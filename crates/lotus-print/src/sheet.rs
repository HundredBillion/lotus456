//! How a sheet is laid out, the same on screen and on paper: column
//! widths, row heights, the text a cell shows, and how far a label runs
//! over its empty neighbours.

use lotus_calc::{display_in, Engine, Value};
use lotus_file::{Address, Cell, HAlign, LabelPrefix, Workbook};

/// Points for one of 1-2-3 9's character units (1080 twips is its
/// default 9-character column).
pub const CHAR_PT: f32 = 6.0;
/// Rows not given a height: 240 twips, as 1-2-3 9.8 lays them out (its
/// chart frames put row 2 at 240 twips and row 18 at 4080).
pub const DEFAULT_ROW_PT: f32 = 12.0;

/// A column's width in points (0 for a hidden column).
pub fn col_width(wb: &Workbook, sheet: u8, col: u8) -> f32 {
    wb.col_width_twips(sheet, col) as f32 / 20.0
}

/// A column's width in 1-2-3 characters, for fitting numbers.
pub fn col_chars(wb: &Workbook, sheet: u8, col: u8) -> usize {
    ((col_width(wb, sheet, col) / CHAR_PT).round() as usize).max(1)
}

/// A row's height in points: the .123 row-height layer (twips at offset 4
/// of the value), else the default.
pub fn row_height(wb: &Workbook, sheet: u8, row: u16) -> f32 {
    wb.row_height_twips(sheet, row) as f32 / 20.0
}

/// The block of used cells on a sheet, or `None` when it is empty.
pub fn used_area(wb: &Workbook, sheet: u8) -> Option<lotus_file::Block> {
    let s = wb.sheets.get(sheet as usize)?;
    let mut keys = s.cells.keys();
    let &(r0, c0) = keys.next()?;
    let (mut lo, mut hi) = ((r0, c0), (r0, c0));
    for &(r, c) in s.cells.keys() {
        lo = (lo.0.min(r), lo.1.min(c));
        hi = (hi.0.max(r), hi.1.max(c));
    }
    Some(lotus_file::Block::new(
        Address::new(sheet, lo.1, lo.0),
        Address::new(sheet, hi.1, hi.0),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
    Center,
}

/// What a cell shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CellText {
    pub text: String,
    pub align: Align,
    /// A label (which may run over its neighbours) rather than a value.
    pub is_text: bool,
}

/// The text cell `a` shows, fitted to `chars` characters for numbers, or
/// `None` for a blank cell.
pub fn cell_text(wb: &Workbook, eng: &Engine, a: Address, chars: usize) -> Option<CellText> {
    let v = eng.value(a);
    let is_text = matches!(v, Value::Text(_));
    let (text, mut align) = match (&v, wb.get(a)) {
        (Value::Text(t), Some(Cell::Label { prefix, .. })) => match prefix {
            LabelPrefix::Right => (t.clone(), Align::Right),
            LabelPrefix::Center => (t.clone(), Align::Center),
            LabelPrefix::Repeat if !t.is_empty() => (
                t.repeat(chars / t.chars().count().max(1) + 1)
                    .chars()
                    .take(chars)
                    .collect(),
                Align::Left,
            ),
            _ => (t.clone(), Align::Left),
        },
        (Value::Text(t), _) => (t.clone(), Align::Left),
        (Value::Blank, _) => return None,
        (v, _) => (display_in(v, wb.format_at(a), chars), Align::Right),
    };
    if let Some(s) = wb.style_at(a) {
        align = match s.halign {
            HAlign::Left => Align::Left,
            HAlign::Right => Align::Right,
            HAlign::Center => Align::Center,
            _ => align,
        };
    }
    Some(CellText {
        text,
        align,
        is_text,
    })
}

/// Where a cell's text goes along a row of columns `cols` (the cell is
/// `cols[ci]`): the columns it is aligned over and the columns it may be
/// seen in, as index ranges `first..last` into `cols` (end exclusive).
///
/// Labels run on over empty neighbours: left-aligned ones to the right,
/// right-aligned ones to the left, centred ones both ways. A label set to
/// "align across columns" is aligned over the run of empty, flagged cells
/// to its right.
pub fn text_span(
    wb: &Workbook,
    a: Address,
    ci: usize,
    cols: &[u8],
    t: &CellText,
) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let empty = |k: usize| wb.get(Address::new(a.sheet, cols[k], a.row)).is_none();
    let mut cell = ci..ci + 1;
    let across = t.is_text && wb.aligned_across(a);
    if across {
        let mut k = ci + 1;
        while k < cols.len() && empty(k) && wb.aligned_across(Address::new(a.sheet, cols[k], a.row))
        {
            k += 1;
        }
        cell.end = k;
    }
    let mut seen = cell.clone();
    if t.is_text && !across && t.align != Align::Right {
        let mut k = ci + 1;
        while k < cols.len() && empty(k) {
            k += 1;
        }
        seen.end = k;
    }
    if t.is_text && !across && t.align != Align::Left {
        let mut k = ci;
        while k > 0 && empty(k - 1) {
            k -= 1;
        }
        seen.start = k;
    }
    (cell, seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(t: &str) -> Cell {
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: t.into(),
        }
    }

    #[test]
    fn labels_run_over_empty_cells() {
        let mut wb = Workbook::default();
        wb.set("A:A1".parse().unwrap(), label("A long heading"));
        wb.set("A:D1".parse().unwrap(), Cell::Number(1.0));
        let eng = Engine::new(&wb);
        let a: Address = "A:A1".parse().unwrap();
        let t = cell_text(&wb, &eng, a, 9).unwrap();
        let (cell, seen) = text_span(&wb, a, 0, &[0, 1, 2, 3, 4], &t);
        assert_eq!((cell, seen), (0..1, 0..3));
    }

    #[test]
    fn numbers_fit_the_column() {
        let mut wb = Workbook::default();
        wb.set("A:A1".parse().unwrap(), Cell::Number(1234.5));
        let eng = Engine::new(&wb);
        let t = cell_text(&wb, &eng, "A:A1".parse().unwrap(), 9).unwrap();
        assert_eq!(t.align, Align::Right);
        assert!(!t.is_text);
        assert_eq!(used_area(&wb, 0).unwrap().end, "A:A1".parse().unwrap());
        assert_eq!(col_width(&wb, 0, 0), 54.0);
        assert_eq!(row_height(&wb, 0, 0), DEFAULT_ROW_PT);
    }
}
