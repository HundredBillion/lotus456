//! The in-memory workbook a file is read into.

use crate::address::Address;
use crate::formula::{Expr, FormulaError};
use std::collections::BTreeMap;

/// Which 1-2-3 file generation a workbook came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFormat {
    /// 1-2-3 Release 1A (.wks, BOF 0x0404) or Release 2.x (.wk1, 0x0406).
    /// One sheet; text is LICS.
    Wk1 { version: u16 },
    /// 1-2-3 Release 3.x (.wk3)
    Wk3,
    /// 1-2-3 Release 4/5 (.wk4)
    Wk4,
    /// 1-2-3 97 / Millennium Edition / 9.x (.123). `version` is the BOF code.
    Lotus123 { version: u16 },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    /// Named ranges (Range > Name), in file order.
    pub names: Vec<NamedRange>,
    /// Cell styles (.123 only), by the id cells refer to in [`Sheet::styles`].
    pub styles: BTreeMap<u16, Style>,
    /// Typeface names (.123 only), by the id in [`Style::font`].
    pub fonts: BTreeMap<u8, String>,
    /// .123 only: the style table records (record 0x1B, between 0x010E and
    /// 0x2AF6) as stored, so that saving keeps every style attribute,
    /// including the ones [`Style`] does not decode (fills, borders...).
    pub style_records: Vec<Vec<u8>>,
    /// .123 only: every formatting layer as stored, by layer marker
    /// (0x292 sheet settings, 0x294 borders and colours, 0x296 row
    /// heights...). Number formats, styles and column widths are also
    /// decoded into [`Sheet`]; saving writes those from `Sheet`.
    pub layers: BTreeMap<u16, Layer>,
    /// .123 only: objects stored as streams of their own inside the file
    /// (charts), kept as read. They are not written back yet.
    pub embedded: Vec<Embedded>,
    /// .123 only: charts' range records (0x0A whose byte 4 is `G`), as
    /// stored; see [`Workbook::charts`].
    pub chart_ranges: Vec<Vec<u8>>,
    /// .123 only: chart frames (record 0x39A: name and position), as
    /// stored.
    pub chart_frames: Vec<Vec<u8>>,
    /// .123 only: the sheet each of `chart_frames` is on (255: a sheet
    /// since deleted).
    pub chart_frame_sheets: Vec<u8>,
    /// .123 only: the stream each of `chart_frames` shows ("Chart 2").
    pub chart_frame_streams: Vec<String>,
    /// Charts made since the file was read; a .123 save writes them.
    pub new_charts: Vec<crate::charts::ChartSpec>,
    /// Charts of the file deleted (or changed: deleted and made again),
    /// by stream name.
    pub removed_charts: Vec<String>,
    /// .123 only: the LotusScript modules in the file. Saving keeps them
    /// as they were (with 1-2-3's compiled code).
    pub scripts: Vec<crate::scripts::ScriptModule>,
    /// The dialog boxes made with the dialog editor.
    pub dialogs: Vec<crate::scripts::Dialog>,
    /// The objects drawn on the sheets (buttons, pictures...).
    pub drawn: Vec<crate::scripts::DrawnObject>,
    /// .123 only: Version Manager versions, as read (saving keeps them
    /// from the original file).
    pub versions: crate::versions::Versions,
    /// .123 only: the current print settings (saving changes only the
    /// ones that differ from the file's).
    pub print: crate::print::PrintSetup,
    /// .123 only: the file this workbook was read from, so that saving
    /// keeps what Lotus 456 does not model.
    pub original: Original,
}

