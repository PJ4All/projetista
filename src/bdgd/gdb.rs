// SPDX-License-Identifier: GPL-3.0-or-later
//! Reader for the tables of an ESRI File Geodatabase, as the BDGD ships them: a `.gdbtable` with
//! the rows and a `.gdbtablx` with where each row starts. Only the field types the BDGD uses are
//! read; a table with any other type is refused rather than guessed at.

use anyhow::{Context, Result, bail, ensure};
use std::io::Read;

/// What a field holds, and for points, how its coordinates are scaled.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// The object id. It is not stored in the row.
    Oid,
    /// Text, stored as a length and UTF-8 bytes.
    Str,
    /// A 32-bit integer.
    Int32,
    /// A number with decimals, in eight bytes.
    Double,
    /// A point, stored as integers: `x = x_origin + xi / scale`, and the same for y.
    Point {
        x_origin: f64,
        y_origin: f64,
        scale: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    /// Whether a row may leave it out. Each row then starts with a bit for each such field.
    pub nullable: bool,
}

/// The layout of a table: its fields, its row count, and where the first row starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub fields: Vec<Field>,
    pub rows: u32,
    pub rows_start: u64,
}

/// One value of a row. `Oid` stands for the object id, which is not stored in the row.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell<'a> {
    Oid,
    Str(&'a str),
    Int(i32),
    Double(f64),
    Point(f64, f64),
    Null,
}

/// Reads a table header and its field descriptions. `head` must hold at least the start of the
/// `.gdbtable` file, up to the end of the descriptions.
pub fn read_header(head: &[u8]) -> Result<Table> {
    ensure!(
        u32_at(head, 0)? == 3,
        "BDGD_FORMAT: not a geodatabase table"
    );
    let rows = u32_at(head, 4)?;
    let description_len = u32_at(head, 40)? as usize;
    let rows_start = 44 + description_len;
    let count = u16_at(head, 52)? as usize;
    ensure!(
        rows_start <= head.len(),
        "BDGD_FORMAT: the field descriptions are cut short"
    );

    let mut fields = Vec::with_capacity(count);
    let mut p = 54;
    for _ in 0..count {
        let (name, next) = utf16_name(head, p)?;
        p = next;
        let (_alias, next) = utf16_name(head, p)?;
        p = next;
        let kind_code = *head
            .get(p)
            .context("BDGD_FORMAT: a field description is cut short")?;
        p += 1;
        let flags = head.get(p + if kind_code == 4 { 4 } else { 1 });
        let nullable = kind_code != 6 && flags.is_some_and(|f| f & 1 != 0);
        let kind = match kind_code {
            // OID: two bytes of flags follow.
            6 => {
                p += 2;
                Kind::Oid
            }
            // Text: a 4-byte width, then two bytes of flags.
            4 => {
                p += 4 + 2;
                Kind::Str
            }
            // 32-bit integer: three bytes of flags.
            1 => {
                p += 3;
                Kind::Int32
            }
            // A number with decimals: the same three bytes.
            3 => {
                p += 3;
                Kind::Double
            }
            // Geometry: a 4-byte header, the spatial reference text, then a 126-byte domain:
            // one byte, then the origin of x, the origin of y and the scale, as doubles.
            7 => {
                let wkt_len = u16_at(head, p + 2)? as usize;
                let domain = p + 4 + wkt_len;
                let x_origin = f64_at(head, domain + 1)?;
                let y_origin = f64_at(head, domain + 9)?;
                let scale = f64_at(head, domain + 17)?;
                p = domain + 126;
                Kind::Point {
                    x_origin,
                    y_origin,
                    scale,
                }
            }
            other => bail!("BDGD_FORMAT: field {name} has type {other}, which is not supported"),
        };
        fields.push(Field {
            name,
            kind,
            nullable,
        });
    }
    ensure!(
        p == rows_start,
        "BDGD_FORMAT: the field descriptions end at {p}, expected {rows_start}"
    );
    Ok(Table {
        fields,
        rows,
        rows_start: rows_start as u64,
    })
}

