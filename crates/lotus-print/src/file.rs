//! The page setup a .123 file holds (lotus_file::print), and back.
//!
//! Saving changes only the settings that differ from what the file's
//! settings already give, so what Lotus 456 does not use (centering,
//! fonts, fit to rows, a page range...) stays as 1-2-3 saved it.

use crate::{Fit, Margins, PageSetup, Paper};
use lotus_file::print::{fit, flags, what, PrintSetup};
use lotus_file::workbook::NamedRange;
use lotus_file::{Address, Block};

const TWIPS_PER_POINT: f32 = 20.0;

/// A range text (`A:B2..A:D9`, or a range name) as a block.
fn block(t: &str, names: &[NamedRange]) -> Option<Block> {
    if let Some(n) = names.iter().find(|n| n.name.eq_ignore_ascii_case(t)) {
        return Some(Block::new(n.start, n.end));
    }
    let (a, b) = t.split_once("..").unwrap_or((t, t));
    Some(Block::new(a.parse().ok()?, b.parse().ok()?))
}

fn text(b: Block) -> String {
    if b.start == b.end {
        b.start.to_string()
    } else {
        format!("{}..{}", b.start, b.end)
    }
}

/// The paper whose size (in twips, either way round) is `h` by `w`.
fn paper(h: u32, w: u32) -> Paper {
    let near = |a: u32, b: f32| (a as f32 - b * TWIPS_PER_POINT).abs() <= 20.0;
    Paper::ALL
        .into_iter()
        .find(|p| {
            let (pw, ph) = p.size();
            (near(h, ph) && near(w, pw)) || (near(h, pw) && near(w, ph))
        })
        .unwrap_or_default()
}

/// 1-2-3's three header (or footer) parts as one, `|` between them.
fn join(parts: &[String]) -> String {
    match parts {
        [l, c, r] if c.is_empty() && r.is_empty() => l.clone(),
        [l, c, r] if r.is_empty() => format!("{l}|{c}"),
        [l, c, r] => format!("{l}|{c}|{r}"),
        _ => String::new(),
    }
}

fn split(s: &str) -> [String; 3] {
    let mut it = s.splitn(3, '|');
    std::array::from_fn(|_| it.next().unwrap_or("").to_string())
}

impl PageSetup {
    /// The settings in a .123 file's print settings.
    pub fn from_file(p: &PrintSetup, names: &[NamedRange]) -> PageSetup {
        let m = |i: usize| p.margins[i] as f32 / TWIPS_PER_POINT;
        let range = matches!(p.what, what::SELECTION | what::NONE)
            .then(|| p.range.as_deref().and_then(|t| block(t, names)))
            .flatten();
        PageSetup {
            range,
            paper: paper(p.paper[0], p.paper[1]),
            landscape: p.landscape,
            margins: Margins {
                top: m(0),
                bottom: m(1),
                left: m(2),
                right: m(3),
            },
            header: join(&p.texts[..3]),
            footer: join(&p.texts[3..]),
            title_rows: p
                .row_titles
                .as_deref()
                .and_then(|t| block(t, names))
                .map(|b| (b.start.row, b.end.row)),
            title_cols: p
                .column_titles
                .as_deref()
                .and_then(|t| block(t, names))
                .map(|b| (b.start.col, b.end.col)),
            gridlines: p.flags & flags::GRID_LINES != 0,
            frame: p.flags & flags::FRAME != 0,
            fit: match p.fit {
                fit::CUSTOM => Fit::Percent(p.scale),
                fit::COLUMNS => Fit::Columns,
                fit::ROWS | fit::ROWS_AND_COLUMNS => Fit::Page,
                _ => Fit::Actual,
            },
            first_page: p.pages[2] as u32,
        }
    }

