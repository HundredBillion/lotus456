//! A .123 file's print settings (File > Preview & Page Setup, and
//! LotusScript's CurrentPrintSettings), as 1-2-3 9.8 saves them (probes
//! analysis/scripts/probes/print ps1, ps2).
//!
//! The settings are record 0x0400 and six 0x0401 records after it, in an
//! object `00 08 42 01`. A file has two: the first is the defaults, the
//! last the document's current settings, which are the ones read here.
//!
//! Record 0x0400 (offsets in bytes):
//! - 0: top, bottom, left and right margins, u32 twips each;
//! - 16: paper height and width, u32 twips (0 when 1-2-3 had no printer);
//! - 24: nine u16s (fonts, 2 in the current settings);
//! - 42: five u32 object ids (0: none): what is printed (the selection,
//!   the sheet or the sheets), the print range (twice), the column
//!   titles and the row titles; the ranges are range objects
//!   (`00 06 1a 01`, the range as text in record 0x643);
//! - 62: u16 flags, [`flags`];
//! - 68: u16 first and last page to print (1 and 9999 for all), and the
//!   number of the first page;
//! - 74: u16 scale, in percent;
//! - 78: u8 fit, [`fit`];
//! - 82: u8 1 for landscape;
//! - 84: u8 what is printed, [`what`];
//! - then the name ("Default") and the header and footer heights.
//!
//! Record 0x0401: u8 which text (header left, centre, right, footer left,
//! centre, right), u16 its length, the text and a 0; an empty one is
//! seven bytes, all 0 but the first.

use crate::text::{self, Charset};

/// Record 0x0400's flags (offset 62).
pub mod flags {
    /// All pages, not a page range (AllPagesPrint).
    pub const ALL_PAGES: u16 = 0x01;
    /// Centered top to bottom.
    pub const CENTER_DOWN: u16 = 0x02;
    /// Centered left to right.
    pub const CENTER_ACROSS: u16 = 0x04;
    pub const GRID_LINES: u16 = 0x08;
    /// The column letters and row numbers (SheetFramePrint).
    pub const FRAME: u16 = 0x40;
    /// The cells (SheetDataPrint).
    pub const SHEET_DATA: u16 = 0x100;
    /// The formulas, as a list (FormulasPrint).
    pub const FORMULAS: u16 = 0x200;
    /// The print range is kept with named print settings
    /// (PrintRangeSaved).
    pub const RANGE_SAVED: u16 = 0x800;
}

/// Record 0x0400's fit (offset 78): LotusScript's Scaling.
pub mod fit {
    pub const NONE: u8 = 0;
    pub const ROWS_AND_COLUMNS: u8 = 1;
    pub const ROWS: u8 = 2;
    pub const COLUMNS: u8 = 3;
    /// The scale percent.
    pub const CUSTOM: u8 = 4;
}

/// Record 0x0400's "what is printed" (offset 84): LotusScript's PrintWhat.
pub mod what {
    pub const SELECTION: u8 = 0;
    pub const SHEET: u8 = 1;
    pub const ALL_SHEETS: u8 = 2;
    pub const NONE: u8 = 3;
}

/// The current print settings.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSetup {
    /// Top, bottom, left and right, in twips.
    pub margins: [u32; 4],
    /// Height and width in twips; 0 for the printer's.
    pub paper: [u32; 2],
    pub flags: u16,
    /// The first and last page printed, and the first page's number.
    pub pages: [u16; 3],
    pub scale: u16,
    pub fit: u8,
    pub landscape: bool,
    pub what: u8,
    /// Header left, centre and right, then footer left, centre and right,
    /// in 1-2-3's codes (`#` page, `@` date...).
    pub texts: [String; 6],
    /// The print range, column titles and row titles, as record 0x643
    /// texts (`A:B2..A:D9`).
    pub range: Option<String>,
    pub column_titles: Option<String>,
    pub row_titles: Option<String>,
}

impl Default for PrintSetup {
    /// A new workbook's.
    fn default() -> Self {
        PrintSetup {
            margins: [720; 4],
            paper: [0; 2],
            flags: 0x131,
            pages: [1, 9999, 1],
            scale: 100,
            fit: fit::NONE,
            landscape: false,
            what: what::NONE,
            texts: Default::default(),
            range: None,
            column_titles: None,
            row_titles: None,
        }
    }
}

/// The shortest record 0x0400 read: up to what is printed.
const MIN_LEN: usize = 85;

/// The current settings' records, by index into `recs`: the 0x0400 and
/// the 0x0401s right after it.
pub(crate) fn current(recs: &[(u16, &[u8])]) -> Option<(usize, Vec<usize>)> {
    let at = recs
        .iter()
        .rposition(|(op, p)| *op == 0x400 && p.len() >= MIN_LEN)?;
    let texts = (at + 1..recs.len())
        .take_while(|&k| recs[k].0 == 0x401)
        .collect();
    Some((at, texts))
}

/// The range texts of the range objects, by object id.
pub(crate) fn range_objects(recs: &[(u16, &[u8])]) -> Vec<(u32, usize)> {
    let mut out = Vec::new();
    let mut id = None;
    for (k, (op, p)) in recs.iter().enumerate() {
        match op {
            0x104 => id = None,
            0x100 if p.len() >= 4 => id = Some(u32::from_le_bytes(p[..4].try_into().unwrap())),
            0x643 => {
                if let Some(v) = id {
                    out.push((v, k));
                }
            }
            _ => {}
        }
    }
    out
}

fn u16_at(p: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([p[at], p[at + 1]])
}

fn u32_at(p: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(p[at..at + 4].try_into().unwrap())
}

