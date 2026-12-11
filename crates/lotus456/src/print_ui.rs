//! File > Print: page setup beside a preview of the pages, then Save as
//! PDF or Print. The preview draws the same pages the PDF is made from.

use crate::fonts::Faces;
use crate::paint;
use crate::session::Session;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use lotus_print::{Align, Fit, Item, Page, PageSetup, Paper};
use std::io::Write;

/// What the print window asks the app to do.
pub enum Outcome {
    /// Keep the window open.
    Open,
    /// Closed; the page setup to remember.
    Closed(PageSetup),
    /// A message for the status line, and the setup to remember.
    Done(PageSetup, String),
}

pub struct PrintWindow {
    setup: PageSetup,
    /// The range as typed (empty = the sheet's used area).
    range: String,
    title_rows: String,
    title_cols: String,
    percent: u16,
    page: usize,
    /// The pages for `laid_out`.
    pages: Vec<Page>,
    laid_out: Option<PageSetup>,
    error: Option<String>,
}

fn range_text(b: lotus_file::Block) -> String {
    format!("{}..{}", b.start, b.end)
}

impl PrintWindow {
    /// The window for `s`: its remembered setup, with the selection as the
    /// range when more than one cell is selected.
    pub fn new(s: &Session) -> Self {
        let mut setup = s.page_setup().clone();
        let sel = s.selection();
        if sel.start != sel.end {
            setup.range = Some(sel);
        }
        let percent = match setup.fit {
            Fit::Percent(p) => p,
            _ => 100,
        };
        PrintWindow {
            range: setup.range.map(range_text).unwrap_or_default(),
            title_rows: setup
                .title_rows
                .map(|(a, z)| format!("{}..{}", u32::from(a) + 1, u32::from(z) + 1))
                .unwrap_or_default(),
            title_cols: setup
                .title_cols
                .map(|(a, z)| {
                    format!(
                        "{}..{}",
                        lotus_file::address::letters(a),
                        lotus_file::address::letters(z)
                    )
                })
                .unwrap_or_default(),
            setup,
            percent,
            page: 0,
            pages: Vec::new(),
            laid_out: None,
            error: None,
        }
    }