    /// Put these settings into a .123 file's print settings: only the
    /// ones that differ from what `p` gives now.
    pub fn to_file(&self, p: &mut PrintSetup, names: &[NamedRange]) {
        let was = PageSetup::from_file(p, names);
        if *self == was {
            return;
        }
        if self.range != was.range {
            p.range = self.range.map(text);
            p.what = match self.range {
                Some(_) => what::SELECTION,
                None if p.what == what::SELECTION => what::NONE,
                None => p.what,
            };
        }
        if self.paper != was.paper {
            let (w, h) = self.paper.size();
            p.paper = [
                (h * TWIPS_PER_POINT).round() as u32,
                (w * TWIPS_PER_POINT).round() as u32,
            ];
        }
        p.landscape = self.landscape;
        let twips = |pt: f32| (pt * TWIPS_PER_POINT).round().max(0.0) as u32;
        let (m, o) = (self.margins, was.margins);
        for (i, (now, before)) in [
            (m.top, o.top),
            (m.bottom, o.bottom),
            (m.left, o.left),
            (m.right, o.right),
        ]
        .into_iter()
        .enumerate()
        {
            if now != before {
                p.margins[i] = twips(now);
            }
        }
        if self.header != was.header {
            let [l, c, r] = split(&self.header);
            p.texts[..3].clone_from_slice(&[l, c, r]);
        }
        if self.footer != was.footer {
            let [l, c, r] = split(&self.footer);
            p.texts[3..].clone_from_slice(&[l, c, r]);
        }
        let sheet = self.range.map_or(0, |b| b.start.sheet);
        if self.title_rows != was.title_rows {
            p.row_titles = self.title_rows.map(|(a, b)| {
                text(Block::new(
                    Address::new(sheet, 0, a),
                    Address::new(sheet, 0, b),
                ))
            });
        }
        if self.title_cols != was.title_cols {
            p.column_titles = self.title_cols.map(|(a, b)| {
                text(Block::new(
                    Address::new(sheet, a, 0),
                    Address::new(sheet, b, 0),
                ))
            });
        }
        let flag = |p: &mut PrintSetup, f: u16, on: bool| {
            if on {
                p.flags |= f
            } else {
                p.flags &= !f
            }
        };
        flag(p, flags::GRID_LINES, self.gridlines);
        flag(p, flags::FRAME, self.frame);
        if self.fit != was.fit {
            match self.fit {
                Fit::Actual => p.fit = fit::NONE,
                Fit::Columns => p.fit = fit::COLUMNS,
                Fit::Page => p.fit = fit::ROWS_AND_COLUMNS,
                Fit::Percent(n) => {
                    p.fit = fit::CUSTOM;
                    p.scale = n;
                }
            }
        }
        if self.first_page != was.first_page {
            p.pages[2] = self.first_page.min(u16::MAX as u32) as u16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut p = PrintSetup::default();
        let none: &[NamedRange] = &[];
        assert_eq!(PageSetup::from_file(&p, none), PageSetup::default());
        let mut s = PageSetup::default();
        PageSetup::default().to_file(&mut p, none);
        assert_eq!(p, PrintSetup::default(), "nothing changed");
        s.range = Some(Block::new(Address::new(0, 1, 1), Address::new(0, 3, 8)));
        s.paper = Paper::A4;
        s.landscape = true;
        s.margins.left = 72.0;
        s.header = "|Page #".into();
        s.footer = "a|b|c".into();
        s.title_rows = Some((0, 1));
        s.title_cols = Some((0, 0));
        s.gridlines = true;
        s.fit = Fit::Percent(80);
        s.first_page = 3;
        s.to_file(&mut p, none);
        assert_eq!(p.range.as_deref(), Some("A:B2..A:D9"));
        assert_eq!(p.what, what::SELECTION);
        assert_eq!(p.margins, [720, 720, 1440, 720]);
        assert_eq!(p.texts, ["", "Page #", "", "a", "b", "c"]);
        assert_eq!(p.row_titles.as_deref(), Some("A:A1..A:A2"));
        assert_eq!(p.column_titles.as_deref(), Some("A:A1"));
        assert_eq!((p.fit, p.scale), (fit::CUSTOM, 80));
        assert_eq!(PageSetup::from_file(&p, none), s);
        // Fit to rows has no Lotus 456 equivalent: kept unless changed.
        p.fit = fit::ROWS;
        let s = PageSetup::from_file(&p, none);
        s.to_file(&mut p, none);
        assert_eq!(p.fit, fit::ROWS);
    }
}