/// The object ids in a 0x0400's slots.
pub(crate) fn slots(p: &[u8]) -> [u32; 5] {
    std::array::from_fn(|i| u32_at(p, 42 + 4 * i))
}

fn text_of(p: &[u8]) -> String {
    let t = p.strip_suffix(&[0]).unwrap_or(p);
    text::decode(t, Charset::Lmbcs)
}

/// The current print settings in a .123 file's records.
pub(crate) fn read(recs: &[(u16, &[u8])]) -> Option<PrintSetup> {
    let (at, texts) = current(recs)?;
    let p = recs[at].1;
    let objects = range_objects(recs);
    let range = |id: u32| {
        (id != 0)
            .then(|| objects.iter().find(|(v, _)| *v == id))
            .flatten()
            .map(|&(_, k)| text_of(recs[k].1))
    };
    let ids = slots(p);
    let mut s = PrintSetup {
        margins: std::array::from_fn(|i| u32_at(p, 4 * i)),
        paper: [u32_at(p, 16), u32_at(p, 20)],
        flags: u16_at(p, 62),
        pages: [u16_at(p, 68), u16_at(p, 70), u16_at(p, 72)],
        scale: u16_at(p, 74),
        fit: p[78],
        landscape: p[82] == 1,
        what: p[84],
        range: range(ids[1]),
        column_titles: range(ids[3]),
        row_titles: range(ids[4]),
        ..Default::default()
    };
    for &k in &texts {
        let t = recs[k].1;
        if t.len() < 3 {
            continue;
        }
        let n = u16_at(t, 1) as usize;
        if let (Some(slot), Some(body)) = (s.texts.get_mut(t[0] as usize), t.get(3..3 + n)) {
            *slot = text::decode(body, Charset::Lmbcs);
        }
    }
    Some(s)
}

/// Record 0x0400 `p` with `s`'s settings and the object ids `ids`.
pub(crate) fn encode(p: &[u8], s: &PrintSetup, ids: [u32; 5]) -> Vec<u8> {
    let mut p = p.to_vec();
    for (i, m) in s.margins.iter().enumerate() {
        p[4 * i..4 * i + 4].copy_from_slice(&m.to_le_bytes());
    }
    p[16..20].copy_from_slice(&s.paper[0].to_le_bytes());
    p[20..24].copy_from_slice(&s.paper[1].to_le_bytes());
    for (i, v) in ids.iter().enumerate() {
        p[42 + 4 * i..46 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    p[62..64].copy_from_slice(&s.flags.to_le_bytes());
    for (i, v) in s.pages.iter().enumerate() {
        p[68 + 2 * i..70 + 2 * i].copy_from_slice(&v.to_le_bytes());
    }
    p[74..76].copy_from_slice(&s.scale.to_le_bytes());
    p[78] = s.fit;
    p[82] = s.landscape as u8;
    p[84] = s.what;
    p
}

/// Record 0x0401 for text `i`.
pub(crate) fn encode_text(i: usize, t: &str) -> Vec<u8> {
    if t.is_empty() {
        let mut p = vec![0; 7];
        p[0] = i as u8;
        return p;
    }
    let b = text::encode_lmbcs(t);
    let mut p = vec![i as u8];
    p.extend((b.len() as u16).to_le_bytes());
    p.extend(b);
    p.push(0);
    p
}

/// 1-2-3's record 0x0400 for the defaults (the first of the two), as
/// it saved blank.123 (probes/print ps0).
fn defaults() -> Vec<u8> {
    let mut p = Vec::with_capacity(105);
    for _ in 0..4 {
        p.extend(720u32.to_le_bytes());
    }
    p.resize(62, 0);
    p.extend([
        0x31, 1, 7, 0, 1, 0, 1, 0, 0x0f, 0x27, 1, 0, 0x64, 0, 1, 0, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1,
    ]);
    p.extend(b"Default\0\0");
    p.extend(0x2a3u32.to_le_bytes());
    p.extend(0x2a3u32.to_le_bytes());
    p
}

/// A new workbook's current record 0x0400, before its settings: the
/// defaults' but for the fonts and what is printed.
pub(crate) fn new_current() -> Vec<u8> {
    let mut p = defaults();
    for f in 0..9 {
        p[24 + 2 * f] = 2;
    }
    p[84] = what::NONE;
    p
}

/// The object 1-2-3 keeps the print settings in (`00 0a 42 01`, holding
/// the defaults and the current settings, objects `ids`), for a file
/// that has none: `current` is its record 0x0400, `texts` the 0x0401s.
pub(crate) fn object(ids: [u32; 2], current: Vec<u8>, texts: Vec<Vec<u8>>) -> Vec<(u16, Vec<u8>)> {
    const OUTER: [u8; 4] = [0, 0x0a, 0x42, 1];
    const INNER: [u8; 4] = [0, 8, 0x42, 1];
    let mut r: Vec<(u16, Vec<u8>)> = vec![(0x104, OUTER.to_vec()), (0x106, vec![])];
    let empty: Vec<Vec<u8>> = (0..6).map(|i| encode_text(i, "")).collect();
    for (k, (rec, texts)) in [(defaults(), empty), (current, texts)]
        .into_iter()
        .enumerate()
    {
        if k == 1 {
            r.push((0x106, vec![]));
        }
        r.push((0x104, INNER.to_vec()));
        r.push((0x100, ids[k].to_le_bytes().to_vec()));
        r.push((0x106, vec![]));
        r.push((0x107, vec![]));
        r.push((0x400, rec));
        r.extend(texts.into_iter().map(|t| (0x401, t)));
        r.push((0x105, INNER.to_vec()));
        r.push((0x107, vec![]));
    }
    r.push((0x106, vec![]));
    r.push((0x107, vec![]));
    r.push((0x105, OUTER.to_vec()));
    r
}
