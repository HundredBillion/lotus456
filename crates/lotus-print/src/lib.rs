//! Printing 1-2-3 worksheets: page setup, breaking a range into pages,
//! and drawing the pages as PDF. The same pages drive the app's print
//! preview, so what is previewed is what is printed.
//!
//! Pages are laid out in points (1/72 inch) from the top-left corner of
//! the paper. Like 1-2-3, a range too wide or long for one page is
//! printed down, then across: all the rows of the first columns, then
//! the rows of the next columns.

pub mod chart;
mod file;
pub mod fonts;
pub mod pdf;
pub mod sheet;
pub mod text;

use lotus_calc::Engine;
use lotus_file::colors::{Fill, Line};
use lotus_file::{Address, Block, Workbook};
pub use sheet::{Align, CellText};

/// Paper sizes, in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    Letter,
    Legal,
    A4,
    A3,
}

impl Paper {
    pub const ALL: [Paper; 4] = [Paper::Letter, Paper::Legal, Paper::A4, Paper::A3];
    /// Width and height in portrait.
    pub fn size(self) -> (f32, f32) {
        match self {
            Paper::Letter => (612.0, 792.0),
            Paper::Legal => (612.0, 1008.0),
            Paper::A4 => (595.28, 841.89),
            Paper::A3 => (841.89, 1190.55),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Paper::Letter => "Letter",
            Paper::Legal => "Legal",
            Paper::A4 => "A4",
            Paper::A3 => "A3",
        }
    }
}

/// How the range is sized to the paper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// Actual size.
    #[default]
    Actual,
    /// Shrunk so all the columns fit across one page.
    Columns,
    /// Shrunk so the whole range fits on one page.
    Page,
    /// A percentage of actual size.
    Percent(u16),
}

/// Page margins in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

impl Default for Margins {
    /// 1-2-3 9's defaults: half an inch all round.
    fn default() -> Self {
        Margins {
            top: 36.0,
            bottom: 36.0,
            left: 36.0,
            right: 36.0,
        }
    }
}

/// What to print and how (1-2-3's File > Page Setup and Print).
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    /// The range; `None` prints the used area of the current sheet.
    pub range: Option<Block>,
    pub paper: Paper,
    pub landscape: bool,
    pub margins: Margins,
    /// Header and footer, in 1-2-3's codes: `|` separates the left,
    /// centre and right parts, `#` is the page number and `@` today's
    /// date. A header that is just `\` and a cell address prints that
    /// cell's contents.
    pub header: String,
    pub footer: String,
    /// Rows printed at the top of every page (first and last).
    pub title_rows: Option<(u16, u16)>,
    /// Columns printed at the left of every page.
    pub title_cols: Option<(u8, u8)>,
    /// Print the grid lines between cells.
    pub gridlines: bool,
    /// Print the column letters and row numbers.
    pub frame: bool,
    pub fit: Fit,
    /// The number of the first page.
    pub first_page: u32,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            range: None,
            paper: Paper::default(),
            landscape: false,
            margins: Margins::default(),
            header: String::new(),
            footer: String::new(),
            title_rows: None,
            title_cols: None,
            gridlines: false,
            frame: false,
            fit: Fit::default(),
            first_page: 1,
        }
    }
}

/// A rectangle in points: left, top, right, bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Rect { x0, y0, x1, y1 }
    }
}

/// How text is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// The typeface the file names (Arial, Times New Roman, ...).
    pub typeface: Option<String>,
    /// Points, already scaled.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// One thing drawn on a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A cell's background.
    Fill { rect: Rect, fill: Fill },
    /// Text aligned in `rect` (vertically centred), cut to `clip`.
    Text {
        rect: Rect,
        clip: Rect,
        text: String,
        align: Align,
        font: Font,
        rgb: [u8; 3],
    },
    /// A border line; `scale` is the page scale, for its width.
    Border {
        from: (f32, f32),
        to: (f32, f32),
        line: Line,
        scale: f32,
    },
    /// A grid line or the frame's outline: thin grey.
    Rule { from: (f32, f32), to: (f32, f32) },
    /// The frame's shaded background.
    Shade { rect: Rect },
    /// A chart filling `rect`, cut to `clip` (the printed cells); `unit`
    /// is points per screen pixel at the page's scale.
    Chart {
        rect: Rect,
        clip: Rect,
        data: Box<chart::ChartData>,
        unit: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Its printed number.
    pub number: u32,
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
}

