//! Text widths read from a font file, for the text effects that need to
//! know how wide a word is (rounded boxes, marker, chars-up, ticker):
//! libass lays text out but does not say where.
//!
//! shortcut: advances only, no kerning or shaping; widths run a little
//! wide for kerned pairs. Fine for boxes with padding; upgrade to the
//! `kern`/`GPOS` tables if a layout ever needs exact glyph positions.

use std::path::Path;

#[derive(Clone)]
pub struct Font {
    /// Typographic family (name ID 16), else family (name ID 1).
    pub family: String,
    pub weight: u16,
    data: Vec<u8>,
    /// libass sizes text so that win ascent + descent equals `\fs`.
    height: f64,
    hmtx: usize,
    metrics: usize,
    cmap: Cmap,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Font({} {})", self.family, self.weight)
    }
}

/// The face of `family` closest to `weight`.
pub fn face<'a>(faces: &'a [Font], family: &str, weight: u16) -> Option<&'a Font> {
    faces
        .iter()
        .filter(|f| f.family.eq_ignore_ascii_case(family))
        .min_by_key(|f| f.weight.abs_diff(weight))
}

#[derive(Clone, Copy)]
enum Cmap {
    Segments(usize),
    Groups(usize),
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

impl Font {
    /// Every face in the file that can be measured; none for a file this
    /// reader does not understand (libass may still draw it).
    pub fn load(path: &Path) -> Vec<Font> {
        let Ok(data) = std::fs::read(path) else {
            return vec![];
        };
        let bases: Vec<usize> = if data.get(..4) == Some(b"ttcf") {
            (0..u32_at(&data, 8).unwrap_or(0) as usize)
                .filter_map(|i| Some(u32_at(&data, 12 + 4 * i)? as usize))
                .collect()
        } else {
            vec![0]
        };
        bases
            .into_iter()
            .filter_map(|base| Font::parse(data.clone(), base))
            .collect()
    }

    fn parse(data: Vec<u8>, base: usize) -> Option<Font> {
        let d = &data;
        let table = |tag: &[u8]| -> Option<usize> {
            (0..u16_at(d, base + 4)? as usize)
                .map(|i| base + 12 + 16 * i)
                .find(|&r| d.get(r..r + 4) == Some(tag))
                .and_then(|r| Some(u32_at(d, r + 8)? as usize))
        };
        let (os2, hhea, name, cmap) = (
            table(b"OS/2")?,
            table(b"hhea")?,
            table(b"name")?,
            table(b"cmap")?,
        );

        let mut found = None;
        for i in 0..u16_at(d, cmap + 2)? as usize {
            let (platform, encoding) = (u16_at(d, cmap + 4 + 8 * i)?, u16_at(d, cmap + 6 + 8 * i)?);
            let at = cmap + u32_at(d, cmap + 8 + 8 * i)? as usize;
            match (platform, encoding, u16_at(d, at)?) {
                (0 | 3, _, 12) => found = Some(Cmap::Groups(at)),
                (0, _, 4) | (3, 1, 4) if found.is_none() => found = Some(Cmap::Segments(at)),
                _ => {}
            }
        }

        let (mut family, mut typographic) = (None, None);
        let strings = name + u16_at(d, name + 4)? as usize;
        for i in 0..u16_at(d, name + 2)? as usize {
            let r = name + 6 + 12 * i;
            let (platform, id) = (u16_at(d, r)?, u16_at(d, r + 6)?);
            let at = strings + u16_at(d, r + 10)? as usize;
            let bytes = d.get(at..at + u16_at(d, r + 8)? as usize)?;
            let text = match platform {
                0 | 3 => String::from_utf16_lossy(
                    &(0..bytes.len() / 2)
                        .filter_map(|i| u16_at(bytes, 2 * i))
                        .collect::<Vec<_>>(),
                ),
                _ => bytes.iter().map(|&b| b as char).collect(),
            };
            match id {
                1 if family.is_none() || platform == 3 => family = Some(text),
                16 if typographic.is_none() || platform == 3 => typographic = Some(text),
                _ => {}
            }
        }

        Some(Font {
            family: typographic.or(family)?,
            weight: u16_at(d, os2 + 4)?,
            height: (u16_at(d, os2 + 74)? as f64 + u16_at(d, os2 + 76)? as f64).max(1.0),
            hmtx: table(b"hmtx")?,
            metrics: u16_at(d, hhea + 34)?.max(1) as usize,
            cmap: found?,
            data,
        })
    }

