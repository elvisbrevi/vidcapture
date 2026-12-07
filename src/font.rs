//! Text widths read from a font file, for the text effects that need to
//! know how wide a word is (rounded boxes, marker, chars-up, ticker):
//! libass lays text out but does not say where.
//!
//! Widths add the glyph advances and the pair kerning of the `GPOS` `kern`
//! feature (or the older `kern` table), as libass does with `Kerning: yes`
//! and no letter spacing.
//! shortcut: no ligatures or contextual shaping; fine for Latin UI text,
//! upgrade to a shaper for scripts that need it.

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
    /// Pair-adjustment subtables, one list per lookup.
    kerning: Vec<Vec<Pairs>>,
}

/// Where a subtable of kerning pairs starts, by format.
#[derive(Clone, Copy)]
enum Pairs {
    /// GPOS PairPos format 1: pairs listed per first glyph.
    Listed(usize),
    /// GPOS PairPos format 2: pairs of glyph classes.
    Classes(usize),
    /// `kern` table format 0.
    Legacy(usize),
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

        let kerning = match (table(b"GPOS"), table(b"kern")) {
            (Some(gpos), _) => gpos_kerning(d, gpos).unwrap_or_default(),
            (None, Some(kern)) => legacy_kerning(d, kern).unwrap_or_default(),
            _ => vec![],
        };

