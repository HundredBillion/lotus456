//! Walk the record stream of a 1-2-3 file and build a [`Workbook`].
//!
//! Every file is a sequence of records: u16 opcode, u16 length, payload.
//! Reading stops at the first EOF record; .wk3/.wk4 files may have a
//! formatting section after it, which is not read yet.
//!
//! Cell addresses differ by generation:
//! - .wks/.wk1: u8 format byte, u16 column, u16 row (one sheet)
//! - .wk3 and later: u16 row, u8 sheet, u8 column

use crate::address::Address;
use crate::formula::{self, FormulaDialect};
use crate::number::{f80_to_f64, snum16_to_f64, snum32_to_f64};
use crate::text::{self, Charset};
use crate::workbook::{
    Cell, FileFormat, LabelPrefix, NamedRange, NumberFormat, Workbook, SAVED_ERR, SAVED_NA,
};
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("not a 1-2-3 file (no BOF record)")]
    NotLotus,
    #[error("1-2-3 file version {0:#06x} is not supported yet")]
    UnsupportedVersion(u16),
    #[error("file is password protected")]
    Password,
    #[error(".123 container streams exceed the workbook read budget")]
    StreamBudget,
}

/// A read file.
#[derive(Debug, Clone)]
pub struct LotusFile {
    pub format: FileFormat,
    pub workbook: Workbook,
    /// Records that were skipped because they are not decoded yet:
    /// (opcode, how many times). Useful for deciding what to support next.
    pub skipped: Vec<(u16, usize)>,
    /// Problems that did not stop the read, e.g. a damaged record. Everything
    /// before the problem has been read.
    pub warnings: Vec<String>,
}

const BOF: u16 = 0x00;
const EOF: u16 = 0x01;
const PASSWORD: u16 = 0x02;

#[derive(Clone, Copy)]
struct Ctx {
    dialect: FormulaDialect,
    charset: Charset,
    version: u16,
}

/// (first column, column count, format) in a .wk3/.wk4 FORMAT row.
type FormatRun = (u16, u16, NumberFormat);

/// What the reader remembers between records.
#[derive(Default)]
struct State {
    last_formula: Option<Address>,
    /// .123: inside the style table (between records 0x010E and 0x2AF6).
    in_styles: bool,
    /// .123: the 0x299/0x29A record seen in the current layer.
    layer_header: Option<(u16, Vec<u8>)>,
    /// .123: the most recent layer marker (0x282-0x296), which says what the
    /// next 0x804 tree holds.
    layer: u16,
    tree: Option<Tree>,
    /// .123: sheet objects opened so far (each chart frame is in its
    /// sheet's).
    sheet_objects: u8,
    /// .123: the stream named by the last chart object (record 0x500).
    chart_stream: String,
    /// .wk3/.wk4 FORMAT rows, kept so later rows can copy them:
    /// (sheet, row) -> (first column, column count, format).
    wk3_rows: BTreeMap<(u8, u16), Vec<FormatRun>>,
}

pub fn read(bytes: &[u8]) -> Result<LotusFile, ReadError> {
    // Every 1-2-3 file starts with a BOF record (opcode 0).
    if bytes.len() < 6 || bytes[0..2] != [0, 0] {
        return Err(ReadError::NotLotus);
    }
    let mut records = Records { b: bytes, pos: 0 };
    let Some(Ok((BOF, bof))) = records.next() else {
        return Err(ReadError::NotLotus);
    };
    if bof.len() < 2 {
        return Err(ReadError::NotLotus);
    }
    let version = u16::from_le_bytes([bof[0], bof[1]]);
    let format = match version {
        0x0404 | 0x0406 => FileFormat::Wk1 { version },
        0x1000 => FileFormat::Wk3,
        0x1002 => FileFormat::Wk4,
        0x1003..=0x1006 => FileFormat::Lotus123 { version },
        other => return Err(ReadError::UnsupportedVersion(other)),
    };
    let ctx = match format {
        FileFormat::Wk1 { .. } => Ctx {
            dialect: FormulaDialect::Wk1,
            charset: Charset::Lics,
            version,
        },
        FileFormat::Wk3 | FileFormat::Wk4 => Ctx {
            dialect: FormulaDialect::Wk3,
            charset: Charset::Lmbcs,
            version,
        },
        FileFormat::Lotus123 { .. } => Ctx {
            dialect: FormulaDialect::R97,
            charset: Charset::Lmbcs,
            version,
        },
    };

    let mut wb = Workbook::default();
    let mut skipped = std::collections::BTreeMap::<u16, usize>::new();
    let mut warnings = Vec::new();
    let mut st = State::default();

    // A .123 file is a container: read its records stream, which 1-2-3
    // breaks wherever it put a chart, and the charts from their own
    // streams. Files whose layout is not understood are read as a run of
    // records, a chart being taken where its 0x200 record is.
    let layout = matches!(format, FileFormat::Lotus123 { .. })
        .then(|| crate::container::Layout::of(bytes))
        .flatten();
    if let Some(l) = &layout {
        l.visit_streams("WCHChart", |name, s| {
            if let Some((mut e, _)) = s.get(4..8).and_then(|kind| embedded(&s, 8, kind)) {
                e.stream_name = name;
                wb.embedded.push(e);
            }
        })?;
    }
    let stream = layout.as_ref().map_or(bytes, |l| &l.records[..]);
    let mut records = Records { b: stream, pos: 0 };
    records.next();

    while let Some(rec) = records.next() {
        let (op, p) = match rec {
            Ok(r) => r,
            Err(at) => {
                warnings.push(format!(
                    "record at byte {at} runs past the end of the file; stopped reading there"
                ));
                break;
            }
        };
        if op == EOF {
            break;
        }
        if op == PASSWORD {
            return Err(ReadError::Password);
        }
        // An embedded object (a chart): its stream follows the record.
        if op == 0x200 && p.len() == 4 && ctx.dialect == FormulaDialect::R97 && layout.is_none() {
            match embedded(bytes, records.pos, p) {
                Some((e, end)) => {
                    wb.embedded.push(e);
                    records.pos = end;
                    continue;
                }
                None => {
                    warnings.push(format!(
                        "embedded object at byte {} is damaged; stopped reading there",
                        records.pos
                    ));
                    break;
                }
            }
        }
        let handled = match ctx.dialect {
            FormulaDialect::Wk1 => wk1_record(&mut wb, ctx, op, p, &mut st.last_formula),
            _ => modern_record(&mut wb, ctx, &mut st, op, p),
        };
        if !handled {
            *skipped.entry(op).or_default() += 1;
        }
    }
    flush_wk3_formats(&mut wb, &st);
    if wb.sheets.is_empty() {
        wb.sheets.push(Default::default());
    }
    if matches!(format, FileFormat::Lotus123 { .. }) {
        let found = crate::scripts::read_all(stream);
        wb.scripts = found.modules;
        wb.dialogs = found.dialogs;
        wb.drawn = found.drawn;
        // Empty sheets after the last one with anything in it.
        if found.sheets <= 256 && wb.sheets.len() < found.sheets {
            wb.sheets.resize_with(found.sheets, Default::default);
        }
        let pieces = layout
            .as_ref()
            .and_then(|l| crate::container::pieces(&l.records))
            .unwrap_or_default();
        wb.versions = crate::versions::read(pieces.iter().map(|p| (p.op, p.payload)));
        let view: Vec<(u16, &[u8])> = pieces.iter().map(|p| (p.op, p.payload)).collect();
        if let Some(print) = crate::print::read(&view) {
            wb.print = print;
        }
        let frame_offsets = pieces
            .iter()
            .filter(|p| p.op == 0x39A)
            .map(|p| p.at)
            .collect();
        let range_texts = pieces
            .iter()
            .filter(|p| p.op == 0x643)
            .map(|p| {
                let t = p.payload.strip_suffix(&[0]).unwrap_or(p.payload);
                (p.at, text::decode(t, Charset::Lmbcs))
            })
            .collect();
        wb.original = crate::workbook::Original {
            bytes: Some(bytes.into()),
            sheets: (0..wb.sheets.len()).map(Some).collect(),
            range_texts,
            frame_offsets,
            drawn: wb.drawn.iter().filter_map(|d| d.origin).collect(),
        };
    }

    Ok(LotusFile {
        format,
        workbook: wb,
        skipped: skipped.into_iter().collect(),
        warnings,
    })
}

