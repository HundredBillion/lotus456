//! Changing cell styles and borders (.123): the Range Properties side of
//! 1-2-3.
//!
//! A style change patches the cell's 1-2-3 style record (record 0x1B
//! subtype 4050), so fields Lotus 456 does not decode yet are kept. Cells
//! with the same patched record share one style, as in 1-2-3. Borders
//! live in formatting layer 0x294 (see [`crate::colors::Borders`]).

use crate::colors::{Fill, Line, LineStyle};
use crate::workbook::{HAlign, Style, VAlign, Workbook};
use crate::{Address, Block};

/// Subtype of a cell style record.
const CELL_STYLE: u16 = 4050;
/// Data bytes in a cell style record.
const STYLE_LEN: usize = 27;
/// A style record that sets nothing (as 1-2-3 writes for cells whose
/// properties all come from the workbook default).
const UNSET: [u8; STYLE_LEN] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x80, 0xFF, 0xFF, 0x00, 0xC0, 0x10, 0x0E,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// One property to set on a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleChange {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    /// Text colour (a palette index, see [`crate::colors`]).
    Color(u16),
    /// The fill, or `None` for no fill of the cell's own.
    Fill(Option<Fill>),
    /// Typeface id (see [`Workbook::fonts`]).
    Font(u8),
    /// Size in points.
    Size(u16),
    HAlign(HAlign),
    VAlign(VAlign),
}

/// Which edges [`Workbook::set_borders`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edges {
    /// Round the outside of the range.
    Outline,
    /// Round every cell.
    All,
    /// Inside lines only.
    Inside,
    Top,
    Bottom,
    Left,
    Right,
}

/// Decode a cell style record's data (after the 8-byte header).
pub(crate) fn decode(d: &[u8]) -> Style {
    let u16_at = |i: usize| d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let opt8 = |i: usize| d.get(i).copied().filter(|&b| b != 0xFF);
    let opt16 = |i: usize| u16_at(i).filter(|&v| v != 0xFFFF);
    Style {
        font: opt8(1),
        size: opt16(2),
        color: opt16(4),
        // +8 the attribute bits, +10 the bits this style leaves unset
        // (0xFFFC: sets bold and italic).
        attributes: u16_at(8).unwrap_or(0) & !u16_at(10).unwrap_or(0) & 0x7FFF,
        halign: HAlign::from_byte(d.get(12).copied().unwrap_or(0)),
        valign: VAlign::from_byte(d.get(13).copied().unwrap_or(0)),
        // Pattern colour, background colour, pattern number.
        fill: match (opt16(16), opt16(18), opt8(20)) {
            (Some(pattern_color), Some(background), Some(pattern)) => Some(Fill {
                pattern_color,
                background,
                pattern,
            }),
            _ => None,
        },
    }
}

fn patch(d: &mut [u8; STYLE_LEN], change: StyleChange) {
    let put16 = |d: &mut [u8; STYLE_LEN], i: usize, v: u16| {
        d[i..i + 2].copy_from_slice(&v.to_le_bytes());
    };
    let attr = |d: &mut [u8; STYLE_LEN], bit: u16, on: bool| {
        let mut v = u16::from_le_bytes([d[8], d[9]]);
        let mut unset = u16::from_le_bytes([d[10], d[11]]);
        if on {
            v |= bit;
        } else {
            v &= !bit;
        }
        unset &= !bit;
        d[8..10].copy_from_slice(&v.to_le_bytes());
        d[10..12].copy_from_slice(&unset.to_le_bytes());
    };
    match change {
        StyleChange::Bold(on) => attr(d, 1, on),
        StyleChange::Italic(on) => attr(d, 2, on),
        StyleChange::Underline(on) => attr(d, 4, on),
        StyleChange::Color(c) => put16(d, 4, c),
        StyleChange::Fill(Some(f)) => {
            put16(d, 16, f.pattern_color);
            put16(d, 18, f.background);
            d[20] = f.pattern;
        }
        StyleChange::Fill(None) => d[16..21].fill(0xFF),
        StyleChange::Font(f) => d[1] = f,
        // The stored size is points x 26.5 (see `Style::size`).
        StyleChange::Size(pt) => put16(d, 2, (pt as f64 * 26.5).round() as u16),
        StyleChange::HAlign(a) => {
            d[12] = match a {
                HAlign::General => 4,
                HAlign::Left => 1,
                HAlign::Right => 2,
                HAlign::Center => 3,
                HAlign::Justify => 6,
                HAlign::Other(n) => n,
            }
        }
        StyleChange::VAlign(a) => {
            d[13] = match a {
                VAlign::Top => 1,
                VAlign::Middle => 2,
                VAlign::Bottom => 4,
            }
        }
    }
}