        Some(Font {
            kerning,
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
        let glyphs: Vec<u16> = text.chars().map(|c| self.glyph(c) as u16).collect();
        let advances: f64 = glyphs
            .iter()
            .map(|&g| {
                let g = (g as usize).min(self.metrics - 1);
                u16_at(&self.data, self.hmtx + 4 * g).unwrap_or(0) as f64
            })
            .sum();
        // libass kerns only text without letter spacing.
        let kerns: f64 = match spacing {
            0.0 => glyphs.windows(2).map(|p| self.kern(p[0], p[1])).sum(),
            _ => 0.0,
        };
        (advances + kerns) * size / self.height + spacing * glyphs.len() as f64
    }

    /// The advance adjustment in font units between glyphs `a` and `b`:
    /// lookups add up, and in each the first subtable with the pair wins.
    fn kern(&self, a: u16, b: u16) -> f64 {
        let d = &self.data;
        let pair = |p: Pairs| -> Option<i16> {
            match p {
                Pairs::Listed(st) => {
                    let set = st
                        + u16_at(
                            d,
                            st + 10 + 2 * coverage(d, st + u16_at(d, st + 2)? as usize, a)?,
                        )? as usize;
                    let (vf1, vf2) = (u16_at(d, st + 4)?, u16_at(d, st + 6)?);
                    let size = 2 + 2 * (vf1.count_ones() + vf2.count_ones()) as usize;
                    (0..u16_at(d, set)? as usize)
                        .map(|i| set + 2 + size * i)
                        .find(|&r| u16_at(d, r) == Some(b))
                        .and_then(|r| x_advance(d, r + 2, vf1))
                }
                Pairs::Classes(st) => {
                    coverage(d, st + u16_at(d, st + 2)? as usize, a)?;
                    let (vf1, vf2) = (u16_at(d, st + 4)?, u16_at(d, st + 6)?);
                    let c1 = class(d, st + u16_at(d, st + 8)? as usize, a) as usize;
                    let c2 = class(d, st + u16_at(d, st + 10)? as usize, b) as usize;
                    let size = 2 * (vf1.count_ones() + vf2.count_ones()) as usize;
                    let row = c1 * u16_at(d, st + 14)? as usize + c2;
                    x_advance(d, st + 16 + size * row, vf1)
                }
                Pairs::Legacy(st) => (0..u16_at(d, st + 6)? as usize)
                    .map(|i| st + 14 + 6 * i)
                    .find(|&r| u16_at(d, r) == Some(a) && u16_at(d, r + 2) == Some(b))
                    .and_then(|r| Some(u16_at(d, r + 4)? as i16)),
            }
        };
        self.kerning
            .iter()
            .filter_map(|lookup| lookup.iter().find_map(|&p| pair(p)))
            .map(f64::from)
            .sum()
    }
}

/// The index of glyph `g` in the coverage table at `at`.
fn coverage(d: &[u8], at: usize, g: u16) -> Option<usize> {
    match u16_at(d, at)? {
        1 => (0..u16_at(d, at + 2)? as usize).find(|&i| u16_at(d, at + 4 + 2 * i) == Some(g)),
        2 => (0..u16_at(d, at + 2)? as usize).find_map(|i| {
            let r = at + 4 + 6 * i;
            let (start, end) = (u16_at(d, r)?, u16_at(d, r + 2)?);
            (start..=end)
                .contains(&g)
                .then(|| Some((u16_at(d, r + 4)? + g - start) as usize))?
        }),
        _ => None,
    }
}

/// The class of glyph `g` in the class definition at `at` (0 if none).
fn class(d: &[u8], at: usize, g: u16) -> u16 {
    let found = || -> Option<u16> {
        match u16_at(d, at)? {
            1 => {
                let start = u16_at(d, at + 2)?;
                let i = g.checked_sub(start)?;
                (i < u16_at(d, at + 4)?).then(|| u16_at(d, at + 6 + 2 * i as usize))?
            }
            2 => (0..u16_at(d, at + 2)? as usize).find_map(|i| {
                let r = at + 4 + 6 * i;
                (u16_at(d, r)?..=u16_at(d, r + 2)?)
                    .contains(&g)
                    .then(|| u16_at(d, r + 4))?
            }),
            _ => None,
        }
    };
    found().unwrap_or(0)
}

/// The XAdvance of the value record at `at` written with `format`.
fn x_advance(d: &[u8], at: usize, format: u16) -> Option<i16> {
    (format & 4 != 0)
        .then(|| Some(u16_at(d, at + 2 * (format & 3).count_ones() as usize)? as i16))?
}

/// The pair-adjustment subtables of the lookups the `kern` feature uses.
fn gpos_kerning(d: &[u8], gpos: usize) -> Option<Vec<Vec<Pairs>>> {
    let features = gpos + u16_at(d, gpos + 6)? as usize;
    let lookups = gpos + u16_at(d, gpos + 8)? as usize;
    let mut used = Vec::new();
    for i in 0..u16_at(d, features)? as usize {
        let r = features + 2 + 6 * i;
        if d.get(r..r + 4) != Some(b"kern") {
            continue;
        }
        let f = features + u16_at(d, r + 4)? as usize;
        for j in 0..u16_at(d, f + 2)? as usize {
            let l = u16_at(d, f + 4 + 2 * j)?;
            if !used.contains(&l) {
                used.push(l);
            }
        }
    }
    used.sort();
    let mut out = Vec::new();
    for l in used {
        let lookup = lookups + u16_at(d, lookups + 2 + 2 * l as usize)? as usize;
        let kind = u16_at(d, lookup)?;
        let mut subtables = Vec::new();
        for j in 0..u16_at(d, lookup + 4)? as usize {
            let mut st = lookup + u16_at(d, lookup + 6 + 2 * j)? as usize;
            // An extension subtable points on to the real one.
            if kind == 9 {
                if u16_at(d, st + 2)? != 2 {
                    continue;
                }
                st += u32_at(d, st + 4)? as usize;
            } else if kind != 2 {
                continue;
            }
            match u16_at(d, st)? {
                1 => subtables.push(Pairs::Listed(st)),
                2 => subtables.push(Pairs::Classes(st)),
                _ => {}
            }
        }
        out.push(subtables);
    }
    Some(out)
}

/// The horizontal format-0 subtables of a `kern` table, as one lookup.
fn legacy_kerning(d: &[u8], kern: usize) -> Option<Vec<Vec<Pairs>>> {
    let mut st = kern + 4;
    let mut subtables = Vec::new();
    for _ in 0..u16_at(d, kern + 2)? {
        let coverage = u16_at(d, st + 4)?;
        if coverage >> 8 == 0 && coverage & 1 == 1 {
            subtables.push(Pairs::Legacy(st));
        }
        st += u16_at(d, st + 2)? as usize;
    }
    Some(vec![subtables])
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A font with the glyphs 'A' (600 units) and 'B' (400 units), win
    /// ascent + descent 1000, named `family` with weight `weight`.
    pub fn tiny(family: &str, weight: u16) -> Vec<u8> {
        // GPOS: a `kern` feature with one PairPos format 1 lookup that
        // moves 'A' 100 units closer after 'B'.
        let gpos = words(&[
            1, 0, 0, 10,
            24, // header: version 1.0, script list (unused), feature list, lookup list
            1, 0x6B65, 0x726E, 8, 0, 1, 0, // FeatureList: "kern" -> lookup 0
            1, 4, 2, 0, 1, 8, // LookupList -> lookup: type 2, one subtable
            1, 12, 4, 0, 1, 18, // PairPos 1: coverage, XAdvance only, one pair set
            1, 1, 2, // coverage format 1: glyph 2 ('B')
            1, 1, 0xFF9C, // pair set: glyph 1 ('A'), XAdvance -100
        ]);
        tiny_with(family, weight, (*b"GPOS", gpos))
    }

    fn tiny_with(family: &str, weight: u16, kerning: ([u8; 4], Vec<u8>)) -> Vec<u8> {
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

        sfnt(vec![
            kerning,
            (*b"OS/2", os2),
            (*b"cmap", cmap),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"name", name),
        ])
    }

    fn words(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn sfnt(tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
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
        // (600 + 400 + 600 - 100 kerning "BA") units at 100 px for 1000 units.
        assert_eq!(f.width("ABA", 100.0, 0.0), 150.0);
        assert_eq!(f.width("AB", 100.0, 0.0), 100.0);
        // Letter spacing turns kerning off: 2 px a letter instead.
        assert_eq!(f.width("ABA", 100.0, 2.0), 166.0);
        // Unknown characters take glyph 0's advance.
        assert_eq!(f.width("z", 100.0, 0.0), 50.0);
    }

    #[test]
    fn reads_the_older_kern_table() {
        // Version 0, one horizontal format-0 subtable with "BA" at -50.
        let kern = words(&[0, 1, 0, 20, 1, 1, 0, 0, 0, 2, 1, 0xFFCE]);
        let f = Font::parse(tiny_with("Old", 400, (*b"kern", kern)), 0).unwrap();
        assert_eq!(f.width("BA", 100.0, 0.0), 95.0);
    }
}