/// The embedded object starting at `at` (after its 0x200 record, whose
/// payload is its kind): u16 name length, the name, a u32 (0 so far), the
/// u32 stream length and the stream. Also the offset after it.
fn embedded(b: &[u8], at: usize, kind: &[u8]) -> Option<(crate::workbook::Embedded, usize)> {
    let n = u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize;
    let name = b.get(at + 2..at + 2 + n)?;
    let len_at = at + 2 + n + 4;
    let len = u32::from_le_bytes(b.get(len_at..len_at + 4)?.try_into().ok()?) as usize;
    let start = len_at + 4;
    let stream = b.get(start..start.checked_add(len)?)?;
    Some((
        crate::workbook::Embedded {
            kind: String::from_utf8_lossy(kind).into_owned(),
            name: String::from_utf8_lossy(name).into_owned(),
            stream: stream.to_vec(),
            stream_name: String::new(),
        },
        start + len,
    ))
}

struct Records<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Iterator for Records<'a> {
    /// Err carries the byte offset of a record that runs past the end.
    type Item = Result<(u16, &'a [u8]), usize>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.pos + 4 > self.b.len() {
            return None;
        }
        let start = self.pos;
        let op = u16::from_le_bytes([self.b[start], self.b[start + 1]]);
        let len = u16::from_le_bytes([self.b[start + 2], self.b[start + 3]]) as usize;
        let end = start + 4 + len;
        if end > self.b.len() {
            self.pos = self.b.len();
            return Some(Err(start));
        }
        self.pos = end;
        Some(Ok((op, &self.b[start + 4..end])))
    }
}

fn u16_at(p: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(p.get(i..i + 2)?.try_into().ok()?))
}

// ---------------------------------------------------------------- .wk3+ --

fn modern_record(wb: &mut Workbook, ctx: Ctx, st: &mut State, op: u16, p: &[u8]) -> bool {
    use FormulaDialect::{Wk3, R97};
    if ctx.dialect == R97 {
        match op {
            0x10E => st.in_styles = true,
            0x2AF6 => st.in_styles = false,
            0x1B if st.in_styles => wb.style_records.push(p.to_vec()),
            0x0A if p.get(4) == Some(&0x47) => {
                wb.chart_ranges.push(p.to_vec());
                return true;
            }
            // A chart object names its stream: u32, u16 length, the name.
            0x500 if p.len() >= 6 => {
                let n = u16::from_le_bytes([p[4], p[5]]) as usize;
                st.chart_stream =
                    String::from_utf8_lossy(p.get(6..6 + n).unwrap_or(&[])).into_owned();
            }
            0x104 if p == [0, 6, 0x16, 1] => st.sheet_objects = st.sheet_objects.saturating_add(1),
            0x39A => {
                wb.chart_frames.push(p.to_vec());
                wb.chart_frame_sheets
                    .push(st.sheet_objects.saturating_sub(1));
                wb.chart_frame_streams
                    .push(std::mem::take(&mut st.chart_stream));
                return true;
            }
            _ => {}
        }
        if let Some(handled) = layer_record(wb, ctx, st, op, p) {
            return handled;
        }
    }
    match (ctx.dialect, op) {
        (_, 0x07) if ctx.dialect == Wk3 => column_widths(wb, p),
        (_, 0x09) => named_range(wb, ctx, p),
        (_, 0x16) => label(wb, ctx, addr(p), p.get(4..)),
        (Wk3, 0x14) => put(wb, p, Cell::Error),
        (Wk3, 0x15) => put(wb, p, Cell::NotAvailable),
        (Wk3, 0x17) => fixed(p)
            .map(|v| wb.put(addr(p).unwrap(), Cell::Number(f80_to_f64(v))))
            .is_some(),
        (Wk3, 0x18) => fixed::<2>(p)
            .map(|v| {
                let n = snum16_to_f64(i16::from_le_bytes(v));
                wb.put(addr(p).unwrap(), Cell::Number(n))
            })
            .is_some(),
        (Wk3, 0x19) => formula_cell(wb, ctx, addr(p), p.get(4..), 10),
        (Wk3, 0x1B) => wk3_extended(wb, ctx, p),
        (Wk3, 0x13) => wk3_format(st, p),
        (R97, 0x1B) => styles_123(wb, ctx, p),
        (R97, 0x23) => sheet_name_123(wb, ctx, p),
        (R97, 0x25) => fixed::<4>(p)
            .map(|v| {
                let n = snum32_to_f64(u32::from_le_bytes(v));
                wb.put(addr(p).unwrap(), Cell::Number(n))
            })
            .is_some(),
        (R97, 0x27) => fixed::<8>(p)
            .map(|v| wb.put(addr(p).unwrap(), Cell::Number(f64::from_le_bytes(v))))
            .is_some(),
        (R97, 0x28) => formula_cell(wb, ctx, addr(p), p.get(4..), 8),
        (R97, 0x1A) => formula_text(wb, ctx, p),
        _ => false,
    }
}

