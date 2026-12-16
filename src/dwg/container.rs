// SPDX-License-Identifier: GPL-3.0-or-later
//! The file layouts of DWG: how the sections are stored and compressed.
//!
//! - R13 to R2000: sections at plain file offsets.
//! - R2004, R2010 and later: pages compressed with an LZ77 variant.
//! - R2007: another LZ77 variant, with interleaved Reed-Solomon blocks.

use super::bits::Bits;
use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::collections::HashMap;

/// The sections needed to read a drawing.
pub struct Sections<'a> {
    pub header: Cow<'a, [u8]>,
    pub classes: Cow<'a, [u8]>,
    /// Object map: handle -> offset in `objects`.
    pub handles: Cow<'a, [u8]>,
    pub objects: Cow<'a, [u8]>,
}

/// No section of a real drawing is larger; refuse to allocate for damaged sizes.
const MAX_SECTION: usize = 2 << 30;

pub fn open(file: &[u8], version: u8) -> Result<Sections<'_>> {
    match version {
        12..=15 => plain(file),
        21 => {
            let f = Paged2007::open(file)?;
            f.sections()
        }
        _ => {
            let f = Paged2004::open(file)?;
            f.sections()
        }
    }
}

fn u32_at(d: &[u8], i: usize) -> Result<u32> {
    let b = d.get(i..i + 4).context("the DWG file is truncated")?;
    Ok(u32::from_le_bytes(b.try_into()?))
}

fn u64_at(d: &[u8], i: usize) -> Result<u64> {
    let b = d.get(i..i + 8).context("the DWG file is truncated")?;
    Ok(u64::from_le_bytes(b.try_into()?))
}

fn slice(d: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    at.checked_add(len)
        .and_then(|end| d.get(at..end))
        .context("the DWG file is truncated")
}

// ---------------------------------------------------------------- R13 - R2000

fn plain(file: &[u8]) -> Result<Sections<'_>> {
    let mut found: HashMap<u8, &[u8]> = HashMap::new();
    for i in 0..u32_at(file, 0x15)?.min(16) as usize {
        let at = 0x19 + i * 9;
        let (id, pos, len) = (
            *file.get(at).context("the DWG file is truncated")?,
            u32_at(file, at + 1)? as usize,
            u32_at(file, at + 5)? as usize,
        );
        if let Ok(s) = slice(file, pos, len) {
            found.insert(id, s);
        }
    }
    let get = |id| found.get(&id).copied().unwrap_or_default();
    Ok(Sections {
        header: get(0).into(),
        classes: get(1).into(),
        handles: (*found.get(&2).context("the DWG file has no object map")?).into(),
        objects: file.into(),
    })
}

// ---------------------------------------------------------------- R2004, R2010+

struct Section2004 {
    size: usize,
    max_page: usize,
    compressed: bool,
    encrypted: bool,
    /// Page number and offset of its data in the section.
    pages: Vec<(i32, usize)>,
}

struct Paged2004<'a> {
    file: &'a [u8],
    /// Page number -> file offset.
    pages: HashMap<i32, usize>,
    sections: HashMap<String, Section2004>,
}

