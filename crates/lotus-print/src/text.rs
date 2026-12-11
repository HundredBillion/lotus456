//! Printing to a text file, as 1-2-3 Classic's /Print File does: the
//! range laid out in characters, each column as many characters wide as
//! it is, with margins, headers and footers, and pages of a set number of
//! lines.

use crate::sheet::{self, Align};
use crate::{header_parts, PageSetup};
use lotus_calc::Engine;
use lotus_file::{Address, Block, Workbook};

/// Text-printing settings, in characters and lines (1-2-3 Release 3's
/// defaults).
#[derive(Debug, Clone, PartialEq)]
pub struct TextOptions {
    pub left: usize,
    /// The column the right margin is at.
    pub right: usize,
    pub top: usize,
    pub bottom: usize,
    pub page_length: usize,
    /// Headers, footers and page breaks (Formatted) or just the rows
    /// (Unformatted).
    pub formatted: bool,
    /// List each cell's contents, one per line (Cell-Formulas), rather
    /// than the range as displayed.
    pub formulas: bool,
}

impl Default for TextOptions {
    fn default() -> Self {
        TextOptions {
            left: 4,
            right: 76,
            top: 2,
            bottom: 2,
            page_length: 66,
            formatted: true,
            formulas: false,
        }
    }
}

/// Lines a header or footer takes: itself and two blank lines.
const HEADER_LINES: usize = 3;

/// `block` (with `setup`'s header, footer and print titles) as text.
/// `first_page` numbers the pages for `#`.
pub fn render(
    wb: &Workbook,
    block: Block,
    setup: &PageSetup,
    opts: &TextOptions,
    first_page: u32,
    today: &str,
) -> String {
    let body = if opts.formulas {
        formulas(wb, block)
    } else {
        displayed(wb, block, setup, opts)
    };
    if !opts.formatted {
        return body.join("\n") + "\n";
    }
    let per_page = opts
        .page_length
        .saturating_sub(opts.top + opts.bottom + 2 * HEADER_LINES)
        .max(1);
    let width = opts.right.saturating_sub(opts.left).max(1);
    let margin = " ".repeat(opts.left);
    let hf = |text: &str, page: u32| -> String {
        let mut line = vec![' '; width];
        for (part, align) in header_parts(wb, text, page, today) {
            let n = part.chars().count().min(width);
            let start = match align {
                Align::Left => 0,
                Align::Center => (width - n) / 2,
                Align::Right => width - n,
            };
            for (i, ch) in part.chars().take(n).enumerate() {
                line[start + i] = ch;
            }
        }
        let s: String = line.into_iter().collect();
        format!("{margin}{}", s.trim_end()).trim_end().to_string()
    };
    let mut out = Vec::new();
    for (i, chunk) in body.chunks(per_page).enumerate() {
        let page = first_page + i as u32;
        out.resize(out.len() + opts.top, String::new());
        out.push(hf(&setup.header, page));
        out.resize(out.len() + HEADER_LINES - 1, String::new());
        out.extend(chunk.iter().cloned());
        out.resize(out.len() + per_page - chunk.len(), String::new());
        out.resize(out.len() + HEADER_LINES - 1, String::new());
        out.push(hf(&setup.footer, page));
        out.resize(out.len() + opts.bottom, String::new());
    }
    out.join("\n") + "\n"
}

/// Cell-Formulas: `A:B2: contents` for each cell in the block.
fn formulas(wb: &Workbook, b: Block) -> Vec<String> {
    let mut out = Vec::new();
    for s in b.start.sheet..=b.end.sheet {
        for r in b.start.row..=b.end.row {
            for c in b.start.col..=b.end.col {
                let a = Address::new(s, c, r);
                if wb.get(a).is_some() {
                    out.push(format!("{a}: {}", lotus_calc::entry::typed_contents(wb, a)));
                }
            }
        }
    }
    out
}