/// The .123 file a workbook was read from. Saving as .123 starts from it,
/// so that charts, Version Manager versions, drawings, print settings,
/// document properties and the rest are kept. It is not part of the
/// workbook's contents: any two compare equal.
#[derive(Debug, Clone, Default)]
pub struct Original {
    pub bytes: Option<std::sync::Arc<[u8]>>,
    /// For each sheet, the sheet of the file it is (None: added since).
    pub sheets: Vec<Option<usize>>,
    /// The ranges charts (and other features) draw from: record 0x643,
    /// text such as `A:B3..A:E3` or a range name, by the record's offset
    /// in the file's records. Edits move them as they move formulas'
    /// references; saving writes the ones that changed.
    pub range_texts: Vec<(usize, String)>,
    /// Where each of [`Workbook::chart_frames`] was in the file's records.
    pub frame_offsets: Vec<usize>,
    /// Where each drawn object the file had began (its 0x104): saving
    /// leaves out the ones no longer in [`Workbook::drawn`].
    pub drawn: Vec<usize>,
}

impl PartialEq for Original {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The record 0x643 text for `start..end`, as 1-2-3 writes it.
pub(crate) fn range_text(start: Address, end: Address) -> String {
    if start == end {
        start.to_string()
    } else {
        format!("{start}..{end}")
    }
}

/// The range a record 0x643 text names, when it is addresses.
pub(crate) fn parse_range_text(t: &str) -> Option<(Address, Address)> {
    let (a, b) = t.split_once("..").unwrap_or((t, t));
    Some((a.parse().ok()?, b.parse().ok()?))
}

impl Original {
    /// `n` sheets were inserted before sheet `at`.
    pub fn sheets_inserted(&mut self, at: usize, n: usize) {
        if self.bytes.is_some() {
            let at = at.min(self.sheets.len());
            self.sheets.splice(at..at, std::iter::repeat(None).take(n));
        }
    }

    /// Sheets `at..end` were deleted.
    pub fn sheets_deleted(&mut self, at: usize, end: usize) {
        let end = end.min(self.sheets.len());
        if at < end {
            self.sheets.drain(at..end);
        }
    }
}

/// An object a .123 file stores as a stream of its own: record 0x200
/// gives its kind (`.cht` for a chart), then come its name ("Lotus
/// Chart"), a 32-bit length and its own records.
#[derive(Debug, Clone, PartialEq)]
pub struct Embedded {
    /// The kind, e.g. `.cht`.
    pub kind: String,
    pub name: String,
    /// Its records, as stored.
    pub stream: Vec<u8>,
    /// Its name in the file's directory ("Chart 2"); empty when the
    /// directory was not read.
    pub stream_name: String,
}

/// One .123 formatting layer: its header records and its leaf values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    /// The record before the tree (0x299 or 0x29A) and its payload.
    pub header: Option<(u16, Vec<u8>)>,
    /// The 0x804 record's payload; byte 2 is the tree depth.
    pub tree: Vec<u8>,
    /// Values by sheet. Depth 3 (sheet, column, row): by column and row.
    /// Depth 2 (sheet, x): column 0, "row" x. Depth 1: column 0, row 0.
    pub values: BTreeMap<u8, Ranges<Vec<u8>>>,
}

impl Layer {
    pub fn depth(&self) -> usize {
        self.tree.get(2).copied().unwrap_or(3) as usize
    }
}

/// A named range: `start..end` (the same cell for a one-cell name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRange {
    pub name: String,
    pub start: Address,
    pub end: Address,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    /// Name given with Sheet > Rename; unnamed sheets are shown as A, B, C...
    pub name: Option<String>,
    /// Keyed by (row, column) so iteration goes row by row.
    pub cells: BTreeMap<(u16, u8), Cell>,
    /// Column widths set by the user, in characters. 0 = hidden column.
    /// For .123 files this is the width in twips / 120 (1-2-3 9's own
    /// character unit: its default 9-character column is 1080 twips).
    pub col_widths: BTreeMap<u8, u8>,
    /// .123 only: the exact column widths, in twips (1/1440 inch). 1-2-3 9
    /// lays text out in proportional fonts, so this is the true width.
    pub col_widths_twips: BTreeMap<u8, u32>,
    /// Width of columns not in `col_widths`, in characters, when the file says.
    pub default_col_width: Option<u8>,
    /// Number formats. Cells not covered use [`Sheet::default_format`].
    pub formats: Ranges<NumberFormat>,
    /// The sheet's own default format, when the file stores one.
    pub default_format: Option<NumberFormat>,
    /// Style ids (.123), resolved with [`Workbook::styles`].
    pub styles: Ranges<u16>,
}