/// Address at the start of a .wk3+ cell record: u16 row, u8 sheet, u8 column.
fn addr(p: &[u8]) -> Option<Address> {
    Some(Address {
        row: u16_at(p, 0)?,
        sheet: *p.get(2)?,
        col: *p.get(3)?,
    })
}

/// The N bytes after the address, if the record is long enough.
fn fixed<const N: usize>(p: &[u8]) -> Option<[u8; N]> {
    p.get(4..4 + N)?.try_into().ok()
}

fn put(wb: &mut Workbook, p: &[u8], cell: Cell) -> bool {
    match addr(p) {
        Some(a) => {
            wb.put(a, cell);
            true
        }
        None => false,
    }
}

fn label(wb: &mut Workbook, ctx: Ctx, at: Option<Address>, body: Option<&[u8]>) -> bool {
    let (Some(at), Some(body)) = (at, body) else {
        return false;
    };
    let raw = text::decode(body, ctx.charset);
    let (prefix, text) = LabelPrefix::split(&raw);
    wb.put(
        at,
        Cell::Label {
            prefix,
            text: text.to_string(),
        },
    );
    true
}

/// `body` starts at the cached value: `cached_len` bytes (8 = f64,
/// 10 = x87 extended), then the formula tokens. .wk1 has a u16 token
/// length in between, which the caller strips.
fn formula_cell(
    wb: &mut Workbook,
    ctx: Ctx,
    at: Option<Address>,
    body: Option<&[u8]>,
    cached_len: usize,
) -> bool {
    let (Some(at), Some(body)) = (at, body) else {
        return false;
    };
    let Some(c) = body.get(..cached_len) else {
        return false;
    };
    let cached = match cached_len {
        8 => Some(f64::from_le_bytes(c.try_into().unwrap())),
        10 => Some(f80_to_f64(c.try_into().unwrap())),
        _ => None,
    }
    .filter(|v| v.is_finite() || matches!(v.to_bits(), SAVED_ERR | SAVED_NA));
    let raw = body[cached_len..].to_vec();
    let expr = formula::decode(&raw, ctx.dialect, at);
    wb.put(
        at,
        Cell::Formula {
            expr,
            cached,
            cached_text: None,
            raw,
        },
    );
    true
}

/// .123 record 0x1A: the text result of a string formula (address, then
/// NUL-terminated text). It follows the formula's 0x28 record. [Test]
fn formula_text(wb: &mut Workbook, ctx: Ctx, p: &[u8]) -> bool {
    let Some(at) = addr(p) else {
        return false;
    };
    let text = text::decode(&p[4..], ctx.charset);
    match wb
        .sheets
        .get_mut(at.sheet as usize)
        .and_then(|s| s.cells.get_mut(&(at.row, at.col)))
    {
        Some(Cell::Formula { cached_text, .. }) => {
            *cached_text = Some(text);
            true
        }
        _ => false,
    }
}

/// .wk3/.wk4 record 0x07: u8 sheet, u8 window (1 = second window, skipped),
/// 2 bytes, then (u8 column, u8 width) pairs. [LO]
fn column_widths(wb: &mut Workbook, p: &[u8]) -> bool {
    if p.len() < 4 {
        return false;
    }
    if p[1] != 0 {
        return true; // widths for the second window: not modelled
    }
    let sheet = wb.sheet_mut(p[0]);
    for pair in p[4..].chunks_exact(2) {
        sheet.col_widths.insert(pair[0], pair[1]);
    }
    true
}

/// Record 0x09 (.wk3, .wk4, .123): u16 type, 16-byte name (NUL-padded;
/// bytes after the NUL are leftovers), start address, end address.
fn named_range(wb: &mut Workbook, ctx: Ctx, p: &[u8]) -> bool {
    if p.len() < 26 {
        return false;
    }
    let name = text::decode(&p[2..18], ctx.charset);
    let (Some(start), Some(end)) = (addr(&p[18..]), addr(&p[22..])) else {
        return false;
    };
    wb.names.push(NamedRange { name, start, end });
    true
}

/// .wk3/.wk4 record 0x1B carries a u16 subtype. 14000 = sheet name.
fn wk3_extended(wb: &mut Workbook, ctx: Ctx, p: &[u8]) -> bool {
    match u16_at(p, 0) {
        Some(14000) => {
            let Some(sheet) = u16_at(p, 2).and_then(|s| u8::try_from(s).ok()) else {
                return false;
            };
            wb.sheet_mut(sheet).name = Some(text::decode(&p[4..], ctx.charset));
            true
        }
        _ => false,
    }
}