/// Decodes one row (the bytes after its length) into `cells`, one per field.
/// The row must be used up exactly; otherwise the table is not in the layout this reads.
pub fn read_row<'a>(row: &'a [u8], fields: &[Field], cells: &mut Vec<Cell<'a>>) -> Result<()> {
    cells.clear();
    let mut p = fields.iter().filter(|f| f.nullable).count().div_ceil(8);
    let mut nullable = 0;
    for field in fields {
        if field.nullable {
            let bits = *row
                .get(nullable / 8)
                .context("BDGD_FORMAT: a row is cut short")?;
            let absent = bits >> (nullable % 8) & 1 != 0;
            nullable += 1;
            if absent {
                cells.push(Cell::Null);
                continue;
            }
        }
        match &field.kind {
            Kind::Oid => cells.push(Cell::Oid),
            Kind::Str => {
                let (len, next) = varuint(row, p)?;
                let end = next + len as usize;
                let bytes = row
                    .get(next..end)
                    .context("BDGD_FORMAT: a text runs past its row")?;
                let text = std::str::from_utf8(bytes)
                    .with_context(|| format!("BDGD_FORMAT: {} is not UTF-8", field.name))?;
                cells.push(Cell::Str(text));
                p = end;
            }
            Kind::Int32 => {
                cells.push(Cell::Int(i32_at(row, p)?));
                p += 4;
            }
            Kind::Double => {
                cells.push(Cell::Double(f64_at(row, p)?));
                p += 8;
            }
            Kind::Point {
                x_origin,
                y_origin,
                scale,
            } => {
                // The length and the type of the shape, then the two coordinates.
                let (_, next) = varuint(row, p)?;
                let (_, next) = varuint(row, next)?;
                let (xi, next) = varuint(row, next)?;
                let (yi, next) = varuint(row, next)?;
                cells.push(Cell::Point(
                    x_origin + xi as f64 / scale,
                    y_origin + yi as f64 / scale,
                ));
                p = next;
            }
        }
    }
    ensure!(
        p == row.len(),
        "BDGD_FORMAT: a row has {} bytes, but its fields use {p}",
        row.len()
    );
    Ok(())
}

/// Reads the rows of a table in order, one at a time, from the start of the `.gdbtable` stream.
/// Row offsets must grow, which is how the geodatabase writes them.
pub struct Rows<R: Read> {
    reader: R,
    offsets: Vec<u64>,
    next: usize,
    position: u64,
    row: Vec<u8>,
}

impl<R: Read> Rows<R> {
    /// `reader` is the `.gdbtable` from its first byte; `index` is the `.gdbtablx` bytes. The index
    /// header says how many entries count (the highest object id); entries past them are not rows.
    pub fn new(reader: R, index: &[u8]) -> Result<Self> {
        ensure!(
            u32_at(index, 0)? == 3,
            "BDGD_FORMAT: not a geodatabase table index"
        );
        let declared = u32_at(index, 8)? as usize;
        let count = declared.min(index.len().saturating_sub(16) / 5);
        let offsets = (0..count)
            .map(|i| {
                let at = 16 + 5 * i;
                let bytes = &index[at..at + 5];
                u64::from(bytes[0])
                    | u64::from(bytes[1]) << 8
                    | u64::from(bytes[2]) << 16
                    | u64::from(bytes[3]) << 24
                    | u64::from(bytes[4]) << 32
            })
            .collect();
        Ok(Self {
            reader,
            offsets,
            next: 0,
            position: 0,
            row: Vec::new(),
        })
    }

    /// The next row with its object id and its bytes, or `None` at the end of the table.
    /// Deleted rows (offset 0 in the index) are skipped.
    pub fn next_row(&mut self) -> Result<Option<(u32, &[u8])>> {
        while self.next < self.offsets.len() {
            let oid = self.next as u32 + 1;
            let offset = self.offsets[self.next];
            self.next += 1;
            if offset == 0 {
                continue;
            }
            ensure!(
                offset >= self.position,
                "BDGD_FORMAT: rows are out of order"
            );
            let skip = offset - self.position;
            if skip > 0 {
                std::io::copy(&mut (&mut self.reader).take(skip), &mut std::io::sink())?;
            }
            let mut len = [0u8; 4];
            self.reader.read_exact(&mut len)?;
            let size = u32::from_le_bytes(len) as usize;
            ensure!(size < 1 << 24, "BDGD_FORMAT: a row claims {size} bytes");
            self.row.resize(size, 0);
            self.reader.read_exact(&mut self.row)?;
            self.position = offset + 4 + size as u64;
            return Ok(Some((oid, &self.row)));
        }
        Ok(None)
    }
}

/// Finds the object id of the table called `name` in the geodatabase catalog.
pub fn find_table(catalog: &[u8], index: &[u8], name: &str) -> Result<Option<u32>> {
    let table = read_header(catalog)?;
    let mut rows = Rows::new(std::io::Cursor::new(catalog), index)?;
    while let Some((oid, row)) = rows.next_row()? {
        let mut cells = Vec::with_capacity(table.fields.len());
        read_row(row, &table.fields, &mut cells)?;
        if let Some(Cell::Str(found)) = cells.get(1)
            && *found == name
        {
            return Ok(Some(oid));
        }
    }
    Ok(None)
}

/// Index of the field called `name`, if the table has it.
pub fn field_index(fields: &[Field], name: &str) -> Option<usize> {
    fields.iter().position(|field| field.name == name)
}

