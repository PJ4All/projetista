// SPDX-License-Identifier: GPL-3.0-or-later
//! Bit-level reader for the compressed field types of the DWG format.
//!
//! Reads past the end never panic: they return zero and set `over`, so a
//! damaged object can be skipped without losing the rest of the drawing.

#[derive(Clone)]
pub struct Bits<'a> {
    data: &'a [u8],
    /// Position and limit, in bits.
    pub pos: usize,
    end: usize,
    /// True once something was read past the end.
    pub over: bool,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Bits {
            data,
            pos: 0,
            end: data.len() * 8,
            over: false,
        }
    }
    /// The same data, read from another bit position.
    pub fn at(&self, pos: usize) -> Self {
        Bits {
            data: self.data,
            pos,
            end: self.end,
            over: pos > self.end,
        }
    }
    /// Bits left to read.
    pub fn left(&self) -> usize {
        self.end.saturating_sub(self.pos)
    }
    pub fn skip(&mut self, bits: usize) {
        if bits > self.left() {
            self.over = true;
            self.pos = self.end;
        } else {
            self.pos += bits;
        }
    }

    // ---- raw types (least significant byte first)
    pub fn b(&mut self) -> bool {
        if self.pos >= self.end {
            self.over = true;
            return false;
        }
        let v = self.data[self.pos >> 3] >> (7 - (self.pos & 7)) & 1;
        self.pos += 1;
        v == 1
    }
    pub fn bb(&mut self) -> u8 {
        (self.b() as u8) << 1 | self.b() as u8
    }
    pub fn rc(&mut self) -> u8 {
        if self.left() < 8 {
            self.over = true;
            self.pos = self.end;
            return 0;
        }
        let (i, s) = (self.pos >> 3, self.pos & 7);
        self.pos += 8;
        if s == 0 {
            self.data[i]
        } else {
            self.data[i] << s | self.data[i + 1] >> (8 - s)
        }
    }
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        std::array::from_fn(|_| self.rc())
    }
    pub fn rs(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }
    pub fn rs_be(&mut self) -> u16 {
        u16::from_be_bytes(self.bytes())
    }
    pub fn rl(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }
    pub fn rd(&mut self) -> f64 {
        f64::from_le_bytes(self.bytes())
    }

    // ---- compressed types
    pub fn bs(&mut self) -> u16 {
        match self.bb() {
            0 => self.rs(),
            1 => self.rc() as u16,
            2 => 0,
            _ => 256,
        }
    }
    pub fn bl(&mut self) -> u32 {
        match self.bb() {
            0 => self.rl(),
            1 => self.rc() as u32,
            _ => 0,
        }
    }
    pub fn bll(&mut self) -> u64 {
        let n = self.bb() << 1 | self.b() as u8;
        (0..n).fold(0, |v, i| v | (self.rc() as u64) << (8 * i))
    }
    pub fn bd(&mut self) -> f64 {
        match self.bb() {
            0 => self.rd(),
            1 => 1.0,
            _ => 0.0,
        }
    }
    pub fn bd3(&mut self) -> [f64; 3] {
        [self.bd(), self.bd(), self.bd()]
    }
    /// A double stored as the difference to a default.
    pub fn dd(&mut self, default: f64) -> f64 {
        let mut d = default.to_le_bytes();
        match self.bb() {
            0 => return default,
            1 => d[..4].copy_from_slice(&self.bytes::<4>()),
            2 => {
                d[4..6].copy_from_slice(&self.bytes::<2>());
                d[..4].copy_from_slice(&self.bytes::<4>());
            }
            _ => return self.rd(),
        }
        f64::from_le_bytes(d)
    }
    /// Object type (R2010 and later).
    pub fn object_type(&mut self) -> u16 {
        match self.bb() {
            0 => self.rc() as u16,
            1 => self.rc() as u16 + 0x1f0,
            _ => self.rs(),
        }
    }
    /// Modular short: object sizes.
    pub fn ms(&mut self) -> usize {
        let lo = self.rs() as usize;
        if lo & 0x8000 == 0 {
            return lo;
        }
        (lo & 0x7fff) | (self.rs() as usize & 0x7fff) << 15
    }
    /// Unsigned modular char.
    pub fn umc(&mut self) -> u64 {
        let mut v = 0;
        for i in 0..10 {
            let c = self.rc();
            v |= ((c & 0x7f) as u64) << (7 * i);
            if c & 0x80 == 0 {
                break;
            }
        }
        v
    }
    /// Signed modular char: bit 6 of the last byte is the sign.
    pub fn mc(&mut self) -> i64 {
        let mut v = 0i64;
        for i in 0..9 {
            let c = self.rc();
            if c & 0x80 == 0 {
                v |= ((c & 0x3f) as i64) << (7 * i);
                return if c & 0x40 != 0 { -v } else { v };
            }
            v |= ((c & 0x7f) as i64) << (7 * i);
        }
        v
    }
    /// Handle reference, resolved against the handle of the object it is in.
    pub fn h(&mut self, owner: u64) -> u64 {
        let c = self.rc();
        let v = (0..(c & 15).min(8)).fold(0u64, |v, _| v << 8 | self.rc() as u64);
        match c >> 4 {
            6 => owner.wrapping_add(1),
            8 => owner.wrapping_sub(1),
            10 => owner.wrapping_add(v),
            12 => owner.wrapping_sub(v),
            _ => v,
        }
    }
    /// Text in the drawing's code page (up to R2004).
    pub fn tv(&mut self) -> String {
        let n = self.bs() as usize;
        if n * 8 > self.left() {
            self.over = true;
            return String::new();
        }
        let raw: Vec<u8> = (0..n).map(|_| self.rc()).collect();
        windows_1252(&raw)
    }
    /// UTF-16 text (R2007 and later).
    pub fn tu(&mut self) -> String {
        let n = self.bs() as usize;
        if n * 16 > self.left() {
            self.over = true;
            return String::new();
        }
        let raw: Vec<u16> = (0..n).map(|_| self.rs()).collect();
        String::from_utf16_lossy(&raw)
            .trim_end_matches('\0')
            .to_string()
    }
}