/// .123 record 0x23: two unknown bytes, u16 sheet number, name.
fn sheet_name_123(wb: &mut Workbook, ctx: Ctx, p: &[u8]) -> bool {
    let Some(sheet) = u16_at(p, 2).and_then(|s| u8::try_from(s).ok()) else {
        return false;
    };
    if p.len() <= 4 {
        return false;
    }
    wb.sheet_mut(sheet).name = Some(text::decode(&p[4..], ctx.charset));
    true
}

// ------------------------------------------------------- formatting --
//
// See docs/format-notes.md, "Formatting".

/// .wk3/.wk4 record 0x13 (FORMAT), one per row: u8 sheet, u8 kind, u16 row.
/// Kind 0: entries of (format byte, 3 bytes, and a repeat count byte when
/// bit 7 of the third is set), one per column from column A. Kind 2: the
/// row is the same as the row in the last u16. Kind 1: the sheet default.
fn wk3_format(st: &mut State, p: &[u8]) -> bool {
    let (Some(&sheet), Some(&kind), Some(row)) = (p.first(), p.get(1), u16_at(p, 2)) else {
        return false;
    };
    match kind {
        0 | 1 => {
            let mut runs = Vec::new();
            let (mut i, mut col) = (4, 0u16);
            while let Some(e) = p.get(i..i + 4) {
                let fmt = NumberFormat::from_code(e[0]);
                let mut n = 1u16;
                i += 4;
                if e[3] & 0x80 != 0 {
                    n += u16::from(*p.get(i).unwrap_or(&0));
                    i += 1;
                }
                runs.push((col, n, fmt));
                col += n;
            }
            if kind == 1 {
                // The sheet default: only the first entry's format matters.
                st.wk3_rows.insert((sheet, u16::MAX), runs);
            } else {
                st.wk3_rows.insert((sheet, row), runs);
            }
            true
        }
        2 => match u16_at(p, 6).and_then(|src| st.wk3_rows.get(&(sheet, src)).cloned()) {
            Some(runs) => {
                st.wk3_rows.insert((sheet, row), runs);
                true
            }
            None => false,
        },
        _ => false,
    }
}

fn flush_wk3_formats(wb: &mut Workbook, st: &State) {
    for (&(sheet, row), runs) in &st.wk3_rows {
        let s = wb.sheet_mut(sheet);
        if row == u16::MAX {
            s.default_format = runs.first().map(|r| r.2);
            continue;
        }
        for &(col, n, fmt) in runs {
            if fmt.kind() == crate::FormatKind::Default {
                continue;
            }
            for c in col..col.saturating_add(n).min(256) {
                s.formats.set(c as u8, row, row, fmt);
            }
        }
    }
}

/// A .123 layout tree: 0x804, then 0x106 (open a level) / 0x107 (close)
/// with 0x800 (u32 count, u16 in 1-2-3 97: the next run of sheets, columns
/// or rows) and 0x801 (the value for the current runs). Levels are sheet,
/// column, row.
struct Tree {
    layer: u16,
    depth: usize,
    pos: [u32; 4],
    cnt: [u32; 4],
}

const LAYER_FORMATS: u16 = 0x293;
const LAYER_STYLES: u16 = 0x284;
const LAYER_COLUMN_WIDTHS: u16 = 0x295;

/// .123 formatting layers. Returns None for records that are not part of
/// one, so the normal dispatch handles them.
fn layer_record(wb: &mut Workbook, ctx: Ctx, st: &mut State, op: u16, p: &[u8]) -> Option<bool> {
    if let Some(t) = st.tree.as_mut() {
        match op {
            0x106 => {
                t.depth += 1;
                if t.depth < t.pos.len() {
                    t.pos[t.depth] = 0;
                    t.cnt[t.depth] = 0;
                }
            }
            0x107 => {
                t.depth = t.depth.saturating_sub(1);
                if t.depth == 0 {
                    st.tree = None;
                }
            }
            0x800 if t.depth < t.pos.len() => {
                let n = match p.len() {
                    0 | 1 => 0,
                    2 | 3 => u32::from(u16_at(p, 0)?),
                    _ => u32::from_le_bytes(p[..4].try_into().ok()?),
                };
                t.pos[t.depth] += t.cnt[t.depth];
                t.cnt[t.depth] = n;
            }
            0x801 => layer_value(wb, ctx, t, p),
            _ => return None,
        }
        return Some(true);
    }
    match op {
        0x282 | 0x283 | 0x284 | 0x293..=0x296 => {
            st.layer = op;
            st.layer_header = None;
            Some(true)
        }
        0x299 | 0x29A => {
            st.layer_header = Some((op, p.to_vec()));
            Some(true)
        }
        0x804 => {
            wb.layers.insert(
                st.layer,
                crate::workbook::Layer {
                    header: st.layer_header.take(),
                    tree: p.to_vec(),
                    values: Default::default(),
                },
            );
            st.tree = Some(Tree {
                layer: st.layer,
                depth: 0,
                pos: [0; 4],
                cnt: [0; 4],
            });
            Some(true)
        }
        _ => None,
    }
}