impl Workbook {
    /// Give the workbook 1-2-3's default style table (from its blank
    /// workbook) if it has none, so new styles can be added to it.
    fn ensure_style_table(&mut self) {
        if !self.style_records.is_empty() {
            return;
        }
        let mut in_table = false;
        let blank = crate::container::pieces(crate::skeleton_123::SHELLNEW)
            .expect("the blank workbook's records");
        for &crate::container::Piece { op, payload: p, .. } in &blank {
            match op {
                0x10E => in_table = true,
                0x2AF6 => break,
                0x1B if in_table => self.style_records.push(p.to_vec()),
                _ => {}
            }
        }
        for r in &self.style_records {
            let sub = u16::from_le_bytes([r[0], r[1]]);
            if sub == CELL_STYLE {
                let id = u16::from_le_bytes([r[2], r[3]]);
                self.styles.insert(id, decode(&r[8..]));
            } else if sub == 4060 && r.len() > 10 {
                let name = &r[10..];
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                self.fonts
                    .entry(r[3])
                    .or_insert_with(|| String::from_utf8_lossy(&name[..end]).into_owned());
            }
        }
    }

    fn style_record(&self, id: u16) -> Option<[u8; STYLE_LEN]> {
        self.style_records.iter().find_map(|r| {
            (u16::from_le_bytes([r[0], r[1]]) == CELL_STYLE
                && u16::from_le_bytes([r[2], r[3]]) == id)
                .then(|| r.get(8..8 + STYLE_LEN)?.try_into().ok())
                .flatten()
        })
    }

    /// The id of a style with record data `d`, adding one if needed.
    /// `None` when all 256 style slots are taken.
    fn style_id(&mut self, d: &[u8; STYLE_LEN]) -> Option<u16> {
        let mut used = [false; 256];
        for r in &self.style_records {
            if u16::from_le_bytes([r[0], r[1]]) != CELL_STYLE || r[3] != 0x50 {
                continue;
            }
            if r.get(8..8 + STYLE_LEN) == Some(&d[..]) {
                return Some(u16::from_le_bytes([r[2], r[3]]));
            }
            used[r[2] as usize] = true;
        }
        let index = used.iter().position(|u| !u)? as u8;
        let mut r = vec![0xD2, 0x0F, index, 0x50, 1, 0, 0, 0];
        r.extend_from_slice(d);
        // Keep the 4050 records together, after the last one.
        let at = self
            .style_records
            .iter()
            .rposition(|r| u16::from_le_bytes([r[0], r[1]]) == CELL_STYLE)
            .map_or(self.style_records.len(), |i| i + 1);
        self.style_records.insert(at, r);
        let id = 0x5000 | index as u16;
        self.styles.insert(id, decode(d));
        Some(id)
    }

    /// Set one style property on every cell of `b`. Returns false if the
    /// workbook ran out of style slots (some cells are then unchanged).
    pub fn restyle(&mut self, b: Block, change: StyleChange) -> bool {
        self.ensure_style_table();
        let mut ok = true;
        // Patched records by the id they started from.
        let mut done: std::collections::BTreeMap<Option<u16>, Option<u16>> = Default::default();
        for s in b.start.sheet..=b.end.sheet {
            for c in b.start.col..=b.end.col {
                // Runs of rows that share a style are restyled together.
                let mut r = b.start.row as u32;
                while r <= b.end.row as u32 {
                    let row = r as u16;
                    let old = self.sheet_mut(s).styles.get(row, c).copied();
                    let mut last = row;
                    while last < b.end.row
                        && self.sheet_mut(s).styles.get(last + 1, c).copied() == old
                    {
                        last += 1;
                    }
                    let new = match done.get(&old) {
                        Some(&n) => n,
                        None => {
                            let mut d = old.and_then(|id| self.style_record(id)).unwrap_or(UNSET);
                            patch(&mut d, change);
                            let n = self.style_id(&d);
                            done.insert(old, n);
                            n
                        }
                    };
                    match new {
                        Some(id) => self.sheet_mut(s).styles.assign(c, row, last, Some(id)),
                        None => ok = false,
                    }
                    r = last as u32 + 1;
                }
            }
        }
        ok
    }