impl<'a> Paged2004<'a> {
    fn open(file: &'a [u8]) -> Result<Self> {
        // The file header is XORed with a fixed pseudo-random sequence.
        let mut seed = 1u32;
        let head: Vec<u8> = slice(file, 0x80, 0x6c)?
            .iter()
            .map(|b| {
                seed = seed.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
                b ^ (seed >> 16) as u8
            })
            .collect();
        ensure!(head.starts_with(b"AcFssFcAJMB"), "not a valid DWG file");
        let map_at = u64_at(&head, 0x54)? as usize + 0x100;
        let info_id = u32_at(&head, 0x5c)? as i32;

        let map = Self::system_page(file, map_at)?;
        let (mut pages, mut at, mut i) = (HashMap::new(), 0x100usize, 0);
        while i + 8 <= map.len() {
            let (id, size) = (u32_at(&map, i)? as i32, u32_at(&map, i + 4)? as usize);
            pages.insert(id, at);
            at = at.saturating_add(size);
            // Negative: an unused gap, with 16 more bytes about it.
            i += if id < 0 { 24 } else { 8 };
        }

        let info_at = *pages.get(&info_id).context("the DWG has no section map")?;
        let info = Self::system_page(file, info_at)?;
        let mut sections = HashMap::new();
        let mut i = 20;
        for _ in 0..u32_at(&info, 0)? {
            let Ok(rec) = slice(&info, i, 96) else { break };
            i += 96;
            let name = rec[32..].split(|b| *b == 0).next().unwrap_or_default();
            let mut s = Section2004 {
                size: u64_at(rec, 0)? as usize,
                max_page: u32_at(rec, 12)? as usize,
                compressed: u32_at(rec, 20)? == 2,
                encrypted: u32_at(rec, 28)? == 1,
                pages: vec![],
            };
            for _ in 0..u32_at(rec, 8)? {
                let Ok(p) = slice(&info, i, 16) else { break };
                i += 16;
                s.pages.push((u32_at(p, 0)? as i32, u64_at(p, 8)? as usize));
            }
            sections.insert(String::from_utf8_lossy(name).into_owned(), s);
        }
        Ok(Paged2004 {
            file,
            pages,
            sections,
        })
    }

    /// The page map and the section map: a 20-byte header, then compressed data.
    fn system_page(file: &[u8], at: usize) -> Result<Vec<u8>> {
        let h = slice(file, at, 20)?;
        let (size, packed) = (u32_at(h, 4)? as usize, u32_at(h, 8)? as usize);
        ensure!(size < MAX_SECTION, "damaged DWG file (page map size)");
        let mut out = vec![0; size];
        unpack_2004(slice(file, at + 20, packed)?, &mut out);
        Ok(out)
    }

    fn section(&self, name: &str) -> Result<Vec<u8>> {
        let s = self
            .sections
            .get(name)
            .with_context(|| format!("the DWG has no section {name}"))?;
        ensure!(!s.encrypted, "DWG_ENCRYPTED: the drawing has a password");
        ensure!(s.size < MAX_SECTION, "damaged DWG file (section size)");
        let mut out = vec![0; s.size];
        for (id, start) in &s.pages {
            let Some(&at) = self.pages.get(id) else {
                continue;
            };
            let Some(dst) = out.get_mut(*start..) else {
                continue;
            };
            // The page header is XORed with a mask made from its own offset.
            let mask = 0x4164_536b ^ at as u32;
            let packed = (u32_at(self.file, at + 8)? ^ mask) as usize;
            let room = dst.len().min(s.max_page);
            if s.compressed {
                unpack_2004(slice(self.file, at + 32, packed)?, &mut dst[..room]);
            } else {
                let n = room.min(packed);
                dst[..n].copy_from_slice(slice(self.file, at + 32, n)?);
            }
        }
        Ok(out)
    }

    fn sections(&self) -> Result<Sections<'a>> {
        Ok(Sections {
            header: self.section("AcDb:Header").unwrap_or_default().into(),
            classes: self.section("AcDb:Classes").unwrap_or_default().into(),
            handles: self.section("AcDb:Handles")?.into(),
            objects: self.section("AcDb:AcDbObjects")?.into(),
        })
    }
}

/// Copies `len` bytes from `offset` bytes back; the ranges may overlap.
fn copy_back(dst: &mut [u8], at: &mut usize, offset: usize, len: usize) -> bool {
    if offset == 0 || offset > *at {
        return false;
    }
    let len = len.min(dst.len() - *at);
    if offset >= len {
        dst.copy_within(*at - offset..*at - offset + len, *at);
    } else {
        for i in *at..*at + len {
            dst[i] = dst[i - offset];
        }
    }
    *at += len;
    true
}