/// Windows-1252, the code page of Western European and Brazilian drawings.
pub fn windows_1252(raw: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    raw.iter()
        .map(|&b| match b {
            0x80..=0x9f => HIGH[b as usize - 0x80],
            _ => b as char,
        })
        .collect::<String>()
        .trim_end_matches('\0')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_numbers() {
        // BS: 01 + 0x0f, then 10 (zero), then 11 (256)
        let d = [0b0100_0011, 0b1110_1100];
        let mut b = Bits::new(&d);
        assert_eq!((b.bs(), b.bs(), b.bs()), (15, 0, 256));
        // BD: 01 = 1.0, 10 = 0.0
        let d = [0b0110_0000];
        let mut b = Bits::new(&d);
        assert_eq!((b.bd(), b.bd()), (1.0, 0.0));
        // Modular chars, from the specification.
        assert_eq!(Bits::new(&[0x82, 0x24]).umc(), 4610);
        assert_eq!(Bits::new(&[0xe9, 0x97, 0xe6, 0x35]).mc(), 112823273);
        assert_eq!(Bits::new(&[0x85, 0x4b]).mc(), -1413);
        assert_eq!(Bits::new(&[0x31, 0xf4, 0x8d, 0x00]).ms(), 4650033);
    }

    #[test]
    fn handles_are_resolved() {
        assert_eq!(Bits::new(&[0x51, 0x0f]).h(1), 0x0f);
        assert_eq!(Bits::new(&[0x60]).h(0x20), 0x21);
        assert_eq!(Bits::new(&[0xc1, 0x05]).h(0x20), 0x1b);
    }

    #[test]
    fn reading_past_the_end_is_safe() {
        let mut b = Bits::new(&[0x00]);
        assert_eq!(b.rd(), 0.0);
        assert!(b.over);
        assert_eq!(b.tu(), "");
    }

    #[test]
    fn code_page() {
        assert_eq!(
            windows_1252(b"S\xc3O JOS\xc9 \x96 m\xb2\0"),
            "SÃO JOSÉ – m²"
        );
    }
}