    /// Read the typed fields into the setup; an error names the field.
    fn read_fields(&mut self, s: &Session) -> Result<(), String> {
        let sheet = s.sheet();
        self.setup.range = if self.range.trim().is_empty() {
            None
        } else {
            Some(
                lotus_print::parse_range(&s.wb, sheet, &self.range)
                    .ok_or_else(|| format!("Range: not a range: {}", self.range))?,
            )
        };
        self.setup.title_rows = if self.title_rows.trim().is_empty() {
            None
        } else {
            Some(parse_rows(&self.title_rows).ok_or("Title rows: use row numbers, like 1..2")?)
        };
        self.setup.title_cols = if self.title_cols.trim().is_empty() {
            None
        } else {
            Some(
                parse_cols(&self.title_cols)
                    .ok_or("Title columns: use column letters, like A..B")?,
            )
        };
        if let Fit::Percent(_) = self.setup.fit {
            self.setup.fit = Fit::Percent(self.percent);
        }
        Ok(())
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        s: &Session,
        faces: &Faces,
        tiles: &mut paint::Tiles,
    ) -> Outcome {
        self.error = self.read_fields(s).err();
        if self.laid_out.as_ref() != Some(&self.setup) {
            self.pages =
                lotus_print::paginate(&s.wb, s.sheet(), &self.setup, &lotus_print::today());
            self.laid_out = Some(self.setup.clone());
            self.page = self.page.min(self.pages.len().saturating_sub(1));
        }
        let mut outcome = Outcome::Open;
        let mut open = true;
        let screen = ctx.content_rect();
        egui::Window::new("Print")
            .open(&mut open)
            .collapsible(false)
            .default_size(screen.size() * 0.85)
            .default_pos(screen.min + screen.size() * 0.075)
            .show(ctx, |ui| {
                egui::Panel::left("print-setup")
                    .resizable(false)
                    .exact_size(250.0)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| self.settings(ui));
                    });
                egui::Panel::bottom("print-buttons").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let n = self.pages.len();
                        if ui.button("◀").clicked() {
                            self.page = self.page.saturating_sub(1);
                        }
                        ui.label(if n == 0 {
                            "Nothing to print".to_string()
                        } else {
                            format!("Page {} of {n}", self.page + 1)
                        });
                        if ui.button("▶").clicked() && self.page + 1 < n {
                            self.page += 1;
                        }
                        ui.separator();
                        let ready = n > 0 && self.error.is_none();
                        if ui
                            .add_enabled(ready, egui::Button::new("Save as PDF…"))
                            .clicked()
                        {
                            if let Some(m) = self.save_pdf(s) {
                                outcome = Outcome::Done(self.setup.clone(), m);
                            }
                        }
                        if ui.add_enabled(ready, egui::Button::new("Print")).clicked() {
                            outcome = Outcome::Done(self.setup.clone(), self.print());
                        }
                        if ui.button("Close").clicked() {
                            outcome = Outcome::Closed(self.setup.clone());
                        }
                    });
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    if let Some(p) = self.pages.get(self.page) {
                        preview(ui, p, faces, tiles);
                    }
                });
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            outcome = Outcome::Closed(self.setup.clone());
        }
        outcome
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        let field = |ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str| {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
        };
        field(ui, "Range", &mut self.range, "the sheet's used area");
        ui.separator();
        egui::ComboBox::from_label("Paper")
            .selected_text(self.setup.paper.name())
            .show_ui(ui, |ui| {
                for p in Paper::ALL {
                    ui.selectable_value(&mut self.setup.paper, p, p.name());
                }
            });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.setup.landscape, false, "Portrait");
            ui.radio_value(&mut self.setup.landscape, true, "Landscape");
        });
        ui.label("Size");
        ui.radio_value(&mut self.setup.fit, Fit::Actual, "Actual size");
        ui.radio_value(
            &mut self.setup.fit,
            Fit::Columns,
            "Fit all columns on a page",
        );
        ui.radio_value(&mut self.setup.fit, Fit::Page, "Fit all to one page");
        ui.horizontal(|ui| {
            let on = matches!(self.setup.fit, Fit::Percent(_));
            if ui.radio(on, "Percent").clicked() {
                self.setup.fit = Fit::Percent(self.percent);
            }
            ui.add(
                egui::DragValue::new(&mut self.percent)
                    .range(10..=400)
                    .suffix("%"),
            );
        });
        ui.separator();
        ui.label("Margins (inches)");
        let m = &mut self.setup.margins;
        egui::Grid::new("margins").show(ui, |ui| {
            for (name, v) in [
                ("Top", &mut m.top),
                ("Bottom", &mut m.bottom),
                ("Left", &mut m.left),
                ("Right", &mut m.right),
            ] {
                ui.label(name);
                let mut inches = *v / 72.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut inches)
                            .range(0.0..=3.0)
                            .speed(0.01)
                            .max_decimals(2),
                    )
                    .changed()
                {
                    *v = inches * 72.0;
                }
                ui.end_row();
            }
        });
        ui.separator();
        field(ui, "Header", &mut self.setup.header, "left|centre|right");
        field(ui, "Footer", &mut self.setup.footer, "|Page #|");
        ui.small("# page number, @ date, | parts, \\A1 a cell's text");
        ui.separator();
        field(ui, "Title rows", &mut self.title_rows, "e.g. 1..2");
        field(ui, "Title columns", &mut self.title_cols, "e.g. A");
        ui.checkbox(&mut self.setup.gridlines, "Grid lines");
        ui.checkbox(&mut self.setup.frame, "Column letters and row numbers");
        if let Some(e) = &self.error {
            ui.colored_label(Color32::DARK_RED, e);
        }
    }

    fn save_pdf(&self, s: &Session) -> Option<String> {
        let name = s
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
        let mut dialog = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{name}.pdf"));
        if let Some(dir) = s.path.as_ref().and_then(|p| p.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let path = dialog.save_file()?;
        Some(
            match std::fs::write(&path, lotus_print::pdf::write(&self.pages)) {
                Ok(()) => format!("Saved {} page(s) to {}", self.pages.len(), path.display()),
                Err(e) => format!("Could not save {}: {e}", path.display()),
            },
        )
    }

    fn print(&self) -> String {
        match send_to_printer(&lotus_print::pdf::write(&self.pages), self.pages.len()) {
            Ok(m) => m,
            Err(e) => format!("Could not print: {e}"),
        }
    }
}

/// Send a PDF to the default printer (CUPS `lp` on Linux and macOS); on
/// Windows, open it in the PDF viewer to print. Says what was done.
pub fn send_to_printer(pdf: &[u8], pages: usize) -> Result<String, String> {
    #[cfg(windows)]
    {
        let mut file = tempfile::Builder::new()
            .prefix("lotus456-")
            .suffix(".pdf")
            .tempfile()
            .map_err(|e| e.to_string())?;
        file.write_all(pdf).map_err(|e| e.to_string())?;
        let path = file.into_temp_path();
        let path = path.keep().map_err(|e| e.to_string())?;
        let launch = std::process::Command::new("powershell.exe")
            .env("LOTUS456_PRINT_PDF", &path)
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "try { Start-Process -FilePath $env:LOTUS456_PRINT_PDF -Wait -ErrorAction Stop } finally { Remove-Item -LiteralPath $env:LOTUS456_PRINT_PDF -Force }"])
            .spawn();
        if let Err(e) = launch {
            let _ = std::fs::remove_file(path);
            return Err(e.to_string());
        }
        Ok(format!("Sent {pages} page(s) to the PDF viewer to print"))
    }
    #[cfg(not(windows))]
    {
        use std::process::{Command, Stdio};
        let mut child = Command::new("lp")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| format!("lp: {e}; use File > Print > Save as PDF"))?;
        let input = child.stdin.take().unwrap().write_all(pdf);
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        input.map_err(|e| e.to_string())?;
        Ok(format!("Sent {pages} page(s) to the printer"))
    }
}