fn layer_value(wb: &mut Workbook, ctx: Ctx, t: &Tree, p: &[u8]) {
    let run = |level: usize| {
        let first = t.pos[level];
        (first, first.saturating_add(t.cnt[level]).saturating_sub(1))
    };
    // Keep the value as stored.
    if let Some(layer) = wb.layers.get_mut(&t.layer) {
        if t.depth == layer.depth() {
            let (s0, s1) = run(1);
            for s in s0.min(255)..=s1.min(255) {
                let v = layer.values.entry(s as u8).or_default();
                match t.depth {
                    3 => {
                        let (c0, c1) = run(2);
                        let (r0, r1) = run(3);
                        if r0 > 0xFFFF {
                            continue;
                        }
                        for c in c0..=c1.min(255) {
                            v.assign(c as u8, r0 as u16, r1.min(0xFFFF) as u16, Some(p.to_vec()));
                        }
                    }
                    2 => {
                        let (x0, x1) = run(2);
                        if x0 <= 0xFFFF {
                            v.assign(0, x0 as u16, x1.min(0xFFFF) as u16, Some(p.to_vec()));
                        }
                    }
                    _ => v.assign(0, 0, 0, Some(p.to_vec())),
                }
            }
        }
    }
    let (s0, s1) = run(1);
    let (c0, c1) = run(2);
    let sheets = s0.min(255)..=s1.min(255);
    let cols = c0.min(255)..=c1.min(255);
    match (t.layer, t.depth) {
        (LAYER_FORMATS, 3) if p.len() >= 4 => {
            let ext = u16::from_le_bytes([p[2], p[3]]);
            let mut fmt = NumberFormat {
                code: p[0],
                flags: p[1],
                extended: if ext & 0x8000 != 0 { ext & 0x7FFF } else { 0 },
            };
            if fmt == NumberFormat::DEFAULT {
                return;
            }
            fmt.extended = extended_id_for_version(fmt.extended, ctx.version);
            let (r0, r1) = run(3);
            let rows = (r0.min(0xFFFF) as u16, r1.min(0xFFFF) as u16);
            for s in sheets {
                let sheet = wb.sheet_mut(s as u8);
                for c in cols.clone() {
                    sheet.formats.set(c as u8, rows.0, rows.1, fmt);
                }
            }
        }
        (LAYER_STYLES, 3) => {
            let Some(id) = u16_at(p, 0) else { return };
            let (r0, r1) = run(3);
            let rows = (r0.min(0xFFFF) as u16, r1.min(0xFFFF) as u16);
            for s in sheets {
                let sheet = wb.sheet_mut(s as u8);
                for c in cols.clone() {
                    sheet.styles.set(c as u8, rows.0, rows.1, id);
                }
            }
        }
        // Column widths: u32 at offset 4. In twips (9.x: every sample is a
        // multiple of 120, and the default 9-character column is 1080); in
        // 1/256 point in 1-2-3 97 (sc8en.123: 0x5400 = 84pt).
        (LAYER_COLUMN_WIDTHS, 2) => {
            let Some(w) = p.get(4..8) else { return };
            let raw = u32::from_le_bytes(w.try_into().unwrap());
            let twips = if ctx.version == 0x1003 {
                (u64::from(raw) * 20 / 256) as u32
            } else {
                raw
            };
            let chars = u8::try_from((twips + 60) / 120).unwrap_or(u8::MAX);
            for s in sheets {
                let sheet = wb.sheet_mut(s as u8);
                for c in cols.clone() {
                    sheet.col_widths.insert(c as u8, chars);
                    sheet.col_widths_twips.insert(c as u8, twips);
                }
            }
        }
        _ => {}
    }
}

/// 1-2-3 97 (BOF 0x1003) numbered extended formats before the euro was
/// added: its US Dollar is 53 where 9.x has 54 (`sc8en.123`). Inferred
/// from that one file: ids from the Euro's place (22) and the ISO Euro's
/// (72) on are one higher in 9.x.
fn extended_id_for_version(id: u16, version: u16) -> u16 {
    if version != 0x1003 || id == 0 {
        return id;
    }
    let id = if id >= 22 { id + 1 } else { id };
    if id >= 72 {
        id + 1
    } else {
        id
    }
}

/// .123 record 0x1B: u16 subtype, u8 index, u8 type, u32 use count, data.
/// Subtype 4050 is a cell style (id = type << 8 | index), 4060 a typeface
/// (id = type byte). Field widths come from 1-2-3's own byte-order table
/// for these records (`lgln12.dll`); the meanings from LibreOffice and the
/// samples.
fn styles_123(wb: &mut Workbook, ctx: Ctx, p: &[u8]) -> bool {
    let (Some(sub), Some(id)) = (u16_at(p, 0), u16_at(p, 2)) else {
        return false;
    };
    let Some(d) = p.get(8..) else {
        return false;
    };
    match sub {
        4050 if d.len() >= 14 => {
            wb.styles.insert(id, crate::styling::decode(d));
            true
        }
        4060 if d.len() > 2 => {
            wb.fonts.insert(p[3], text::decode(&d[2..], ctx.charset));
            true
        }
        _ => false,
    }
}

// ----------------------------------------------------------------- .wk1 --
//
// Record layouts are those of the published Release 2 file format, as also
// read by LibreOffice (sc/source/filter/lotus/op.cxx).

/// .wk1 cell header: u8 format, u16 column, u16 row.
fn wk1_addr(p: &[u8]) -> Option<(NumberFormat, Address)> {
    let col = u16_at(p, 1)?;
    let row = u16_at(p, 3)?;
    Some((
        NumberFormat::from_code(p[0]),
        Address {
            sheet: 0,
            col: u8::try_from(col).ok()?,
            row,
        },
    ))
}

