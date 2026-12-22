// SPDX-License-Identifier: GPL-3.0-or-later
//! A plain Excel workbook: text, numbers with a format, and formulas with their results.

use anyhow::{Result, bail};
use serde::Deserialize;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub name: String,
    /// Column widths, in characters.
    pub widths: Vec<f64>,
    /// Rows that stay in place at the top.
    pub freeze: usize,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Number(f64),
    Text(String),
    /// A value with a look and, for a number, the formula it comes from (without the `=`).
    Styled {
        v: Box<Cell>,
        #[serde(default)]
        s: String,
        #[serde(default)]
        f: Option<String>,
    },
    Empty(Option<()>),
}

/// The looks a cell may have, in the order of `cellXfs` below.
const LOOKS: [&str; 14] = [
    "", "title", "head", "money", "int", "metre", "coord", "bold", "sum", "note", "percent",
    "summoney", "input", "headr",
];

const STYLES: &str = r##"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="4"><numFmt numFmtId="164" formatCode="&quot;R$&quot;\ #,##0.00"/><numFmt numFmtId="165" formatCode="#,##0.0"/><numFmt numFmtId="166" formatCode="0.0000000"/><numFmt numFmtId="167" formatCode="+0%;-0%;0%"/></numFmts><fonts count="6"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="16"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font><font><i/><sz val="10"/><color rgb="FF64748B"/><name val="Calibri"/></font><font><sz val="11"/><color rgb="FF1D4ED8"/><name val="Calibri"/></font></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF1F2937"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFF1F5F9"/></patternFill></fill></fills><borders count="2"><border/><border><left/><right/><top style="thin"><color rgb="FF94A3B8"/></top><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="14"><xf/><xf fontId="1" applyFont="1"/><xf fontId="2" fillId="2" applyFont="1" applyFill="1" applyAlignment="1"><alignment vertical="center" wrapText="1"/></xf><xf numFmtId="164" applyNumberFormat="1"/><xf numFmtId="3" applyNumberFormat="1"/><xf numFmtId="165" applyNumberFormat="1"/><xf numFmtId="166" applyNumberFormat="1"/><xf fontId="3" applyFont="1"/><xf fontId="3" fillId="3" borderId="1" applyFont="1" applyFill="1" applyBorder="1"/><xf fontId="4" applyFont="1" applyAlignment="1"><alignment vertical="top" wrapText="1"/></xf><xf numFmtId="167" applyNumberFormat="1"/><xf numFmtId="164" fontId="3" fillId="3" borderId="1" applyNumberFormat="1" applyFont="1" applyFill="1" applyBorder="1"/><xf numFmtId="164" fontId="5" applyNumberFormat="1" applyFont="1"/><xf fontId="2" fillId="2" applyFont="1" applyFill="1" applyAlignment="1"><alignment horizontal="right" vertical="center" wrapText="1"/></xf></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"##;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            // XML 1.0 has no room for the other control characters.
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn column(mut at: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, (b'A' + (at % 26) as u8) as char);
        if at < 26 {
            return out;
        }
        at = at / 26 - 1;
    }
}

