//! Worksheet commands that depend on calculated values: Range Value,
//! Range Trans, Data Fill and Data Sort. The structural edits (copy, move,
//! insert, delete) are in [`lotus_file::edit`].

use crate::{Engine, Value};
use lotus_file::edit::{copied, formula_cell};
use lotus_file::{Address, Block, Cell, EditError, LabelPrefix, Workbook};
use std::cmp::Ordering;

/// Calculate every formula and store its value in the cell (the value a
/// saved file carries for programs that do not recalculate).
pub fn store_values(wb: &mut Workbook) {
    store_values_for_file(wb, None);
}

/// Cache formula results using the filename known to the calling application.
pub fn store_values_for_file(wb: &mut Workbook, path: Option<&str>) {
    let values: Vec<(Address, Value)> = {
        let eng = Engine::new(wb).with_session(crate::Session {
            path: path.map(str::to_owned),
            ..Default::default()
        });
        let mut v = Vec::new();
        for (s, sheet) in wb.sheets.iter().enumerate() {
            for (&(r, c), cell) in &sheet.cells {
                if matches!(cell, Cell::Formula { .. }) {
                    let at = Address::new(s as u8, c, r);
                    v.push((at, eng.value(at)));
                }
            }
        }
        v
    };
    for (at, v) in values {
        if let Some(Cell::Formula {
            cached,
            cached_text,
            ..
        }) = wb.sheet_mut(at.sheet).cells.get_mut(&(at.row, at.col))
        {
            (*cached, *cached_text) = match v {
                Value::Number(n) => (Some(n), None),
                Value::Text(t) => (None, Some(t)),
                // Saved as 1-2-3 saves them, so 1-2-3 shows ERR / NA too.
                Value::Err => (Some(f64::from_bits(lotus_file::SAVED_ERR)), None),
                Value::Na => (Some(f64::from_bits(lotus_file::SAVED_NA)), None),
                _ => (None, None),
            };
        }
    }
}

/// The cell 1-2-3 stores for a calculated value.
pub fn value_cell(v: &Value) -> Option<Cell> {
    Some(match v {
        Value::Number(n) => Cell::Number(*n),
        Value::Text(t) => Cell::Label {
            prefix: LabelPrefix::Left,
            text: t.clone(),
        },
        Value::Blank => return None,
        Value::Na => Cell::NotAvailable,
        Value::Err | Value::Unsupported(_) => Cell::Error,
    })
}

fn put(wb: &mut Workbook, at: Address, cell: Option<Cell>) {
    match cell {
        Some(c) => wb.set(at, c),
        None => wb.clear(at),
    }
}

/// Range Value: copy `from` to the block starting at `to`, formulas
/// replaced by their current values. Number formats are copied too.
pub fn range_value(wb: &mut Workbook, from: Block, to: Address) -> Result<(), EditError> {
    let items = {
        let eng = Engine::new(wb);
        from.addresses()
            .map(|a| (a, value_cell(&eng.value(a)), wb.format_at(a)))
            .collect::<Vec<_>>()
    };
    for (a, cell, fmt) in items {
        let at = offset(a, from.start, to).ok_or(EditError::OffSheet)?;
        put(wb, at, cell);
        wb.set_format(at, fmt);
    }
    Ok(())
}

/// Range Trans (Rows/Columns): copy `from` to `to` with rows and columns
/// swapped, as values.
pub fn range_transpose(wb: &mut Workbook, from: Block, to: Address) -> Result<(), EditError> {
    let items = {
        let eng = Engine::new(wb);
        from.addresses()
            .map(|a| (a, value_cell(&eng.value(a)), wb.format_at(a)))
            .collect::<Vec<_>>()
    };
    for (a, cell, fmt) in items {
        let col = to.col as u32 + (a.row - from.start.row) as u32;
        let row = to.row as u32 + (a.col - from.start.col) as u32;
        let sheet = to.sheet as u32 + (a.sheet - from.start.sheet) as u32;
        let (Ok(col), Ok(row), Ok(sheet)) =
            (u8::try_from(col), u16::try_from(row), u8::try_from(sheet))
        else {
            return Err(EditError::OffSheet);
        };
        let at = Address::new(sheet, col, row);
        put(wb, at, cell);
        wb.set_format(at, fmt);
    }
    Ok(())
}

fn offset(a: Address, from: Address, to: Address) -> Option<Address> {
    Some(Address::new(
        u8::try_from(to.sheet as i32 + a.sheet as i32 - from.sheet as i32).ok()?,
        u8::try_from(to.col as i32 + a.col as i32 - from.col as i32).ok()?,
        u16::try_from(to.row as i32 + a.row as i32 - from.row as i32).ok()?,
    ))
}

/// Data Fill: `start`, `start + step`, ... down each column of `range` in
/// turn, stopping before a value passes `stop`.
pub fn data_fill(wb: &mut Workbook, range: Block, start: f64, step: f64, stop: f64) {
    let mut v = start;
    for a in range.addresses_by_column().collect::<Vec<_>>() {
        if (step >= 0.0 && v > stop) || (step < 0.0 && v < stop) {
            break;
        }
        wb.set(a, Cell::Number(v));
        v += step;
    }
}

/// One Data Sort key: a column, and whether it sorts ascending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey {
    pub col: u8,
    pub ascending: bool,
}