/// Values attached to blocks of cells: for each column, runs of rows.
/// 1-2-3 stores formatting this way, and a run often covers a whole column.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranges<T> {
    /// column -> first row -> (last row, value)
    cols: BTreeMap<u8, BTreeMap<u16, (u16, T)>>,
}

impl<T> Default for Ranges<T> {
    fn default() -> Self {
        Self {
            cols: BTreeMap::new(),
        }
    }
}

impl<T: Clone> Ranges<T> {
    /// The value covering (row, col), if any.
    pub fn get(&self, row: u16, col: u8) -> Option<&T> {
        let (_, (last, v)) = self.cols.get(&col)?.range(..=row).next_back()?;
        (*last >= row).then_some(v)
    }

    /// Set `value` for rows `first..=last` of column `col`. Runs are expected
    /// not to overlap (1-2-3 never writes overlapping ones); a run starting
    /// at the same row replaces the old one.
    pub fn set(&mut self, col: u8, first: u16, last: u16, value: T) {
        self.cols
            .entry(col)
            .or_default()
            .insert(first, (last, value));
    }

    /// All runs: (column, first row, last row, value).
    pub fn runs(&self) -> impl Iterator<Item = (u8, u16, u16, &T)> {
        self.cols
            .iter()
            .flat_map(|(&c, rows)| rows.iter().map(move |(&f, (l, v))| (c, f, *l, v)))
    }

    pub fn is_empty(&self) -> bool {
        self.cols.is_empty()
    }

    /// The runs of one column: (first row, last row, value).
    pub fn column_runs(&self, col: u8) -> impl Iterator<Item = (u16, u16, &T)> {
        self.cols
            .get(&col)
            .into_iter()
            .flat_map(|rows| rows.iter().map(|(&f, (l, v))| (f, *l, v)))
    }

    /// Give rows `first..=last` of `col` the value `value` (None removes
    /// it), splitting any runs it overlaps.
    pub fn assign(&mut self, col: u8, first: u16, last: u16, value: Option<T>) {
        if first > last {
            return;
        }
        let rows = self.cols.entry(col).or_default();
        // Only the immediate predecessor can cross the left boundary.
        let start = rows
            .range(..first)
            .next_back()
            .filter(|(_, (end, _))| *end >= first)
            .map_or(first, |(&start, _)| start);
        let overlapping: Vec<_> = rows.range(start..=last).map(|(&f, _)| f).collect();
        for f in overlapping {
            let (l, v) = rows.remove(&f).expect("present");
            if f < first {
                rows.insert(f, (first - 1, v.clone()));
            }
            if l > last {
                rows.insert(last + 1, (l, v));
            }
        }
        if let Some(v) = value {
            rows.insert(first, (last, v));
        }
        if rows.is_empty() {
            self.cols.remove(&col);
        }
    }

    /// Rebuild with every run's rows passed through `f`, which maps a run
    /// (first, last) to its new rows or None to drop it.
    fn map_rows(&mut self, f: impl Fn(u16, u16) -> Option<(u16, u16)>) {
        for rows in self.cols.values_mut() {
            let old = std::mem::take(rows);
            for (first, (last, v)) in old {
                if let Some((a, b)) = f(first, last) {
                    rows.insert(a, (b, v));
                }
            }
        }
        self.cols.retain(|_, r| !r.is_empty());
    }

