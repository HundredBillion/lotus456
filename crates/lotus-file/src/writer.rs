//! Write 1-2-3 worksheet files: .wk4 (Release 4/5), .wk3 (Release 3) and
//! .wk1 (Release 2).
//!
//! What is written: cell contents (numbers, labels, formulas with their
//! last values, ERR and NA), number formats, column widths, range names
//! and sheet names. Cell styles (fonts, bold, colours), print and window
//! settings, charts and the rest are not written yet.
//!
//! The .wk3/.wk4 records follow `employee.wk4`, saved by 1-2-3 9.8 itself:
//! the same BOF layout and record shapes, without the window, print and
//! style records. The .wk1 records are Release 2's documented ones.
//! Formula values come from each formula cell's cached value: calculate
//! first (lotus_calc::commands::store_values) to save current values.

use crate::address::Address;
use crate::encode::{encode, EncodeError};
use crate::formula::{Expr, FormulaDialect};
use crate::number::f64_to_f80;
use crate::text::{encode_lics, encode_lmbcs};
use crate::workbook::{Cell, LabelPrefix, NumberFormat, Sheet, Workbook};

/// A file format Lotus 456 can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    /// Release 2 (.wk1): one sheet, 256 columns, 8,192 rows.
    Wk1,
    /// Release 3 (.wk3).
    Wk3,
    /// Release 4 and 5 (.wk4).
    Wk4,
    /// 1-2-3 97, Millennium Edition and 9.x (.123).
    Lotus123,
}