/// 1-2-3's default collating order for ascending sorts: blank cells, then
/// labels (ignoring case), then numbers, then ERR and NA. A descending
/// sort reverses it. (1-2-3 9 can be set to put numbers before words and
/// blanks at the bottom; those preference options are not modelled.)
fn collate(a: &Value, b: &Value) -> Ordering {
    let rank = |v: &Value| match v {
        Value::Blank => 0,
        Value::Text(t) if t.is_empty() => 0,
        Value::Text(_) => 1,
        Value::Number(_) => 2,
        _ => 3,
    };
    match (a, b) {
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Value::Number(x), Value::Number(y)) => x.total_cmp(y),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// Data Sort: reorder the rows of `range` (each sheet separately) by
/// `keys`. Records that tie keep their order. Rows move like a copy:
/// relative references in their formulas keep pointing the same distance
/// away, as in 1-2-3.
pub fn data_sort(wb: &mut Workbook, range: Block, keys: &[SortKey]) {
    if keys.is_empty() {
        return;
    }
    for s in range.start.sheet..=range.end.sheet {
        let rows: Vec<u16> = (range.start.row..=range.end.row).collect();
        let order: Vec<u16> = {
            let eng = Engine::new(wb);
            let key_values: Vec<Vec<Value>> = rows
                .iter()
                .map(|&r| {
                    keys.iter()
                        .map(|k| eng.value(Address::new(s, k.col, r)))
                        .collect()
                })
                .collect();
            let mut idx: Vec<usize> = (0..rows.len()).collect();
            idx.sort_by(|&i, &j| {
                for (n, k) in keys.iter().enumerate() {
                    let o = collate(&key_values[i][n], &key_values[j][n]);
                    let o = if k.ascending { o } else { o.reverse() };
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                Ordering::Equal
            });
            idx.into_iter().map(|i| rows[i]).collect()
        };
        let mut moved = Vec::new();
        for (new_i, &old_row) in order.iter().enumerate() {
            let new_row = range.start.row + new_i as u16;
            for c in range.start.col..=range.end.col {
                let from = Address::new(s, c, old_row);
                let cell = wb.get(from).cloned().map(|cell| match cell {
                    Cell::Formula { expr: Ok(e), .. } => {
                        formula_cell(copied(&e, 0, 0, new_row as i32 - old_row as i32))
                    }
                    other => other,
                });
                let fmt = wb
                    .sheets
                    .get(s as usize)
                    .and_then(|sh| sh.formats.get(old_row, c).copied());
                moved.push((Address::new(s, c, new_row), cell, fmt));
            }
        }
        for (at, cell, fmt) in moved {
            put(wb, at, cell);
            wb.sheet_mut(at.sheet)
                .formats
                .assign(at.col, at.row, at.row, fmt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Address {
        s.parse().unwrap()
    }
    fn label(t: &str) -> Cell {
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: t.into(),
        }
    }

    #[test]
    fn fill_goes_down_each_column_and_stops() {
        let mut wb = Workbook::default();
        data_fill(&mut wb, Block::new(a("A:A1"), a("A:B3")), 10.0, 5.0, 30.0);
        let v = |s| wb.get(a(s)).cloned();
        assert_eq!(v("A:A3"), Some(Cell::Number(20.0)));
        assert_eq!(v("A:B1"), Some(Cell::Number(25.0)));
        assert_eq!(v("A:B2"), Some(Cell::Number(30.0)));
        assert_eq!(v("A:B3"), None);
    }

    #[test]
    fn sort_orders_blanks_labels_numbers() {
        let mut wb = Workbook::default();
        wb.set(a("A:A1"), Cell::Number(3.0));
        wb.set(a("A:A2"), label("beta"));
        wb.set(a("A:A4"), label("Alpha"));
        wb.set(a("A:A5"), Cell::Number(1.0));
        for r in 1..=5u16 {
            wb.set(Address::new(0, 1, r - 1), Cell::Number(r as f64));
        }
        let keys = [SortKey {
            col: 0,
            ascending: true,
        }];
        data_sort(&mut wb, Block::new(a("A:A1"), a("A:B5")), &keys);
        let col_b: Vec<_> = (0..5)
            .map(|r| wb.get(Address::new(0, 1, r)).cloned())
            .collect();
        let want: Vec<_> = [3.0, 4.0, 2.0, 5.0, 1.0]
            .map(|n| Some(Cell::Number(n)))
            .to_vec();
        assert_eq!(col_b, want);
    }

    #[test]
    fn value_and_transpose_store_results() {
        let mut wb = Workbook::default();
        wb.set(a("A:A1"), Cell::Number(2.0));
        wb.set(
            a("A:B1"),
            formula_cell(lotus_file::parse::parse("A1*10", a("A:B1")).unwrap()),
        );
        range_value(&mut wb, Block::new(a("A:A1"), a("A:B1")), a("A:A3")).unwrap();
        assert_eq!(wb.get(a("A:B3")), Some(&Cell::Number(20.0)));
        range_transpose(&mut wb, Block::new(a("A:A1"), a("A:B1")), a("A:D1")).unwrap();
        assert_eq!(wb.get(a("A:D2")), Some(&Cell::Number(20.0)));
    }
}