    /// Insert `n` rows before row `at`. A run that spans `at` grows.
    pub fn insert_rows(&mut self, at: u16, n: u16) {
        self.map_rows(|f, l| {
            let up = |r: u16| r.saturating_add(n);
            Some(if l < at {
                (f, l)
            } else if f >= at {
                (up(f), up(l))
            } else {
                (f, up(l))
            })
        });
    }

    /// Delete rows `at..at + n`.
    pub fn delete_rows(&mut self, at: u16, n: u16) {
        self.delete_rows_count(at, u32::from(n));
    }

    pub(crate) fn delete_rows_count(&mut self, at: u16, n: u32) {
        let end = at as u32 + n; // first row after the deletion
        self.map_rows(|f, l| {
            let keep = |r: u16| -> u16 {
                if (r as u32) < at as u32 {
                    r
                } else {
                    (r as u32 - n) as u16
                }
            };
            let (f2, l2) = (f as u32, l as u32);
            if f2 >= at as u32 && l2 < end {
                None
            } else {
                let nf = if f2 >= at as u32 && f2 < end {
                    at
                } else {
                    keep(f)
                };
                let nl = if l2 >= at as u32 && l2 < end {
                    at.checked_sub(1)?
                } else {
                    keep(l)
                };
                (nf <= nl).then_some((nf, nl))
            }
        });
    }

    /// Insert `n` columns before column `at`.
    pub fn insert_cols(&mut self, at: u8, n: u8) {
        let old = std::mem::take(&mut self.cols);
        for (c, rows) in old {
            if c < at {
                self.cols.insert(c, rows);
            } else if let Some(c2) = c.checked_add(n) {
                self.cols.insert(c2, rows);
            }
        }
    }

    /// Delete columns `at..at + n`.
    pub fn delete_cols(&mut self, at: u8, n: u8) {
        self.delete_cols_count(at, u32::from(n));
    }

    pub(crate) fn delete_cols_count(&mut self, at: u8, n: u32) {
        let old = std::mem::take(&mut self.cols);
        for (c, rows) in old {
            if c < at {
                self.cols.insert(c, rows);
            } else if c as u32 >= at as u32 + n {
                self.cols.insert((u32::from(c) - n) as u8, rows);
            }
        }
    }
}

/// A cell's number format.
///
/// `code` is the format byte of 1-2-3 Release 2, which every later release
/// keeps: bit 7 = protected, bits 4-6 = kind, bits 0-3 = decimal places or,
/// for kind 7, which special format. Release 9 adds an `extended` format
/// id (currencies, more date and time styles) that overrides the kind;
/// the decimal places still come from `code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberFormat {
    pub code: u8,
    /// The byte stored after `code` in .123 files. 0x10: align across
    /// columns (see [`Workbook::aligned_across`]); others not known.
    pub flags: u8,
    /// Extended format id (see [`ExtendedFormat`]); 0 = none.
    pub extended: u16,
}

/// What a [`NumberFormat`] code shows. Names follow 1-2-3's own format
/// codes (as returned by `@CELL("format")`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatKind {
    /// F: Fixed, n decimals
    Fixed(u8),
    /// S: Scientific, n decimals
    Scientific(u8),
    /// C: Currency, n decimals
    Currency(u8),
    /// P: Percent, n decimals
    Percent(u8),
    /// , (comma), n decimals
    Comma(u8),
    /// +/- (bar chart of + or - signs)
    PlusMinus,
    /// G
    General,
    /// D1: 31-Dec-92
    DayMonthYear,
    /// D2: 31-Dec
    DayMonth,
    /// D3: Dec-92
    MonthYear,
    /// D4: long international date (US: 12/31/92)
    LongIntlDate,
    /// D5: short international date (US: 12/31)
    ShortIntlDate,
    /// D6: 11:59:59 AM
    TimeHms,
    /// D7: 11:59 AM
    TimeHm,
    /// D8: long international time (US: 23:59:59)
    LongIntlTime,
    /// D9: short international time (US: 23:59)
    ShortIntlTime,
    /// T: Text (1-2-3 9 calls it Formula): show the formula, not its value
    Text,
    /// H
    Hidden,
    /// L: Label. Numbers show plainly; new entries become labels.
    Label,
    /// A: Automatic. 1-2-3 picks a format from how a number is typed.
    Automatic,
    /// D: use the sheet's default format
    Default,
    /// Kinds 5 and 6, which 1-2-3 does not define.
    Unknown,
}