/// LZ77 variant of R2004 and R2010+. Stops quietly at damaged data: what was
/// unpacked so far is kept.
fn unpack_2004(src: &[u8], dst: &mut [u8]) {
    let _ = unpack_2004_inner(src, dst);
}

fn unpack_2004_inner(src: &[u8], dst: &mut [u8]) -> Option<()> {
    let mut s = src.iter().copied();
    // A run length continues over zero bytes, each worth 255.
    fn long(s: &mut impl Iterator<Item = u8>, base: usize) -> Option<usize> {
        let mut n = base;
        loop {
            match s.next()? {
                0 => n += 0xff,
                b => return Some(n + b as usize),
            }
        }
    }
    let literal_len = |s: &mut std::iter::Copied<std::slice::Iter<u8>>, op: u8| match op & 15 {
        0 => long(s, 15 + 3),
        n => Some(n as usize + 3),
    };
    let mut at = 0;
    let mut op = s.next()?;
    let mut literal = if op & 0xf0 == 0 {
        literal_len(&mut s, op)?
    } else {
        0
    };
    loop {
        if literal > 0 {
            for b in s.by_ref().take(literal) {
                *dst.get_mut(at)? = b;
                at += 1;
            }
            op = s.next()?;
        }
        let (len, offset, low);
        match op {
            0x11 => return Some(()),
            0x10..=0x3f => {
                let far = op < 0x20;
                let bits = if far { 7 } else { 0x1f };
                len = 2 + match (op & bits) as usize {
                    0 => long(&mut s, bits as usize)?,
                    n => n,
                };
                let (b1, b2) = (s.next()?, s.next()?);
                let o = (b1 >> 2) as usize | (b2 as usize) << 6;
                offset = if far {
                    (o | ((op & 8) as usize) << 11) + 0x4000
                } else {
                    o + 1
                };
                low = b1;
            }
            0x40.. => {
                len = (op >> 4) as usize - 1;
                offset = ((op >> 2 & 3) as usize | (s.next()? as usize) << 2) + 1;
                low = op;
            }
            _ => return None,
        }
        if !copy_back(dst, &mut at, offset, len) || at == dst.len() {
            return None;
        }
        literal = (low & 3) as usize;
        if literal == 0 {
            op = s.next()?;
            if op & 0xf0 == 0 {
                literal = literal_len(&mut s, op)?;
            }
        }
    }
}

// ---------------------------------------------------------------- R2007

struct Page2007 {
    start: usize,
    id: i64,
    size: usize,
    packed: usize,
}

struct Paged2007<'a> {
    file: &'a [u8],
    /// Page id -> file offset and size.
    pages: HashMap<i64, (usize, usize)>,
    sections: HashMap<String, (usize, Vec<Page2007>)>,
}