fn u16_at(buf: &[u8], at: usize) -> Result<u16> {
    let bytes = buf
        .get(at..at + 2)
        .context("BDGD_FORMAT: the table is cut short")?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(buf: &[u8], at: usize) -> Result<u32> {
    let bytes = buf
        .get(at..at + 4)
        .context("BDGD_FORMAT: the table is cut short")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn i32_at(buf: &[u8], at: usize) -> Result<i32> {
    Ok(u32_at(buf, at)? as i32)
}

fn f64_at(buf: &[u8], at: usize) -> Result<f64> {
    let bytes = buf
        .get(at..at + 8)
        .context("BDGD_FORMAT: the table is cut short")?;
    let mut raw = [0u8; 8];
    raw.copy_from_slice(bytes);
    Ok(f64::from_le_bytes(raw))
}

/// A name stored as a one-byte length in UTF-16 characters, then the characters.
fn utf16_name(buf: &[u8], at: usize) -> Result<(String, usize)> {
    let chars = *buf
        .get(at)
        .context("BDGD_FORMAT: a field name is cut short")? as usize;
    let bytes = buf
        .get(at + 1..at + 1 + 2 * chars)
        .context("BDGD_FORMAT: a field name is cut short")?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    Ok((String::from_utf16_lossy(&units), at + 1 + 2 * chars))
}

/// A length or count written 7 bits at a time, least significant first; the top bit of each byte
/// says whether another byte follows. Returns the value and the position after it.
fn varuint(buf: &[u8], mut at: usize) -> Result<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *buf
            .get(at)
            .context("BDGD_FORMAT: a number runs past its row")?;
        at += 1;
        ensure!(shift < 64, "BDGD_FORMAT: a number is too long");
        value |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Ok((value, at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &[u8] = include_bytes!("../../tests/fixtures/bdgd/ponnot_header.bin");
    const ROWS: &[u8] = include_bytes!("../../tests/fixtures/bdgd/ponnot_rows.bin");
    const CATALOG: &[u8] = include_bytes!("../../tests/fixtures/bdgd/catalog.gdbtable.bin");
    const CATALOG_INDEX: &[u8] = include_bytes!("../../tests/fixtures/bdgd/catalog.gdbtablx.bin");

    #[test]
    fn reads_the_pole_table_fields() {
        let table = read_header(HEADER).unwrap();
        assert_eq!(table.fields.len(), 27);
        assert_eq!(table.rows_start, 921);
        assert_eq!(table.rows, 6_525_293);
        let names: Vec<&str> = table.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(&names[..4], ["OBJECTID", "Shape", "COD_ID", "DIST"]);
        assert!(names.contains(&"MUN") && names.contains(&"TIP_PN"));
        assert!(matches!(table.fields[1].kind, Kind::Point { .. }));
    }

    #[test]
    fn decodes_the_first_pole_row() {
        let table = read_header(HEADER).unwrap();
        // The first row is 124 bytes; the fixture holds the first three rows.
        let size = u32::from_le_bytes([ROWS[0], ROWS[1], ROWS[2], ROWS[3]]) as usize;
        assert_eq!(size, 124);
        let mut cells = Vec::new();
        read_row(&ROWS[4..4 + size], &table.fields, &mut cells).unwrap();
        let at = |name: &str| {
            let index = field_index(&table.fields, name).unwrap();
            cells[index].clone()
        };
        assert_eq!(at("COD_ID"), Cell::Str("220321737"));
        assert_eq!(at("DIST"), Cell::Int(4950));
        assert_eq!(at("TIP_PN"), Cell::Str("POS"));
        assert_eq!(at("MUN"), Cell::Str("3114550"));
        let Cell::Point(x, y) = at("Shape") else {
            panic!("not a point")
        };
        // Same as the geodatabase reader of GDAL, to better than a nanodegree.
        assert!((x - -50.961179970279375).abs() < 1e-8, "x = {x}");
        assert!((y - -19.91318616620856).abs() < 1e-8, "y = {y}");
    }

    #[test]
    fn finds_the_pole_table_in_the_catalog() {
        assert_eq!(
            find_table(CATALOG, CATALOG_INDEX, "PONNOT").unwrap(),
            Some(56)
        );
        assert_eq!(find_table(CATALOG, CATALOG_INDEX, "NOPE").unwrap(), None);
    }

    #[test]
    fn varuint_reads_multi_byte_numbers() {
        assert_eq!(varuint(&[0x7f], 0).unwrap(), (127, 1));
        assert_eq!(varuint(&[0x80, 0x01], 0).unwrap(), (128, 2));
        assert_eq!(
            varuint(&[0xb3, 0x89, 0xea, 0xea, 0xa5, 0x0b], 0).unwrap(),
            (388_113_269_939, 6)
        );
        assert!(varuint(&[0x80], 0).is_err());
    }

    #[test]
    fn refuses_a_row_that_does_not_match_its_fields() {
        let fields = vec![Field {
            name: "A".into(),
            kind: Kind::Int32,
            nullable: false,
        }];
        let mut cells = Vec::new();
        assert!(read_row(&[1, 0, 0, 0, 9], &fields, &mut cells).is_err());
    }

    #[test]
    fn refuses_unknown_field_types() {
        let mut head = HEADER.to_vec();
        // The first field is the OID: its name and alias come first, then its type byte.
        let (_, after_name) = utf16_name(&head, 54).unwrap();
        let (_, type_at) = utf16_name(&head, after_name).unwrap();
        head[type_at] = 99;
        assert!(read_header(&head).is_err());
    }
}