    /// Draw `line` (or remove lines, with `None`) on `edges` of `b`.
    pub fn set_borders(&mut self, b: Block, edges: Edges, line: Option<Line>) {
        let layer = self.layers.entry(0x294).or_default();
        // (cell, true = its top edge / false = its left edge, flag bit)
        let mut marks: Vec<(Address, bool, u8)> = Vec::new();
        for s in b.start.sheet..=b.end.sheet {
            for r in b.start.row as u32..=b.end.row as u32 + 1 {
                for c in b.start.col as u32..=b.end.col as u32 + 1 {
                    let (Ok(row), Ok(col)) = (u16::try_from(r), u8::try_from(c)) else {
                        continue;
                    };
                    let at = Address::new(s, col, row);
                    let in_cols = c <= b.end.col as u32;
                    let in_rows = r <= b.end.row as u32;
                    let top_edge = r == b.start.row as u32;
                    let bottom_edge = r == b.end.row as u32 + 1;
                    let left_edge = c == b.start.col as u32;
                    let right_edge = c == b.end.col as u32 + 1;
                    // Horizontal line above (s, row, col), for col in range.
                    if in_cols {
                        let want = match edges {
                            Edges::Outline => top_edge || bottom_edge,
                            Edges::All => true,
                            Edges::Inside => !top_edge && !bottom_edge,
                            Edges::Top => top_edge,
                            Edges::Bottom => bottom_edge,
                            Edges::Left | Edges::Right => false,
                        };
                        if want {
                            // 0x80 for a line set as the bottom of the
                            // cell above, 0x40 otherwise (1-2-3 draws
                            // both the same).
                            marks.push((at, true, if bottom_edge { 0x80 } else { 0x40 }));
                        }
                    }
                    if in_rows {
                        let want = match edges {
                            Edges::Outline => left_edge || right_edge,
                            Edges::All => true,
                            Edges::Inside => !left_edge && !right_edge,
                            Edges::Left => left_edge,
                            Edges::Right => right_edge,
                            Edges::Top | Edges::Bottom => false,
                        };
                        if want {
                            marks.push((at, false, if right_edge { 0x80 } else { 0x40 }));
                        }
                    }
                }
            }
        }
        for (at, top, flag) in marks {
            let ranges = layer.values.entry(at.sheet).or_default();
            let mut v = ranges
                .get(at.row, at.col)
                .cloned()
                .unwrap_or_else(|| vec![0; 8]);
            v.resize(8, 0);
            let i = if top { 0 } else { 2 };
            match line {
                Some(l) => {
                    v[i] = l.color as u8;
                    v[i + 1] = flag | l.style.bits();
                }
                None => {
                    v[i] = 0;
                    v[i + 1] = 0;
                }
            }
            let keep = v[1] & 0x0F != 0 || v[3] & 0x0F != 0;
            ranges.assign(at.col, at.row, at.row, keep.then_some(v));
        }
    }
}

impl LineStyle {
    /// The low bits of a layer 0x294 flags byte.
    pub fn bits(self) -> u8 {
        match self {
            LineStyle::Thin => 1,
            LineStyle::Double => 2,
            LineStyle::Thick => 3,
            LineStyle::FineDash => 4,
            LineStyle::Dotted => 5,
            LineStyle::Dashed => 6,
            LineStyle::DashDot => 7,
            LineStyle::Other(n) => n & 0x0F,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::{Borders, LineStyle};

    fn a(s: &str) -> Address {
        s.parse().unwrap()
    }

    #[test]
    fn restyle_adds_and_shares_styles() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        let b = Block::new(a("A:A1"), a("A:B2"));
        assert!(wb.restyle(b, StyleChange::Bold(true)));
        let id = wb.sheets[0].styles.get(0, 0).copied().unwrap();
        assert_eq!(wb.sheets[0].styles.get(1, 1), Some(&id));
        assert!(wb.style_at(a("A:B2")).unwrap().bold());
        // A second change on part of the range splits it.
        wb.restyle(Block::new(a("A:A1"), a("A:A1")), StyleChange::Italic(true));
        let s = wb.style_at(a("A:A1")).unwrap();
        assert!(s.bold() && s.italic());
        assert!(!wb.style_at(a("A:A2")).unwrap().italic());
        // Turning bold off again finds a style that says "not bold".
        wb.restyle(b, StyleChange::Bold(false));
        assert!(!wb.style_at(a("A:B2")).unwrap().bold());
        wb.restyle(b, StyleChange::Color(0x81));
        assert_eq!(wb.style_at(a("A:A2")).unwrap().color, Some(0x81));
    }

    #[test]
    fn outline_borders_use_neighbours_for_bottom_and_right() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        let line = Line {
            color: 0xEF,
            style: LineStyle::Thin,
        };
        wb.set_borders(Block::new(a("A:B2"), a("A:C3")), Edges::Outline, Some(line));
        let at = |s| wb.borders_at(a(s));
        assert_eq!(at("A:B2").top, Some(line));
        assert_eq!(at("A:B2").left, Some(line));
        assert_eq!(at("A:C3").top, None);
        assert_eq!(at("A:C4").top, Some(line)); // bottom edge
        assert_eq!(at("A:D3").left, Some(line)); // right edge
        assert_eq!(at("A:D4"), Borders::default());
        wb.set_borders(Block::new(a("A:B2"), a("A:C3")), Edges::All, None);
        assert_eq!(wb.borders_at(a("A:B2")), Borders::default());
        assert_eq!(wb.borders_at(a("A:C4")), Borders::default());
    }
}