impl SaveFormat {
    /// The format for a file name's extension (.wk1, .wk3, .wk4).
    pub fn for_path(path: &str) -> Option<Self> {
        let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match ext.as_str() {
            "wk1" => Self::Wk1,
            "wk3" => Self::Wk3,
            "wk4" => Self::Wk4,
            "123" => Self::Lotus123,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("cell {at}: {source}")]
    Formula {
        at: Address,
        #[source]
        source: EncodeError,
    },
    #[error("cell {0} holds a formula that could not be read, so it cannot be written in another format")]
    UndecodedFormula(Address),
    #[error("the .wk1 format holds one sheet; this workbook uses {0}")]
    TooManySheets(usize),
    #[error("cell {0} is past row 8192, the last row of a .wk1 file")]
    PastWk1Rows(Address),
    #[error("a record would be longer than 65,535 bytes (cell {0})")]
    TooLong(Address),
    #[error("Lotus 456 cannot add charts to this file yet")]
    CannotAddCharts,
}

/// The bytes of `wb` saved as `format`.
pub fn write(wb: &Workbook, format: SaveFormat) -> Result<Vec<u8>, WriteError> {
    let mut w = Out::default();
    match format {
        SaveFormat::Wk1 => wk1(wb, &mut w)?,
        SaveFormat::Wk3 => modern(wb, 0x1000, &mut w)?,
        SaveFormat::Wk4 => modern(wb, 0x1002, &mut w)?,
        SaveFormat::Lotus123 => return lotus123(wb),
    }
    w.rec(0x01, &[], Address::default())?;
    Ok(w.bytes)
}

#[derive(Default)]
pub(crate) struct Out {
    pub(crate) bytes: Vec<u8>,
    /// Write layer counts (record 0x800) as u16, as the source file does.
    short_counts: bool,
}

impl Out {
    pub(crate) fn rec(&mut self, op: u16, payload: &[u8], at: Address) -> Result<(), WriteError> {
        let len = u16::try_from(payload.len()).map_err(|_| WriteError::TooLong(at))?;
        self.bytes.extend_from_slice(&op.to_le_bytes());
        self.bytes.extend_from_slice(&len.to_le_bytes());
        self.bytes.extend_from_slice(payload);
        Ok(())
    }
}

/// First and last used cell over all sheets (A:A1..A:A1 when empty).
fn extent(wb: &Workbook) -> (Address, Address) {
    let mut lo: Option<Address> = None;
    let mut hi = Address::default();
    for (s, sheet) in wb.sheets.iter().enumerate() {
        for &(r, c) in sheet.cells.keys() {
            let a = Address::new(s as u8, c, r);
            lo = Some(match lo {
                None => a,
                Some(l) => Address::new(l.sheet.min(a.sheet), l.col.min(c), l.row.min(r)),
            });
            hi = Address::new(hi.sheet.max(a.sheet), hi.col.max(c), hi.row.max(r));
        }
    }
    (lo.unwrap_or_default(), hi)
}

fn label_bytes(prefix: LabelPrefix, text: &str, lics: bool) -> Vec<u8> {
    let mut b = vec![prefix.as_char().unwrap_or('\'') as u8];
    b.extend(if lics {
        encode_lics(text)
    } else {
        encode_lmbcs(text)
    });
    b.push(0);
    b
}

fn formula_expr(cell: &Cell, at: Address) -> Result<Option<&Expr>, WriteError> {
    match cell {
        Cell::Formula { expr: Ok(e), .. } => Ok(Some(e)),
        Cell::Formula { expr: Err(_), .. } => Err(WriteError::UndecodedFormula(at)),
        _ => Ok(None),
    }
}

// ------------------------------------------------------- .wk3 / .wk4 --

pub(crate) fn addr4(a: Address) -> [u8; 4] {
    let r = a.row.to_le_bytes();
    [r[0], r[1], a.sheet, a.col]
}

fn modern(wb: &Workbook, version: u16, w: &mut Out) -> Result<(), WriteError> {
    let (lo, hi) = extent(wb);
    let mut bof = Vec::with_capacity(26);
    bof.extend_from_slice(&version.to_le_bytes());
    bof.extend_from_slice(&4u16.to_le_bytes());
    bof.extend_from_slice(&addr4(lo));
    bof.extend_from_slice(&addr4(hi));
    // The rest as in employee.wk4 (meaning not decoded yet).
    bof.extend_from_slice(&[
        0x02, 0x00, 0x21, 0x00, 0x01, 0x02, 0, 0, 0, 0x01, 0, 0, 0, 0x01,
    ]);
    w.rec(0x00, &bof, lo)?;

    for (s, sheet) in wb.sheets.iter().enumerate() {
        if !sheet.col_widths.is_empty() {
            // u8 sheet, u8 window, 2 bytes, then (column, width) pairs.
            let mut p = vec![s as u8, 0, 0, 0];
            for (&c, &wd) in &sheet.col_widths {
                p.extend_from_slice(&[c, wd]);
            }
            w.rec(0x07, &p, Address::new(s as u8, 0, 0))?;
        }
    }
    for n in &wb.names {
        let mut p = vec![0u8, 0];
        let mut name = encode_lmbcs(&n.name);
        name.resize(16, 0);
        name[15] = 0;
        p.extend_from_slice(&name);
        p.extend_from_slice(&addr4(n.start));
        p.extend_from_slice(&addr4(n.end));
        w.rec(0x09, &p, n.start)?;
    }
    for (s, sheet) in wb.sheets.iter().enumerate() {
        if let Some(name) = &sheet.name {
            let mut p = 14000u16.to_le_bytes().to_vec();
            p.extend_from_slice(&(s as u16).to_le_bytes());
            p.extend(encode_lmbcs(name));
            p.push(0);
            w.rec(0x1B, &p, Address::new(s as u8, 0, 0))?;
        }
    }
    for (s, sheet) in wb.sheets.iter().enumerate() {
        wk3_formats(s as u8, sheet, w)?;
    }
    for (s, sheet) in wb.sheets.iter().enumerate() {
        for (&(row, col), cell) in &sheet.cells {
            let at = Address::new(s as u8, col, row);
            let mut p = addr4(at).to_vec();
            let op = match cell {
                Cell::Number(n) => {
                    p.extend_from_slice(&f64_to_f80(*n));
                    0x17
                }
                Cell::Label { prefix, text } => {
                    p.extend(label_bytes(*prefix, text, false));
                    0x16
                }
                Cell::Error => 0x14,
                Cell::NotAvailable => 0x15,
                Cell::Formula { cached, .. } => {
                    let e = formula_expr(cell, at)?.expect("a formula");
                    p.extend_from_slice(&f64_to_f80(
                        cached.filter(|v| v.is_finite()).unwrap_or(0.0),
                    ));
                    let tokens = encode(e, FormulaDialect::Wk3, at)
                        .map_err(|source| WriteError::Formula { at, source })?;
                    p.extend(tokens);
                    0x19
                }
            };
            w.rec(op, &p, at)?;
        }
    }
    Ok(())
}

/// FORMAT records (0x13), one per row that has formats: u8 sheet, u8 kind
/// (0), u16 row, then for each column from A an entry of the format byte,
/// three attribute bytes (written as the sheet default's `40 04 40`) and,
/// when bit 7 of the third is set, a count of further columns with the
/// same entry. Columns without a format of their own get 0xFF (default).
fn wk3_formats(s: u8, sheet: &Sheet, w: &mut Out) -> Result<(), WriteError> {
    let at = Address::new(s, 0, 0);
    if let Some(f) = sheet.default_format {
        // Kind 1: the sheet default. Trailing bytes as in employee.wk4.
        let mut p = vec![s, 1, 0, 0, f.release2_code(), 0x40, 0x04, 0x40];
        p.extend_from_slice(&[0x27, 0, 0, 0]);
        w.rec(0x13, &p, at)?;
    }
    if sheet.formats.is_empty() {
        return Ok(());
    }
    let mut rows = std::collections::BTreeSet::new();
    for (_, first, last, _) in sheet.formats.runs() {
        rows.extend(first..=last);
    }
    for row in rows {
        let codes: Vec<u8> = (0..=255u8)
            .map(|c| {
                sheet
                    .formats
                    .get(row, c)
                    .map_or(0xFF, |f: &NumberFormat| f.release2_code())
            })
            .collect();
        let last = codes.iter().rposition(|&c| c != 0xFF).unwrap_or(0);
        let mut p = vec![s, 0];
        p.extend_from_slice(&row.to_le_bytes());
        let mut c = 0;
        while c <= last {
            let code = codes[c];
            let mut n = 1;
            while c + n <= last && codes[c + n] == code && n < 256 {
                n += 1;
            }
            if n == 1 {
                p.extend_from_slice(&[code, 0x40, 0x04, 0x40]);
            } else {
                p.extend_from_slice(&[code, 0x40, 0x04, 0xC0, (n - 1) as u8]);
            }
            c += n;
        }
        w.rec(0x13, &p, Address::new(s, 0, row))?;
    }
    Ok(())
}

// --------------------------------------------------------------- .wk1 --

/// Release 2 formulas cannot name a range: 1-2-3 stores the address and
/// shows the name when one matches.
fn names_to_ranges(e: &Expr, wb: &Workbook) -> Expr {
    let go = |x: &Expr| Box::new(names_to_ranges(x, wb));
    match e {
        // A name becomes the absolute reference 1-2-3 would copy it as.
        Expr::Name { name, .. } => match wb.name(name) {
            Some(n) => {
                let r = |a: Address| crate::CellRef {
                    addr: a,
                    col_relative: false,
                    row_relative: false,
                    sheet_relative: true,
                };
                if n.start == n.end {
                    Expr::Cell(r(n.start))
                } else {
                    Expr::Range(r(n.start), r(n.end))
                }
            }
            None => e.clone(),
        },
        Expr::Unary(op, a) => Expr::Unary(*op, go(a)),
        Expr::Binary(op, a, b) => Expr::Binary(*op, go(a), go(b)),
        Expr::Paren(a) => Expr::Paren(go(a)),
        Expr::Function { name, args } => Expr::Function {
            name: name.clone(),
            args: args.iter().map(|a| names_to_ranges(a, wb)).collect(),
        },
        other => other.clone(),
    }
}

fn wk1(wb: &Workbook, w: &mut Out) -> Result<(), WriteError> {
    let used = wb.sheets.iter().filter(|s| !s.cells.is_empty()).count();
    let last_used = wb
        .sheets
        .iter()
        .rposition(|s| !s.cells.is_empty())
        .unwrap_or(0);
    if used > 1 || last_used > 0 {
        return Err(WriteError::TooManySheets(last_used + 1));
    }
    let empty = Sheet::default();
    let sheet = wb.sheets.first().unwrap_or(&empty);
    let (lo, hi) = extent(wb);
    if let Some((&(r, c), _)) = sheet.cells.iter().find(|(&(r, _), _)| r >= 8192) {
        return Err(WriteError::PastWk1Rows(Address::new(0, c, r)));
    }
    let a0 = Address::default();
    w.rec(0x00, &0x0406u16.to_le_bytes(), a0)?;
    let mut range = Vec::new();
    for v in [lo.col as u16, lo.row, hi.col as u16, hi.row] {
        range.extend_from_slice(&v.to_le_bytes());
    }
    w.rec(0x06, &range, a0)?;
    // WINDOW1: cursor, default format, unused, default width, then screen
    // layout (8 columns by 20 rows, borders 4 wide, 72 wide window).
    let fmt = sheet.default_format.map_or(0x71, |f| f.release2_code());
    let width = sheet.default_col_width.unwrap_or(9) as u16;
    let mut win = vec![0, 0, 0, 0, fmt, 0];
    for v in [width, 8, 20, 0, 0, 0, 0, 0, 0, 4, 4, 72, 0] {
        win.extend_from_slice(&v.to_le_bytes());
    }
    w.rec(0x07, &win, a0)?;
    for (&c, &wd) in &sheet.col_widths {
        let mut p = (c as u16).to_le_bytes().to_vec();
        p.push(wd);
        w.rec(0x08, &p, a0)?;
    }
    for n in &wb.names {
        if n.start.sheet != 0 || n.end.sheet != 0 {
            continue;
        }
        let mut p = encode_lics(&n.name);
        p.resize(16, 0);
        p[15] = 0;
        for v in [n.start.col as u16, n.start.row, n.end.col as u16, n.end.row] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        w.rec(0x0B, &p, n.start)?;
    }
    // Formatted blank cells keep their format in a BLANK record.
    for (c, first, last, f) in sheet.formats.runs() {
        for r in first..=last.min(8191) {
            if !sheet.cells.contains_key(&(r, c)) && f.release2_code() != 0xFF {
                let mut p = vec![f.release2_code()];
                p.extend_from_slice(&(c as u16).to_le_bytes());
                p.extend_from_slice(&r.to_le_bytes());
                w.rec(0x0C, &p, Address::new(0, c, r))?;
            }
        }
    }
    for (&(row, col), cell) in &sheet.cells {
        let at = Address::new(0, col, row);
        let code = sheet
            .formats
            .get(row, col)
            .map_or(0xFF, |f| f.release2_code());
        let mut p = vec![code];
        p.extend_from_slice(&(col as u16).to_le_bytes());
        p.extend_from_slice(&row.to_le_bytes());
        match cell {
            Cell::Number(n) => {
                if n.fract() == 0.0
                    && (-32768.0..=32767.0).contains(n)
                    && !(*n == 0.0 && n.is_sign_negative())
                {
                    p.extend_from_slice(&(*n as i16).to_le_bytes());
                    w.rec(0x0D, &p, at)?;
                } else {
                    p.extend_from_slice(&n.to_le_bytes());
                    w.rec(0x0E, &p, at)?;
                }
            }
            Cell::Label { prefix, text } => {
                p.extend(label_bytes(*prefix, text, true));
                w.rec(0x0F, &p, at)?;
            }
            // Release 2 has no ERR or NA cell: they are the formulas @ERR
            // and @NA.
            Cell::Error | Cell::NotAvailable => {
                let f = if matches!(cell, Cell::Error) {
                    "ERR"
                } else {
                    "NA"
                };
                let e = Expr::Function {
                    name: f.into(),
                    args: vec![],
                };
                let tokens = encode(&e, FormulaDialect::Wk1, at)
                    .map_err(|source| WriteError::Formula { at, source })?;
                // 1-2-3 stores ERR and NA values as these NaN patterns
                // (LibreOffice reads them so); a plain 0 is safer.
                p.extend_from_slice(&0f64.to_le_bytes());
                p.extend_from_slice(&(tokens.len() as u16).to_le_bytes());
                p.extend(tokens);
                w.rec(0x10, &p, at)?;
            }
            Cell::Formula {
                cached,
                cached_text,
                ..
            } => {
                let e = names_to_ranges(formula_expr(cell, at)?.expect("a formula"), wb);
                let tokens = encode(&e, FormulaDialect::Wk1, at)
                    .map_err(|source| WriteError::Formula { at, source })?;
                // How .wk1 marks an ERR or NA result is not known yet.
                let v = cached.filter(|v| v.is_finite()).unwrap_or(0.0);
                p.extend_from_slice(&v.to_le_bytes());
                p.extend_from_slice(&(tokens.len() as u16).to_le_bytes());
                p.extend(tokens);
                w.rec(0x10, &p, at)?;
                if let Some(t) = cached_text {
                    let mut sp = vec![code];
                    sp.extend_from_slice(&(col as u16).to_le_bytes());
                    sp.extend_from_slice(&row.to_le_bytes());
                    sp.extend(encode_lics(t));
                    sp.push(0);
                    w.rec(0x33, &sp, at)?;
                }
            }
        }
    }
    Ok(())
}

// --------------------------------------------------------------- .123 --

use crate::container::{pieces, Layout, Piece};
use std::collections::BTreeMap;

/// Where the parts a .123 save rewrites lie in a source file's records.
struct Plan {
    /// The cell block: the 0x106 right after record 0x1C and its 0x107.
    cells: (usize, usize),
    /// The sheet objects (0x104 `00 06 16 01` to its 0x105), in order and
    /// next to each other.
    sheets: Vec<(usize, usize)>,
    /// Record 0x202, which lists the sheets' main object ids.
    sheet_list: usize,
    /// The 0x107 closing the group of range objects (`00 06 1a 01` with
    /// a 0x643 range text), where new charts' range objects go.
    range_close: Option<usize>,
    /// The placeholder range object (with a 0x640, no range) in the group
    /// before: first and last record, and its id. 1-2-3 uses it for a new
    /// chart's first range object.
    placeholder: Option<(usize, usize, u32)>,
}

const SHEET_TAG: [u8; 4] = [0, 6, 0x16, 1];

/// The records a .123 save writes from the workbook: the column index,
/// range names, chart ranges, sheet names and cells.
fn is_cell_record(p: &Piece) -> bool {
    matches!(p.op, 0x09 | 0x16 | 0x1A | 0x1F | 0x23 | 0x25 | 0x27 | 0x28) || is_chart_range(p)
}

/// The column index (record 0x1F), one record per column with cells:
/// sheet, column, the number of runs, a flags byte (kept from the source
/// file's record for the same column; its meaning is not known), then
/// for each 512-row block holding cells its first and last used row
/// (u16 each). 1-2-3 finds cells through it when it draws charts, so it
/// must follow the cells when rows move.
fn column_index_123(
    wb: &Workbook,
    source: &[Piece],
    origins: &[Option<usize>],
    w: &mut Out,
) -> Result<(), WriteError> {
    let flags: BTreeMap<(u8, u8), u8> = source
        .iter()
        .filter(|p| p.op == 0x1F && p.payload.len() >= 4)
        .map(|p| ((p.payload[0], p.payload[1]), p.payload[3]))
        .collect();
    for (s, sheet) in wb.sheets.iter().enumerate() {
        let mut blocks: BTreeMap<u8, BTreeMap<u16, (u16, u16)>> = BTreeMap::new();
        for &(row, col) in sheet.cells.keys() {
            let run = blocks
                .entry(col)
                .or_default()
                .entry(row / 512)
                .or_insert((row, row));
            run.0 = run.0.min(row);
            run.1 = run.1.max(row);
        }
        let from = origins.get(s).copied().flatten();
        for (col, runs) in blocks {
            let flag = from
                .and_then(|k| flags.get(&(k as u8, col)))
                .copied()
                .unwrap_or(0);
            let mut p = vec![s as u8, col, runs.len() as u8, flag];
            for (first, last) in runs.values() {
                p.extend_from_slice(&first.to_le_bytes());
                p.extend_from_slice(&last.to_le_bytes());
            }
            w.rec(0x1F, &p, Address::new(s as u8, col, 0))?;
        }
    }
    Ok(())
}

/// A range text record (0x643) or chart frame (0x39A) as it now reads,
/// when an edit changed it.
fn range_text_123(wb: &Workbook, p: &Piece) -> Option<Vec<u8>> {
    if p.op == 0x39A {
        let k = wb
            .original
            .frame_offsets
            .iter()
            .position(|&at| at == p.at)?;
        let now = wb.chart_frames.get(k)?;
        return (now.as_slice() != p.payload).then(|| now.clone());
    }
    if p.op != 0x643 {
        return None;
    }
    let (_, t) = wb.original.range_texts.iter().find(|(at, _)| *at == p.at)?;
    let mut new = encode_lmbcs(t);
    new.push(0);
    (new != p.payload).then_some(new)
}

fn is_chart_range(p: &Piece) -> bool {
    p.op == 0x0A && p.payload.get(4) == Some(&0x47)
}

impl Plan {
    fn of(p: &[Piece]) -> Option<Plan> {
        if p.first()?.op != 0x00 || p.first()?.payload.len() < 13 {
            return None;
        }
        let open = p.iter().position(|x| x.op == 0x1C)? + 1;
        if p.get(open)?.op != 0x106 {
            return None;
        }
        let close = matching_close(p, open)?;
        let mut sheets = Vec::new();
        let mut i = 0;
        while i < p.len() {
            if p[i].op == 0x104 && p[i].payload == SHEET_TAG {
                let end =
                    (i + 1..p.len()).find(|&k| p[k].op == 0x105 && p[k].payload == SHEET_TAG)?;
                if sheets.last().is_some_and(|&(_, e)| e + 1 != i) {
                    return None;
                }
                sheets.push((i, end));
                i = end;
            }
            i += 1;
        }
        let sheet_list = p.iter().position(|x| x.op == 0x202)?;
        let n = u16::from_le_bytes(p[sheet_list].payload.get(..2)?.try_into().ok()?) as usize;
        if sheets.is_empty() || n != sheets.len() || p[sheet_list].payload.len() < 2 + 4 * n {
            return None;
        }
        let inside = |i: usize| sheets.iter().any(|&(a, b)| (a..=b).contains(&i));
        if (open..=close).any(inside) || inside(sheet_list) {
            return None;
        }
        // The range objects are in the third group after record 0x704
        // (the second holds 0x640 objects).
        let placeholder = p.iter().position(|x| x.op == 0x704).and_then(|j| {
            let g1 = matching_close(p, j + 1)?;
            let g2 = g1 + 1;
            if p.get(g2)?.op != 0x106 {
                return None;
            }
            let end2 = matching_close(p, g2)?;
            let a =
                (g2 + 1..end2).find(|&k| p[k].op == 0x104 && p[k].payload == [0, 6, 0x1a, 1])?;
            let b = (a..end2).find(|&k| p[k].op == 0x105 && p[k].payload == [0, 6, 0x1a, 1])?;
            let id = p.get(a + 1).filter(|x| x.op == 0x100)?;
            p[a..=b]
                .iter()
                .any(|x| x.op == 0x640)
                .then(|| (a, b, object_id(id.payload)))
        });
        let range_close = p.iter().position(|x| x.op == 0x704).and_then(|j| {
            let mut at = j + 1;
            let mut close = None;
            for _ in 0..3 {
                if p.get(at)?.op != 0x106 {
                    return None;
                }
                let c = matching_close(p, at)?;
                close = Some(c);
                at = c + 1;
            }
            close.filter(|&c| !inside(c))
        });
        Some(Plan {
            cells: (open, close),
            sheets,
            sheet_list,
            range_close,
            placeholder,
        })
    }
}

/// Where the drawn object whose 0x104 is at `q` ends (exclusive): its
/// object, its properties record, the 0x10D records after them and a
/// 0x395 (see [`crate::scripts::DrawnObject`]).
fn drawn_end(p: &[Piece], q: usize) -> Option<usize> {
    let tag = p[q].payload;
    let mut depth = 0usize;
    let mut k = q;
    loop {
        let x = p.get(k)?;
        if x.op == 0x104 && x.payload == tag {
            depth += 1;
        } else if x.op == 0x105 && x.payload == tag {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        k += 1;
    }
    k += 2;
    while p.get(k).is_some_and(|x| x.op == 0x10D) {
        k += 1;
    }
    if p.get(k).is_some_and(|x| x.op == 0x395) {
        k += 1;
    }
    Some(k)
}

/// Drawn objects copied since, by key: their records with new ids.
type AddedDrawn = BTreeMap<u32, Vec<(u16, Vec<u8>)>>;

/// A copied drawn object's records with new ids for the objects it
/// defines (0x100), and its owner (0x10B) the drawing container
/// `container`.
fn fresh_ids(mut r: Vec<(u16, Vec<u8>)>, container: u32, next: &mut u32) -> Vec<(u16, Vec<u8>)> {
    let mut map = BTreeMap::new();
    for (op, p) in &r {
        if *op == 0x100 && p.len() >= 4 {
            map.insert(object_id(p), *next);
            *next += 1;
        }
    }
    for (op, p) in &mut r {
        if OBJECT_ID_RECORDS.contains(op) && p.len() >= 4 {
            let v = object_id(p);
            let to = match map.get(&v) {
                Some(&to) => to,
                None if *op == 0x10B => container,
                None => v,
            };
            p[..4].copy_from_slice(&to.to_le_bytes());
        }
    }
    r
}

/// The 0x107 that closes the 0x106 at `open`.
fn matching_close(p: &[Piece], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, x) in p.iter().enumerate().skip(open) {
        match x.op {
            0x106 => depth += 1,
            0x107 => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The object holding the Version Manager records.
const VERSIONS_OBJECT: [u8; 4] = [0, 2, 0x62, 1];
/// The object whose end the versions object goes before.
const VERSIONS_BEFORE: [u8; 4] = [0, 4, 0x32, 1];

/// Version Manager records (crate::versions).
fn is_version_record(op: u16) -> bool {
    (0x0A00..=0x0A1F).contains(&op)
}

/// Whether saving `wb` as .123 keeps everything in the file it was read
/// from that Lotus 456 does not model (charts, Version Manager versions,
/// drawings, print settings, document properties...): true when it was
/// read from a .123 file whose layout Lotus 456 understands.
pub fn keeps_original(wb: &Workbook) -> bool {
    let Some(layout) = wb.original.bytes.as_deref().and_then(Layout::of) else {
        return false;
    };
    matches!(from_layout(wb, &layout, &wb.original.sheets), Ok(Some(_)))
}

/// A .123 file, made from the file the workbook was read from (or, for a
/// workbook that did not come from a .123 file, from 1-2-3 9.8's blank
/// workbook in `skeleton_123.rs`). Every record is kept as it was except:
/// the BOF gets the used range; the cell block gets the workbook's range
/// names, chart ranges, sheet names and cells; the style table and the
/// formatting layers are written from the workbook; each sheet keeps its
/// own sheet object (with its charts), with its current name and number,
/// and an added sheet gets a copy of the blank workbook's. The streams
/// after EOF are kept and the directory's offsets moved to match (see
/// `container.rs`).
fn lotus123(wb: &Workbook) -> Result<Vec<u8>, WriteError> {
    if let Some(layout) = wb.original.bytes.as_deref().and_then(Layout::of) {
        if let Some(out) = from_layout(wb, &layout, &wb.original.sheets)? {
            return Ok(out);
        }
    }
    let blank = Layout::of(crate::skeleton_123::SHELLNEW).expect("the blank workbook's layout");
    Ok(from_layout(wb, &blank, &[Some(0)])?.expect("the blank workbook's plan"))
}

/// [`lotus123`] from `layout`'s file, whose sheet `origins[s]` sheet `s`
/// of the workbook is; None when its records do not fit what is known.
fn from_layout(
    wb: &Workbook,
    layout: &Layout,
    origins: &[Option<usize>],
) -> Result<Option<Vec<u8>>, WriteError> {
    let Some(pieces) = pieces(&layout.records) else {
        return Ok(None);
    };
    let records_end = layout.records.len();
    if pieces.last().map(|p| p.at + p.raw.len()) != Some(records_end) {
        return Ok(None);
    }
    let Some(plan) = Plan::of(&pieces) else {
        return Ok(None);
    };
    let pieces = &pieces;
    let view: Vec<(u16, &[u8])> = pieces.iter().map(|p| (p.op, p.payload)).collect();
    let blank = pieces_of_blank();
    let mut next_id = pieces
        .iter()
        .chain(&blank)
        .filter(|p| p.op == 0x100 && p.payload.len() >= 4)
        .map(|p| object_id(p.payload))
        .max()
        .unwrap_or(0)
        + 1;
    let sheets_out = plan_sheets(wb, pieces, &plan, origins, &blank, &mut next_id);
    // Drawn objects copied since, with new ids (their owner, 0x10B, is
    // set to their sheet's drawing container when written), by key.
    let added: AddedDrawn = wb
        .drawn
        .iter()
        .filter(|d| d.origin.is_none() && (d.sheet as usize) < sheets_out.len())
        .map(|d| (d.key, fresh_ids(d.records_now(), 0, &mut next_id)))
        .collect();
    // The script directory (8-byte 0x301 records: 0x20, an object with a
    // script): less deleted objects, plus copies of objects in it.
    let first_id = |r: &[(u16, Vec<u8>)]| {
        r.iter()
            .find(|(op, p)| *op == 0x100 && p.len() >= 4)
            .map(|(_, p)| object_id(p))
    };
    let listed: std::collections::BTreeSet<u32> = pieces
        .iter()
        .filter(|p| p.op == 0x301 && p.payload.len() == 8)
        .map(|p| object_id(&p.payload[4..]))
        .collect();
    let gone: std::collections::BTreeSet<u32> = wb
        .original
        .drawn
        .iter()
        .filter(|at| !wb.drawn.iter().any(|d| d.origin == Some(**at)))
        .filter_map(|at| {
            let k = pieces.iter().position(|p| p.at == *at)?;
            pieces
                .get(k + 1)
                .filter(|p| p.op == 0x100 && p.payload.len() >= 4)
                .map(|p| object_id(p.payload))
        })
        .collect();
    let joining: Vec<u32> = wb
        .drawn
        .iter()
        .filter(|d| d.origin.is_none())
        .filter(|d| first_id(&d.records).is_some_and(|v| listed.contains(&v)))
        .filter_map(|d| first_id(added.get(&d.key)?))
        .collect();
    // Charts made since: numbered after every chart the file has had.
    let removed: Vec<u8> = wb
        .removed_charts
        .iter()
        .filter_map(|n| n.strip_prefix("Chart ")?.parse().ok())
        .collect();
    if !wb.new_charts.is_empty() && plan.range_close.is_none() {
        return Ok(None);
    }
    let first_number = wb
        .embedded
        .iter()
        .filter_map(|e| e.stream_name.strip_prefix("Chart ")?.parse::<u8>().ok())
        .chain(wb.chart_ranges.iter().filter_map(|r| r.get(3).copied()))
        .max()
        .map_or(2, |n| n.saturating_add(1));
    let first_frame = wb
        .chart_frames
        .iter()
        .filter_map(|p| Some(u32::from_le_bytes(p.get(..4)?.try_into().ok()?)))
        .max()
        .unwrap_or(0)
        + 1;
    let reuse = plan.placeholder.filter(|_| !wb.new_charts.is_empty());
    let new_charts = crate::chart_write::plan(
        &wb.new_charts,
        first_number,
        first_frame,
        reuse.map(|r| r.2),
        &mut next_id,
    );
    // Version Manager records, written again when the versions changed (a
    // group shown, a version made, cells typed into a range with versions).
    let version_recs: Vec<(u16, &[u8])> = view
        .iter()
        .filter(|(op, _)| is_version_record(*op))
        .copied()
        .collect();
    let new_versions = crate::versions::rewrite(wb, &version_recs);
    let print = print_plan(wb, &view, &mut next_id);
    if print.as_ref().is_some_and(|p| !p.new_objects.is_empty()) && plan.range_close.is_none() {
        return Ok(None);
    }
    let mut versions_done = false;
    let mut w = Out::default();
    // Where new charts' streams go: after record 0x10C, as 1-2-3 puts them.
    let mut charts_at = None;
    // Where each piece of the source went, and which were copied as is.
    let mut moved = BTreeMap::new();
    let mut copied = std::collections::BTreeSet::new();
    let (lo, hi) = extent(wb);
    let empty = wb.sheets.iter().all(|s| s.cells.is_empty());
    let mut sheet_ids = Vec::new();
    let mut in_styles = false;
    let mut layer: Option<u16> = None;
    let mut skip_tree = false;
    let (mut names_done, mut cells_done) = (false, false);
    let mut i = 0;
    while i < pieces.len() {
        let piece = pieces[i];
        let (op, payload) = (piece.op, piece.payload);
        moved.insert(piece.at, w.bytes.len());
        if let Some(nv) = &new_versions {
            if is_version_record(op) {
                if !versions_done {
                    for (o, p) in nv {
                        w.rec(*o, p, lo)?;
                    }
                    versions_done = true;
                }
                i += 1;
                continue;
            }
            // A file without versions: 1-2-3 puts their object between
            // the 0x106 and 0x107 before the end of object `00 04 32 01`
            // (blank.123 against vers4.123).
            let next = pieces.get(i + 1).map(|p| (p.op, p.payload));
            if !versions_done && op == 0x107 && next == Some((0x105, &VERSIONS_BEFORE[..])) {
                w.rec(0x104, &VERSIONS_OBJECT, lo)?;
                for (o, p) in nv {
                    w.rec(*o, p, lo)?;
                }
                w.rec(0x105, &VERSIONS_OBJECT, lo)?;
                versions_done = true;
            }
        }
        // The print settings and the texts of their ranges.
        if let Some(pp) = &print {
            if let Some((_, recs)) = pp.insert.as_ref().filter(|(k, _)| *k == i) {
                for (o, p) in recs {
                    w.rec(*o, p, lo)?;
                }
            }
            if let Some(p) = pp.records.get(&i) {
                w.rec(op, p, lo)?;
                i += 1;
                continue;
            }
        }
        // The placeholder range object, now a chart's.
        if reuse.is_some_and(|(a, b, _)| (a..=b).contains(&i)) {
            i += 1;
            continue;
        }
        // The cell block.
        if i > plan.cells.0 && i <= plan.cells.1 {
            if !names_done && (i == plan.cells.1 || is_cell_record(&piece) || op == 0x0A) {
                column_index_123(wb, pieces, origins, &mut w)?;
                names_123(wb, &mut w)?;
                for r in &wb.chart_ranges {
                    if !r.get(3).is_some_and(|n| removed.contains(n)) {
                        w.rec(0x0A, r, lo)?;
                    }
                }
                for c in &new_charts {
                    crate::chart_write::range_records(c, &mut w)?;
                }
                names_done = true;
            }
            if !cells_done
                && (i == plan.cells.1
                    || (is_cell_record(&piece) && !matches!(op, 0x09 | 0x0A | 0x1F)))
            {
                cells_123(wb, &mut w)?;
                cells_done = true;
            }
            if is_cell_record(&piece) {
                i += 1;
                continue;
            }
        }
        if Some(i) == plan.range_close {
            let inner = |sheet: u8| {
                sheets_out
                    .get(sheet as usize)
                    .map_or(0, |s: &SheetOut| s.inner_21a)
            };
            let version = range_version(&sheets_out);
            for c in &new_charts {
                crate::chart_write::range_objects(c, &inner, version.as_deref(), &mut w)?;
            }
            for (id, t) in print.iter().flat_map(|p| &p.new_objects) {
                let at = crate::workbook::parse_range_text(t).map_or(lo, |(a, _)| a);
                let owner = inner(at.sheet);
                crate::chart_write::range_object(*id, t, owner, version.as_deref(), at, &mut w)?;
            }
        }
        if i == plan.sheets[0].0 {
            let (first, last) = (plan.sheets[0].0, plan.sheets[plan.sheets.len() - 1].1);
            // Pieces of sheets that are gone end up here, empty.
            for p in &pieces[first..=last] {
                moved.insert(p.at, w.bytes.len());
            }
            sheet_ids = sheet_objects_123(
                wb,
                &sheets_out,
                (&new_charts, &added),
                &mut next_id,
                &mut w,
                (&mut moved, &mut copied),
            )?;
            i = last + 1;
            continue;
        }
        // The style table: the workbook's, when it has one.
        match op {
            0x10E => {
                w.rec(op, payload, lo)?;
                in_styles = true;
                if !wb.style_records.is_empty() {
                    for r in &wb.style_records {
                        w.rec(0x1B, r, lo)?;
                    }
                }
                i += 1;
                continue;
            }
            0x2AF6 => in_styles = false,
            0x1B if in_styles && !wb.style_records.is_empty() => {
                i += 1;
                continue;
            }
            _ => {}
        }
        // Formatting layers: marker, header, 0x804 tree, marker.
        if matches!(op, 0x282 | 0x283 | 0x284 | 0x293..=0x296) {
            if layer == Some(op) {
                layer = None;
                skip_tree = false;
            } else {
                layer = Some(op);
            }
            w.rec(op, payload, lo)?;
            i += 1;
            continue;
        }
        if skip_tree {
            i += 1;
            continue;
        }
        if let Some(l) = layer {
            if matches!(op, 0x299 | 0x29A) {
                // A layer made in Lotus 456 (no header or tree of its
                // own) takes the source's.
                match wb.layers.get(&l).and_then(|x| x.header.as_ref()) {
                    Some((hop, hp)) => w.rec(*hop, hp, lo)?,
                    None => w.rec(op, payload, lo)?,
                }
                i += 1;
                continue;
            }
            if op == 0x804 {
                let tree = wb
                    .layers
                    .get(&l)
                    .filter(|x| !x.tree.is_empty())
                    .map_or(payload, |x| x.tree.as_slice());
                w.rec(op, tree, lo)?;
                let body_end = view[i + 1..]
                    .iter()
                    .position(|(o, _)| *o == l)
                    .map_or(view.len(), |k| i + 1 + k);
                let body = &view[i + 1..body_end];
                let totals = level_totals(body);
                let values = layer_values_123(wb, l);
                w.short_counts = body.iter().any(|(o, p)| *o == 0x800 && p.len() == 2);
                write_tree(&totals, &values, &mut w)?;
                w.short_counts = false;
                skip_tree = true;
                i += 1;
                continue;
            }
        }
        // The script directory: deleted objects leave it, copies of
        // objects in it join it after the last entry.
        if op == 0x301 {
            if !(payload.len() == 8 && gone.contains(&object_id(&payload[4..]))) {
                copied.insert(piece.at);
                w.bytes.extend_from_slice(piece.raw);
            }
            if !pieces.get(i + 1).is_some_and(|n| n.op == 0x301) {
                for id in &joining {
                    let mut p = 0x20u32.to_le_bytes().to_vec();
                    p.extend(id.to_le_bytes());
                    w.rec(0x301, &p, lo)?;
                }
            }
            i += 1;
            continue;
        }
        if i == plan.sheet_list {
            // u16 count, the sheets' object ids, then the rest as is.
            let n = plan.sheets.len();
            let mut p = (sheet_ids.len() as u16).to_le_bytes().to_vec();
            for id in &sheet_ids {
                p.extend_from_slice(&id.to_le_bytes());
            }
            p.extend_from_slice(&payload[2 + 4 * n..]);
            w.rec(op, &p, lo)?;
        } else if op == 0x00 {
            let mut bof = payload.to_vec();
            if !empty {
                bof[4..8].copy_from_slice(&addr4(lo));
                bof[8..12].copy_from_slice(&addr4(hi));
                // 4 in the blank workbook, 2 in every sample with data.
                bof[12] = 2;
            }
            w.rec(op, &bof, lo)?;
        } else if let Some(p) = range_text_123(wb, &piece) {
            w.rec(op, &p, lo)?;
        } else {
            copied.insert(piece.at);
            w.bytes.extend_from_slice(piece.raw);
            if op == 0x10C
                && pieces
                    .get(i + 1)
                    .is_some_and(|n| n.op == 0x104 && n.payload == [0, 2, 0x16, 1])
            {
                charts_at = Some(w.bytes.len());
            }
        }
        i += 1;
    }
    moved.insert(records_end, w.bytes.len());
    // Where a piece of the old records ended (a chart was saved there):
    // a piece's start, or a point inside a piece copied as is.
    let place = |x: usize| {
        if let Some(&n) = moved.get(&x) {
            return Some(n);
        }
        let (&start, &n) = moved.range(..x).next_back()?;
        copied.contains(&start).then_some(n + (x - start))
    };
    // 1-2-3 numbers objects in the order they first appear and fills its
    // table that way; a file whose ids jump ahead (an added sheet, chart or
    // drawn object) or leave a gap (a deleted one) crashes it. Renumbering
    // leaves a file that had them in order as it was. A file edited in
    // 1-2-3 can have them out of order (scripts.123 does); when it used
    // every id from 1 up, it does again, with as few ids moved as can be.
    // (Files with gaps in their ids open in 1-2-3 too: they are left so.)
    if numbered_in_order(pieces) {
        renumber_objects(&mut w.bytes);
    } else if !new_charts.is_empty() {
        return Err(WriteError::CannotAddCharts);
    } else if ids_dense(pieces) {
        fill_object_gaps(&mut w.bytes);
    }
    let changes = crate::container::Changes {
        add: new_charts
            .iter()
            .map(|c| crate::container::NewStream {
                name: format!("Chart {}", c.number),
                class: "WCHChart".into(),
                bytes: crate::chart_write::stream(c.spec),
            })
            .collect(),
        remove: wb.removed_charts.clone(),
        insert_at: charts_at,
    };
    Ok(layout.rebuild(&w.bytes, place, &changes))
}

/// What saving changes in the print settings (crate::print): records by
/// their index in the source (the 0x0400, its 0x0401s and the 0x643 texts
/// of the range objects it uses), and range objects to add (id, range).
type Records = Vec<(u16, Vec<u8>)>;

struct PrintPlan {
    records: BTreeMap<usize, Vec<u8>>,
    new_objects: Vec<(u32, String)>,
    /// For a file without print settings: their object, and the record
    /// it goes before.
    insert: Option<(usize, Records)>,
}

/// None when the print settings are as the source has them (or it has
/// none). A range changed goes into the range object the setting had,
/// or a new one; a range taken away leaves its object unused.
fn print_plan(wb: &Workbook, view: &[(u16, &[u8])], next_id: &mut u32) -> Option<PrintPlan> {
    use crate::print::{self, what};
    let now = &wb.print;
    // A file without print settings (1-2-3's blank workbook): 1-2-3 puts
    // them after object `00 02 3e 01`, before the 0x107 ahead of 0x10C.
    let existing = print::current(view);
    let was = match existing {
        Some(_) => print::read(view)?,
        None => print::PrintSetup::default(),
    };
    if was == *now {
        return None;
    }
    let insert_at = match existing {
        Some(_) => None,
        None => Some((1..view.len().saturating_sub(1)).find(|&k| {
            view[k - 1] == (0x105, &[0, 2, 0x3e, 1][..])
                && view[k].0 == 0x107
                && view[k + 1].0 == 0x10C
        })?),
    };
    let current = match existing {
        Some((at, _)) => view[at].1.to_vec(),
        None => print::new_current(),
    };
    let (at, texts) = existing.unwrap_or((usize::MAX, Vec::new()));
    let old = print::slots(&current);
    let objects = print::range_objects(view);
    let mut records = BTreeMap::new();
    let mut new_objects = Vec::new();
    let mut place = |id: u32, before: &Option<String>, after: &Option<String>| -> u32 {
        if before == after {
            return id;
        }
        let Some(t) = after else { return 0 };
        if let Some(&(_, k)) = objects.iter().find(|(v, _)| id != 0 && *v == id) {
            let mut p = encode_lmbcs(t);
            p.push(0);
            records.insert(k, p);
            return id;
        }
        let id = *next_id;
        *next_id += 1;
        new_objects.push((id, t.clone()));
        id
    };
    let mut ids = old;
    ids[1] = place(old[1], &was.range, &now.range);
    ids[2] = if old[2] == old[1] || ids[1] == 0 {
        ids[1]
    } else {
        old[2]
    };
    ids[3] = place(old[3], &was.column_titles, &now.column_titles);
    ids[4] = place(old[4], &was.row_titles, &now.row_titles);
    // What is printed: the selection is the print range (1-2-3 sets it to
    // its current selection, an object Lotus 456 does not know).
    if now.what == what::SELECTION && now.range.is_some() {
        ids[0] = ids[1];
    } else if now.what == what::NONE {
        ids[0] = 0;
    }
    let record = print::encode(&current, now, ids);
    let insert = match insert_at {
        Some(k) => {
            let texts = (0..6)
                .map(|i| print::encode_text(i, &now.texts[i]))
                .collect();
            let ids = [*next_id, *next_id + 1];
            *next_id += 2;
            Some((k, print::object(ids, record, texts)))
        }
        None => {
            records.insert(at, record);
            for (i, &k) in texts.iter().enumerate().take(6) {
                if now.texts[i] != was.texts[i] {
                    records.insert(k, print::encode_text(i, &now.texts[i]));
                }
            }
            None
        }
    };
    Some(PrintPlan {
        records,
        new_objects,
        insert,
    })
}

/// The object ids in a record (definitions and references), with their
/// offsets in its payload: records 0x100 (the definition), 0x103, 0x10B,
/// 0x205, 0x285 and 0x200 (at 0), 0x481 (at 8), 0x281 (at 28), 0x202
/// (its list), 0x39A (18 and 4 bytes from its end) and an 8-byte 0x301
/// (at 4). 0 is no object.
fn id_fields(op: u16, p: &[u8]) -> Vec<usize> {
    let n = p.len();
    let at: Vec<usize> = match op {
        0x100 | 0x103 | 0x10B | 0x205 | 0x285 | 0x200 => vec![0],
        0x481 => vec![8],
        0x281 => vec![28],
        // The print settings' objects (crate::print).
        0x400 if n >= 62 => (0..5).map(|i| 42 + 4 * i).collect(),
        // The script directory's entries: kind, then the object.
        0x301 if n == 8 => vec![4],
        0x39A if n >= 18 => vec![n - 18, n - 4],
        0x202 if n >= 2 => {
            let k = u16::from_le_bytes([p[0], p[1]]) as usize;
            (0..k).map(|i| 2 + 4 * i).collect()
        }
        _ => vec![],
    };
    at.into_iter()
        .filter(|&i| i + 4 <= n && p[i..i + 4] != [0, 0, 0, 0])
        .collect()
}

/// Whether the objects are numbered 1, 2, 3... in the order their ids
/// first appear (as 1-2-3 numbers them), as far as the known id fields
/// show. A file with ids in records Lotus 456 does not know fails this.
fn numbered_in_order(pieces: &[Piece]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    for p in pieces {
        for at in id_fields(p.op, p.payload) {
            let v = object_id(&p.payload[at..]);
            if !seen.contains(&v) {
                if v as usize != seen.len() + 1 {
                    return false;
                }
                seen.insert(v);
            }
        }
    }
    true
}

/// Number the objects 1, 2, 3... in the order their ids first appear.
fn renumber_objects(records: &mut [u8]) {
    let mut spans = Vec::new();
    let mut i = 0;
    while i + 4 <= records.len() {
        let op = u16::from_le_bytes([records[i], records[i + 1]]);
        let len = u16::from_le_bytes([records[i + 2], records[i + 3]]) as usize;
        spans.push((op, i + 4, len));
        i += 4 + len;
        if op == 0x01 {
            break;
        }
    }
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for &(op, at, len) in &spans {
        for f in id_fields(op, &records[at..at + len]) {
            let v = object_id(&records[at + f..]);
            let n = map.len() as u32 + 1;
            map.entry(v).or_insert(n);
        }
    }
    for &(op, at, len) in &spans {
        for f in id_fields(op, &records[at..at + len]) {
            let v = object_id(&records[at + f..]);
            records[at + f..at + f + 4].copy_from_slice(&map[&v].to_le_bytes());
        }
    }
}

/// Whether the objects' ids are 1 to the number of objects.
fn ids_dense(pieces: &[Piece]) -> bool {
    let ids: std::collections::BTreeSet<u32> = pieces
        .iter()
        .flat_map(|p| {
            id_fields(p.op, p.payload)
                .into_iter()
                .map(|f| object_id(&p.payload[f..]))
        })
        .collect();
    ids.last().map_or(true, |&m| m as usize == ids.len())
}

/// Make the object ids 1 to the number of objects again: the ids past
/// that number take the unused ones below it, in order; the others stay.
fn fill_object_gaps(records: &mut [u8]) {
    let mut spans = Vec::new();
    let mut i = 0;
    while i + 4 <= records.len() {
        let op = u16::from_le_bytes([records[i], records[i + 1]]);
        let len = u16::from_le_bytes([records[i + 2], records[i + 3]]) as usize;
        spans.push((op, i + 4, len));
        i += 4 + len;
        if op == 0x01 {
            break;
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    for &(op, at, len) in &spans {
        for f in id_fields(op, &records[at..at + len]) {
            ids.insert(object_id(&records[at + f..]));
        }
    }
    let n = ids.len() as u32;
    let gaps = (1..=n).filter(|v| !ids.contains(v));
    let map: BTreeMap<u32, u32> = ids.range(n + 1..).copied().zip(gaps).collect();
    if map.is_empty() {
        return;
    }
    for &(op, at, len) in &spans {
        for f in id_fields(op, &records[at..at + len]) {
            if let Some(v) = map.get(&object_id(&records[at + f..])) {
                records[at + f..at + f + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

fn pieces_of_blank() -> Vec<Piece<'static>> {
    pieces(crate::skeleton_123::SHELLNEW).expect("the blank workbook")
}

/// Records whose payload starts with an object id: 0x100 defines one, the
/// others refer to one.
const OBJECT_ID_RECORDS: [u16; 5] = [0x100, 0x103, 0x10B, 0x205, 0x285];

fn object_id(p: &[u8]) -> u32 {
    u32::from_le_bytes(p[..4].try_into().unwrap())
}

/// A sheet object to write: the source's own for a sheet that came from
/// it (charts and all), a copy of the blank workbook's for one added since
/// (with fresh object ids; references to objects outside the sheet object
/// keep theirs).
struct SheetOut<'a> {
    group: &'a [Piece<'a>],
    /// The source sheet it is.
    origin: Option<usize>,
    /// The sheet number its records hold.
    from: usize,
    /// Object ids given new values.
    map: Vec<(u32, u32)>,
    /// Its inner objects' ids (`00 02 1a 01`, `00 04 1a 01`).
    inner_21a: u32,
    inner_41a: u32,
}

impl SheetOut<'_> {
    fn remap(&self, v: u32) -> u32 {
        self.map
            .iter()
            .find(|(a, _)| *a == v)
            .map_or(v, |(_, b)| *b)
    }

    /// The id of the object opened by the first `0x104 tag` in it.
    fn id_of(&self, tag: [u8; 4]) -> Option<u32> {
        let k = self
            .group
            .iter()
            .position(|p| p.op == 0x104 && p.payload == tag)?;
        let p = self.group.get(k + 1).filter(|p| p.op == 0x100)?;
        Some(self.remap(object_id(p.payload)))
    }
}

fn plan_sheets<'a>(
    wb: &Workbook,
    source: &'a [Piece<'a>],
    plan: &Plan,
    origins: &[Option<usize>],
    blank: &'a [Piece<'a>],
    next: &mut u32,
) -> Vec<SheetOut<'a>> {
    let blank_plan = Plan::of(blank).expect("the blank workbook's plan");
    let (b0, b1) = blank_plan.sheets[0];
    let template = &blank[b0..=b1];
    let defined: Vec<u32> = template
        .iter()
        .filter(|p| p.op == 0x100)
        .map(|p| object_id(p.payload))
        .collect();
    // The template's references to objects outside it (shared by all the
    // sheets) are to the blank workbook's; in this file they are what its
    // first sheet refers to, in the same records in the same order. (A
    // file edited in 1-2-3 can have other ids for them: scripts.123's
    // sheets refer to 28 and 29, not 6 and 7, and 6 and 7 are other
    // objects; pointing at those crashes 1-2-3.)
    let shared: Vec<(u32, u32)> = match plan.sheets.first() {
        Some(&(a, b)) => outside_refs(template)
            .into_iter()
            .zip(outside_refs(&source[a..=b]))
            .take_while(|(t, f)| t.0 == f.0)
            .map(|(t, f)| (t.1, f.1))
            .collect(),
        None => Vec::new(),
    };
    let mut used = vec![false; plan.sheets.len()];
    let mut out = Vec::new();
    for s in 0..wb.sheets.len().max(1) {
        let origin = origins
            .get(s)
            .copied()
            .flatten()
            .filter(|&k| k < used.len() && !used[k]);
        let mut sheet = match origin {
            Some(k) => {
                used[k] = true;
                let (a, b) = plan.sheets[k];
                SheetOut {
                    group: &source[a..=b],
                    origin,
                    from: k,
                    map: Vec::new(),
                    inner_21a: 0,
                    inner_41a: 0,
                }
            }
            None => SheetOut {
                group: template,
                origin: None,
                from: 0,
                map: defined
                    .iter()
                    .map(|&d| {
                        *next += 1;
                        (d, *next - 1)
                    })
                    .chain(shared.iter().copied())
                    .collect(),
                inner_21a: 0,
                inner_41a: 0,
            },
        };
        sheet.inner_21a = sheet.id_of([0, 2, 0x1a, 1]).unwrap_or(0);
        sheet.inner_41a = sheet.id_of([0, 4, 0x1a, 1]).unwrap_or(0);
        out.push(sheet);
    }
    out
}

/// The version of range objects (record 0x642) this file's sheets have:
/// 3 in the blank workbook and most files, 4 in scripts.123. An added
/// sheet's, and a new chart's, must be the file's own: 1-2-3 crashes
/// opening a file with both (1-2-3's own sheet added to scripts.123 has
/// 4, probe sheets/byhand).
fn range_version(sheets: &[SheetOut]) -> Option<Vec<u8>> {
    sheets
        .iter()
        .filter(|s| s.origin.is_some())
        .flat_map(|s| s.group.iter())
        .find(|p| p.op == 0x642 && p.payload.len() == 4)
        .map(|p| p.payload.to_vec())
}

/// The references in `group` to objects it does not define, in order:
/// (record, id).
fn outside_refs(group: &[Piece]) -> Vec<(u16, u32)> {
    let defined: std::collections::BTreeSet<u32> = group
        .iter()
        .filter(|p| p.op == 0x100 && p.payload.len() >= 4)
        .map(|p| object_id(p.payload))
        .collect();
    group
        .iter()
        .filter(|p| p.op != 0x100 && OBJECT_ID_RECORDS.contains(&p.op) && p.payload.len() >= 4)
        .map(|p| (p.op, object_id(p.payload)))
        .filter(|(_, v)| *v != 0 && !defined.contains(v))
        .collect()
}

/// The sheet objects, each with its sheet's tab name (record 0x0204) and
/// number (record 0x0640), less deleted charts and with the sheet's new
/// charts. Returns the id of each sheet's main object (after the 0x104
/// `00 0a 16 01`), which record 0x0202 lists.
fn sheet_objects_123(
    wb: &Workbook,
    sheets: &[SheetOut],
    (new_charts, added_drawn): (&[crate::chart_write::NewChart], &AddedDrawn),
    next: &mut u32,
    w: &mut Out,
    (moved, copied): (
        &mut BTreeMap<usize, usize>,
        &mut std::collections::BTreeSet<usize>,
    ),
) -> Result<Vec<u32>, WriteError> {
    let mut mains = Vec::new();
    let range_version = range_version(sheets);
    for (s, sheet) in sheets.iter().enumerate() {
        let group = sheet.group;
        let name = wb.sheets.get(s).map_or_else(
            || crate::address::letters(s as u8),
            |sh| sh.display_name(s as u8),
        );
        let at = Address::new(s as u8, 0, 0);
        let mine: Vec<&crate::chart_write::NewChart> = new_charts
            .iter()
            .filter(|c| c.spec.sheet as usize == s)
            .collect();
        // Deleted charts: their chart objects and frames.
        let mut skip = vec![false; group.len()];
        for q in 0..group.len() {
            if !(group[q].op == 0x104 && group[q].payload == [0, 0x12, 0x22, 1]) {
                continue;
            }
            let Some(end) = (q + 1..group.len())
                .find(|&k| group[k].op == 0x105 && group[k].payload == [0, 0x12, 0x22, 1])
            else {
                continue;
            };
            let named = group[q..end].iter().find(|p| p.op == 0x500).and_then(|p| {
                let n = u16::from_le_bytes(p.payload.get(4..6)?.try_into().ok()?) as usize;
                Some(String::from_utf8_lossy(p.payload.get(6..6 + n)?).into_owned())
            });
            if named.is_some_and(|n| wb.removed_charts.contains(&n)) {
                let last = if group.get(end + 1).is_some_and(|p| p.op == 0x39A) {
                    end + 1
                } else {
                    end
                };
                skip[q..=last].iter_mut().for_each(|x| *x = true);
            }
        }
        // Where new charts go: into the sheet's chart container, or a new
        // container before the sheet's inner object closes.
        let container = group
            .iter()
            .position(|p| p.op == 0x104 && p.payload == [0, 2, 0x22, 1]);
        let mut insert_at = None;
        let mut container_ids = [0u32; 2];
        if let Some(cq) = container {
            container_ids = [
                sheet.id_of([0, 2, 0x22, 1]).unwrap_or(0),
                sheet.id_of([0, 6, 0x22, 1]).unwrap_or(0),
            ];
            insert_at = (cq..group.len())
                .find(|&k| group[k].op == 0x385)
                .and_then(|r| (r..group.len()).find(|&k| group[k].op == 0x106))
                .and_then(|g| matching_close(group, g));
        }
        // Drawn objects (buttons, pictures...): the file's as they are now
        // (or gone), and the ones added since, which go after the others.
        let mut redrawn: BTreeMap<usize, Vec<(u16, Vec<u8>)>> = BTreeMap::new();
        if sheet.origin.is_some() {
            for q in 0..group.len() {
                if skip[q] || !wb.original.drawn.contains(&group[q].at) {
                    continue;
                }
                let Some(end) = drawn_end(group, q) else {
                    continue;
                };
                let now = wb.drawn.iter().find(|d| d.origin == Some(group[q].at));
                let records = now.map(|d| d.records_now());
                let same = records.as_ref().is_some_and(|r| {
                    r.len() == end - q
                        && r.iter()
                            .zip(&group[q..end])
                            .all(|((op, p), g)| *op == g.op && p.as_slice() == g.payload)
                });
                if !same {
                    skip[q..end].iter_mut().for_each(|x| *x = true);
                    if let Some(r) = records {
                        redrawn.insert(q, r);
                    }
                }
            }
        }
        let added: Vec<&crate::scripts::DrawnObject> = wb
            .drawn
            .iter()
            .filter(|d| d.origin.is_none() && d.sheet as usize == s)
            .collect();
        let new_container_at = (container.is_none() && (!mine.is_empty() || !added.is_empty()))
            .then(|| {
                group
                    .iter()
                    .rposition(|p| p.op == 0x105 && p.payload == [0, 2, 0x1a, 1])
            })
            .flatten();
        let new_container_ids = [*next, *next + 1];
        if new_container_at.is_some() {
            *next += 2;
            container_ids = new_container_ids;
        }
        let added: Vec<Vec<(u16, Vec<u8>)>> = added
            .iter()
            .filter_map(|d| added_drawn.get(&d.key))
            .map(|r| {
                let mut r = r.clone();
                for (op, p) in &mut r {
                    if *op == 0x10B && p.len() >= 4 && object_id(p) == 0 {
                        p[..4].copy_from_slice(&container_ids[0].to_le_bytes());
                    }
                }
                r
            })
            .collect();
        let mut after_main = false;
        for (gi, piece) in group.iter().enumerate() {
            let (op, payload) = (piece.op, piece.payload);
            if sheet.origin.is_some() {
                moved.insert(piece.at, w.bytes.len());
            }
            if let Some(r) = redrawn.get(&gi) {
                for (op, p) in r {
                    let mut p = p.clone();
                    if OBJECT_ID_RECORDS.contains(op) && p.len() >= 4 {
                        let v = sheet.remap(object_id(&p));
                        p[..4].copy_from_slice(&v.to_le_bytes());
                    }
                    w.rec(*op, &p, at)?;
                }
            }
            if skip[gi] {
                continue;
            }
            if Some(gi) == insert_at {
                for c in &mine {
                    crate::chart_write::chart_object(c, container_ids, w)?;
                }
                for r in &added {
                    for (op, p) in r {
                        w.rec(*op, p, at)?;
                    }
                }
            }
            if Some(gi) == new_container_at {
                crate::chart_write::container(
                    &mine,
                    &added,
                    new_container_ids,
                    sheet.inner_41a,
                    w,
                )?;
            }
            let mut p = match sheet.origin {
                Some(_) => range_text_123(wb, piece).unwrap_or_else(|| payload.to_vec()),
                None => payload.to_vec(),
            };
            if OBJECT_ID_RECORDS.contains(&op) && p.len() >= 4 {
                let v = sheet.remap(object_id(&p));
                p[..4].copy_from_slice(&v.to_le_bytes());
                if op == 0x100 && after_main {
                    mains.push(v);
                }
            }
            after_main = op == 0x104 && payload == [0, 0x0a, 0x16, 1];
            match op {
                0x204 if p.len() >= 10 => {
                    // Object tag (8 bytes), u16 length with NUL, name, 4 bytes.
                    let old = u16::from_le_bytes([p[8], p[9]]) as usize;
                    let mut n = encode_lmbcs(&name);
                    n.push(0);
                    if let Some(tail) = payload.get(10 + old..) {
                        p = payload[..8].to_vec();
                        p.extend_from_slice(&(n.len() as u16).to_le_bytes());
                        p.extend(n);
                        p.extend_from_slice(tail);
                    }
                }
                0x642 if sheet.origin.is_none() => {
                    if let Some(v) = &range_version {
                        p.clone_from(v);
                    }
                }
                0x640 if p.len() >= 12 => {
                    // The sheet's number, at offsets 4 and 10.
                    for o in [4, 10] {
                        if u16::from_le_bytes([p[o], p[o + 1]]) as usize == sheet.from {
                            p[o..o + 2].copy_from_slice(&(s as u16).to_le_bytes());
                        }
                    }
                }
                // The sheet has charts (or other drawn objects).
                0x280 if p.len() >= 8 && (!mine.is_empty() || !added.is_empty()) => {
                    p[4..8].copy_from_slice(&1u32.to_le_bytes());
                }
                // The sheet's settings name its chart container's inner
                // object (bytes 28-31).
                0x281 if p.len() >= 32 && new_container_at.is_some() => {
                    p[28..32].copy_from_slice(&new_container_ids[1].to_le_bytes());
                }
                _ => {}
            }
            if sheet.origin.is_some() && p == payload {
                copied.insert(piece.at);
            }
            w.rec(op, &p, at)?;
        }
    }
    Ok(mains)
}

fn names_123(wb: &Workbook, w: &mut Out) -> Result<(), WriteError> {
    for n in &wb.names {
        let mut p = vec![0u8, 0];
        let mut name = encode_lmbcs(&n.name);
        name.resize(16, 0);
        name[15] = 0;
        p.extend_from_slice(&name);
        p.extend_from_slice(&addr4(n.start));
        p.extend_from_slice(&addr4(n.end));
        w.rec(0x09, &p, n.start)?;
    }
    Ok(())
}

fn cells_123(wb: &Workbook, w: &mut Out) -> Result<(), WriteError> {
    for (s, sheet) in wb.sheets.iter().enumerate() {
        if let Some(name) = &sheet.name {
            let mut p = 14000u16.to_le_bytes().to_vec();
            p.extend_from_slice(&(s as u16).to_le_bytes());
            p.extend(encode_lmbcs(name));
            p.push(0);
            w.rec(0x23, &p, Address::new(s as u8, 0, 0))?;
        }
    }
    for (s, sheet) in wb.sheets.iter().enumerate() {
        for (&(row, col), cell) in &sheet.cells {
            let at = Address::new(s as u8, col, row);
            let mut p = addr4(at).to_vec();
            match cell {
                Cell::Number(n) => match crate::number::f64_to_snum32(*n) {
                    Some(packed) => {
                        p.extend_from_slice(&packed.to_le_bytes());
                        w.rec(0x25, &p, at)?;
                    }
                    None => {
                        p.extend_from_slice(&n.to_le_bytes());
                        w.rec(0x27, &p, at)?;
                    }
                },
                Cell::Label { prefix, text } => {
                    p.extend(label_bytes(*prefix, text, false));
                    w.rec(0x16, &p, at)?;
                }
                Cell::Error | Cell::NotAvailable => {
                    let name = if matches!(cell, Cell::Error) {
                        "ERR"
                    } else {
                        "NA"
                    };
                    let e = Expr::Function {
                        name: name.into(),
                        args: vec![],
                    };
                    p.extend_from_slice(&0f64.to_le_bytes());
                    p.extend(
                        encode(&e, FormulaDialect::R97, at)
                            .map_err(|source| WriteError::Formula { at, source })?,
                    );
                    w.rec(0x28, &p, at)?;
                }
                Cell::Formula {
                    cached,
                    cached_text,
                    ..
                } => {
                    let e = formula_expr(cell, at)?.expect("a formula");
                    p.extend_from_slice(&cached.unwrap_or(0.0).to_le_bytes());
                    p.extend(
                        encode(e, FormulaDialect::R97, at)
                            .map_err(|source| WriteError::Formula { at, source })?,
                    );
                    w.rec(0x28, &p, at)?;
                    if let Some(t) = cached_text {
                        let mut tp = addr4(at).to_vec();
                        tp.extend(encode_lmbcs(t));
                        tp.push(0);
                        w.rec(0x1A, &tp, at)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Each level's full count in a tree body (256 sheets, 256 or 257
/// columns, 65,536 or 65,537 rows): the counts (0x800) of any one group
/// at a depth add up to the whole level, so the first group's are used.
fn level_totals(body: &[(u16, &[u8])]) -> Vec<u32> {
    let mut totals: Vec<Option<u32>> = Vec::new();
    let mut open: Vec<u32> = Vec::new();
    for (op, p) in body {
        match op {
            0x106 => open.push(0),
            0x107 => {
                let depth = open.len();
                if let Some(sum) = open.pop() {
                    if totals.len() < depth {
                        totals.resize(depth, None);
                    }
                    totals[depth - 1].get_or_insert(sum);
                }
            }
            0x800 => {
                if let (Some(sum), Some(n)) = (open.last_mut(), count_value(p)) {
                    *sum += n;
                }
            }
            _ => {}
        }
    }
    totals.into_iter().map_while(|t| t).collect()
}

/// A layer's leaf values by sheet. Number formats (0x293), styles (0x284)
/// and column widths (0x295) come from the workbook's own model, so edits
/// show; the other layers as read.
fn layer_values_123(
    wb: &Workbook,
    layer: u16,
) -> std::collections::BTreeMap<u8, crate::Ranges<Vec<u8>>> {
    let mut out = std::collections::BTreeMap::new();
    match layer {
        0x293 | 0x284 | 0x295 => {
            for (s, sheet) in wb.sheets.iter().enumerate() {
                let mut r = crate::Ranges::default();
                match layer {
                    0x293 => {
                        for (c, f, l, fmt) in sheet.formats.runs() {
                            if *fmt == NumberFormat::DEFAULT {
                                continue;
                            }
                            let ext = if fmt.extended != 0 {
                                fmt.extended | 0x8000
                            } else {
                                0
                            };
                            let mut v = vec![fmt.code, fmt.flags];
                            v.extend_from_slice(&ext.to_le_bytes());
                            r.assign(c, f, l, Some(v));
                        }
                    }
                    0x284 => {
                        for (c, f, l, id) in sheet.styles.runs() {
                            r.assign(c, f, l, Some(id.to_le_bytes().to_vec()));
                        }
                    }
                    _ => {
                        let mut cols: std::collections::BTreeMap<u8, u32> = sheet
                            .col_widths
                            .iter()
                            .map(|(&c, &w)| (c, w as u32 * 120))
                            .collect();
                        cols.extend(sheet.col_widths_twips.iter().map(|(&c, &t)| (c, t)));
                        for (c, twips) in cols {
                            let mut v = vec![0, 0, 1, 0];
                            v.extend_from_slice(&twips.to_le_bytes());
                            v.extend_from_slice(&[0; 4]);
                            r.assign(0, c as u16, c as u16, Some(v));
                        }
                    }
                }
                if !r.is_empty() {
                    out.insert(s as u8, r);
                }
            }
        }
        _ => {
            if let Some(l) = wb.layers.get(&layer) {
                out = l.values.clone();
            }
        }
    }
    out
}

fn count(n: u32, w: &mut Out) -> Result<(), WriteError> {
    match w.short_counts {
        true => w.rec(0x800, &(n as u16).to_le_bytes(), Address::default()),
        false => w.rec(0x800, &n.to_le_bytes(), Address::default()),
    }
}

/// A count record's value: a u32, or a u16 in files from 1-2-3 97 (whose
/// sheets have 8,192 rows).
fn count_value(p: &[u8]) -> Option<u32> {
    match p.len() {
        2 => Some(u16::from_le_bytes([p[0], p[1]]) as u32),
        4 => Some(u32::from_le_bytes(p.try_into().unwrap())),
        _ => None,
    }
}

/// A level with nothing in it, and the empty levels under it.
fn empty_levels(totals: &[u32], w: &mut Out) -> Result<(), WriteError> {
    let a = Address::default();
    w.rec(0x106, &[], a)?;
    count(totals[0], w)?;
    if totals.len() > 1 {
        empty_levels(&totals[1..], w)?;
    }
    w.rec(0x107, &[], a)
}

/// Leaf runs: gaps as bare counts, values as a count and 0x801.
fn leaf_runs<'a>(
    runs: impl Iterator<Item = (u32, u32, &'a Vec<u8>)>,
    total: u32,
    w: &mut Out,
) -> Result<(), WriteError> {
    let mut pos = 0u32;
    for (f, l, v) in runs {
        if f >= total {
            break;
        }
        if f > pos {
            count(f - pos, w)?;
        }
        let l = l.min(total - 1);
        count(l - f + 1, w)?;
        w.rec(0x801, v, Address::default())?;
        pos = l + 1;
    }
    if pos < total {
        count(total - pos, w)?;
    }
    Ok(())
}

/// A layer tree body: sheets, then (for deeper trees) columns or rows,
/// then rows, with runs of identical neighbours merged into one count.
fn write_tree(
    totals: &[u32],
    values: &std::collections::BTreeMap<u8, crate::Ranges<Vec<u8>>>,
    w: &mut Out,
) -> Result<(), WriteError> {
    let a = Address::default();
    w.rec(0x106, &[], a)?;
    if totals.len() == 1 {
        let runs = values
            .iter()
            .filter_map(|(&s, r)| r.get(0, 0).map(|v| (s as u32, s as u32, v)));
        leaf_runs(runs, totals[0], w)?;
        return w.rec(0x107, &[], a);
    }
    let mut s = 0u32;
    while s < totals[0] {
        match values.get(&(s as u8)).filter(|r| !r.is_empty() && s < 256) {
            Some(r) => {
                count(1, w)?;
                w.rec(0x106, &[], a)?;
                if totals.len() == 2 {
                    leaf_runs(
                        r.column_runs(0).map(|(f, l, v)| (f as u32, l as u32, v)),
                        totals[1],
                        w,
                    )?;
                } else {
                    let mut c = 0u32;
                    while c < totals[1] {
                        let runs = |c: u32| -> Vec<(u16, u16, &Vec<u8>)> {
                            if c > 255 {
                                Vec::new()
                            } else {
                                r.column_runs(c as u8).collect()
                            }
                        };
                        let mine = runs(c);
                        let mut n = 1;
                        while c + n < totals[1] && runs(c + n) == mine {
                            n += 1;
                        }
                        count(n, w)?;
                        if mine.is_empty() {
                            empty_levels(&totals[2..], w)?;
                        } else {
                            w.rec(0x106, &[], a)?;
                            leaf_runs(
                                mine.into_iter().map(|(f, l, v)| (f as u32, l as u32, v)),
                                totals[2],
                                w,
                            )?;
                            w.rec(0x107, &[], a)?;
                        }
                        c += n;
                    }
                }
                w.rec(0x107, &[], a)?;
                s += 1;
            }
            None => {
                let mut n = 1;
                while s + n < totals[0]
                    && values
                        .get(&((s + n) as u8))
                        .map_or(true, |r| r.is_empty() || s + n > 255)
                {
                    n += 1;
                }
                count(n, w)?;
                empty_levels(&totals[1..], w)?;
                s += n;
            }
        }
    }
    w.rec(0x107, &[], a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;
    use crate::{read, Block};

    fn a(s: &str) -> Address {
        s.parse().unwrap()
    }

    fn sample() -> Workbook {
        let mut wb = Workbook::default();
        wb.set(a("A:A1"), Cell::Number(1234.5));
        wb.set(a("A:A2"), Cell::Number(7.0));
        wb.set(
            a("A:B1"),
            Cell::Label {
                prefix: LabelPrefix::Right,
                text: "Café".into(),
            },
        );
        let f = parse("@SUM(A1..A2)*RATE", a("A:C1")).unwrap();
        wb.set(
            a("A:C1"),
            Cell::Formula {
                expr: Ok(f),
                cached: Some(2482.5),
                cached_text: None,
                raw: vec![],
            },
        );
        wb.set(a("A:D1"), Cell::Error);
        wb.set_name("RATE", Block::cell(a("A:A2")));
        wb.set_format(a("A:A1"), NumberFormat::from_code(0x22));
        wb.sheet_mut(0).col_widths.insert(1, 14);
        wb
    }

    fn check(wb: &Workbook, back: &Workbook, sheets: bool) {
        assert_eq!(back.get(a("A:A1")), Some(&Cell::Number(1234.5)));
        assert_eq!(back.get(a("A:B1")), wb.get(a("A:B1")));
        assert_eq!(back.format_at(a("A:A1")).code, 0x22);
        assert_eq!(back.sheets[0].col_widths.get(&1), Some(&14));
        assert_eq!(back.name("rate").map(|n| n.start), Some(a("A:A2")));
        let Some(Cell::Formula {
            expr: Ok(e),
            cached,
            ..
        }) = back.get(a("A:C1"))
        else {
            panic!("{:?}", back.get(a("A:C1")))
        };
        assert_eq!(*cached, Some(2482.5));
        let text = e.to_lotus(a("A:C1"));
        assert!(
            text == "@SUM(A1..A2)*RATE" || text == "@SUM(A1..A2)*$A$2",
            "{text}"
        );
        if sheets {
            assert_eq!(back.get(a("A:D1")), Some(&Cell::Error));
            assert_eq!(back.get(a("B:A1")), Some(&Cell::Number(2.0)));
            assert_eq!(back.sheets[1].name.as_deref(), Some("Second"));
        }
    }

    #[test]
    fn wk4_and_wk3_read_back() {
        let mut wb = sample();
        wb.set(a("B:A1"), Cell::Number(2.0));
        wb.sheet_mut(1).name = Some("Second".into());
        for f in [SaveFormat::Wk4, SaveFormat::Wk3] {
            let bytes = write(&wb, f).unwrap();
            let file = read(&bytes).unwrap();
            assert!(file.warnings.is_empty());
            check(&wb, &file.workbook, true);
        }
    }

    #[test]
    fn wk1_reads_back() {
        let wb = sample();
        let file = read(&write(&wb, SaveFormat::Wk1).unwrap()).unwrap();
        check(&wb, &file.workbook, false);
        assert!(matches!(
            file.workbook.get(a("A:D1")),
            Some(Cell::Formula { expr: Ok(Expr::Function { name, .. }), .. }) if name == "ERR"
        ));
    }

    #[test]
    fn wk1_refuses_a_second_sheet() {
        let mut wb = sample();
        wb.set(a("B:A1"), Cell::Number(2.0));
        assert_eq!(
            write(&wb, SaveFormat::Wk1),
            Err(WriteError::TooManySheets(2))
        );
    }

    #[test]
    fn the_column_index_follows_the_cells() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        for row in [1u16, 4, 600] {
            wb.set(Address::new(0, 1, row), Cell::Number(1.0));
        }
        let bytes = write(&wb, SaveFormat::Lotus123).unwrap();
        let layout = Layout::of(&bytes).unwrap();
        let index: Vec<Vec<u8>> = pieces(&layout.records)
            .unwrap()
            .iter()
            .filter(|p| p.op == 0x1F)
            .map(|p| p.payload.to_vec())
            .collect();
        // Column B: rows 2-5 in the first 512-row block, 601 in the next.
        assert_eq!(index, vec![vec![0, 1, 2, 0, 1, 0, 4, 0, 88, 2, 88, 2]]);
        // Inserting rows moves it on the next save.
        let mut back = crate::read(&bytes).unwrap().workbook;
        back.insert_rows((0, 0), 0, 2).unwrap();
        let bytes = write(&back, SaveFormat::Lotus123).unwrap();
        let layout = Layout::of(&bytes).unwrap();
        let index: Vec<_> = pieces(&layout.records)
            .unwrap()
            .iter()
            .filter(|p| p.op == 0x1F)
            .map(|p| p.payload.to_vec())
            .collect();
        assert_eq!(index, vec![vec![0, 1, 2, 0, 3, 0, 6, 0, 90, 2, 90, 2]]);
    }

    #[test]
    fn chart_range_texts_move_with_rows() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        wb.original.range_texts = vec![
            (0, "A:B1..A:E1".into()),
            (1, "A:A2".into()),
            (2, "REGIONA".into()),
        ];
        wb.insert_rows((0, 0), 0, 2).unwrap();
        let texts: Vec<&str> = wb
            .original
            .range_texts
            .iter()
            .map(|(_, t)| t.as_str())
            .collect();
        assert_eq!(texts, ["A:B3..A:E3", "A:A4", "REGIONA"]);
    }

    #[test]
    fn frames_and_row_heights_move_with_rows_as_in_1_2_3() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        let mut frame = vec![0u8; 134];
        frame[14] = 8;
        for (i, v) in [6480u32, 240, 12960, 3840].iter().enumerate() {
            frame[72 + 4 * i..76 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        wb.chart_frames = vec![frame];
        wb.chart_frame_sheets = vec![0];
        let mut heights = crate::Layer {
            tree: vec![0, 0, 2],
            ..Default::default()
        };
        let mut tall = vec![0, 0, 1, 0];
        tall.extend(480u32.to_le_bytes());
        tall.extend([0; 4]);
        heights.values.entry(0).or_default().set(0, 5, 5, tall);
        wb.layers.insert(0x296, heights);
        let edges = |wb: &Workbook| {
            let p = &wb.chart_frames[0];
            [72, 76, 80, 84].map(|i| u32::from_le_bytes(p[i..i + 4].try_into().unwrap()))
        };

        // 1-2-3 9.8 moved this frame from 240..3840 to 720..4320.
        wb.insert_rows((0, 0), 0, 2).unwrap();
        assert_eq!(edges(&wb), [6480, 720, 12960, 4320]);
        assert_eq!(wb.row_height_twips(0, 7), 480);
        assert_eq!(wb.row_height_twips(0, 5), 240);
        // Deleting rows 3-8 (one of them 480 twips) takes the top edge to
        // where they started and the bottom up by their height.
        wb.delete_rows((0, 0), 2, 6);
        assert_eq!(edges(&wb), [6480, 480, 12960, 4320 - 1680]);
        // Columns: two default columns before A.
        wb.insert_cols((0, 0), 0, 2).unwrap();
        assert_eq!(edges(&wb)[0], 6480 + 2160);
        // A deleted sheet takes its frames with it.
        wb.delete_sheets(0, 1);
        assert_eq!(wb.chart_frame_sheets, [255]);
    }
}
