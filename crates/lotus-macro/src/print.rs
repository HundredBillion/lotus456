//! 1-2-3 Classic's /Print menu (classen.dll table 9): Printer, File and
//! Encoded, each with Range, Line, Page, Options, Clear, Align, Go and
//! Quit. The menu stays open after each command, as in 1-2-3, until Quit.
//!
//! /Print Printer Go sends the pages to the host's printer as PDF; /Print
//! File writes the range as text (a `.prn` file, laid out in characters as
//! 1-2-3 does); /Print Encoded writes the pages as a PDF file (1-2-3 wrote
//! printer codes there). Margins are in characters (10 to the inch) and
//! lines (6 to the inch), as in 1-2-3 Classic.

use super::classic::{d, ig, m, un, Action, Item};
use super::{ErrorKind, Runner};
use crate::Host;
use lotus_file::Block;
use lotus_print::text::TextOptions;
use lotus_print::PageSetup;

/// Where /Print sends its output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Printer,
    File,
    Encoded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clear {
    All,
    Range,
    Borders,
    Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum P {
    /// Printer, File or Encoded: open the target's menu.
    Target(Target),
    Range,
    Line,
    Page,
    Go,
    Header,
    Footer,
    Margin(Side),
    NoMargins,
    /// Border columns (true) or rows.
    Borders(bool),
    Frame(bool),
    Setup,
    PageLength,
    /// As-Displayed (false) or Cell-Formulas.
    Formulas(bool),
    /// Formatted or Unformatted.
    Formatted(bool),
    Landscape(bool),
    Clear(Clear),
    /// Accepted with no effect (Align, Blank-Header...): back to the menu.
    Nothing,
    /// Options Quit: back to the Printer/File/Encoded menu.
    Back,
    /// Quit: close the print file and leave the menu.
    Quit,
}

pub(crate) const OPTIONS: &[Item] = &[
    d("Header", Action::Print(P::Header)),
    d("Footer", Action::Print(P::Footer)),
    m(
        "Margins",
        &[
            d("Left", Action::Print(P::Margin(Side::Left))),
            d("Right", Action::Print(P::Margin(Side::Right))),
            d("Top", Action::Print(P::Margin(Side::Top))),
            d("Bottom", Action::Print(P::Margin(Side::Bottom))),
            d("None", Action::Print(P::NoMargins)),
        ],
    ),
    m(
        "Borders",
        &[
            d("Columns", Action::Print(P::Borders(true))),
            d("Rows", Action::Print(P::Borders(false))),
            d("Frame", Action::Print(P::Frame(true))),
            d("No-Frame", Action::Print(P::Frame(false))),
        ],
    ),
    d("Setup", Action::Print(P::Setup)),
    d("Pg-Length", Action::Print(P::PageLength)),
    m(
        "Other",
        &[
            d("As-Displayed", Action::Print(P::Formulas(false))),
            d("Cell-Formulas", Action::Print(P::Formulas(true))),
            d("Formatted", Action::Print(P::Formatted(true))),
            d("Unformatted", Action::Print(P::Formatted(false))),
            d("Blank-Header", Action::Print(P::Nothing)),
        ],
    ),
    un("Name"),
    m(
        "Advanced",
        &[
            un("Device"),
            m(
                "Layout",
                &[
                    un("Pitch"),
                    un("Line-Spacing"),
                    m(
                        "Orientation",
                        &[
                            d("Portrait", Action::Print(P::Landscape(false))),
                            d("Landscape", Action::Print(P::Landscape(true))),
                        ],
                    ),
                    d("Quit", Action::Print(P::Nothing)),
                ],
            ),
            un("Fonts"),
            un("Color"),
            un("Image"),
            d("Priority", Action::Print(P::Nothing)),
            d("AutoLf", Action::Print(P::Nothing)),
            d("Wait", Action::Print(P::Nothing)),
            d("Quit", Action::Print(P::Nothing)),
        ],
    ),
    d("Quit", Action::Print(P::Back)),
];

pub(crate) const TARGET: &[Item] = &[
    d("Range", Action::Print(P::Range)),
    d("Line", Action::Print(P::Line)),
    d("Page", Action::Print(P::Page)),
    m("Options", OPTIONS),
    m(
        "Clear",
        &[
            d("All", Action::Print(P::Clear(Clear::All))),
            d("Range", Action::Print(P::Clear(Clear::Range))),
            d("Borders", Action::Print(P::Clear(Clear::Borders))),
            d("Format", Action::Print(P::Clear(Clear::Format))),
            d("Image", Action::Print(P::Nothing)),
            d("Device", Action::Print(P::Nothing)),
        ],
    ),
    d("Align", Action::Print(P::Nothing)),
    d("Go", Action::Print(P::Go)),
    un("Image"),
    un("Sample"),
    d("Hold", Action::Ready),
    d("Quit", Action::Print(P::Quit)),
];

pub(crate) const PRINT: &[Item] = &[
    d("Printer", Action::Print(P::Target(Target::Printer))),
    d("File", Action::Print(P::Target(Target::File))),
    d("Encoded", Action::Print(P::Target(Target::Encoded))),
    ig("Suspend"),
    ig("Resume"),
    ig("Cancel"),
    d("Quit", Action::Ready),
];

/// What /Print remembers (1-2-3 saves these with the file).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrintSettings {
    /// Range, header, footer, borders, frame, orientation and margins.
    pub setup: PageSetup,
    /// Margins in characters and lines, page length, and the text options.
    pub text: TextOptions,
    /// The open print file: its target, name and what is written so far.
    pub(crate) file: Option<(Target, String, Vec<u8>)>,
}