fn wk1_record(
    wb: &mut Workbook,
    ctx: Ctx,
    op: u16,
    p: &[u8],
    last_formula: &mut Option<Address>,
) -> bool {
    let cell = |wb: &mut Workbook, cell: Cell| -> bool {
        match wk1_addr(p) {
            Some((fmt, at)) => {
                wb.put(at, cell);
                wb.sheet_mut(0).formats.set(at.col, at.row, at.row, fmt);
                true
            }
            None => false,
        }
    };
    match op {
        // WINDOW1: cursor (4 bytes), default format, unused, u16 default width.
        0x07 => match (p.get(4), u16_at(p, 6)) {
            (Some(&f), Some(w)) => {
                let s = wb.sheet_mut(0);
                s.default_col_width = u8::try_from(w).ok();
                s.default_format = Some(NumberFormat::from_code(f));
                true
            }
            _ => false,
        },
        // COLW1: u16 column, u8 width.
        0x08 => match (u16_at(p, 0), p.get(2)) {
            (Some(col), Some(&w)) => match u8::try_from(col) {
                Ok(col) => {
                    wb.sheet_mut(0).col_widths.insert(col, w);
                    true
                }
                Err(_) => false,
            },
            _ => false,
        },
        // NAME: 16-byte name, u16 start col, start row, end col, end row.
        0x0B => {
            let (Some(c0), Some(r0), Some(c1), Some(r1)) =
                (u16_at(p, 16), u16_at(p, 18), u16_at(p, 20), u16_at(p, 22))
            else {
                return false;
            };
            let a = |c: u16, r: u16| Address::new(0, c as u8, r);
            wb.names.push(NamedRange {
                name: text::decode(&p[..16], ctx.charset),
                start: a(c0, r0),
                end: a(c1, r1),
            });
            true
        }
        // BLANK: a formatted empty cell; keep only the format.
        0x0C => match wk1_addr(p) {
            Some((fmt, at)) => {
                wb.sheet_mut(0).formats.set(at.col, at.row, at.row, fmt);
                true
            }
            None => false,
        },
        0x0D => match u16_at(p, 5) {
            Some(v) => cell(wb, Cell::Number(v as i16 as f64)),
            None => false,
        },
        0x0E => match p.get(5..13) {
            Some(v) => cell(wb, Cell::Number(f64::from_le_bytes(v.try_into().unwrap()))),
            None => false,
        },
        0x0F => {
            let ok = label(wb, ctx, wk1_addr(p).map(|x| x.1), p.get(5..));
            if let Some((fmt, at)) = wk1_addr(p).filter(|_| ok) {
                wb.sheet_mut(0).formats.set(at.col, at.row, at.row, fmt);
            }
            ok
        }
        // FORMULA: header, f64 value, u16 token length, tokens.
        0x10 => {
            let Some((fmt, at)) = wk1_addr(p) else {
                return false;
            };
            let (Some(value), Some(len)) = (p.get(5..13), u16_at(p, 13)) else {
                return false;
            };
            let Some(tokens) = p.get(15..15 + len as usize) else {
                return false;
            };
            let body = [value, tokens].concat();
            let ok = formula_cell(wb, ctx, Some(at), Some(&body), 8);
            if ok {
                wb.sheet_mut(0).formats.set(at.col, at.row, at.row, fmt);
                *last_formula = Some(at);
            }
            ok
        }
        // STRING: the text result of the formula just before it.
        0x33 => {
            let Some((_, at)) = wk1_addr(p) else {
                return false;
            };
            if *last_formula != Some(at) {
                return false;
            }
            let text = text::decode(p.get(5..).unwrap_or(&[]), ctx.charset);
            if let Some(Cell::Formula { cached_text, .. }) =
                wb.sheet_mut(0).cells.get_mut(&(at.row, at.col))
            {
                *cached_text = Some(text);
                return true;
            }
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::Address;
    use crate::workbook::FormatKind;
    use crate::workbook::{HAlign, VAlign};

    fn rec(op: u16, payload: &[u8]) -> Vec<u8> {
        let mut v = op.to_le_bytes().to_vec();
        v.extend((payload.len() as u16).to_le_bytes());
        v.extend(payload);
        v
    }

    fn at(row: u16, sheet: u8, col: u8) -> Vec<u8> {
        let mut v = row.to_le_bytes().to_vec();
        v.extend([sheet, col]);
        v
    }

    fn file(bof: &[u8], body: &[Vec<u8>]) -> Vec<u8> {
        let mut f = rec(BOF, bof);
        for r in body {
            f.extend(r);
        }
        f.extend(rec(EOF, &[]));
        f
    }

    fn file_123(body: &[Vec<u8>]) -> Vec<u8> {
        let mut bof = vec![0x05, 0x10, 0x04, 0x00];
        bof.resize(26, 0);
        file(&bof, body)
    }

    #[test]
    fn embedded_charts_are_kept_and_reading_goes_on_after_them() {
        // Record 0x200 ".cht", then the name, a zero, the stream length
        // and the chart's own records (as 1-2-3 9.8 saves a chart).
        let stream = [
            rec(0x2AF5, &[0xDC, 0, 1, 0, 0x0C, 0, 0, 0]),
            rec(0x2AF6, &[]),
        ]
        .concat();
        let mut chart = rec(0x200, b".cht");
        chart.extend(11u16.to_le_bytes());
        chart.extend(b"Lotus Chart");
        chart.extend(0u32.to_le_bytes());
        chart.extend((stream.len() as u32).to_le_bytes());
        chart.extend(&stream);
        let bytes = file_123(&[
            chart,
            rec(0x16, &[at(0, 0, 0), b"'After\0".to_vec()].concat()),
        ]);
        let f = read(&bytes).unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        assert_eq!(f.workbook.embedded.len(), 1);
        let e = &f.workbook.embedded[0];
        assert_eq!((e.kind.as_str(), e.name.as_str()), (".cht", "Lotus Chart"));
        assert_eq!(e.stream, stream);
        assert!(f.workbook.get(Address::new(0, 0, 0)).is_some());
    }

    #[test]
    fn reads_labels_numbers_formulas_and_sheet_names() {
        let mut formula = at(2, 0, 0);
        formula.extend(7.0f64.to_le_bytes());
        formula.extend([5]);
        formula.extend((3u32 << 6).to_le_bytes());
        formula.extend([5]);
        formula.extend((4u32 << 6).to_le_bytes());
        formula.extend([15, 3]);

        let mut name = vec![0xB0, 0x36];
        name.extend(0u16.to_le_bytes());
        name.extend(b"Budget\0");

        let mut range = vec![0, 0];
        range.extend(b"TOTAL\0junkjunkju"); // 16 bytes, leftovers after NUL
        range.extend(at(0, 0, 1));
        range.extend(at(9, 0, 1));

        let bytes = file_123(&[
            rec(0x23, &name),
            rec(0x16, &[at(0, 0, 0), b"^Title\0".to_vec()].concat()),
            rec(0x27, &[at(1, 0, 0), 2.5f64.to_le_bytes().to_vec()].concat()),
            rec(0x28, &formula),
            rec(0x09, &range),
            rec(0x999, b"ignored"),
        ]);
        let f = read(&bytes).unwrap();
        assert_eq!(f.format, FileFormat::Lotus123 { version: 0x1005 });
        let wb = &f.workbook;
        assert_eq!(wb.sheets[0].name.as_deref(), Some("Budget"));
        assert_eq!(
            wb.get(Address::new(0, 0, 0)),
            Some(&Cell::Label {
                prefix: LabelPrefix::Center,
                text: "Title".into()
            })
        );
        assert_eq!(wb.get(Address::new(0, 0, 1)), Some(&Cell::Number(2.5)));
        match wb.get(Address::new(0, 0, 2)).unwrap() {
            Cell::Formula { expr, cached, .. } => {
                assert_eq!(
                    expr.as_ref().unwrap().to_lotus(Address::new(0, 0, 2)),
                    "3+4"
                );
                assert_eq!(*cached, Some(7.0));
            }
            other => panic!("expected formula, got {other:?}"),
        }
        let total = wb.name("total").unwrap();
        assert_eq!(
            (total.start, total.end),
            (Address::new(0, 1, 0), Address::new(0, 1, 9))
        );
        assert_eq!(f.skipped, vec![(0x999, 1)]);
    }

    #[test]
    fn rejects_non_lotus_and_keeps_what_precedes_damage() {
        assert!(matches!(read(b"PK\x03\x04hello"), Err(ReadError::NotLotus)));
        assert!(matches!(read(&[]), Err(ReadError::NotLotus)));
        let mut bad = file_123(&[rec(
            0x27,
            &[at(0, 0, 0), 1.0f64.to_le_bytes().to_vec()].concat(),
        )]);
        bad.truncate(bad.len() - 4); // drop EOF
        bad.extend([0x16, 0x00, 0xFF, 0x00, b'x']); // label claiming 255 bytes
        let f = read(&bad).unwrap();
        assert_eq!(
            f.workbook.get(Address::new(0, 0, 0)),
            Some(&Cell::Number(1.0))
        );
        assert_eq!(f.warnings.len(), 1);
    }

    fn wk1_cell(fmt: u8, col: u16, row: u16) -> Vec<u8> {
        let mut v = vec![fmt];
        v.extend(col.to_le_bytes());
        v.extend(row.to_le_bytes());
        v
    }

    #[test]
    fn reads_a_wk1_file() {
        // C3: +A1+B$2 with A1 relative (-2 cols, -2 rows) and B$2 mixed.
        let mut tokens = vec![1];
        tokens.extend((0x8000u16 | 0xFE).to_le_bytes()); // col -2
        tokens.extend((0x8000u16 | 0x1FFE).to_le_bytes()); // row -2
        tokens.push(1);
        tokens.extend((0x8000u16 | 0xFF).to_le_bytes()); // col -1
        tokens.extend(1u16.to_le_bytes()); // row 2, absolute
        tokens.extend([0x09, 0x03]); // +, return
        let mut formula = wk1_cell(0x72, 2, 2); // D1 date format
        formula.extend(3.0f64.to_le_bytes());
        formula.extend((tokens.len() as u16).to_le_bytes());
        formula.extend(&tokens);

        let mut name = b"DATA\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        for v in [0u16, 0, 1, 1] {
            name.extend(v.to_le_bytes());
        }

        let bytes = file(
            &[0x06, 0x04],
            &[
                rec(0x08, &[1, 0, 14]),
                rec(0x0B, &name),
                rec(
                    0x0D,
                    &[wk1_cell(0x02, 0, 0), 1i16.to_le_bytes().to_vec()].concat(),
                ),
                rec(
                    0x0E,
                    &[wk1_cell(0xFF, 1, 1), 2.0f64.to_le_bytes().to_vec()].concat(),
                ),
                rec(
                    0x0F,
                    &[wk1_cell(0xF5, 0, 5), b"'Z\xFCrich\0".to_vec()].concat(),
                ),
                rec(0x10, &formula),
            ],
        );
        let f = read(&bytes).unwrap();
        assert_eq!(f.format, FileFormat::Wk1 { version: 0x0406 });
        let wb = &f.workbook;
        let s = &wb.sheets[0];
        assert_eq!(s.col_widths.get(&1), Some(&14));
        assert_eq!(wb.get(Address::new(0, 0, 0)), Some(&Cell::Number(1.0)));
        assert_eq!(s.formats.get(0, 0).unwrap().kind(), FormatKind::Fixed(2));
        assert_eq!(
            s.formats.get(2, 2).unwrap().kind(),
            FormatKind::DayMonthYear
        );
        assert!(s.formats.get(1, 1).unwrap().is_protected());
        assert_eq!(
            wb.get(Address::new(0, 0, 5)),
            Some(&Cell::Label {
                prefix: LabelPrefix::Left,
                text: "Zürich".into()
            })
        );
        let home = Address::new(0, 2, 2);
        match wb.get(home).unwrap() {
            Cell::Formula { expr, cached, .. } => {
                assert_eq!(expr.as_ref().unwrap().to_lotus(home), "A1+B$2");
                assert_eq!(*cached, Some(3.0));
            }
            other => panic!("expected formula, got {other:?}"),
        }
        assert_eq!(wb.name("data").unwrap().end, Address::new(0, 1, 1));
    }

    /// A .123 layout tree for one sheet: `(columns, [(rows, value)])` runs.
    type RowRuns<'a> = &'a [(u32, Vec<u8>)];

    fn tree(layer: u16, cols: &[(u32, RowRuns)]) -> Vec<Vec<u8>> {
        let mut v = vec![rec(layer, &[]), rec(0x29A, &[0; 10]), rec(0x804, &[3, 0])];
        v.push(rec(0x106, &[]));
        v.push(rec(0x800, &1u32.to_le_bytes()));
        v.push(rec(0x106, &[]));
        for (ncols, rows) in cols {
            v.push(rec(0x800, &ncols.to_le_bytes()));
            v.push(rec(0x106, &[]));
            for (nrows, value) in rows.iter() {
                v.push(rec(0x800, &nrows.to_le_bytes()));
                if !value.is_empty() {
                    v.push(rec(0x801, value));
                }
            }
            v.push(rec(0x107, &[]));
        }
        v.push(rec(0x107, &[]));
        v.push(rec(0x107, &[]));
        v
    }

    #[test]
    fn reads_123_formats_styles_and_widths() {
        let mut style = vec![0xD2, 0x0F, 0x03, 0x50, 1, 0, 0, 0];
        // face 1, size 318 (12pt), colour 0xEF, bold+italic, centred, top
        style.extend([0xFF, 1, 0x3E, 0x01, 0xEF, 0, 0, 0, 3, 0, 0, 0, 3, 1]);
        style.resize(35, 0);
        let mut font = vec![0xDC, 0x0F, 0x00, 0x01, 1, 0, 0, 0, 1, 0];
        font.extend(b"Times New Roman\0");
        let us_dollar = vec![0x82, 0x00, 0x36, 0x80];
        let percent = vec![0xB2, 0, 0, 0];
        let mut body = vec![rec(0x1B, &style), rec(0x1B, &font)];
        // Formats: column A rows 1-2 US Dollar, row 3 nothing, row 4 Percent 2.
        body.extend(tree(
            0x293,
            &[(1, &[(2, us_dollar), (1, vec![]), (1, percent)])],
        ));
        // Styles: columns B-C, rows 1-5 style 0x5003.
        body.extend(tree(
            0x284,
            &[(1, &[(0, vec![])]), (2, &[(5, vec![0x03, 0x50])])],
        ));
        // Column widths (two levels: sheet, column): column B 1200 twips.
        let mut widths = vec![rec(0x295, &[]), rec(0x299, &[0; 10]), rec(0x804, &[3, 0])];
        for r in [
            rec(0x106, &[]),
            rec(0x800, &1u32.to_le_bytes()),
            rec(0x106, &[]),
            rec(0x800, &1u32.to_le_bytes()),
            rec(0x800, &1u32.to_le_bytes()),
            rec(0x801, &[0, 0, 1, 0, 0xB0, 0x04, 0, 0, 0, 0, 0, 0]),
            rec(0x107, &[]),
            rec(0x107, &[]),
        ] {
            widths.push(r);
        }
        body.extend(widths);
        let f = read(&file_123(&body)).unwrap();
        let wb = &f.workbook;
        let s = &wb.sheets[0];
        let fmt = |row, col| wb.format_at(Address::new(0, col, row));
        assert_eq!(fmt(1, 0).extended_format().unwrap().name, "US Dollar");
        assert_eq!(fmt(1, 0).decimals(), 2);
        assert_eq!(fmt(2, 0).kind(), FormatKind::General); // not covered
        assert_eq!(fmt(3, 0).kind(), FormatKind::Percent(2));
        let st = wb.style_at(Address::new(0, 2, 4)).unwrap();
        assert!(st.bold() && st.italic() && !st.underline());
        assert_eq!((st.halign, st.valign), (HAlign::Center, VAlign::Top));
        assert_eq!(st.size_points(), Some(12));
        assert_eq!(wb.fonts[&st.font.unwrap()], "Times New Roman");
        assert!(wb.style_at(Address::new(0, 0, 0)).is_none());
        assert_eq!(s.col_widths_twips.get(&1), Some(&1200));
        assert_eq!(s.col_widths.get(&1), Some(&10));
        // The trees' header records are kept with their layers.
        assert!(f.skipped.is_empty(), "{:?}", f.skipped);
        assert_eq!(wb.layers.len(), 3);
    }

    #[test]
    fn reads_wk4_format_rows() {
        let mut bof = vec![0x02, 0x10];
        bof.resize(26, 0);
        let bytes = file(
            &bof,
            &[
                // Row 0: A default, B-C Label, D date (D4), E-H General.
                rec(
                    0x13,
                    &[
                        0, 0, 0, 0, 0xFF, 0x80, 4, 0x40, 0xFD, 0, 5, 0xC0, 1, 0xF9, 0, 5, 0x40,
                        0xF1, 0, 5, 0xC0, 3,
                    ],
                ),
                // Row 1 is the same as row 0.
                rec(0x13, &[0, 2, 1, 0, 0, 0, 0, 0]),
                // Sheet default: General.
                rec(0x13, &[0, 1, 0, 0, 0x71, 0x40, 4, 0x40]),
            ],
        );
        let f = read(&bytes).unwrap();
        let wb = &f.workbook;
        let fmt = |row, col| wb.format_at(Address::new(0, col, row)).kind();
        assert_eq!(fmt(0, 1), FormatKind::Label);
        assert_eq!(fmt(0, 2), FormatKind::Label);
        assert_eq!(fmt(1, 3), FormatKind::LongIntlDate);
        assert_eq!(fmt(1, 7), FormatKind::General);
        assert_eq!(fmt(0, 0), FormatKind::General); // default -> sheet default
        assert_eq!(fmt(5, 3), FormatKind::General);
    }

    #[test]
    fn unknown_versions_are_reported() {
        let bytes = rec(BOF, &[0x99, 0x09]);
        assert!(matches!(
            read(&bytes),
            Err(ReadError::UnsupportedVersion(0x0999))
        ));
    }
}