impl<'a> Paged2007<'a> {
    fn open(file: &'a [u8]) -> Result<Self> {
        let head = deinterleave(slice(file, 0x80, 0x3d8)?, 3, 239)?;
        let packed = u32_at(&head, 24)? as usize;
        let mut h = vec![0; 34 * 8];
        if packed > 0 && packed < head.len() - 32 {
            unpack_2007(&head[32..32 + packed], &mut h);
        } else {
            h.copy_from_slice(&head[32..32 + 34 * 8]);
        }
        let field = |i: usize| u64_at(&h, i * 8).map(|v| v as usize);

        let map = Self::system_page(
            file,
            0x480usize.saturating_add(field(7)?),
            field(10)?,
            field(11)?,
            field(3)?,
        )?;
        let (mut pages, mut at) = (HashMap::new(), 0x480usize);
        for r in map.as_chunks::<16>().0 {
            let size = u64_at(r, 0)? as usize;
            pages.insert(u64_at(r, 8)? as i64, (at, size));
            at = at.saturating_add(size);
        }

        let (map_at, _) = *pages
            .get(&(field(24)? as i64))
            .context("the DWG has no section map")?;
        let map = Self::system_page(file, map_at, field(22)?, field(25)?, field(27)?)?;
        let mut sections = HashMap::new();
        let mut i = 0;
        while let Ok(rec) = slice(&map, i, 64) {
            let (size, name_len, n) = (
                u64_at(rec, 0)? as usize,
                u64_at(rec, 32)? as usize,
                u64_at(rec, 56)? as usize,
            );
            i += 64;
            let Ok(raw) = slice(&map, i, name_len) else {
                break;
            };
            i += name_len;
            let name: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|c| *c != 0)
                .collect();
            let mut list = vec![];
            for _ in 0..n {
                let Ok(p) = slice(&map, i, 56) else { break };
                i += 56;
                list.push(Page2007 {
                    start: u64_at(p, 0)? as usize,
                    id: u64_at(p, 16)? as i64,
                    size: u64_at(p, 24)? as usize,
                    packed: u64_at(p, 32)? as usize,
                });
            }
            sections.insert(String::from_utf16_lossy(&name), (size, list));
        }
        Ok(Paged2007 {
            file,
            pages,
            sections,
        })
    }

    fn system_page(
        file: &[u8],
        at: usize,
        packed: usize,
        size: usize,
        repeat: usize,
    ) -> Result<Vec<u8>> {
        ensure!(
            packed <= file.len() && size < MAX_SECTION && repeat <= 1024,
            "damaged DWG file (page map size)"
        );
        let blocks = (packed.next_multiple_of(8) * repeat).div_ceil(239);
        let raw = slice(file, at, blocks * 255)?;
        let data = deinterleave(raw, blocks, 239)?;
        Ok(unpacked(&data, packed, size)?.into_owned())
    }

    fn section(&self, name: &str) -> Result<Vec<u8>> {
        let (size, list) = self
            .sections
            .get(name)
            .with_context(|| format!("the DWG has no section {name}"))?;
        ensure!(*size < MAX_SECTION, "damaged DWG file (section size)");
        let mut out = vec![0; *size];
        for p in list {
            let Some(&(at, on_disk)) = self.pages.get(&p.id) else {
                continue;
            };
            ensure!(
                p.packed <= self.file.len() && p.size < MAX_SECTION,
                "damaged DWG file (page size)"
            );
            let blocks = p.packed.next_multiple_of(8).div_ceil(251);
            // A page is either stored as is, or in blocks of 251 bytes of data
            // and 4 of parity.
            let data: Cow<[u8]> =
                if p.packed != p.size || on_disk == (blocks * 255).next_multiple_of(32) {
                    let raw = slice(self.file, at, blocks * 255)?;
                    deinterleave(raw, blocks, 251)?.into()
                } else {
                    slice(self.file, at, p.size)?.into()
                };
            let data = unpacked(&data, p.packed, p.size)?;
            if let Some(dst) = out.get_mut(p.start..) {
                let n = dst.len().min(data.len());
                dst[..n].copy_from_slice(&data[..n]);
            }
        }
        Ok(out)
    }

    fn sections(&self) -> Result<Sections<'a>> {
        Ok(Sections {
            header: self.section("AcDb:Header").unwrap_or_default().into(),
            classes: self.section("AcDb:Classes").unwrap_or_default().into(),
            handles: self.section("AcDb:Handles")?.into(),
            objects: self.section("AcDb:AcDbObjects")?.into(),
        })
    }
}

/// Takes the data bytes out of interleaved 255-byte Reed-Solomon blocks. The
/// parity is not used: files on disk are not expected to have bit errors.
fn deinterleave(src: &[u8], blocks: usize, data: usize) -> Result<Vec<u8>> {
    if blocks == 0 || src.len() < blocks * data {
        bail!("damaged DWG file (page blocks)");
    }
    let mut out = Vec::with_capacity(blocks * data);
    for b in 0..blocks {
        out.extend(src[b..].iter().step_by(blocks).take(data));
    }
    Ok(out)
}