/// As-Displayed: each row a line, columns as wide as they are, bands of
/// columns that fit between the margins one after the other.
fn displayed(wb: &Workbook, b: Block, setup: &PageSetup, opts: &TextOptions) -> Vec<String> {
    let width = opts.right.saturating_sub(opts.left).max(1);
    let margin = " ".repeat(opts.left);
    let mut lines = Vec::new();
    for s in b.start.sheet..=b.end.sheet {
        let eng = Engine::new(wb);
        let chars = |c: u8| -> usize {
            if sheet::col_width(wb, s, c) <= 0.0 {
                0
            } else {
                sheet::col_chars(wb, s, c)
            }
        };
        let title_cols: Vec<u8> = setup
            .title_cols
            .map(|(a, z)| (a.min(z)..=a.max(z)).filter(|&c| chars(c) > 0).collect())
            .unwrap_or_default();
        let title_rows: Vec<u16> = setup
            .title_rows
            .map(|(a, z)| (a.min(z)..=a.max(z)).collect())
            .unwrap_or_default();
        let cols: Vec<u8> = (b.start.col..=b.end.col)
            .filter(|&c| chars(c) > 0 && !title_cols.contains(&c))
            .collect();
        let rows: Vec<u16> = (b.start.row..=b.end.row)
            .filter(|r| !title_rows.contains(r))
            .collect();
        let fixed: usize = title_cols.iter().map(|&c| chars(c)).sum();
        // Bands of columns, at least one each.
        let mut start = 0;
        while start < cols.len() {
            let mut end = start;
            let mut used = fixed;
            while end < cols.len() && (end == start || used + chars(cols[end]) <= width) {
                used += chars(cols[end]);
                end += 1;
            }
            let band: Vec<u8> = title_cols
                .iter()
                .chain(&cols[start..end])
                .copied()
                .collect();
            for &r in title_rows.iter().chain(&rows) {
                let line = row_line(wb, &eng, s, r, &band, &chars);
                lines.push(format!("{margin}{line}").trim_end().to_string());
            }
            start = end;
        }
    }
    lines
}

fn row_line(
    wb: &Workbook,
    eng: &Engine,
    s: u8,
    r: u16,
    cols: &[u8],
    chars: &dyn Fn(u8) -> usize,
) -> String {
    let mut xs = vec![0usize];
    for &c in cols {
        xs.push(xs.last().unwrap() + chars(c));
    }
    let mut line = vec![' '; *xs.last().unwrap()];
    for (ci, &c) in cols.iter().enumerate() {
        let a = Address::new(s, c, r);
        if wb.get(a).is_none() {
            continue;
        }
        let Some(t) = sheet::cell_text(wb, eng, a, chars(c)) else {
            continue;
        };
        let (span, seen) = sheet::text_span(wb, a, ci, cols, &t);
        let n = t.text.chars().count();
        let (x0, x1) = (xs[span.start] as isize, xs[span.end] as isize);
        // Numbers and right-aligned labels keep the last character free.
        let at = match t.align {
            Align::Left => x0,
            Align::Right => x1 - 1 - n as isize,
            Align::Center => x0 + (x1 - x0 - n as isize) / 2,
        };
        let (lo, hi) = (xs[seen.start] as isize, xs[seen.end] as isize);
        for (i, ch) in t.text.chars().enumerate() {
            let x = at + i as isize;
            if x >= lo && x < hi {
                line[x as usize] = ch;
            }
        }
    }
    line.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lotus_file::{Cell, LabelPrefix};

    fn sample() -> Workbook {
        let mut wb = Workbook::default();
        let label = |t: &str| Cell::Label {
            prefix: LabelPrefix::Left,
            text: t.into(),
        };
        wb.set("A1".parse().unwrap(), label("Sales report for the year"));
        wb.set("A2".parse().unwrap(), label("North"));
        wb.set("B2".parse().unwrap(), Cell::Number(1234.0));
        wb
    }

    #[test]
    fn as_displayed() {
        let wb = sample();
        let b = Block::new("A1".parse().unwrap(), "B2".parse().unwrap());
        let opts = TextOptions {
            formatted: false,
            ..Default::default()
        };
        let t = render(&wb, b, &PageSetup::default(), &opts, 1, "");
        // Labels run on over empty cells; numbers end a character short
        // of their column's right edge.
        assert_eq!(
            t, "    Sales report for t\n    North        1234\n",
            "{t:?}"
        );
    }

    #[test]
    fn formatted_pages_have_headers() {
        let wb = sample();
        let b = Block::new("A1".parse().unwrap(), "B2".parse().unwrap());
        let setup = PageSetup {
            header: "|Page #".into(),
            ..Default::default()
        };
        let t = render(&wb, b, &setup, &TextOptions::default(), 1, "");
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 66);
        assert_eq!(lines[2].trim(), "Page 1");
        assert!(lines[5].starts_with("    Sales"));
    }

    #[test]
    fn cell_formulas() {
        let wb = sample();
        let b = Block::new("A1".parse().unwrap(), "B2".parse().unwrap());
        let opts = TextOptions {
            formatted: false,
            formulas: true,
            ..Default::default()
        };
        let t = render(&wb, b, &PageSetup::default(), &opts, 1, "");
        assert_eq!(
            t,
            "A:A1: 'Sales report for the year\nA:A2: 'North\nA:B2: 1234\n"
        );
    }
}