impl NumberFormat {
    /// Release 2's "default" format byte (protected, use the sheet default).
    pub const DEFAULT: NumberFormat = NumberFormat::from_code(0xFF);

    pub const fn from_code(code: u8) -> Self {
        Self {
            code,
            flags: 0,
            extended: 0,
        }
    }

    pub fn is_protected(self) -> bool {
        self.code & 0x80 != 0
    }

    pub fn decimals(self) -> u8 {
        self.code & 0x0F
    }

    /// The Release 2 format byte closest to this format, for files that
    /// cannot store 1-2-3 9's extended formats (.wk1/.wk3/.wk4): the
    /// extended currencies become Currency, the international dates and
    /// times their Release 2 forms, and so on. Protection and decimals are
    /// kept.
    pub fn release2_code(self) -> u8 {
        if self.extended == 0 {
            return self.code;
        }
        let prot = self.code & 0x80;
        let dec = self.code & 0x0F;
        let code = match self.extended {
            1 => 0x71,
            2 => dec,
            3 | 6..=10 => 0x40 | dec,
            4 => 0x10 | dec,
            5 => 0x30 | dec,
            11..=110 => 0x20 | dec,
            113 => 0x72,
            114 => 0x73,
            115 | 116 => 0x74,
            112 | 117 | 125 => 0x7A,
            137 | 138 => 0x77,
            139 | 140 => 0x78,
            141 | 142 | 145 | 135 | 146..=150 => 0x7B,
            143 | 144 | 136 => 0x7C,
            151 => 0x7D,
            152 => 0x75,
            // The other dates (long international and its variants).
            _ => 0x79,
        };
        prot | code
    }

    /// The kind given by `code` alone. Check [`NumberFormat::extended_format`]
    /// first: an extended format takes precedence.
    pub fn kind(self) -> FormatKind {
        let n = self.code & 0x0F;
        match (self.code >> 4) & 0x07 {
            0 => FormatKind::Fixed(n),
            1 => FormatKind::Scientific(n),
            2 => FormatKind::Currency(n),
            3 => FormatKind::Percent(n),
            4 => FormatKind::Comma(n),
            7 => match n {
                0 => FormatKind::PlusMinus,
                1 => FormatKind::General,
                2 => FormatKind::DayMonthYear,
                3 => FormatKind::DayMonth,
                4 => FormatKind::MonthYear,
                5 => FormatKind::Text,
                6 => FormatKind::Hidden,
                7 => FormatKind::TimeHms,
                8 => FormatKind::TimeHm,
                9 => FormatKind::LongIntlDate,
                10 => FormatKind::ShortIntlDate,
                11 => FormatKind::LongIntlTime,
                12 => FormatKind::ShortIntlTime,
                13 => FormatKind::Label,
                14 => FormatKind::Automatic,
                _ => FormatKind::Default,
            },
            _ => FormatKind::Unknown,
        }
    }

    pub fn extended_format(self) -> Option<ExtendedFormat> {
        ExtendedFormat::by_id(self.extended)
    }
}

/// One of 1-2-3 9's extended number formats, from its own format list
/// (udfen.dll, see `tools/gen_formats.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtendedFormat {
    pub id: u16,
    /// English name as shown in the Number Format list, e.g. "US Dollar".
    pub name: &'static str,
    /// For currencies: the text before and after the number ("$", "").
    pub currency: Option<(&'static str, &'static str)>,
}