fn unpacked(data: &[u8], packed: usize, size: usize) -> Result<Cow<'_, [u8]>> {
    if packed < size {
        let mut out = vec![0; size];
        unpack_2007(slice(data, 0, packed)?, &mut out);
        Ok(out.into())
    } else {
        Ok(slice(data, 0, size)?.into())
    }
}

/// LZ77 variant of R2007. Stops quietly at damaged data.
fn unpack_2007(src: &[u8], dst: &mut [u8]) {
    let _ = unpack_2007_inner(src, dst);
}

fn unpack_2007_inner(src: &[u8], dst: &mut [u8]) -> Option<()> {
    let (mut i, mut at, mut len) = (0usize, 0usize, 0usize);
    let next = |i: &mut usize| {
        *i += 1;
        src.get(*i - 1).map(|b| *b as usize)
    };
    // Length and offset of a back reference. The opcode left in `op` holds the
    // length of the literal run that follows.
    let instruction = |i: &mut usize, op: &mut usize| -> Option<(usize, usize)> {
        Some(match *op >> 4 {
            0 => {
                let len = (*op & 15) + 0x13;
                let off = next(i)?;
                *op = next(i)?;
                (len + (*op >> 3 & 0x10), off + ((*op & 0x78) << 5) + 1)
            }
            1 => {
                let len = (*op & 15) + 3;
                let off = next(i)?;
                *op = next(i)?;
                (len, off + ((*op & 0xf8) << 5) + 1)
            }
            2 => {
                let off = next(i)? | next(i)? << 8;
                let len = *op & 7;
                if *op & 8 == 0 {
                    *op = next(i)?;
                    (len + (*op & 0xf8), off)
                } else {
                    let len = len + (next(i)? << 3);
                    *op = next(i)?;
                    (len + ((*op & 0xf8) << 8) + 0x100, off + 1)
                }
            }
            n => {
                let off = *op & 15;
                *op = next(i)?;
                (n, off + ((*op & 0xf8) << 1) + 1)
            }
        })
    };
    let mut op = next(&mut i)?;
    if op & 0xf0 == 0x20 {
        i += 2;
        len = next(&mut i)? & 7;
    }
    while i < src.len() {
        if len == 0 {
            len = op + 8;
            if len == 0x17 {
                let mut n = next(&mut i)?;
                len += n;
                if n == 0xff {
                    loop {
                        n = next(&mut i)? | next(&mut i)? << 8;
                        len += n;
                        if n != 0xffff {
                            break;
                        }
                    }
                }
            }
        }
        shuffled_copy(src.get(i..i + len)?, dst.get_mut(at..at + len)?);
        i += len;
        at += len;
        if i >= src.len() {
            return Some(());
        }
        op = next(&mut i)?;
        loop {
            let (n, off) = instruction(&mut i, &mut op)?;
            if !copy_back(dst, &mut at, off, n) {
                return None;
            }
            len = op & 7;
            if len != 0 || i >= src.len() {
                break;
            }
            op = next(&mut i)?;
            if op >> 4 == 0 {
                break;
            }
            if op >> 4 == 15 {
                op &= 15;
            }
        }
    }
    Some(())
}

