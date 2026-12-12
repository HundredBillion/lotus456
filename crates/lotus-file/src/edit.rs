//! Worksheet edits with 1-2-3's reference rules: copy, move, erase, and
//! inserting and deleting rows, columns and sheets.
//!
//! References are stored as absolute targets with "relative" flags
//! ([`CellRef`]), so each edit is a rewrite of targets:
//! - Copy moves the relative parts of each copied formula by the distance
//!   copied, wrapping round the worksheet edge as 1-2-3 does.
//! - Move sends every reference to a moved cell (in any formula, and in
//!   range names) along with it; a range reference moves each corner on its
//!   own, so moving a range's corner cell stretches the range. References
//!   to cells the move writes over become ERR.
//! - Insert shifts references at or after the insertion point; a range that
//!   spans it grows.
//! - Delete turns references to deleted cells into ERR; a range that loses
//!   only some of its rows, columns or sheets shrinks. A range name whose
//!   whole range is deleted is removed.

use crate::address::{Address, CellRef};
use crate::formula::Expr;
use crate::workbook::{Cell, LabelPrefix, NamedRange, NumberFormat, Workbook};
use std::collections::BTreeMap;

/// A rectangular block of cells, `start` the top-left-front corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub start: Address,
    pub end: Address,
}

impl Block {
    /// The block with corners `a` and `b`, in either order.
    pub fn new(a: Address, b: Address) -> Self {
        Block {
            start: Address::new(a.sheet.min(b.sheet), a.col.min(b.col), a.row.min(b.row)),
            end: Address::new(a.sheet.max(b.sheet), a.col.max(b.col), a.row.max(b.row)),
        }
    }

    pub fn cell(a: Address) -> Self {
        Block { start: a, end: a }
    }

    pub fn contains(&self, a: Address) -> bool {
        (self.start.sheet..=self.end.sheet).contains(&a.sheet)
            && (self.start.col..=self.end.col).contains(&a.col)
            && (self.start.row..=self.end.row).contains(&a.row)
    }

    pub fn sheets(&self) -> u32 {
        (self.end.sheet - self.start.sheet) as u32 + 1
    }
    pub fn cols(&self) -> u32 {
        (self.end.col - self.start.col) as u32 + 1
    }
    pub fn rows(&self) -> u32 {
        (self.end.row - self.start.row) as u32 + 1
    }