impl ExtendedFormat {
    pub const GENERAL: u16 = 1;
    pub const FIXED: u16 = 2;
    pub const COMMA: u16 = 3;
    pub const SCIENTIFIC: u16 = 4;
    pub const PERCENT: u16 = 5;
    pub const US_DOLLAR: u16 = 54;
    pub const DATE_LONG_INTL: u16 = 111;
    pub const LABEL: u16 = 151;
    pub const FORMULA: u16 = 152;

    pub fn by_id(id: u16) -> Option<Self> {
        let i = usize::from(id).checked_sub(1)?;
        let &(id, name, pre, suf) = crate::format_table::EXTENDED_FORMATS.get(i)?;
        Some(Self {
            id,
            name,
            currency: pre.zip(suf),
        })
    }

    /// True for the user-defined currencies (Other Currency 1-5, plain and
    /// ISO), whose symbols live in each user's settings, not in the file.
    pub fn is_user_currency(self) -> bool {
        matches!(self.id, 56..=60 | 106..=110)
    }
}

/// A cell style (.123): typeface, size, colour, attributes and alignment.
/// `None` = not set by this style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    /// Typeface id, named in [`Workbook::fonts`].
    pub font: Option<u8>,
    /// Size as stored. Every sample is close to points × 26.5 (10pt = 265,
    /// 12pt = 318); see [`Style::size_points`].
    pub size: Option<u16>,
    /// Text colour, an index into 1-2-3's palette.
    pub color: Option<u16>,
    /// bit 0 bold, bit 1 italic, bit 2 underline [LO]; others not known.
    pub attributes: u16,
    pub halign: HAlign,
    pub valign: VAlign,
    /// Background fill.
    pub fill: Option<crate::colors::Fill>,
}

impl Style {
    pub fn bold(&self) -> bool {
        self.attributes & 1 != 0
    }
    pub fn italic(&self) -> bool {
        self.attributes & 2 != 0
    }
    pub fn underline(&self) -> bool {
        self.attributes & 4 != 0
    }
    /// Size in whole points (see [`Style::size`]).
    pub fn size_points(&self) -> Option<u16> {
        self.size.map(|s| ((f64::from(s) / 26.5).round()) as u16)
    }
}

/// Horizontal alignment, as stored in a .123 style [LO].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HAlign {
    /// Labels left, numbers right.
    #[default]
    General,
    Left,
    Right,
    Center,
    /// Evenly spaced
    Justify,
    Other(u8),
}

impl HAlign {
    pub(crate) fn from_byte(b: u8) -> Self {
        match b & 0x07 {
            0 | 4 => Self::General,
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::Center,
            6 => Self::Justify,
            n => Self::Other(n),
        }
    }
}

/// Vertical alignment, as stored in a .123 style [LO].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Bottom,
    Top,
    Middle,
}

impl VAlign {
    pub(crate) fn from_byte(b: u8) -> Self {
        match b & 0x07 {
            1 => Self::Top,
            2 => Self::Middle,
            _ => Self::Bottom,
        }
    }
}

/// How a label is aligned: the prefix character 1-2-3 stores with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPrefix {
    /// `'`
    Left,
    /// `"`
    Right,
    /// `^`
    Center,
    /// `\` repeats the text across the cell
    Repeat,
    /// `|` non-printing row (also used for print commands)
    NonPrinting,
    /// No recognised prefix character.
    None,
}

impl LabelPrefix {
    /// Split a leading label-prefix character off `raw`.
    pub fn split(raw: &str) -> (Self, &str) {
        let mut chars = raw.chars();
        let p = match chars.next() {
            Some('\'') => Self::Left,
            Some('"') => Self::Right,
            Some('^') => Self::Center,
            Some('\\') => Self::Repeat,
            Some('|') => Self::NonPrinting,
            _ => return (Self::None, raw),
        };
        (p, chars.as_str())
    }