/// Literal runs of R2007 are stored in shuffled groups: the groups of each run
/// length, as (source offset, size); groups of 2 and 3 are reversed, and the
/// two halves of a group of 16 are swapped.
fn shuffled_copy(mut src: &[u8], dst: &mut [u8]) {
    #[rustfmt::skip]
    const GROUPS: [&[(usize, usize)]; 32] = [
        &[], &[(0, 1)], &[(0, 2)], &[(0, 3)], &[(0, 4)],
        &[(4, 1), (0, 4)], &[(5, 1), (1, 4), (0, 1)], &[(5, 2), (1, 4), (0, 1)],
        &[(0, 8)], &[(8, 1), (0, 8)], &[(9, 1), (1, 8), (0, 1)], &[(9, 2), (1, 8), (0, 1)],
        &[(8, 4), (0, 8)], &[(12, 1), (8, 4), (0, 8)],
        &[(13, 1), (9, 4), (1, 8), (0, 1)], &[(13, 2), (9, 4), (1, 8), (0, 1)],
        &[(0, 16)], &[(9, 8), (8, 1), (0, 8)], &[(17, 1), (1, 16), (0, 1)],
        &[(16, 3), (0, 16)], &[(16, 4), (0, 16)], &[(20, 1), (16, 4), (0, 16)],
        &[(20, 2), (16, 4), (0, 16)], &[(20, 3), (16, 4), (0, 16)],
        &[(16, 8), (0, 16)], &[(17, 8), (16, 1), (0, 16)],
        &[(25, 1), (17, 8), (16, 1), (0, 16)], &[(25, 2), (17, 8), (16, 1), (0, 16)],
        &[(24, 4), (16, 8), (0, 16)], &[(28, 1), (24, 4), (16, 8), (0, 16)],
        &[(28, 2), (24, 4), (16, 8), (0, 16)],
        &[(30, 1), (26, 4), (18, 8), (2, 16), (0, 2)],
    ];
    let mut out = dst.iter_mut();
    let mut put = |b: &[u8]| b.iter().zip(&mut out).for_each(|(b, o)| *o = *b);
    let mut group = |src: &[u8], at: usize, n: usize| match n {
        2 => put(&[src[at + 1], src[at]]),
        3 => put(&[src[at + 2], src[at + 1], src[at]]),
        16 => {
            let mut g = [0; 16];
            g[..8].copy_from_slice(&src[at + 8..at + 16]);
            g[8..].copy_from_slice(&src[at..at + 8]);
            put(&g);
        }
        _ => put(&src[at..at + n]),
    };
    while src.len() >= 32 {
        group(src, 16, 16);
        group(src, 0, 16);
        src = &src[32..];
    }
    for (at, n) in GROUPS[src.len()] {
        group(src, *at, *n);
    }
}

/// The object map: handle and offset of every object.
pub fn object_map(data: &[u8]) -> Vec<(u64, usize)> {
    let mut out = vec![];
    let mut page = 0;
    while page + 2 <= data.len() {
        let mut b = Bits::new(&data[page..]);
        let size = b.rs_be() as usize;
        if size <= 2 {
            break;
        }
        let (mut handle, mut offset) = (0u64, 0i64);
        while b.pos < size * 8 && !b.over {
            handle = handle.wrapping_add(b.umc());
            offset = offset.wrapping_add(b.mc());
            if offset >= 0 && !b.over {
                out.push((handle, offset as usize));
            }
        }
        page += size + 2; // and a checksum
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_2004() {
        // Four literals, then 4 bytes copied from 4 back, then the end mark.
        let src = [0x01, b'a', b'b', b'c', b'd', 0x5c, 0x00, 0x11, 0, 0];
        let mut out = [0; 9];
        unpack_2004(&src, &mut out);
        assert_eq!(&out, b"abcdabcd\0");
        // Damaged data must not panic.
        for n in 0..src.len() {
            unpack_2004(&src[..n], &mut out);
        }
        unpack_2004(&[0x5c, 0xff, 0x40], &mut out);
    }

    #[test]
    fn shuffles_every_length_completely() {
        for n in 0..70u8 {
            let src: Vec<u8> = (1..=n).collect();
            let mut out = vec![0; n as usize];
            shuffled_copy(&src, &mut out);
            out.sort();
            assert_eq!(out, src, "length {n}");
        }
    }
}