/// Points per character and per line in Classic's margins.
const PT_PER_CHAR: f32 = 7.2;
const PT_PER_LINE: f32 = 12.0;

impl PrintSettings {
    /// Margins in points from the character and line margins.
    fn sync_margins(&mut self) {
        let (w, _) = self.setup.paper_size();
        let t = &self.text;
        self.setup.margins = lotus_print::Margins {
            left: t.left as f32 * PT_PER_CHAR,
            right: (w - t.right as f32 * PT_PER_CHAR).max(0.0),
            top: t.top as f32 * PT_PER_LINE,
            bottom: t.bottom as f32 * PT_PER_LINE,
        };
    }
}

/// A name with `ext` added when it has none.
fn with_ext(name: &str, ext: &str) -> String {
    let n = name.trim();
    let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
    if base.contains('.') {
        n.to_string()
    } else {
        format!("{n}.{ext}")
    }
}

impl<H: Host> Runner<'_, H> {
    pub(crate) fn print_prompt(
        &self,
        p: P,
        n: usize,
    ) -> Option<(&'static str, Option<String>, Option<Block>)> {
        let s = &self.classic_settings.print;
        let t = |text: &'static str, v: String| Some((text, Some(v), None));
        match (p, n) {
            (P::Target(Target::File | Target::Encoded), 0) => {
                t("Enter name of print file:", String::new())
            }
            (P::Range, 0) => Some(("Enter print range:", None, s.setup.range)),
            (P::Header, 0) => t("Enter header:", s.setup.header.clone()),
            (P::Footer, 0) => t("Enter footer:", s.setup.footer.clone()),
            (P::Margin(Side::Left), 0) => {
                t("Enter left margin (0..1000):", s.text.left.to_string())
            }
            (P::Margin(Side::Right), 0) => {
                t("Enter right margin (0..1000):", s.text.right.to_string())
            }
            (P::Margin(Side::Top), 0) => t("Enter top margin (0..240):", s.text.top.to_string()),
            (P::Margin(Side::Bottom), 0) => {
                t("Enter bottom margin (0..240):", s.text.bottom.to_string())
            }
            (P::Borders(true), 0) => Some(("Enter border columns:", None, None)),
            (P::Borders(false), 0) => Some(("Enter border rows:", None, None)),
            (P::Setup, 0) => t("Enter setup string:", String::new()),
            (P::PageLength, 0) => t(
                "Enter lines per page (1..1000):",
                s.text.page_length.to_string(),
            ),
            _ => None,
        }
    }

    /// Carry out a /Print command with its answers (`text` and `range`
    /// read them).
    pub(crate) fn print_perform(
        &mut self,
        p: P,
        name: &str,
        text: &dyn Fn(usize) -> String,
        range: &dyn Fn(usize) -> Block,
    ) -> Result<(), ErrorKind> {
        let number = |v: String, max: usize| -> Result<usize, ErrorKind> {
            v.trim()
                .parse::<usize>()
                .ok()
                .filter(|n| *n <= max)
                .ok_or_else(|| ErrorKind::cmd(name, format!("enter a number from 0 to {max}")))
        };
        let s = &mut self.classic_settings.print;
        match p {
            P::Target(target) => {
                let file = match target {
                    Target::Printer => None,
                    Target::File => Some(with_ext(&text(0), "prn")),
                    Target::Encoded => Some(with_ext(&text(0), "pdf")),
                };
                s.file = match file {
                    Some(f)
                        if f.trim_end_matches(".prn")
                            .trim_end_matches(".pdf")
                            .is_empty() =>
                    {
                        return Err(ErrorKind::cmd(name, "enter a file name"));
                    }
                    Some(f) => Some((target, f, Vec::new())),
                    None => None,
                };
            }
            P::Range => s.setup.range = Some(range(0)),
            P::Header => s.setup.header = text(0),
            P::Footer => s.setup.footer = text(0),
            P::Margin(side) => {
                let (v, max) = match side {
                    Side::Left => (&mut s.text.left, 1000),
                    Side::Right => (&mut s.text.right, 1000),
                    Side::Top => (&mut s.text.top, 240),
                    Side::Bottom => (&mut s.text.bottom, 240),
                };
                *v = number(text(0), max)?;
                s.sync_margins();
            }
            P::NoMargins => {
                s.text.left = 0;
                s.text.top = 0;
                s.text.bottom = 0;
                s.text.right = 1000;
                s.setup.margins = lotus_print::Margins {
                    left: 0.0,
                    right: 0.0,
                    top: 0.0,
                    bottom: 0.0,
                };
            }
            P::Borders(cols) => {
                let b = range(0);
                if cols {
                    s.setup.title_cols = Some((b.start.col, b.end.col));
                } else {
                    s.setup.title_rows = Some((b.start.row, b.end.row));
                }
            }
            P::Frame(on) => s.setup.frame = on,
            P::Setup | P::Nothing | P::Back => {}
            P::PageLength => {
                let n = number(text(0), 1000)?;
                if n == 0 {
                    return Err(ErrorKind::cmd(name, "enter a number from 1 to 1000"));
                }
                s.text.page_length = n;
            }
            P::Formulas(on) => s.text.formulas = on,
            P::Formatted(on) => s.text.formatted = on,
            P::Landscape(on) => {
                s.setup.landscape = on;
                s.sync_margins();
            }
            P::Clear(what) => {
                let keep_file = s.file.take();
                match what {
                    Clear::All => *s = PrintSettings::default(),
                    Clear::Range => s.setup.range = None,
                    Clear::Borders => {
                        s.setup.title_cols = None;
                        s.setup.title_rows = None;
                        s.setup.frame = false;
                    }
                    Clear::Format => {
                        s.text = TextOptions::default();
                        s.setup.margins = Default::default();
                        s.setup.landscape = false;
                    }
                }
                s.file = keep_file;
            }
            P::Line => {
                if let Some((Target::File, _, buf)) = &mut s.file {
                    buf.push(b'\n');
                }
            }
            P::Page => {
                if let Some((Target::File, _, buf)) = &mut s.file {
                    buf.push(0x0C);
                }
            }
            P::Go => self.print_go(name)?,
            P::Quit => s.file = None,
        }
        Ok(())
    }

    fn print_go(&mut self, name: &str) -> Result<(), ErrorKind> {
        let s = self.classic_settings.print.clone();
        let Some(range) = s.setup.range else {
            return Err(ErrorKind::cmd(name, "no print range is set"));
        };
        let today = lotus_print::today();
        match &s.file {
            None => {
                let pages = lotus_print::paginate(self.wb, range.start.sheet, &s.setup, &today);
                let pdf = lotus_print::pdf::write(&pages);
                self.host
                    .print(&pdf, pages.len())
                    .map_err(|e| ErrorKind::cmd(name, e))?;
            }
            Some((Target::Encoded, file, _)) => {
                let pages = lotus_print::paginate(self.wb, range.start.sheet, &s.setup, &today);
                let pdf = lotus_print::pdf::write(&pages);
                self.host
                    .write_file(file, &pdf)
                    .map_err(|e| ErrorKind::cmd(name, e))?;
            }
            Some((_, file, buf)) => {
                let text = lotus_print::text::render(self.wb, range, &s.setup, &s.text, 1, &today);
                let mut all = buf.clone();
                all.extend_from_slice(text.as_bytes());
                self.host
                    .write_file(file, &all)
                    .map_err(|e| ErrorKind::cmd(name, e))?;
                if let Some((_, _, b)) = &mut self.classic_settings.print.file {
                    *b = all;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(with_ext("report", "prn"), "report.prn");
        assert_eq!(with_ext("report.txt", "prn"), "report.txt");
        assert_eq!(
            with_ext("c:\\out.dir\\report", "pdf"),
            "c:\\out.dir\\report.pdf"
        );
    }
}