/// Header and footer text size, and the gap they leave from the range.
const HEADER_PT: f32 = 10.0;
const HEADER_GAP: f32 = 2.0 * HEADER_PT;
/// The frame's row-number column and column-letter row.
const FRAME_W: f32 = 30.0;
const FRAME_H: f32 = 14.0;

impl PageSetup {
    /// Paper width and height as it is turned.
    pub fn paper_size(&self) -> (f32, f32) {
        let (w, h) = self.paper.size();
        if self.landscape {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// The range printed when none is set.
    pub fn range_or_used(&self, wb: &Workbook, sheet: u8) -> Option<Block> {
        self.range.or_else(|| sheet::used_area(wb, sheet))
    }
}

/// Lay out `setup` for `wb`; `sheet` is the current sheet, for when no
/// range is set. `today` is the date printed for `@`.
pub fn paginate(wb: &Workbook, sheet: u8, setup: &PageSetup, today: &str) -> Vec<Page> {
    let Some(range) = setup.range_or_used(wb, sheet) else {
        return Vec::new();
    };
    let mut pages = Vec::new();
    for s in range.start.sheet..=range.end.sheet {
        let block = Block::new(
            Address::new(s, range.start.col, range.start.row),
            Address::new(s, range.end.col, range.end.row),
        );
        lay_out_sheet(wb, block, setup, today, &mut pages);
    }
    pages
}

fn lay_out_sheet(wb: &Workbook, b: Block, setup: &PageSetup, today: &str, pages: &mut Vec<Page>) {
    let s = b.start.sheet;
    let (pw, ph) = setup.paper_size();
    let m = setup.margins;
    let has = |t: &str| !t.trim().is_empty();
    let head = if has(&setup.header) {
        HEADER_PT + HEADER_GAP
    } else {
        0.0
    };
    let foot = if has(&setup.footer) {
        HEADER_PT + HEADER_GAP
    } else {
        0.0
    };
    let avail_w = (pw - m.left - m.right).max(36.0);
    let avail_h = (ph - m.top - m.bottom - head - foot).max(36.0);

    let visible_cols = |a: u8, z: u8| -> Vec<u8> {
        (a..=z)
            .filter(|&c| sheet::col_width(wb, s, c) > 0.0)
            .collect()
    };
    let cols = visible_cols(b.start.col, b.end.col);
    let rows: Vec<u16> = (b.start.row..=b.end.row).collect();
    // Print titles that are inside the range are not printed twice.
    let title_cols: Vec<u8> = setup
        .title_cols
        .map(|(a, z)| visible_cols(a.min(z), a.max(z)))
        .unwrap_or_default();
    let title_rows: Vec<u16> = setup
        .title_rows
        .map(|(a, z)| (a.min(z)..=a.max(z)).collect())
        .unwrap_or_default();
    let cols: Vec<u8> = cols
        .into_iter()
        .filter(|c| !title_cols.contains(c))
        .collect();
    let rows: Vec<u16> = rows
        .into_iter()
        .filter(|r| !title_rows.contains(r))
        .collect();

    let cw = |c: &u8| sheet::col_width(wb, s, *c);
    let rh = |r: &u16| sheet::row_height(wb, s, *r);
    let frame_w = if setup.frame { FRAME_W } else { 0.0 };
    let frame_h = if setup.frame { FRAME_H } else { 0.0 };
    let fixed_w = frame_w + title_cols.iter().map(cw).sum::<f32>();
    let fixed_h = frame_h + title_rows.iter().map(rh).sum::<f32>();
    let total_w = fixed_w + cols.iter().map(cw).sum::<f32>();
    let total_h = fixed_h + rows.iter().map(rh).sum::<f32>();
    let scale = match setup.fit {
        Fit::Actual => 1.0,
        Fit::Percent(p) => (p.clamp(10, 400)) as f32 / 100.0,
        Fit::Columns => (avail_w / total_w).min(1.0),
        Fit::Page => (avail_w / total_w).min(avail_h / total_h).min(1.0),
    };

    // Break into bands that fit, at least one column or row each.
    let bands = |items: &[f32], room: f32| -> Vec<std::ops::Range<usize>> {
        let mut out = Vec::new();
        let mut start = 0;
        while start < items.len() {
            let mut end = start;
            let mut used = 0.0;
            while end < items.len() && (end == start || used + items[end] <= room + 0.01) {
                used += items[end];
                end += 1;
            }
            out.push(start..end);
            start = end;
        }
        out
    };
    let col_ws: Vec<f32> = cols.iter().map(cw).collect();
    let row_hs: Vec<f32> = rows.iter().map(rh).collect();
    let col_bands = bands(&col_ws, avail_w / scale - fixed_w);
    let row_bands = bands(&row_hs, avail_h / scale - fixed_h);
    let eng = Engine::new(wb);
    // The sheet's charts, with what they show now.
    let charts: Vec<(Rect, chart::ChartData)> = wb
        .charts()
        .iter()
        .filter(|c| c.sheet == s)
        .filter_map(|c| {
            let [x0, y0, x1, y1] = c.frame?;
            let pt = |t: u32| t as f32 / 20.0;
            Some((
                Rect::new(pt(x0), pt(y0), pt(x1), pt(y1)),
                chart::data(wb, c),
            ))
        })
        .collect();
    // Where a column or row starts on the sheet, in points.
    let sheet_x = |c: u8| (0..c).map(|k| sheet::col_width(wb, s, k)).sum::<f32>();
    let sheet_y = |r: u16| (0..r).map(|k| sheet::row_height(wb, s, k)).sum::<f32>();
    for cb in &col_bands {
        for rb in &row_bands {
            let number = setup.first_page.max(1) + pages.len() as u32;
            let mut page = Page {
                number,
                width: pw,
                height: ph,
                items: Vec::new(),
            };
            let page_cols: Vec<u8> = title_cols
                .iter()
                .copied()
                .chain(cols[cb.clone()].iter().copied())
                .collect();
            let page_rows: Vec<u16> = title_rows
                .iter()
                .copied()
                .chain(rows[rb.clone()].iter().copied())
                .collect();
            let origin = (m.left, m.top + head);
            draw_cells(
                wb,
                &eng,
                s,
                &page_cols,
                &page_rows,
                origin,
                scale,
                setup,
                &mut page.items,
            );
            // Charts over this page's cells.
            if let (Some(&c0), Some(&c1), Some(&r0), Some(&r1)) = (
                cols[cb.clone()].first(),
                cols[cb.clone()].last(),
                rows[rb.clone()].first(),
                rows[rb.clone()].last(),
            ) {
                let band = Rect::new(
                    sheet_x(c0),
                    sheet_y(r0),
                    sheet_x(c1) + sheet::col_width(wb, s, c1),
                    sheet_y(r1) + sheet::row_height(wb, s, r1),
                );
                let px = origin.0 + fixed_w * scale;
                let py = origin.1 + fixed_h * scale;
                let on_page =
                    |x: f32, y: f32| (px + (x - band.x0) * scale, py + (y - band.y0) * scale);
                for (f, data) in &charts {
                    if f.x1 <= band.x0 || f.x0 >= band.x1 || f.y1 <= band.y0 || f.y0 >= band.y1 {
                        continue;
                    }
                    let (x0, y0) = on_page(f.x0, f.y0);
                    let (x1, y1) = on_page(f.x1, f.y1);
                    let (cx1, cy1) = on_page(band.x1, band.y1);
                    page.items.push(Item::Chart {
                        rect: Rect::new(x0, y0, x1, y1),
                        clip: Rect::new(px, py, cx1, cy1),
                        data: Box::new(data.clone()),
                        unit: 0.75 * scale,
                    });
                }
            }
            let mut hf = |text: &str, y: f32| {
                for (part, align) in header_parts(wb, text, number, today) {
                    if part.is_empty() {
                        continue;
                    }
                    let rect = Rect::new(m.left, y, pw - m.right, y + HEADER_PT * 1.4);
                    page.items.push(Item::Text {
                        rect,
                        clip: rect,
                        text: part,
                        align,
                        font: Font {
                            typeface: None,
                            size: HEADER_PT,
                            bold: false,
                            italic: false,
                            underline: false,
                        },
                        rgb: [0, 0, 0],
                    });
                }
            };
            if head > 0.0 {
                hf(&setup.header, m.top);
            }
            if foot > 0.0 {
                hf(&setup.footer, ph - m.bottom - HEADER_PT * 1.4);
            }
            pages.push(page);
        }
    }
}

/// A range as typed: `A1..D20`, `A:A1..B:D20`, one cell, or a range
/// name. Addresses without a sheet letter are on `sheet`.
pub fn parse_range(wb: &Workbook, sheet: u8, text: &str) -> Option<Block> {
    let text = text.trim();
    if let Some(n) = wb.name(text) {
        return Some(Block::new(n.start, n.end));
    }
    let addr = |t: &str| -> Option<Address> {
        let a: Address = t.trim().parse().ok()?;
        Some(if t.contains(':') {
            a
        } else {
            Address::new(sheet, a.col, a.row)
        })
    };
    let (a, b) = match text.split_once("..").or_else(|| text.split_once('.')) {
        Some((a, b)) => (addr(a)?, addr(b)?),
        None => (addr(text)?, addr(text)?),
    };
    Some(Block::new(a, b))
}

/// Header or footer text split into its left, centre and right parts,
/// with the codes filled in.
pub fn header_parts(wb: &Workbook, text: &str, page: u32, today: &str) -> Vec<(String, Align)> {
    let text = text.trim();
    // `\A1`: the contents of a cell.
    let text = match text
        .strip_prefix('\\')
        .and_then(|r| r.parse::<Address>().ok())
    {
        Some(a) => {
            let eng = Engine::new(wb);
            sheet::cell_text(wb, &eng, a, 80)
                .map(|t| t.text)
                .unwrap_or_default()
        }
        None => text.to_string(),
    };
    let fill = |s: &str| s.replace('#', &page.to_string()).replace('@', today);
    let parts: Vec<&str> = text.splitn(3, '|').collect();
    match parts.as_slice() {
        [one] => vec![(fill(one), Align::Left)],
        [l, c] => vec![(fill(l), Align::Left), (fill(c), Align::Center)],
        [l, c, r, ..] => vec![
            (fill(l), Align::Left),
            (fill(c), Align::Center),
            (fill(r), Align::Right),
        ],
        [] => Vec::new(),
    }
}

/// Today as 1-2-3 prints `@` in a header: DD-Mmm-YY.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Days since 1970 to a civil date (Howard Hinnant's algorithm).
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{d:02}-{}-{:02}", MONTHS[(m - 1) as usize], y % 100)
}

#[allow(clippy::too_many_arguments)]
fn draw_cells(
    wb: &Workbook,
    eng: &Engine,
    s: u8,
    cols: &[u8],
    rows: &[u16],
    origin: (f32, f32),
    scale: f32,
    setup: &PageSetup,
    out: &mut Vec<Item>,
) {
    let (fw, fh) = if setup.frame {
        (FRAME_W * scale, FRAME_H * scale)
    } else {
        (0.0, 0.0)
    };
    let mut xs = vec![origin.0 + fw];
    for c in cols {
        xs.push(xs.last().unwrap() + sheet::col_width(wb, s, *c) * scale);
    }
    let mut ys = vec![origin.1 + fh];
    for r in rows {
        ys.push(ys.last().unwrap() + sheet::row_height(wb, s, *r) * scale);
    }
    let cell = |ci: usize, ri: usize| Rect::new(xs[ci], ys[ri], xs[ci + 1], ys[ri + 1]);
    let (right, bottom) = (*xs.last().unwrap(), *ys.last().unwrap());

    for (ri, &r) in rows.iter().enumerate() {
        for (ci, &c) in cols.iter().enumerate() {
            if let Some(f) = wb.style_at(Address::new(s, c, r)).and_then(|st| st.fill) {
                if !is_plain_white(&f) {
                    out.push(Item::Fill {
                        rect: cell(ci, ri),
                        fill: f,
                    });
                }
            }
        }
    }
    if setup.gridlines {
        for x in &xs {
            out.push(Item::Rule {
                from: (*x, ys[0]),
                to: (*x, bottom),
            });
        }
        for y in &ys {
            out.push(Item::Rule {
                from: (xs[0], *y),
                to: (right, *y),
            });
        }
    }
    if setup.frame {
        let f = Font {
            typeface: None,
            size: 8.0 * scale,
            bold: false,
            italic: false,
            underline: false,
        };
        out.push(Item::Shade {
            rect: Rect::new(origin.0, origin.1, right, ys[0]),
        });
        out.push(Item::Shade {
            rect: Rect::new(origin.0, ys[0], xs[0], bottom),
        });
        let label = |rect: Rect, text: String, out: &mut Vec<Item>| {
            out.push(Item::Text {
                rect,
                clip: rect,
                text,
                align: Align::Center,
                font: f.clone(),
                rgb: [0x40, 0x40, 0x40],
            });
        };
        for (ci, &c) in cols.iter().enumerate() {
            let r = Rect::new(xs[ci], origin.1, xs[ci + 1], ys[0]);
            label(r, lotus_file::address::letters(c), out);
            out.push(Item::Rule {
                from: (xs[ci + 1], origin.1),
                to: (xs[ci + 1], ys[0]),
            });
        }
        for (ri, &r) in rows.iter().enumerate() {
            let rect = Rect::new(origin.0, ys[ri], xs[0], ys[ri + 1]);
            label(rect, (r as u32 + 1).to_string(), out);
            out.push(Item::Rule {
                from: (origin.0, ys[ri + 1]),
                to: (xs[0], ys[ri + 1]),
            });
        }
        for (from, to) in [
            ((origin.0, origin.1), (right, origin.1)),
            ((origin.0, origin.1), (origin.0, bottom)),
            ((origin.0, ys[0]), (right, ys[0])),
            ((xs[0], origin.1), (xs[0], bottom)),
        ] {
            out.push(Item::Rule { from, to });
        }
    }
    for (ri, &r) in rows.iter().enumerate() {
        for (ci, &c) in cols.iter().enumerate() {
            let a = Address::new(s, c, r);
            if wb.get(a).is_none() {
                continue;
            }
            let Some(t) = sheet::cell_text(wb, eng, a, sheet::col_chars(wb, s, c)) else {
                continue;
            };
            let style = wb.style_at(a);
            let rgb = match style.and_then(|st| st.color) {
                Some(i) => match lotus_file::colors::rgb(i) {
                    Some(c) => c,
                    None => continue, // transparent text
                },
                None => [0, 0, 0],
            };
            let font = Font {
                typeface: style
                    .and_then(|st| st.font)
                    .and_then(|f| wb.fonts.get(&f))
                    .cloned(),
                size: style
                    .and_then(|st| st.size_points())
                    .map_or(10.0, f32::from)
                    * scale,
                bold: style.is_some_and(|st| st.bold()),
                italic: style.is_some_and(|st| st.italic()),
                underline: style.is_some_and(|st| st.underline()),
            };
            let (span, seen) = sheet::text_span(wb, a, ci, cols, &t);
            let rect = Rect::new(xs[span.start], ys[ri], xs[span.end], ys[ri + 1]);
            let clip = Rect::new(xs[seen.start], ys[ri], xs[seen.end], ys[ri + 1]);
            out.push(Item::Text {
                rect,
                clip,
                text: t.text,
                align: t.align,
                font,
                rgb,
            });
        }
    }
    // Borders: each cell's top and left lines, and those of the row
    // below and the column to the right for the range's far edges.
    let next_row = rows.last().and_then(|r| r.checked_add(1));
    let next_col = cols.last().and_then(|c| c.checked_add(1));
    for ri in 0..=rows.len() {
        let Some(r) = rows.get(ri).copied().or(next_row) else {
            continue;
        };
        for ci in 0..=cols.len() {
            let Some(c) = cols.get(ci).copied().or(next_col) else {
                continue;
            };
            let b = wb.borders_at(Address::new(s, c, r));
            if let (Some(line), true) = (b.top, ci < cols.len()) {
                out.push(Item::Border {
                    from: (xs[ci], ys[ri]),
                    to: (xs[ci + 1], ys[ri]),
                    line,
                    scale,
                });
            }
            if let (Some(line), true) = (b.left, ri < rows.len()) {
                out.push(Item::Border {
                    from: (xs[ci], ys[ri]),
                    to: (xs[ci], ys[ri + 1]),
                    line,
                    scale,
                });
            }
        }
    }
}

/// Whether a fill would only paint the paper's own white.
pub fn is_plain_white(fill: &Fill) -> bool {
    let white = |c| matches!(lotus_file::colors::rgb(c), Some([255, 255, 255]) | None);
    match fill.pattern() {
        Some(lotus_file::colors::Pattern::Tile(t)) if t == [0xFF; 8] => white(fill.pattern_color),
        Some(lotus_file::colors::Pattern::Tile(t)) if t == [0; 8] => white(fill.background),
        Some(_) => white(fill.pattern_color) && white(fill.background),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lotus_file::{Cell, LabelPrefix};

    fn sample(rows: u16, cols: u8) -> Workbook {
        let mut wb = Workbook::default();
        for r in 0..rows {
            for c in 0..cols {
                wb.set(
                    Address::new(0, c, r),
                    Cell::Number((r as f64) * 100.0 + c as f64),
                );
            }
        }
        wb
    }

    fn texts(p: &Page) -> Vec<&str> {
        p.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn one_page_for_a_small_range() {
        let wb = sample(3, 3);
        let pages = paginate(&wb, 0, &PageSetup::default(), "01-Jan-26");
        assert_eq!(pages.len(), 1);
        assert_eq!(texts(&pages[0]).len(), 9);
    }

    #[test]
    fn down_then_across() {
        // 100 rows of 12pt need two pages on Letter (720pt of room);
        // 15 columns of 54pt need two pages across (540pt).
        let wb = sample(100, 15);
        let pages = paginate(&wb, 0, &PageSetup::default(), "");
        assert_eq!(pages.len(), 4);
        // Page 2 continues down column A; page 3 starts the next columns.
        assert!(texts(&pages[1]).contains(&"6000"));
        assert!(!texts(&pages[2]).contains(&"0"));
        assert_eq!(pages[3].number, 4);
    }

    #[test]
    fn fit_to_page_makes_one_page() {
        let wb = sample(100, 15);
        let setup = PageSetup {
            fit: Fit::Page,
            ..Default::default()
        };
        let pages = paginate(&wb, 0, &setup, "");
        assert_eq!(pages.len(), 1);
        assert_eq!(texts(&pages[0]).len(), 1500);
    }

    #[test]
    fn titles_repeat_on_every_page() {
        let mut wb = sample(100, 2);
        wb.set(
            Address::new(0, 0, 0),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "Title".into(),
            },
        );
        let setup = PageSetup {
            title_rows: Some((0, 0)),
            ..Default::default()
        };
        let pages = paginate(&wb, 0, &setup, "");
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(|p| texts(p).contains(&"Title")));
        assert_eq!(
            texts(&pages[0]).iter().filter(|t| **t == "Title").count(),
            1
        );
    }

    #[test]
    fn ranges_as_typed() {
        let wb = Workbook::default();
        let b = parse_range(&wb, 1, "a1..c5").unwrap();
        assert_eq!(
            (b.start, b.end),
            (Address::new(1, 0, 0), Address::new(1, 2, 4))
        );
        let b = parse_range(&wb, 1, "A:B2").unwrap();
        assert_eq!(b.start, Address::new(0, 1, 1));
        assert!(parse_range(&wb, 0, "nonsense").is_none());
    }

    #[test]
    fn charts_are_printed_with_their_cells() {
        let mut wb = sample(5, 5);
        // One bar chart of B1..E1 over G2..L16 (as 1-2-3 9.8 stores it).
        let mut r = vec![
            0, 0, 0x19, 0x02, 0x47, 0x39, 0, 3, 0, 0, 0, 0, 0x1F, 0, 0, 0, 8, 0,
        ];
        r.extend([0, 0, 0, 1, 0, 0, 0, 4]);
        let mut whole = r.clone();
        whole[5] = 0x5B;
        wb.chart_ranges = vec![r, whole];
        let mut frame = vec![0u8; 134];
        frame[14] = 8;
        for (i, v) in [6480u32, 240, 12960, 3840].into_iter().enumerate() {
            frame[72 + 4 * i..76 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        wb.chart_frames = vec![frame];
        let chart = |setup: &PageSetup| {
            paginate(&wb, 0, setup, "")
                .iter()
                .flat_map(|p| p.items.clone())
                .find_map(|i| match i {
                    Item::Chart { rect, .. } => Some(rect),
                    _ => None,
                })
        };
        // A1..L20: the chart starts at G2, 6 columns of 54pt in.
        let setup = PageSetup {
            range: Some(Block::new(Address::new(0, 0, 0), Address::new(0, 11, 19))),
            fit: Fit::Page,
            ..Default::default()
        };
        let r = chart(&setup).expect("a chart");
        let scale = 540.0 / (12.0 * 54.0);
        assert!((r.x0 - (36.0 + 324.0 * scale)).abs() < 0.01, "{r:?}");
        assert!((r.y0 - (36.0 + 12.0 * scale)).abs() < 0.01, "{r:?}");
        // A range away from the chart has none.
        let setup = PageSetup {
            range: Some(Block::new(Address::new(0, 0, 0), Address::new(0, 4, 0))),
            ..Default::default()
        };
        assert!(chart(&setup).is_none());
    }

    #[test]
    fn header_codes() {
        let wb = Workbook::default();
        let parts = header_parts(&wb, "Budget|Page #|@", 3, "29-Nov-26");
        assert_eq!(
            parts,
            vec![
                ("Budget".to_string(), Align::Left),
                ("Page 3".to_string(), Align::Center),
                ("29-Nov-26".to_string(), Align::Right),
            ]
        );
        assert_eq!(today().len(), 9);
    }
}