fn parse_rows(t: &str) -> Option<(u16, u16)> {
    let (a, z) = t.split_once("..").unwrap_or((t, t));
    let n = |s: &str| u16::try_from(s.trim().parse::<u32>().ok()?.checked_sub(1)?).ok();
    Some((n(a)?, n(z)?))
}

fn parse_cols(t: &str) -> Option<(u8, u8)> {
    let (a, z) = t.split_once("..").unwrap_or((t, t));
    let c = |s: &str| {
        format!("{}1", s.trim())
            .parse::<lotus_file::Address>()
            .ok()
            .map(|a| a.col)
    };
    Some((c(a)?, c(z)?))
}

/// Draw `page` as large as fits, on a grey desk.
fn preview(ui: &mut egui::Ui, page: &Page, faces: &Faces, tiles: &mut paint::Tiles) {
    let (area, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0.0, Color32::from_gray(0x90));
    let k = ((area.width() - 24.0) / page.width).min((area.height() - 24.0) / page.height);
    if k <= 0.0 {
        return;
    }
    let size = Vec2::new(page.width, page.height) * k;
    let paper = Rect::from_center_size(area.center(), size);
    painter.rect_filled(
        paper.translate(Vec2::splat(3.0)),
        0.0,
        Color32::from_gray(0x60),
    );
    painter.rect_filled(paper, 0.0, Color32::WHITE);
    let at = |x: f32, y: f32| paper.min + Vec2::new(x, y) * k;
    let rect = |r: &lotus_print::Rect| Rect::from_min_max(at(r.x0, r.y0), at(r.x1, r.y1));
    let painter = painter.with_clip_rect(paper);
    for item in &page.items {
        match item {
            Item::Fill { rect: r, fill } => paint::fill(&painter, tiles, rect(r), *fill),
            Item::Shade { rect: r } => {
                painter.rect_filled(rect(r), 0.0, Color32::from_gray(0xEE));
            }
            Item::Rule { from, to } => {
                painter.line_segment(
                    [at(from.0, from.1), at(to.0, to.1)],
                    Stroke::new(1.0, Color32::from_gray(0xC0)),
                );
            }
            Item::Chart {
                rect: r,
                clip,
                data,
                unit,
            } => {
                let p = painter.with_clip_rect(rect(clip).intersect(paper));
                crate::chart_paint::draw(&p, rect(r), data, unit * k);
            }
            Item::Border { from, to, line, .. } => {
                paint::line(&painter, at(from.0, from.1), at(to.0, to.1), *line);
            }
            Item::Text {
                rect: r,
                clip,
                text,
                align,
                font,
                rgb: [cr, cg, cb],
            } => {
                let ink = Color32::from_rgb(*cr, *cg, *cb);
                let (family, faux_bold) = faces.family(font.typeface.as_deref(), font.bold);
                let mut job = egui::text::LayoutJob::single_section(
                    text.clone(),
                    egui::TextFormat {
                        font_id: FontId::new((font.size * k).max(1.0), family),
                        color: ink,
                        italics: font.italic,
                        underline: if font.underline {
                            Stroke::new(1.0, ink)
                        } else {
                            Stroke::NONE
                        },
                        ..Default::default()
                    },
                );
                job.wrap.max_rows = 1;
                let galley = painter.layout_job(job);
                let cell = rect(r);
                let pad = 2.0 * k;
                let (anchor, pos) = match align {
                    Align::Left => (
                        Align2::LEFT_CENTER,
                        Pos2::new(cell.left() + pad, cell.center().y),
                    ),
                    Align::Right => (
                        Align2::RIGHT_CENTER,
                        Pos2::new(cell.right() - pad, cell.center().y),
                    ),
                    Align::Center => (Align2::CENTER_CENTER, cell.center()),
                };
                let origin = anchor.anchor_size(pos, galley.size()).min;
                let p = painter.with_clip_rect(rect(clip).intersect(paper));
                p.galley(origin, galley.clone(), ink);
                if faux_bold {
                    p.galley(origin + Vec2::new(0.6, 0.0), galley, ink);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_title_row_displays() {
        let mut s = Session::default();
        let mut setup = s.page_setup().clone();
        setup.title_rows = Some((u16::MAX - 1, u16::MAX));
        s.set_page_setup(setup);
        assert_eq!(PrintWindow::new(&s).title_rows, "65535..65536");
    }

    #[test]
    fn final_title_row_parses() {
        let s = Session::default();
        let mut window = PrintWindow::new(&s);
        window.title_rows = "65535..65536".into();
        window.read_fields(&s).unwrap();
        assert_eq!(window.setup.title_rows, Some((u16::MAX - 1, u16::MAX)));
        window.title_rows = "65537".into();
        assert!(window.read_fields(&s).is_err());
    }

    #[test]
    fn titles_as_typed() {
        assert_eq!(parse_rows("1..2"), Some((0, 1)));
        assert_eq!(parse_rows("3"), Some((2, 2)));
        assert_eq!(parse_rows("0"), None);
        assert_eq!(parse_cols("a..c"), Some((0, 2)));
        assert_eq!(parse_cols("B"), Some((1, 1)));
        assert_eq!(parse_cols("1"), None);
    }
}