    /// Every address, sheet by sheet, row by row.
    pub fn addresses(&self) -> impl Iterator<Item = Address> + '_ {
        (self.start.sheet..=self.end.sheet).flat_map(move |s| {
            (self.start.row..=self.end.row).flat_map(move |r| {
                (self.start.col..=self.end.col).map(move |c| Address::new(s, c, r))
            })
        })
    }

    /// Columns of each row: in 1-2-3's column-by-column order.
    pub fn addresses_by_column(&self) -> impl Iterator<Item = Address> + '_ {
        (self.start.sheet..=self.end.sheet).flat_map(move |s| {
            (self.start.col..=self.end.col).flat_map(move |c| {
                (self.start.row..=self.end.row).map(move |r| Address::new(s, c, r))
            })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// 1-2-3 refuses to push data off the edge of the worksheet.
    #[error("there is data at the edge of the worksheet that would be lost")]
    WouldLoseData,
    #[error("the range goes past the edge of the worksheet")]
    OffSheet,
}

/// Where a reference's point goes in an edit.
enum Point {
    Keep(Address),
    /// The cell is gone: a range corner moves to `as_start`/`as_end`
    /// (None = the whole reference is lost).
    Gone {
        as_start: Option<Address>,
        as_end: Option<Address>,
    },
}

/// Rewrite the targets of every reference in `e`.
fn rewrite(e: &Expr, f: &dyn Fn(Address) -> Point) -> Expr {
    let one = |r: &CellRef| match f(r.addr) {
        Point::Keep(a) => Some(CellRef { addr: a, ..*r }),
        Point::Gone { .. } => None,
    };
    let go = |x: &Expr| Box::new(rewrite(x, f));
    match e {
        Expr::Cell(r) => one(r).map_or(Expr::RefError, Expr::Cell),
        Expr::Range(a, b) => match range_points(a.addr, b.addr, f) {
            Some((s, t)) => Expr::Range(CellRef { addr: s, ..*a }, CellRef { addr: t, ..*b }),
            None => Expr::RefError,
        },
        Expr::Unary(op, a) => Expr::Unary(*op, go(a)),
        Expr::Binary(op, a, b) => Expr::Binary(*op, go(a), go(b)),
        Expr::Paren(a) => Expr::Paren(go(a)),
        Expr::Function { name, args } => Expr::Function {
            name: name.clone(),
            args: args.iter().map(|a| rewrite(a, f)).collect(),
        },
        other => other.clone(),
    }
}

/// A range's corners after an edit (None = the range is gone). The
/// corners are taken in normal order first, as 1-2-3 stores them.
/// Rows or columns inserted or deleted: (first, count).
#[derive(Debug, Clone, Copy)]
enum Lines {
    InsertRows(u16, u16),
    DeleteRows(u16, u32),
    InsertCols(u8, u8),
    DeleteCols(u8, u32),
}

/// A frame edge at `v` when the strip `a..b` is deleted.
fn squeeze(v: u32, a: u32, b: u32) -> u32 {
    if v >= b {
        v - (b - a)
    } else {
        v.min(a)
    }
}

fn range_points(
    a: Address,
    b: Address,
    f: &dyn Fn(Address) -> Point,
) -> Option<(Address, Address)> {
    let blk = Block::new(a, b);
    let mut lost = false;
    let s = match f(blk.start) {
        Point::Keep(x) => x,
        Point::Gone { as_start, .. } => {
            lost = true;
            as_start?
        }
    };
    let t = match f(blk.end) {
        Point::Keep(x) => x,
        Point::Gone { as_end, .. } => {
            lost = true;
            as_end?
        }
    };
    if s.sheet <= t.sheet && s.col <= t.col && s.row <= t.row {
        Some((s, t))
    } else if lost {
        None // every row, column or sheet of the range was deleted
    } else {
        // A moved corner crossed the other one: 1-2-3 keeps the block the
        // two corners now span.
        let b = Block::new(s, t);
        Some((b.start, b.end))
    }
}

/// `e` copied by (sheets, cols, rows): relative parts of references move.
pub fn copied(e: &Expr, ds: i32, dc: i32, dr: i32) -> Expr {
    let mv = |r: &CellRef| {
        let mut r = *r;
        if r.sheet_relative {
            r.addr.sheet = (r.addr.sheet as i32 + ds).rem_euclid(256) as u8;
        }
        if r.col_relative {
            r.addr.col = (r.addr.col as i32 + dc).rem_euclid(256) as u8;
        }
        if r.row_relative {
            r.addr.row = (r.addr.row as i32 + dr).rem_euclid(65536) as u16;
        }
        r
    };
    let go = |x: &Expr| Box::new(copied(x, ds, dc, dr));
    match e {
        Expr::Cell(r) => Expr::Cell(mv(r)),
        Expr::Range(a, b) => Expr::Range(mv(a), mv(b)),
        Expr::Unary(op, a) => Expr::Unary(*op, go(a)),
        Expr::Binary(op, a, b) => Expr::Binary(*op, go(a), go(b)),
        Expr::Paren(a) => Expr::Paren(go(a)),
        Expr::Function { name, args } => Expr::Function {
            name: name.clone(),
            args: args.iter().map(|a| copied(a, ds, dc, dr)).collect(),
        },
        other => other.clone(),
    }
}

/// A formula cell holding `expr`, with nothing cached.
pub fn formula_cell(expr: Expr) -> Cell {
    Cell::Formula {
        expr: Ok(expr),
        cached: None,
        cached_text: None,
        raw: Vec::new(),
    }
}

fn copy_cell(cell: &Cell, ds: i32, dc: i32, dr: i32) -> Cell {
    match cell {
        Cell::Formula { expr: Ok(e), .. } => formula_cell(copied(e, ds, dc, dr)),
        other => other.clone(),
    }
}

/// Cells taken by [`Workbook::clip`]: where they came from and what they
/// held. Style ids refer to the workbook they were taken from.
#[derive(Debug, Clone)]
pub struct Clip {
    from: Block,
    cells: Vec<(Address, Cell)>,
    formats: Vec<(Address, u16, NumberFormat)>,
    styles: Vec<(Address, u16, u16)>,
}

impl Clip {
    /// The block the cells were taken from.
    pub fn source(&self) -> Block {
        self.from
    }
}

fn clip_runs<T: Copy>(
    runs: &crate::workbook::Ranges<T>,
    from: Block,
    sheet: u8,
    out: &mut Vec<(Address, u16, T)>,
) {
    for col in from.start.col..=from.end.col {
        for (first, last, value) in runs.column_runs(col) {
            let start = first.max(from.start.row);
            let end = last.min(from.end.row);
            if start <= end {
                out.push((Address::new(sheet, col, start), end, *value));
            }
        }
    }
}

fn shift(a: Address, ds: i32, dc: i32, dr: i32) -> Option<Address> {
    let s = u8::try_from(a.sheet as i32 + ds).ok()?;
    let c = u8::try_from(a.col as i32 + dc).ok()?;
    let r = u16::try_from(a.row as i32 + dr).ok()?;
    Some(Address::new(s, c, r))
}

impl Workbook {
    fn clear_clip_area(&mut self, block: Block) {
        self.erase(block);
        for s in block.start.sheet..=block.end.sheet {
            let sheet = self.sheet_mut(s);
            for c in block.start.col..=block.end.col {
                sheet
                    .formats
                    .assign(c, block.start.row, block.end.row, None);
                sheet.styles.assign(c, block.start.row, block.end.row, None);
            }
        }
    }

    fn place_clip(&mut self, clip: &Clip, ds: i32, dc: i32, dr: i32, copy: bool) {
        let target = |a| shift(a, ds, dc, dr).expect("validated extent");
        for (a, cell) in &clip.cells {
            self.set(
                target(*a),
                if copy {
                    copy_cell(cell, ds, dc, dr)
                } else {
                    cell.clone()
                },
            );
        }
        for (a, end, value) in &clip.formats {
            let at = target(*a);
            self.sheet_mut(at.sheet)
                .formats
                .set(at.col, at.row, (*end as i32 + dr) as u16, *value);
        }
        for (a, end, value) in &clip.styles {
            let at = target(*a);
            self.sheet_mut(at.sheet)
                .styles
                .set(at.col, at.row, (*end as i32 + dr) as u16, *value);
        }
    }

    /// Apply `f` to every formula and range name.
    fn rewrite_refs(&mut self, f: &dyn Fn(Address) -> Point) {
        for sheet in &mut self.sheets {
            for cell in sheet.cells.values_mut() {
                if let Cell::Formula { expr: Ok(e), .. } = cell {
                    *cell = formula_cell(rewrite(e, f));
                }
            }
        }
        self.names
            .retain_mut(|n| match range_points(n.start, n.end, f) {
                Some((s, t)) => {
                    n.start = s;
                    n.end = t;
                    true
                }
                None => false,
            });
        // The ranges charts draw from (record 0x643 texts).
        for (_, t) in &mut self.original.range_texts {
            if let Some((a, b)) = crate::workbook::parse_range_text(t) {
                if let Some((s, e)) = range_points(a, b, f) {
                    *t = crate::workbook::range_text(s, e);
                }
            }
        }
        // The print range and titles.
        let p = &mut self.print;
        for t in [&mut p.range, &mut p.column_titles, &mut p.row_titles]
            .into_iter()
            .flatten()
        {
            if let Some((a, b)) = crate::workbook::parse_range_text(t) {
                if let Some((s, e)) = range_points(a, b, f) {
                    *t = crate::workbook::range_text(s, e);
                }
            }
        }
        // The ranges of charts made since. A range that is gone stays.
        let block = |b: &mut Block| {
            if let Some((s, e)) = range_points(b.start, b.end, f) {
                *b = Block::new(s, e);
            }
        };
        for c in &mut self.new_charts {
            for (d, l) in &mut c.series {
                block(d);
                if let Some(l) = l {
                    block(l);
                }
            }
            if let Some(x) = &mut c.x {
                block(x);
            }
        }
        // Charts' range records: two addresses at bytes 18-25. A range that is
        // gone stays as it was.
        for r in &mut self.chart_ranges {
            let Some(b) = r.get(18..26) else { continue };
            let at =
                |o: usize| Address::new(b[o + 2], b[o + 3], u16::from_le_bytes([b[o], b[o + 1]]));
            if let Some((s, t)) = range_points(at(0), at(4), f) {
                for (o, a) in [(18, s), (22, t)] {
                    r[o..o + 2].copy_from_slice(&a.row.to_le_bytes());
                    r[o + 2] = a.sheet;
                    r[o + 3] = a.col;
                }
            }
        }
    }

    /// Apply a label prefix to the populated labels in the block.
    pub fn align_labels(&mut self, b: Block, prefix: LabelPrefix) {
        let cols = b.start.col..=b.end.col;
        for s in b.start.sheet..=b.end.sheet {
            let cells = &mut self.sheet_mut(s).cells;
            let start = (b.start.row, b.start.col);
            let end = (b.end.row, b.end.col);
            for (&(_, col), cell) in cells.range_mut(start..=end) {
                if cols.contains(&col) {
                    if let Cell::Label { prefix: old, .. } = cell {
                        *old = prefix;
                    }
                }
            }
        }
    }

    /// Erase the contents of every cell in `b` (formats stay, as with
    /// 1-2-3's Range Erase).
    pub fn erase(&mut self, b: Block) {
        for s in b.start.sheet..=b.end.sheet {
            if let Some(sheet) = self.sheets.get_mut(s as usize) {
                sheet.cells.retain(|&(r, c), _| {
                    !((b.start.row..=b.end.row).contains(&r)
                        && (b.start.col..=b.end.col).contains(&c))
                });
            }
        }
    }

    /// 1-2-3's Copy: `from` is copied to `to`. Where `from` is one cell,
    /// row, column or sheet deep in some direction, it is repeated across
    /// the whole of `to` in that direction; otherwise only `to`'s first
    /// corner matters. Contents, formats and styles are copied; blank
    /// source cells blank the destination.
    pub fn copy(&mut self, from: Block, to: Block) -> Result<(), EditError> {
        let clip = self.clip(from);
        self.paste(&clip, to)
    }

    /// Take a copy of `from` for pasting later (the clipboard).
    pub fn clip(&self, from: Block) -> Clip {
        let mut clip = Clip {
            from,
            cells: Vec::new(),
            formats: Vec::new(),
            styles: Vec::new(),
        };
        for s in from.start.sheet..=from.end.sheet {
            let Some(sheet) = self.sheets.get(s as usize) else {
                break;
            };
            for (&(r, c), cell) in sheet
                .cells
                .range((from.start.row, from.start.col)..=(from.end.row, from.end.col))
            {
                if (from.start.col..=from.end.col).contains(&c) {
                    clip.cells.push((Address::new(s, c, r), cell.clone()));
                }
            }
            clip_runs(&sheet.formats, from, s, &mut clip.formats);
            clip_runs(&sheet.styles, from, s, &mut clip.styles);
        }
        clip
    }

    /// Paste `clip` into `to`, with [`Workbook::copy`]'s rules: relative
    /// references shift by the distance from where the clip was taken.
    pub fn paste(&mut self, clip: &Clip, to: Block) -> Result<(), EditError> {
        let from = clip.from;
        let reps = |src: u32, dst: u32| if src == 1 { dst } else { 1 };
        let (ns, nc, nr) = (
            reps(from.sheets(), to.sheets()),
            reps(from.cols(), to.cols()),
            reps(from.rows(), to.rows()),
        );
        let end = shift(
            to.start,
            (ns * from.sheets() - 1) as i32,
            (nc * from.cols() - 1) as i32,
            (nr * from.rows() - 1) as i32,
        )
        .ok_or(EditError::OffSheet)?;
        self.clear_clip_area(Block {
            start: to.start,
            end,
        });
        for ts in 0..ns {
            for tc in 0..nc {
                for tr in 0..nr {
                    let ds = to.start.sheet as i32 + (ts * from.sheets()) as i32
                        - from.start.sheet as i32;
                    let dc =
                        to.start.col as i32 + (tc * from.cols()) as i32 - from.start.col as i32;
                    let dr =
                        to.start.row as i32 + (tr * from.rows()) as i32 - from.start.row as i32;
                    self.place_clip(clip, ds, dc, dr, true);
                }
            }
        }
        Ok(())
    }

    /// 1-2-3's Move: `from` goes to the block whose first corner is `to`,
    /// and references follow it (see the module notes).
    pub fn move_block(&mut self, from: Block, to: Address) -> Result<(), EditError> {
        let ds = to.sheet as i32 - from.start.sheet as i32;
        let dc = to.col as i32 - from.start.col as i32;
        let dr = to.row as i32 - from.start.row as i32;
        let end = shift(from.end, ds, dc, dr).ok_or(EditError::OffSheet)?;
        let dest = Block { start: to, end };
        self.rewrite_refs(&|a| {
            if from.contains(a) {
                Point::Keep(shift(a, ds, dc, dr).expect("inside the destination"))
            } else if dest.contains(a) {
                Point::Gone {
                    as_start: None,
                    as_end: None,
                }
            } else {
                Point::Keep(a)
            }
        });
        let clip = self.clip(from);
        self.clear_clip_area(from);
        self.clear_clip_area(dest);
        self.place_clip(&clip, ds, dc, dr, false);
        Ok(())
    }

    /// Insert `n` blank rows before row `at` in sheets `sheets`.
    pub fn insert_rows(&mut self, sheets: (u8, u8), at: u16, n: u16) -> Result<(), EditError> {
        let limit = u16::MAX as u32 + 1 - n as u32;
        for s in sheets.0..=sheets.1 {
            if let Some(sheet) = self.sheets.get(s as usize) {
                if sheet.cells.keys().any(|&(r, _)| r as u32 >= limit) {
                    return Err(EditError::WouldLoseData);
                }
            }
        }
        self.move_with_lines(sheets, Lines::InsertRows(at, n));
        let on = |a: Address| (sheets.0..=sheets.1).contains(&a.sheet);
        self.rewrite_refs(&|a| {
            if on(a) && a.row >= at {
                Point::Keep(Address::new(a.sheet, a.col, a.row.saturating_add(n)))
            } else {
                Point::Keep(a)
            }
        });
        for s in sheets.0..=sheets.1 {
            let sheet = self.sheet_mut(s);
            let cells = std::mem::take(&mut sheet.cells);
            sheet.cells = cells
                .into_iter()
                .map(|((r, c), v)| ((if r >= at { r + n } else { r }, c), v))
                .collect();
            sheet.formats.insert_rows(at, n);
            sheet.styles.insert_rows(at, n);
        }
        Ok(())
    }

    /// Delete rows `at..at + n` in sheets `sheets`.
    pub fn delete_rows(&mut self, sheets: (u8, u8), at: u16, n: u16) {
        self.delete_rows_count(sheets, at, u32::from(n));
    }

    pub fn delete_selected_rows(&mut self, b: Block) {
        self.delete_rows_count((b.start.sheet, b.end.sheet), b.start.row, b.rows());
    }

    fn delete_rows_count(&mut self, sheets: (u8, u8), at: u16, n: u32) {
        self.move_with_lines(sheets, Lines::DeleteRows(at, n));
        let after = at as u32 + n;
        let on = |a: Address| (sheets.0..=sheets.1).contains(&a.sheet);
        self.rewrite_refs(&|a| {
            if !on(a) || a.row < at {
                Point::Keep(a)
            } else if a.row as u32 >= after {
                Point::Keep(Address::new(a.sheet, a.col, (u32::from(a.row) - n) as u16))
            } else {
                Point::Gone {
                    as_start: Some(Address::new(a.sheet, a.col, at)),
                    as_end: at.checked_sub(1).map(|r| Address::new(a.sheet, a.col, r)),
                }
            }
        });
        for s in sheets.0..=sheets.1 {
            let Some(sheet) = self.sheets.get_mut(s as usize) else {
                continue;
            };
            let cells = std::mem::take(&mut sheet.cells);
            sheet.cells = cells
                .into_iter()
                .filter(|((r, _), _)| *r < at || *r as u32 >= after)
                .map(|((r, c), v)| {
                    (
                        (
                            if r >= at {
                                (u32::from(r) - n) as u16
                            } else {
                                r
                            },
                            c,
                        ),
                        v,
                    )
                })
                .collect();
            sheet.formats.delete_rows_count(at, n);
            sheet.styles.delete_rows_count(at, n);
        }
    }

    /// Insert `n` blank columns before column `at` in sheets `sheets`.
    pub fn insert_cols(&mut self, sheets: (u8, u8), at: u8, n: u8) -> Result<(), EditError> {
        let limit = 256 - n as u32;
        for s in sheets.0..=sheets.1 {
            if let Some(sheet) = self.sheets.get(s as usize) {
                if sheet.cells.keys().any(|&(_, c)| c as u32 >= limit) {
                    return Err(EditError::WouldLoseData);
                }
            }
        }
        self.move_with_lines(sheets, Lines::InsertCols(at, n));
        let on = |a: Address| (sheets.0..=sheets.1).contains(&a.sheet);
        self.rewrite_refs(&|a| {
            if on(a) && a.col >= at {
                Point::Keep(Address::new(a.sheet, a.col.saturating_add(n), a.row))
            } else {
                Point::Keep(a)
            }
        });
        for s in sheets.0..=sheets.1 {
            let sheet = self.sheet_mut(s);
            let cells = std::mem::take(&mut sheet.cells);
            sheet.cells = cells
                .into_iter()
                .map(|((r, c), v)| ((r, if c >= at { c + n } else { c }), v))
                .collect();
            sheet.formats.insert_cols(at, n);
            sheet.styles.insert_cols(at, n);
            shift_keys(&mut sheet.col_widths, at, n as i32, None);
            shift_keys(&mut sheet.col_widths_twips, at, n as i32, None);
        }
        Ok(())
    }

    /// Delete columns `at..at + n` in sheets `sheets`.
    pub fn delete_cols(&mut self, sheets: (u8, u8), at: u8, n: u8) {
        self.delete_cols_count(sheets, at, u32::from(n));
    }

    pub fn delete_selected_cols(&mut self, b: Block) {
        self.delete_cols_count((b.start.sheet, b.end.sheet), b.start.col, b.cols());
    }

    fn delete_cols_count(&mut self, sheets: (u8, u8), at: u8, n: u32) {
        self.move_with_lines(sheets, Lines::DeleteCols(at, n));
        let after = at as u32 + n;
        let on = |a: Address| (sheets.0..=sheets.1).contains(&a.sheet);
        self.rewrite_refs(&|a| {
            if !on(a) || a.col < at {
                Point::Keep(a)
            } else if a.col as u32 >= after {
                Point::Keep(Address::new(a.sheet, (u32::from(a.col) - n) as u8, a.row))
            } else {
                Point::Gone {
                    as_start: Some(Address::new(a.sheet, at, a.row)),
                    as_end: at.checked_sub(1).map(|c| Address::new(a.sheet, c, a.row)),
                }
            }
        });
        for s in sheets.0..=sheets.1 {
            let Some(sheet) = self.sheets.get_mut(s as usize) else {
                continue;
            };
            let cells = std::mem::take(&mut sheet.cells);
            sheet.cells = cells
                .into_iter()
                .filter(|((_, c), _)| *c < at || *c as u32 >= after)
                .map(|((r, c), v)| ((r, if c >= at { (u32::from(c) - n) as u8 } else { c }), v))
                .collect();
            sheet.formats.delete_cols_count(at, n);
            sheet.styles.delete_cols_count(at, n);
            shift_keys(&mut sheet.col_widths, at, -(n as i32), Some(after));
            shift_keys(&mut sheet.col_widths_twips, at, -(n as i32), Some(after));
        }
    }

    /// Insert `n` blank sheets before sheet `at`.
    pub fn insert_sheets(&mut self, at: u8, n: u8) -> Result<(), EditError> {
        if self.sheets.len() + n as usize > 256 {
            return Err(EditError::WouldLoseData);
        }
        self.rewrite_refs(&|a| {
            if a.sheet >= at {
                Point::Keep(Address::new(a.sheet.saturating_add(n), a.col, a.row))
            } else {
                Point::Keep(a)
            }
        });
        let i = (at as usize).min(self.sheets.len());
        for _ in 0..n {
            self.sheets.insert(i, Default::default());
        }
        self.original.sheets_inserted(i, n as usize);
        self.renumber_sheets(|s| {
            Some(if s as usize >= i {
                s.saturating_add(n)
            } else {
                s
            })
        });
        Ok(())
    }

    /// Delete sheets `at..at + n`.
    pub fn delete_sheets(&mut self, at: u8, n: u8) {
        let after = at as u32 + n as u32;
        self.rewrite_refs(&|a| {
            if a.sheet < at {
                Point::Keep(a)
            } else if a.sheet as u32 >= after {
                Point::Keep(Address::new(a.sheet - n, a.col, a.row))
            } else {
                Point::Gone {
                    as_start: Some(Address::new(at, a.col, a.row)),
                    as_end: at.checked_sub(1).map(|s| Address::new(s, a.col, a.row)),
                }
            }
        });
        let i = (at as usize).min(self.sheets.len());
        let j = (after as usize).min(self.sheets.len());
        self.sheets.drain(i..j);
        self.original.sheets_deleted(i, j);
        let (i, j, n) = (i as u8, j as u32, (j - i) as u8);
        self.renumber_sheets(|s| match s {
            s if s < i => Some(s),
            s if (s as u32) < j => None,
            s => Some(s - n),
        });
    }

    /// Move what else sits on the grid when rows or columns are inserted
    /// or deleted in `sheets`: chart frames (by the rows' and columns'
    /// sizes, as 1-2-3 does) and the .123 formatting layers kept as read
    /// (fills, borders, row heights...). Called before the cells move.
    fn move_with_lines(&mut self, sheets: (u8, u8), e: Lines) {
        let on = |s: u8| (sheets.0..=sheets.1).contains(&s);
        // Frames (left, top, right, bottom in twips), of the file's charts
        // and of those made since.
        let frames: Vec<(u8, [u32; 4])> = self
            .chart_frames
            .iter()
            .enumerate()
            .filter_map(|(k, p)| {
                let at = crate::charts::frame_offset(p)?;
                let u = |i: usize| {
                    u32::from_le_bytes(p[at + 4 * i..at + 4 * i + 4].try_into().unwrap())
                };
                let s = self.chart_frame_sheets.get(k).copied().unwrap_or(0);
                Some((s, [u(0), u(1), u(2), u(3)]))
            })
            .chain(self.new_charts.iter().map(|c| (c.sheet, c.frame)))
            .collect();
        let moved: Vec<Option<[u32; 4]>> = frames
            .iter()
            .map(|&(s, [x0, y0, x1, y1])| on(s).then(|| self.moved_frame(s, [x0, y0, x1, y1], e)))
            .collect();
        let mut moved = moved.into_iter();
        for p in self.chart_frames.iter_mut() {
            let Some(at) = crate::charts::frame_offset(p) else {
                continue;
            };
            if let Some(Some(m)) = moved.next() {
                for (i, v) in m.iter().enumerate() {
                    p[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        for c in self.new_charts.iter_mut() {
            if let Some(Some(m)) = moved.next() {
                c.frame = m;
            }
        }
        // Layers by sheet: depth 3 by column and row; of the depth-2 ones,
        // row heights (0x296) by row and column widths (0x295) by column.
        for (&l, layer) in self.layers.iter_mut() {
            let depth = layer.depth();
            for (_, r) in layer.values.iter_mut().filter(|(s, _)| on(**s)) {
                match (depth, l, e) {
                    (3, _, Lines::InsertRows(a, n)) | (2, 0x296, Lines::InsertRows(a, n)) => {
                        r.insert_rows(a, n)
                    }
                    (3, _, Lines::DeleteRows(a, n)) | (2, 0x296, Lines::DeleteRows(a, n)) => {
                        r.delete_rows_count(a, n)
                    }
                    (3, _, Lines::InsertCols(a, n)) => r.insert_cols(a, n),
                    (3, _, Lines::DeleteCols(a, n)) => r.delete_cols_count(a, n),
                    (2, 0x295, Lines::InsertCols(a, n)) => r.insert_rows(a as u16, n as u16),
                    (2, 0x295, Lines::DeleteCols(a, n)) => r.delete_rows_count(a as u16, n),
                    _ => {}
                }
            }
        }
    }

    /// Where a frame on sheet `s` goes when lines are inserted or deleted.
    fn moved_frame(&self, s: u8, [x0, y0, x1, y1]: [u32; 4], e: Lines) -> [u32; 4] {
        let (x, y) = ([x0, x1], [y0, y1]);
        let (x, y) = match e {
            Lines::InsertRows(at, n) => {
                let top = self.row_top_twips(s, at);
                (x, y.map(|v| if v >= top { v + 240 * n as u32 } else { v }))
            }
            Lines::DeleteRows(at, n) => {
                let a = self.row_top_twips(s, at);
                let b = a.saturating_add(
                    (u32::from(at)..(u32::from(at) + n).min(u32::from(u16::MAX) + 1))
                        .map(|r| self.row_height_twips(s, r as u16))
                        .fold(0u32, u32::saturating_add),
                );
                (x, y.map(|v| squeeze(v, a, b)))
            }
            Lines::InsertCols(at, n) => {
                let left = self.col_left_twips(s, at);
                let w = self
                    .sheets
                    .get(s as usize)
                    .and_then(|x| x.default_col_width);
                let add = w.unwrap_or(9) as u32 * 120 * n as u32;
                (x.map(|v| if v >= left { v + add } else { v }), y)
            }
            Lines::DeleteCols(at, n) => {
                let a = self.col_left_twips(s, at);
                let b = a.saturating_add(
                    (u32::from(at)..(u32::from(at) + n).min(u32::from(u8::MAX) + 1))
                        .map(|c| self.col_width_twips(s, c as u8))
                        .fold(0u32, u32::saturating_add),
                );
                (x.map(|v| squeeze(v, a, b)), y)
            }
        };
        [x[0], y[0], x[1], y[1]]
    }

    /// Give layer values and chart frames their sheets' new numbers
    /// (None: the sheet is gone).
    fn renumber_sheets(&mut self, f: impl Fn(u8) -> Option<u8>) {
        for layer in self.layers.values_mut() {
            let old = std::mem::take(&mut layer.values);
            layer.values = old
                .into_iter()
                .filter_map(|(s, v)| Some((f(s)?, v)))
                .collect();
        }
        for s in &mut self.chart_frame_sheets {
            if *s != 255 {
                *s = f(*s).unwrap_or(255);
            }
        }
        // Charts made since on a deleted sheet go; the others follow.
        self.new_charts.retain_mut(|c| match f(c.sheet) {
            Some(s) => {
                c.sheet = s;
                true
            }
            None => false,
        });
    }

    /// Create or redefine a range name.
    pub fn set_name(&mut self, name: &str, b: Block) {
        match self
            .names
            .iter_mut()
            .find(|n| n.name.eq_ignore_ascii_case(name))
        {
            Some(n) => {
                n.start = b.start;
                n.end = b.end;
            }
            None => self.names.push(NamedRange {
                name: name.to_string(),
                start: b.start,
                end: b.end,
            }),
        }
    }

    /// Delete a range name; true if it existed.
    pub fn delete_name(&mut self, name: &str) -> bool {
        let before = self.names.len();
        self.names.retain(|n| !n.name.eq_ignore_ascii_case(name));
        self.names.len() != before
    }
}

/// Shift map keys at or after `at` by `by`; with `drop_below`, keys in
/// `at..drop_below` are removed first (deleted columns).
fn shift_keys<V>(m: &mut BTreeMap<u8, V>, at: u8, by: i32, drop_below: Option<u32>) {
    let old = std::mem::take(m);
    for (k, v) in old {
        if k < at {
            m.insert(k, v);
        } else if drop_below.is_some_and(|d| u32::from(k) < d) {
            continue;
        } else if let Ok(k2) = u8::try_from(k as i32 + by) {
            m.insert(k2, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn a(s: &str) -> Address {
        s.parse().unwrap()
    }

    fn put(wb: &mut Workbook, at: &str, formula: &str) {
        let at = a(at);
        wb.set(at, formula_cell(parse(formula, at).unwrap()));
    }

    fn text(wb: &Workbook, at: &str) -> String {
        let at = a(at);
        match wb.get(at) {
            Some(Cell::Formula { expr: Ok(e), .. }) => e.to_lotus(at),
            Some(Cell::Number(n)) => n.to_string(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn off_sheet_copy_preserves_destination() {
        let mut wb = Workbook::default();
        wb.set(a("A1"), Cell::Number(1.0));
        let before = wb.clone();
        let result = wb.copy(Block::new(a("A1"), a("A2")), Block::cell(a("A65536")));
        assert_eq!(result, Err(EditError::OffSheet));
        assert_eq!(wb, before);
    }
    #[test]
    fn copy_adjusts_relative_references() {
        let mut wb = Workbook::default();
        put(&mut wb, "A:C1", "+A1+$B$1+$A2");
        wb.copy(Block::cell(a("A:C1")), Block::new(a("A:C2"), a("A:D3")))
            .unwrap();
        assert_eq!(text(&wb, "A:C2"), "A2+$B$1+$A3");
        assert_eq!(text(&wb, "A:D3"), "B3+$B$1+$A4");
    }

    #[test]
    fn copy_wraps_round_the_edge() {
        let mut wb = Workbook::default();
        put(&mut wb, "A:B2", "+A1");
        wb.copy(Block::cell(a("A:B2")), Block::cell(a("A:A1")))
            .unwrap();
        assert_eq!(text(&wb, "A:A1"), "IV65536");
    }

    #[test]
    fn move_carries_references_along() {
        let mut wb = Workbook::default();
        wb.set(a("A:A1"), Cell::Number(5.0));
        put(&mut wb, "A:B1", "+A1*2");
        put(&mut wb, "A:C1", "@SUM(A1..A3)");
        wb.set(a("A:E1"), Cell::Number(9.0));
        put(&mut wb, "A:F1", "+E1");
        wb.move_block(Block::cell(a("A:A1")), a("A:E1")).unwrap();
        assert_eq!(text(&wb, "A:B1"), "E1*2");
        // The range's corner moved on its own.
        assert_eq!(text(&wb, "A:C1"), "@SUM(A1..E3)");
        // E1 was written over.
        assert_eq!(text(&wb, "A:F1"), "ERR");
        assert_eq!(wb.get(a("A:A1")), None);
        assert_eq!(wb.get(a("A:E1")), Some(&Cell::Number(5.0)));
    }

    #[test]
    fn insert_and_delete_rows() {
        let mut wb = Workbook::default();
        put(&mut wb, "A:A10", "@SUM(A1..A5)+A3+A6");
        wb.set_name("TOP", Block::new(a("A:A2"), a("A:A4")));
        wb.insert_rows((0, 0), 2, 2).unwrap();
        assert_eq!(text(&wb, "A:A12"), "@SUM(A1..A7)+A5+A8");
        assert_eq!(wb.name("top").unwrap().end, a("A:A6"));
        wb.delete_rows((0, 0), 4, 1); // row 5 (old A3)
        assert_eq!(text(&wb, "A:A11"), "@SUM(A1..A6)+ERR+A7");
        wb.delete_rows((0, 0), 0, 10);
        assert_eq!(text(&wb, "A:A1"), "@SUM(ERR)+ERR+ERR");
        assert!(wb.name("TOP").is_none());
    }

    #[test]
    fn deleting_full_dimension_removes_names_formats_and_external_references() {
        for rows in [true, false] {
            let mut wb = Workbook::default();
            let extent = Block::new(a("A:A1"), a("A:IV65536"));
            wb.set_name("ALL", extent);
            put(&mut wb, "B:A1", "+A:IV65536");
            wb.sheet_mut(0).styles.assign(255, 0, u16::MAX, Some(1));
            if rows {
                wb.delete_selected_rows(extent);
            } else {
                wb.delete_selected_cols(extent);
            }
            assert_eq!(text(&wb, "B:A1"), "ERR");
            assert!(wb.name("ALL").is_none());
            assert!(wb.sheets[0].styles.column_runs(255).next().is_none());
        }
    }

    #[test]
    fn delete_columns_shrinks_ranges() {
        let mut wb = Workbook::default();
        put(&mut wb, "A:A9", "@SUM(B1..D1)");
        wb.sheet_mut(0).col_widths.insert(4, 20);
        wb.delete_cols((0, 0), 1, 1);
        assert_eq!(text(&wb, "A:A9"), "@SUM(B1..C1)");
        assert_eq!(wb.sheets[0].col_widths.get(&3), Some(&20));
    }

    #[test]
    fn formatting_a_full_column_of_distinct_runs() {
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ranges = crate::Ranges::default();
            for row in 0..=u16::MAX {
                ranges.assign(0, row, row, Some(row));
            }
            ranges.assign(0, 3, u16::MAX - 1, None);
            let runs: Vec<_> = ranges.column_runs(0).map(|(a, b, &v)| (a, b, v)).collect();
            assert_eq!(
                runs,
                vec![
                    (0, 0, 0),
                    (1, 1, 1),
                    (2, 2, 2),
                    (u16::MAX, u16::MAX, u16::MAX)
                ]
            );
            done.send(()).unwrap();
        });
        result
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("full-column formatting must finish within ten seconds");
    }

    #[test]
    fn ranges_assign_splits_runs() {
        let mut r = crate::Ranges::default();
        r.assign(0, 0, 9, Some(1));
        r.assign(0, 3, 4, Some(2));
        r.assign(0, 8, 12, None);
        let runs: Vec<_> = r.runs().map(|(_, f, l, v)| (f, l, *v)).collect();
        assert_eq!(runs, vec![(0, 2, 1), (3, 4, 2), (5, 7, 1)]);
        r.delete_rows(2, 3);
        let runs: Vec<_> = r.runs().map(|(_, f, l, v)| (f, l, *v)).collect();
        assert_eq!(runs, vec![(0, 1, 1), (2, 4, 1)]);
    }
}