    fn glyph(&self, c: char) -> u32 {
        let (d, c) = (&self.data, c as u32);
        match self.cmap {
            Cmap::Groups(at) => (0..u32_at(d, at + 12).unwrap_or(0) as usize)
                .map(|g| at + 16 + 12 * g)
                .find_map(|g| {
                    let (start, end) = (u32_at(d, g)?, u32_at(d, g + 4)?);
                    (start..=end)
                        .contains(&c)
                        .then(|| u32_at(d, g + 8).map(|s| s + c - start))?
                })
                .unwrap_or(0),
            Cmap::Segments(at) => {
                let Ok(c) = u16::try_from(c) else { return 0 };
                let segs = u16_at(d, at + 6).unwrap_or(0) as usize;
                let ends = at + 14;
                let lookup = || -> Option<u32> {
                    let i =
                        (0..segs / 2).find(|i| u16_at(d, ends + 2 * i).is_some_and(|e| e >= c))?;
                    let start = u16_at(d, ends + segs + 2 + 2 * i)?;
                    if c < start {
                        return None;
                    }
                    let delta = u16_at(d, ends + 2 * segs + 2 + 2 * i)?;
                    let range_at = ends + 3 * segs + 2 + 2 * i;
                    let range = u16_at(d, range_at)? as usize;
                    let g = if range == 0 {
                        c
                    } else {
                        match u16_at(d, range_at + range + 2 * (c - start) as usize)? {
                            0 => return None,
                            g => g,
                        }
                    };
                    Some(g.wrapping_add(delta) as u32)
                };
                lookup().unwrap_or(0)
            }
        }
    }

    /// The width in pixels of `text` drawn at `size` (`\fs`), with
    /// `spacing` pixels after each letter (`\fsp`).
    pub fn width(&self, text: &str, size: f64, spacing: f64) -> f64 {
        let units: f64 = text
            .chars()
            .map(|c| {
                let g = (self.glyph(c) as usize).min(self.metrics - 1);
                u16_at(&self.data, self.hmtx + 4 * g).unwrap_or(0) as f64
            })
            .sum();
        units * size / self.height + spacing * text.chars().count() as f64
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A font with the glyphs 'A' (600 units) and 'B' (400 units), win
    /// ascent + descent 1000, named `family` with weight `weight`.
    pub fn tiny(family: &str, weight: u16) -> Vec<u8> {
        let mut os2 = vec![0u8; 78];
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        os2[74..76].copy_from_slice(&800u16.to_be_bytes());
        os2[76..78].copy_from_slice(&200u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
        let hmtx: Vec<u8> = [500u16, 0, 600, 0, 400, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        // Format 4: 'A'..'B' map to glyphs 1..2 (delta -64), then the 0xFFFF end segment.
        let cmap: Vec<u8> = [
            0u16, 1, 3, 1, 0, 12, 4, 32, 0, 4, 0, 0, 0, 0x42, 0xFFFF, 0, 0x41, 0xFFFF, 0xFFC0, 1,
            0, 0,
        ]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
        let utf16: Vec<u8> = family
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        let mut name: Vec<u8> = [0u16, 1, 18, 3, 1, 0x409, 1, utf16.len() as u16, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        name.extend(utf16);

        let tables: [(&[u8], Vec<u8>); 5] = [
            (b"OS/2", os2),
            (b"cmap", cmap),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (b"name", name),
        ];
        let mut out = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
        let mut at = 12 + 16 * tables.len();
        let mut body: Vec<u8> = Vec::new();
        for (tag, data) in &tables {
            out.extend_from_slice(tag);
            out.extend([0; 4]);
            out.extend((at as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            at += data.len();
            body.extend(data);
        }
        out.extend(body);
        out
    }

    #[test]
    fn reads_family_weight_and_advances() {
        let f = Font::parse(tiny("Brand", 900), 0).unwrap();
        assert_eq!((f.family.as_str(), f.weight), ("Brand", 900));
        // (600 + 400 + 600) units at 100 px for 1000 units, plus 2 px a letter.
        assert_eq!(f.width("ABA", 100.0, 2.0), 166.0);
        // Unknown characters take glyph 0's advance.
        assert_eq!(f.width("z", 100.0, 0.0), 50.0);
    }
}