    pub fn as_char(self) -> Option<char> {
        Some(match self {
            Self::Left => '\'',
            Self::Right => '"',
            Self::Center => '^',
            Self::Repeat => '\\',
            Self::NonPrinting => '|',
            Self::None => return None,
        })
    }
}

/// The value .123 files hold for a formula whose result is ERR: a NaN with
/// these bits (seen in files 1-2-3 9.8 saved). Kept in `Cell::Formula`'s
/// `cached` so it is written back the same way.
pub const SAVED_ERR: u64 = 0xFFFF_C000_0000_0000;
/// The value .123 files hold for a formula whose result is NA.
pub const SAVED_NA: u64 = 0xFFFF_D000_0000_0000;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Number(f64),
    /// Text. Macros are labels too: 1-2-3 runs them by reading cell text.
    Label {
        prefix: LabelPrefix,
        text: String,
    },
    Formula {
        /// The decoded formula, or why it could not be decoded.
        expr: Result<Expr, FormulaError>,
        /// The value 1-2-3 last calculated, when it was a plain number, or
        /// [`SAVED_ERR`] / [`SAVED_NA`] for a formula that came out ERR or NA.
        cached: Option<f64>,
        /// The text 1-2-3 last calculated, for string formulas, when the
        /// file stores it (.wk1 STRING records).
        cached_text: Option<String>,
        /// The undecoded token bytes, kept for formulas we cannot read yet.
        raw: Vec<u8>,
    },
    /// ERR
    Error,
    /// NA
    NotAvailable,
}

impl Workbook {
    /// The sheet at `index`, adding empty sheets up to it if needed.
    pub fn sheet_mut(&mut self, index: u8) -> &mut Sheet {
        let i = index as usize;
        if self.sheets.len() <= i {
            self.sheets.resize_with(i + 1, Sheet::default);
        }
        &mut self.sheets[i]
    }

    pub(crate) fn put(&mut self, at: Address, cell: Cell) {
        self.set(at, cell);
    }

    /// Store `cell` at `at` (adding sheets as needed).
    pub fn set(&mut self, at: Address, cell: Cell) {
        self.sheet_mut(at.sheet)
            .cells
            .insert((at.row, at.col), cell);
    }

    /// Erase the contents of `at` (formats and styles stay).
    pub fn clear(&mut self, at: Address) {
        if let Some(s) = self.sheets.get_mut(at.sheet as usize) {
            s.cells.remove(&(at.row, at.col));
        }
    }

    /// Give `at` its own number format.
    pub fn set_format(&mut self, at: Address, format: NumberFormat) {
        self.sheet_mut(at.sheet)
            .formats
            .assign(at.col, at.row, at.row, Some(format));
    }

    /// Give every cell of `start..end` the number format `format`, or
    /// return them to the sheet default (None).
    pub fn set_format_range(&mut self, start: Address, end: Address, format: Option<NumberFormat>) {
        for s in start.sheet..=end.sheet {
            let sheet = self.sheet_mut(s);
            for c in start.col..=end.col {
                sheet.formats.assign(c, start.row, end.row, format);
            }
        }
    }