fn cell(out: &mut String, place: &str, cell: &Cell, look: usize, formula: Option<&str>) {
    let formula = formula
        .map(|f| format!("<f>{}</f>", escaped(f)))
        .unwrap_or_default();
    let _ = match cell {
        Cell::Number(n) if n.is_finite() => {
            write!(out, r#"<c r="{place}" s="{look}">{formula}<v>{n}</v></c>"#)
        }
        Cell::Text(text) => write!(
            out,
            r#"<c r="{place}" s="{look}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
            escaped(text)
        ),
        Cell::Styled { v, s, f } => {
            let look = LOOKS.iter().position(|look| look == s).unwrap_or(0);
            return self::cell(out, place, v, look, f.as_deref());
        }
        _ => write!(out, r#"<c r="{place}" s="{look}"/>"#),
    };
}

fn page(sheet: &Sheet) -> String {
    let mut out = format!(
        r#"{HEAD}<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetViews><sheetView showGridLines="0" workbookViewId="0">"#
    );
    if sheet.freeze > 0 {
        let _ = write!(
            out,
            r#"<pane ySplit="{0}" topLeftCell="A{1}" activePane="bottomLeft" state="frozen"/>"#,
            sheet.freeze,
            sheet.freeze + 1
        );
    }
    out += "</sheetView></sheetViews>";
    if !sheet.widths.is_empty() {
        out += "<cols>";
        for (at, width) in sheet.widths.iter().enumerate() {
            let _ = write!(
                out,
                r#"<col min="{0}" max="{0}" width="{width}" customWidth="1"/>"#,
                at + 1
            );
        }
        out += "</cols>";
    }
    out += "<sheetData>";
    for (row, cells) in sheet.rows.iter().enumerate() {
        let _ = write!(out, r#"<row r="{}">"#, row + 1);
        for (at, value) in cells.iter().enumerate() {
            cell(
                &mut out,
                &format!("{}{}", column(at), row + 1),
                value,
                0,
                None,
            );
        }
        out += "</row>";
    }
    out += r#"</sheetData><pageMargins left="0.5" right="0.5" top="0.6" bottom="0.6" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape" fitToWidth="1" fitToHeight="0"/></worksheet>"#;
    out
}

/// Excel takes names of up to 31 characters, each once, without some signs.
fn names(sheets: &[Sheet]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for sheet in sheets {
        let plain: String = sheet
            .name
            .chars()
            .map(|c| if r"[]:*?/\".contains(c) { ' ' } else { c })
            .take(28)
            .collect();
        let plain = plain.trim().trim_matches('\'');
        let plain = if plain.is_empty() { "Sheet" } else { plain };
        let mut name = plain.to_string();
        let mut n = 2;
        while out.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
            name = format!("{plain} {n}");
            n += 1;
        }
        out.push(name);
    }
    out
}

pub fn workbook(sheets: &[Sheet]) -> Result<Vec<u8>> {
    if sheets.is_empty() {
        bail!("there is nothing to put in the workbook");
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, text: &str| -> Result<()> {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
        Ok(())
    };
    let (mut types, mut pages, mut links) = (String::new(), String::new(), String::new());
    for (at, name) in names(sheets).iter().enumerate() {
        let n = at + 1;
        let _ = write!(
            types,
            r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#
        );
        let _ = write!(
            pages,
            r#"<sheet name="{}" sheetId="{n}" r:id="rId{n}"/>"#,
            escaped(name)
        );
        let _ = write!(
            links,
            r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        );
        add(&format!("xl/worksheets/sheet{n}.xml"), &page(&sheets[at]))?;
    }
    add(
        "[Content_Types].xml",
        &format!(
            r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{types}</Types>"#
        ),
    )?;
    add(
        "_rels/.rels",
        &format!(
            r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    )?;
    add(
        "xl/workbook.xml",
        &format!(
            r#"{HEAD}<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{pages}</sheets><calcPr calcId="0" fullCalcOnLoad="1"/></workbook>"#
        ),
    )?;
    add(
        "xl/_rels/workbook.xml.rels",
        &format!(
            r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{links}<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
            sheets.len() + 1
        ),
    )?;
    add("xl/styles.xml", &format!("{HEAD}{STYLES}"))?;
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn columns_are_named_as_in_excel() {
        assert_eq!(
            [0, 25, 26, 701, 702].map(column),
            ["A", "Z", "AA", "ZZ", "AAA"]
        );
    }

    #[test]
    fn values_formulas_and_text_are_written() {
        let sheets: Vec<Sheet> = serde_json::from_value(serde_json::json!([
            {"name": "Orçamento: 1/2", "widths": [30, 12], "freeze": 1, "rows": [
                [{"v": "Item", "s": "head"}, null, 2.5],
                ["=1+1 <b> & \u{1}", {"v": 7, "s": "money", "f": "B1*2"}]]},
            {"name": "orçamento  1 2", "rows": []}, {"name": "Orçamento  1 2", "rows": []}
        ]))
        .expect("sheets");
        let bytes = workbook(&sheets).expect("a workbook");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip");
        let mut read = |name: &str| {
            let mut text = String::new();
            zip.by_name(name)
                .expect(name)
                .read_to_string(&mut text)
                .expect("text");
            roxmltree::Document::parse(&text).expect("sound XML");
            text
        };
        let page = read("xl/worksheets/sheet1.xml");
        assert!(
            page.contains(r#"<c r="B2" s="3"><f>B1*2</f><v>7</v></c>"#),
            "{page}"
        );
        assert!(
            page.contains("=1+1 &lt;b&gt; &amp; </t>"),
            "text is never a formula: {page}"
        );
        let book = read("xl/workbook.xml");
        assert!(
            book.contains(r#"name="Orçamento  1 2""#)
                && book.contains(r#"name="orçamento  1 2 2""#),
            "{book}"
        );
        read("xl/styles.xml");
        read("[Content_Types].xml");
    }
}