    /// Look up a named range, ignoring case as 1-2-3 does.
    pub fn name(&self, name: &str) -> Option<&NamedRange> {
        self.names
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(name))
    }

    /// The number format that applies at `at`: the cell's own, else the
    /// sheet default, else General.
    pub fn format_at(&self, at: Address) -> NumberFormat {
        let general = NumberFormat::from_code(0x71);
        let Some(sheet) = self.sheets.get(at.sheet as usize) else {
            return general;
        };
        let own = sheet.formats.get(at.row, at.col).copied();
        match own {
            Some(f) if f.extended != 0 || f.kind() != FormatKind::Default => f,
            _ => sheet.default_format.unwrap_or(general),
        }
    }

    /// Whether `at` is in an "align across columns" range (.123 format
    /// flag 0x10). A label at the left of such a run of cells is aligned
    /// over the whole run, with its own alignment (1-2-3 9.8 draws the
    /// SmartMaster titles this way).
    pub fn aligned_across(&self, at: Address) -> bool {
        self.sheets
            .get(at.sheet as usize)
            .and_then(|s| s.formats.get(at.row, at.col))
            .is_some_and(|f| f.flags & 0x10 != 0)
    }

    /// The borders on the top and left edges of `at` (.123 files only;
    /// see [`crate::colors::Borders`]).
    pub fn borders_at(&self, at: Address) -> crate::colors::Borders {
        self.layers
            .get(&0x294)
            .and_then(|l| l.values.get(&at.sheet))
            .and_then(|r| r.get(at.row, at.col))
            .map(|v| crate::colors::Borders::from_layer_value(v))
            .unwrap_or_default()
    }

    /// The style at `at` (.123 files only).
    pub fn style_at(&self, at: Address) -> Option<&Style> {
        let id = self
            .sheets
            .get(at.sheet as usize)?
            .styles
            .get(at.row, at.col)?;
        self.styles.get(id)
    }

    /// A row's height in twips: the .123 row-height layer (0x296; twips
    /// at offset 4 of the value), else 1-2-3 9's default of 240.
    pub fn row_height_twips(&self, sheet: u8, row: u16) -> u32 {
        self.layers
            .get(&0x296)
            .and_then(|l| l.values.get(&sheet))
            .and_then(|r| r.get(row, 0))
            .and_then(|v| v.get(4..8))
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .filter(|h| *h >= 15)
            .unwrap_or(240)
    }

    /// Set rows `first..=last` of `sheet` to `twips` high, in the .123
    /// row-height layer (0x296), as 1-2-3 9.8 writes a height set by
    /// hand: `00 00 01 01`, the twips, then 4 zero bytes.
    pub fn set_row_height_twips(&mut self, sheet: u8, first: u16, last: u16, twips: u32) {
        let layer = self.layers.entry(0x296).or_insert_with(|| Layer {
            tree: vec![0, 0, 2],
            ..Default::default()
        });
        let mut v = vec![0, 0, 1, 1];
        v.extend(twips.to_le_bytes());
        v.extend([0; 4]);
        layer
            .values
            .entry(sheet)
            .or_default()
            .assign(0, first, last, Some(v));
    }

    /// A column's width in twips: its exact width when the file gives
    /// one, else its width (or the sheet's default) in 1-2-3 characters
    /// of 120 twips, else 9 characters.
    pub fn col_width_twips(&self, sheet: u8, col: u8) -> u32 {
        let s = self.sheets.get(sheet as usize);
        if let Some(t) = s.and_then(|s| s.col_widths_twips.get(&col)) {
            return *t;
        }
        let chars = s
            .and_then(|s| s.col_widths.get(&col).copied().or(s.default_col_width))
            .unwrap_or(9);
        chars as u32 * 120
    }

    /// The distance in twips from the sheet's top edge to row `row`'s.
    pub fn row_top_twips(&self, sheet: u8, row: u16) -> u32 {
        (0..row).map(|r| self.row_height_twips(sheet, r)).sum()
    }

    /// The distance in twips from the sheet's left edge to column `col`'s.
    pub fn col_left_twips(&self, sheet: u8, col: u8) -> u32 {
        (0..col).map(|c| self.col_width_twips(sheet, c)).sum()
    }

    pub fn get(&self, at: Address) -> Option<&Cell> {
        self.sheets
            .get(at.sheet as usize)?
            .cells
            .get(&(at.row, at.col))
    }
}

impl Sheet {
    /// The sheet's name, or its letter (A, B, ...) if unnamed.
    pub fn display_name(&self, index: u8) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| crate::address::letters(index))
    }
}
