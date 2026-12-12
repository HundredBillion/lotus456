//! The Lotus 456 window: menus, the edit line, sheet tabs, the worksheet
//! grid and the status bar. All changes go through [`Session`].

use crate::macro_run;
use crate::paint;
use crate::print_ui::{Outcome, PrintWindow};
use crate::session::{Mode, Session, LAST_COL, LAST_ROW};
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2,
};
use lotus_calc::Engine;
use lotus_file::colors::{Fill, Line, LineStyle};
use lotus_file::{address::letters, Address, Edges, HAlign, LabelPrefix, StyleChange};
use std::path::PathBuf;

const ROW_HEADER_W: f32 = 48.0;
const COL_HEADER_H: f32 = 20.0;
/// Screen pixels per point (96 dpi).
const PX_PER_PT: f32 = 96.0 / 72.0;
const GRID: Color32 = Color32::from_rgb(0xD0, 0xD0, 0xD0);
const HEADER_BG: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xEE);
const SELECTION: Color32 = Color32::from_rgba_premultiplied(0x33, 0x66, 0xCC, 0x30);

pub struct App {
    s: Session,
    updates: crate::updates::Updates,
    handoff: Option<std::sync::mpsc::Receiver<std::io::Result<()>>>,
    opened: bool,
    /// Top-left cell shown, per sheet.
    top: Vec<(u16, u8)>,
    message: Option<String>,
    end_mode: bool,
    goto: Option<String>,
    confirm_close: Option<AfterClose>,
    allow_close: bool,
    /// Close the window at the next frame (the file has closed).
    exit_now: bool,
    /// What to do once the file's close events let it close.
    after_close: Option<AfterClose>,
    /// Whether to save, as a script that closed the file said.
    close_save: Option<bool>,
    /// The edit line's text while it has the keyboard.
    edit_buf: String,
    /// Rows and columns that fit on screen (from the last frame).
    visible: (u16, u8),
    frames: u32,
    tiles: paint::Tiles,
    faces: crate::fonts::Faces,
    /// The line Style > Borders draws.
    border: Line,
    /// What is typed in a running macro's dialog.
    macro_input: Option<String>,
    /// A script dialog's typing between frames.
    dialog_bufs: crate::script_dialog::DialogBufs,
    /// File > Print, while open.
    print: Option<PrintWindow>,
    /// A save waiting for the user to agree to leave things out (Save As
    /// when true).
    /// A save waiting for the user to agree to what it leaves out: the
    /// file, and what.
    confirm_loss: Option<(std::path::PathBuf, Vec<String>)>,
    /// File > User Setup > 1-2-3 Preferences, while open: the choices.
    prefs: Option<crate::prefs::Prefs>,
    /// Chart > Chart Properties, while open.
    chart_window: Option<crate::chart_ui::ChartWindow>,
    /// Range > Version Manager, while open.
    version_window: Option<crate::versions_ui::VersionWindow>,
}

/// For checking the window without a person: with LOTUS456_SCREENSHOT set
/// to a file name, the app saves a picture of its window there (PPM) a few
/// frames after starting, and exits.
fn screenshot_when_asked(ctx: &egui::Context, frame_no: u32) {
    let Some(path) = std::env::var_os("LOTUS456_SCREENSHOT") else {
        return;
    };
    ctx.request_repaint();
    // LOTUS456_SHOT_FRAME: a later frame, for a script's dialog to come up.
    let at = std::env::var("LOTUS456_SHOT_FRAME")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(5);
    if frame_no != at {
        return;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
        egui::ScreenshotCallback::new(move |img| {
            let [w, h] = img.size;
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in &img.pixels {
                out.extend_from_slice(&[p.r(), p.g(), p.b()]);
            }
            let _ = std::fs::write(&path, out);
            std::process::exit(0);
        }),
    ));
}

impl App {
    pub fn new(path: Option<PathBuf>) -> Self {
        let opening = path.is_some();
        let (s, message) = match path {
            Some(p) => match Session::open(&p) {
                Ok(s) => {
                    let m = autoexec_note(&s);
                    (s, m)
                }
                Err(e) => (Session::default(), Some(e)),
            },
            None => (Session::default(), None),
        };
        App {
            opened: !opening || s.path.is_some(),
            s,
            updates: Default::default(),
            handoff: None,
            top: Vec::new(),
            message,
            end_mode: false,
            goto: None,
            confirm_close: None,
            allow_close: false,
            exit_now: false,
            after_close: None,
            close_save: None,
            edit_buf: String::new(),
            visible: (20, 8),
            frames: 0,
            tiles: paint::Tiles::default(),
            faces: Default::default(),
            border: Line {
                color: 0xEF,
                style: LineStyle::Thin,
            },
            macro_input: None,
            dialog_bufs: Default::default(),
            print: None,
            confirm_loss: None,
            prefs: None,
            chart_window: None,
            version_window: None,
        }
    }

    /// Range > Version Manager.
    fn versions_window(&mut self, ctx: &egui::Context) {
        use crate::versions_ui::Outcome;
        let Some(mut w) = self.version_window.take() else {
            return;
        };
        let names = self.s.range_names();
        match w.show(ctx, &names, self.s.versions()) {
            Outcome::Open => self.version_window = Some(w),
            Outcome::Closed => {}
            Outcome::Do(a) => {
                let r = self.s.version_action(a);
                self.report(r);
                self.version_window = Some(w);
            }
        }
    }

    /// File > User Setup > 1-2-3 Preferences: the Dates options, kept
    /// for the next run (crate::prefs).
    fn prefs_window(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.prefs else {
            return;
        };
        let mut done = None;
        egui::Window::new("1-2-3 Preferences")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Dates").strong());
                ui.radio_value(
                    &mut p.sliding_years,
                    true,
                    "Interpret entry of 2-digit years using sliding window around system date",
                );
                ui.radio_value(
                    &mut p.sliding_years,
                    false,
                    "Interpret entry of 2-digit years as 20th century (1900 - 1999)",
                );
                ui.checkbox(
                    &mut p.four_digit_years,
                    "Always display 4-digit years in dates",
                );
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
        self.prefs = Some(p);
        match done {
            Some(true) => {
                self.prefs = None;
                p.apply();
                let r = p.save();
                self.report(r);
            }
            Some(false) => self.prefs = None,
            None => {}
        }
    }

    fn report(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.message = Some(e);
        }
    }

    fn top(&mut self) -> (u16, u8) {
        let i = self.s.sheet() as usize;
        if self.top.len() <= i {
            self.top.resize(i + 1, (0, 0));
        }
        self.top[i]
    }

    fn set_top(&mut self, t: (u16, u8)) {
        let i = self.s.sheet() as usize;
        self.top();
        self.top[i] = t;
    }

    /// Points to pixels: 1-2-3 9 lays a sheet out at 96 dots an inch.
    fn col_px(&self, col: u8) -> f32 {
        lotus_print::sheet::col_width(&self.s.wb, self.s.sheet(), col) * PX_PER_PT
    }

    fn row_px(&self, row: u16) -> f32 {
        lotus_print::sheet::row_height(&self.s.wb, self.s.sheet(), row) * PX_PER_PT
    }

    fn col_chars(&self, col: u8) -> usize {
        lotus_print::sheet::col_chars(&self.s.wb, self.s.sheet(), col)
    }

    // ---------------------------------------------------------- files --

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("1-2-3 files", &["123", "12m", "wk4", "wk3", "wk1", "wks"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.close_then(AfterClose::Open(p));
        }
    }

    fn open_path(&mut self, p: &std::path::Path) {
        match Session::open(p) {
            Ok(s) => {
                self.message = autoexec_note(&s);
                self.s = s;
                self.top.clear();
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Close the file, then do `a`: first the file's close events, if
    /// its scripts are loaded (PreClose can keep it open; see
    /// [`Session::begin_close`]).
    fn close_then(&mut self, a: AfterClose) {
        if self.s.running.is_some() {
            self.message = Some("Finish or stop the macro before closing the workbook.".into());
            return;
        }
        if let Err(e) = self.s.commit() {
            self.message = Some(e);
            return;
        }
        if self.s.begin_close() {
            self.after_close = Some(a);
        } else {
            self.finish_close(a, None);
        }
    }

    /// The close events let the file close: `save` as a script said
    /// (None: ask, when closing the window with changes).
    fn finish_close(&mut self, a: AfterClose, save: Option<bool>) {
        if matches!(a, AfterClose::Restart) {
            if self.s.running.is_some() || self.s.in_menu() {
                self.message = Some("Finish the active command before restarting.".into());
                return;
            }
            if let Err(e) = self.s.commit() {
                self.message = Some(e);
                return;
            }
            if self.s.dirty {
                self.confirm_close = Some(a);
                return;
            }
            let args = self
                .s
                .path
                .iter()
                .map(|p| p.as_os_str().to_owned())
                .collect::<Vec<_>>();
            let (tx, rx) = std::sync::mpsc::channel();
            self.handoff = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(crate::updates::start_installed(args));
            });
            return;
        }
        if save == Some(true) {
            self.save(false);
            if self.confirm_loss.is_some() {
                self.confirm_close = Some(a);
                return;
            }
            if self.s.dirty {
                return;
            }
        }
        match a {
            action if save.is_none() && self.s.dirty => self.confirm_close = Some(action),
            AfterClose::Restart => unreachable!(),
            AfterClose::Exit => self.exit_now = true,
            AfterClose::New => {
                self.s = Session::default();
                self.top.clear();
            }
            AfterClose::Open(p) => self.open_path(&p),
        }
    }

    fn complete_close_save(&mut self) {
        if let Some(action) = self.confirm_close.take() {
            if !self.s.dirty {
                self.finish_close(action, Some(false));
            }
        }
    }

    /// What the file's scripts said about closing it, once they end.
    fn close_step(&mut self) {
        use crate::session::CloseStep;
        match self.s.close_step.take() {
            None => {}
            Some(CloseStep::Go(save)) => {
                let save = save.or(self.close_save.take());
                if let Some(a) = self.after_close.take() {
                    self.finish_close(a, save);
                }
            }
            Some(CloseStep::Stay) => {
                self.after_close = None;
                self.close_save = None;
                self.message = Some("The file's script kept it open.".into());
            }
            // A script closed the file: as if the user had (its close
            // events first), leaving an empty workbook.
            Some(CloseStep::Asked(save)) => {
                self.close_save = save;
                self.close_then(AfterClose::New);
            }
        }
    }

    fn open_chart_window(&mut self) {
        if let Some(k) = self.s.chart {
            if let Some(c) = self.s.wb.charts().get(k) {
                self.chart_window = Some(crate::chart_ui::ChartWindow::new(k, c.spec()));
            }
        }
    }

    fn open_print(&mut self) {
        let r = self.s.commit();
        self.report(r);
        self.print = Some(PrintWindow::new(&self.s));
    }

    fn save(&mut self, ask: bool) {
        let path = if ask || self.s.path.is_none() {
            match rfd::FileDialog::new()
                .add_filter("1-2-3 9 (.123)", &["123"])
                .add_filter("1-2-3 Release 4/5 (.wk4)", &["wk4"])
                .add_filter("1-2-3 Release 3 (.wk3)", &["wk3"])
                .add_filter("1-2-3 Release 2 (.wk1)", &["wk1"])
                .set_file_name(
                    self.s
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map_or("Untitled.123".into(), |n| n.to_string_lossy().into_owned()),
                )
                .save_file()
            {
                Some(p) => Some(p),
                None => return,
            }
        } else {
            None
        };
        match self.s.save_target(path.as_deref()) {
            Ok((path, format)) => {
                let lose = self.s.would_lose(format);
                if lose.is_empty() {
                    self.save_to(&path);
                } else {
                    self.confirm_loss = Some((path, lose));
                }
            }
            Err(e) => self.message = Some(e),
        }
    }

    fn save_to(&mut self, path: &std::path::Path) {
        match self.s.save(Some(path)) {
            Ok(p) => self.message = Some(format!("Saved {}", p.display())),
            Err(e) => self.message = Some(e),
        }
    }

    // ------------------------------------------------------- keyboard --

    fn grid_keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        if self.s.running.is_some() {
            self.macro_keys(&events);
            return;
        }
        if self.s.in_menu() {
            self.menu_events(&events);
            return;
        }
        // Alt+letter is a macro key, not typing.
        let alt = ctx.input(|i| i.modifiers.alt && !i.modifiers.command);
        for ev in events {
            match ev {
                egui::Event::Text(_) if alt => {}
                egui::Event::Text(t) => {
                    for c in t.chars() {
                        if self.s.in_menu() {
                            // Keys typed after "/" in the same frame.
                            self.s.menu_keys(&macro_char(c));
                            continue;
                        }
                        if self.s.mode == Mode::Ready && (c == '/' || c == '<') {
                            self.s.open_menu();
                            continue;
                        }
                        self.s.type_char(c);
                    }
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => self.key(key, modifiers),
                // Ctrl+C, Ctrl+X, Ctrl+V (and the system's own keys).
                egui::Event::Copy if self.s.mode == Mode::Ready => {
                    ctx.copy_text(self.s.copy());
                }
                egui::Event::Cut if self.s.mode == Mode::Ready => {
                    ctx.copy_text(self.s.cut());
                }
                egui::Event::Paste(t) => {
                    if self.s.mode == Mode::Ready {
                        let r = self.s.paste(Some(&t));
                        self.report(r);
                    } else {
                        // Into the entry being typed.
                        for c in t.chars().filter(|c| !c.is_control()) {
                            self.s.type_char(c);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// While a macro waits for {GET}: the next key, in macro notation.
    fn macro_keys(&mut self, events: &[egui::Event]) {
        let Some(run) = self.s.running.as_mut() else {
            return;
        };
        // Ctrl+Break stops it, as in 1-2-3.
        let brk = events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::Pause,
                    pressed: true,
                    ..
                }
            )
        });
        if brk {
            run.stop();
            return;
        }
        if !matches!(run.asking, Some(macro_run::Request::Key)) {
            return;
        }
        for ev in events {
            let k = match ev {
                egui::Event::Text(t) => t.chars().next().map(macro_char),
                egui::Event::Key {
                    key, pressed: true, ..
                } => key_name(*key).map(String::from),
                _ => None,
            };
            if let Some(k) = k {
                run.answer(macro_run::Answer::Text(Some(k)));
                return;
            }
        }
    }

    /// The dialog for a running macro's question.
    fn macro_dialog(&mut self, ctx: &egui::Context) {
        use macro_run::{Answer, Request};
        let Some(run) = self.s.running.as_mut() else {
            return;
        };
        let title = format!("Macro {}", run.name);
        let Some(req) = run.asking.clone() else {
            // Working: say so, the window keeps drawing.
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
            return;
        };
        if let Request::Files(ask) = &req {
            // The native dialog: it blocks this frame until answered.
            let mut f = rfd::FileDialog::new();
            if !ask.title.is_empty() {
                f = f.set_title(&ask.title);
            }
            if let Some(d) = &self.s.path.as_ref().and_then(|p| p.parent()) {
                f = f.set_directory(d);
            }
            for (name, pats) in &ask.filters {
                let exts: Vec<String> = pats
                    .split(';')
                    .filter_map(|p| p.trim().strip_prefix("*."))
                    // `*.wk*` cannot be said to the dialog: left out.
                    .filter(|e| !e.is_empty() && !e.contains(['*', '?']))
                    .map(String::from)
                    .collect();
                if !exts.is_empty() {
                    f = f.add_filter(name, &exts);
                }
            }
            let chosen = if ask.save {
                f.save_file().map(|p| vec![p])
            } else if ask.multiple {
                f.pick_files()
            } else {
                f.pick_file().map(|p| vec![p])
            };
            run.answer(Answer::Files(chosen));
            return;
        }
        if let Request::Dialog(d) = &req {
            if let Some(a) = crate::script_dialog::show(ctx, d, &mut self.dialog_bufs) {
                run.answer(Answer::Dialog(a));
            }
            return;
        }
        let mut answer = None;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 80.0))
            .show(ctx, |ui| match &req {
                Request::Prompt { prompt, default } => {
                    ui.label(prompt.as_str());
                    let buf = self.macro_input.get_or_insert_with(|| default.clone());
                    let r = ui.text_edit_singleline(buf);
                    r.request_focus();
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked()
                            || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                        {
                            answer = Some(Answer::Text(Some(buf.clone())));
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            answer = Some(Answer::Text(None));
                        }
                    });
                }
                Request::Alert(message) => {
                    ui.label(message.as_str());
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                            answer = Some(Answer::Ok(true));
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            answer = Some(Answer::Ok(false));
                        }
                    });
                }
                Request::Message {
                    text,
                    title,
                    buttons,
                } => {
                    if !title.is_empty() {
                        ui.label(egui::RichText::new(title.as_str()).strong());
                    }
                    ui.label(text.as_str());
                    let default = lotus_macro::message_default(*buttons);
                    ui.horizontal(|ui| {
                        for &(name, code) in lotus_macro::message_buttons(*buttons) {
                            let mut b = egui::Button::new(name);
                            if code == default {
                                b = b.selected(true);
                            }
                            if ui.add(b).clicked() {
                                answer = Some(Answer::Button(code));
                            }
                        }
                    });
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        answer = Some(Answer::Button(default));
                    } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                        if let Some(c) = lotus_macro::message_escape(*buttons) {
                            answer = Some(Answer::Button(c));
                        }
                    }
                }
                Request::Pause => {
                    ui.label("The macro is waiting for you to type an entry ({?}); ENTER ends it");
                    let buf = self.macro_input.get_or_insert_with(String::new);
                    let r = ui.text_edit_singleline(buf);
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        answer = Some(Answer::Text(Some(buf.clone())));
                    }
                }
                Request::Key => {
                    ui.label("The macro is waiting for a key ({GET})");
                }
                Request::Dialog(_) | Request::Files(_) => {}
                Request::Menu(items) => {
                    for (i, it) in items.iter().enumerate() {
                        if ui
                            .button(egui::RichText::new(&it.name).strong())
                            .on_hover_text(&it.description)
                            .clicked()
                        {
                            answer = Some(Answer::Choice(Some(i)));
                        }
                        if !it.description.is_empty() {
                            ui.label(egui::RichText::new(&it.description).weak());
                        }
                    }
                    if ui.button("Cancel (ESC)").clicked()
                        || ui.input(|i| i.key_pressed(Key::Escape))
                    {
                        answer = Some(Answer::Choice(None));
                    }
                }
            });
        if let Some(a) = answer {
            self.macro_input = None;
            if let Some(run) = self.s.running.as_mut() {
                run.answer(a);
            }
        }
    }

    /// Keys while the Classic menu is open, passed on in macro notation.
    fn menu_events(&mut self, events: &[egui::Event]) {
        for ev in events {
            let keys = match ev {
                egui::Event::Text(t) => t.chars().map(macro_char).collect(),
                egui::Event::Key {
                    key, pressed: true, ..
                } => match key {
                    Key::Enter => "~",
                    Key::Escape => "{ESC}",
                    Key::Backspace => "{BS}",
                    Key::ArrowUp => "{UP}",
                    Key::ArrowDown => "{DOWN}",
                    Key::ArrowLeft => "{LEFT}",
                    Key::ArrowRight => "{RIGHT}",
                    Key::Home => "{HOME}",
                    Key::End => "{END}",
                    Key::PageUp => "{PGUP}",
                    Key::PageDown => "{PGDN}",
                    _ => continue,
                }
                .to_string(),
                _ => continue,
            };
            self.s.menu_keys(&keys);
            if let Some(m) = self.s.menu_message.take() {
                self.message = Some(m);
            }
            if !self.s.in_menu() {
                break;
            }
        }
    }

    fn key(&mut self, key: Key, m: Modifiers) {
        let shift = m.shift;
        let end = std::mem::take(&mut self.end_mode);
        let mv = |app: &mut App, dr: i32, dc: i32| {
            let r = if end {
                app.s.end_move(dr, dc, shift)
            } else {
                app.s.move_by(dr, dc, shift)
            };
            app.report(r);
        };
        match key {
            Key::ArrowDown => mv(self, 1, 0),
            Key::ArrowUp => mv(self, -1, 0),
            Key::ArrowLeft => mv(self, 0, -1),
            Key::ArrowRight => mv(self, 0, 1),
            Key::Tab => mv(self, 0, if shift { -1 } else { 1 }),
            Key::PageDown if m.command => {
                let r = self.s.go_sheet(self.s.sheet().saturating_sub(1));
                self.report(r);
            }
            Key::PageUp if m.command => {
                let r = self.s.go_sheet(self.s.sheet().saturating_add(1));
                self.report(r);
            }
            Key::PageDown => mv(self, 20, 0),
            Key::PageUp => mv(self, -20, 0),
            Key::Home => {
                let r = self.s.commit();
                self.report(r);
                let sh = self.s.sheet();
                self.s.go(Address::new(sh, 0, 0), shift);
            }
            Key::End => self.end_mode = true,
            Key::Enter => {
                let r = self.s.commit();
                self.report(r);
            }
            Key::Escape if self.s.chart.is_some() => self.s.chart = None,
            Key::Escape => self.s.cancel(),
            Key::Backspace => self.s.backspace(),
            Key::Delete if self.s.chart.is_some() && self.s.mode == Mode::Ready => {
                if let Some(k) = self.s.chart {
                    self.s.delete_chart(k);
                }
            }
            Key::Delete => {
                if self.s.mode == Mode::Ready {
                    self.s.clear();
                }
            }
            Key::F2 => self.s.start_edit(),
            Key::F5 => self.goto = Some(String::new()),
            // Alt+letter runs the \letter macro, as in 1-2-3.
            k if m.alt && !m.command && key_letter(k).is_some() => {
                let name = format!("\\{}", key_letter(k).unwrap());
                if self.s.wb.name(&name).is_some() {
                    let r = self.s.start_macro(&name);
                    self.report(r);
                }
            }
            Key::B if m.command => {
                let r = self.s.toggle(1);
                self.report(r);
            }
            Key::I if m.command => {
                let r = self.s.toggle(2);
                self.report(r);
            }
            Key::U if m.command => {
                let r = self.s.toggle(4);
                self.report(r);
            }
            Key::Z if m.command => self.s.undo(),
            Key::Y if m.command => self.s.redo(),
            Key::S if m.command => self.save(false),
            Key::O if m.command => self.open_dialog(),
            Key::P if m.command => self.open_print(),
            _ => {}
        }
    }

    /// Keep the pointer on screen.
    fn scroll_to_pointer(&mut self, rows_visible: u16, cols_visible: u8) {
        let (mut tr, mut tc) = self.top();
        let p = self.s.pointer;
        if p.row < tr {
            tr = p.row;
        } else if p.row >= tr.saturating_add(rows_visible) {
            tr = p.row - rows_visible.saturating_sub(1);
        }
        if p.col < tc {
            tc = p.col;
        } else if p.col >= tc.saturating_add(cols_visible) {
            tc = p.col - cols_visible.saturating_sub(1);
        }
        self.set_top((tr, tc));
    }

    // ----------------------------------------------------------- menus --

    fn menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() {
                    self.close_then(AfterClose::New);
                }
                if ui.button("Open…  Ctrl+O").clicked() {
                    self.open_dialog();
                }
                if ui.button("Save  Ctrl+S").clicked() {
                    self.save(false);
                }
                if ui.button("Save As…").clicked() {
                    self.save(true);
                }
                ui.separator();
                if ui.button("Print…  Ctrl+P").clicked() {
                    self.open_print();
                }
                ui.separator();
                ui.menu_button("User Setup", |ui| {
                    if ui.button("1-2-3 Preferences…").clicked() {
                        self.prefs = Some(crate::prefs::Prefs::current());
                    }
                });
                ui.separator();
                if ui.button("Exit").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui
                    .add_enabled(self.s.can_undo(), egui::Button::new("Undo  Ctrl+Z"))
                    .clicked()
                {
                    self.s.undo();
                }
                if ui.button("Redo  Ctrl+Y").clicked() {
                    self.s.redo();
                }
                ui.separator();
                if ui.button("Cut  Ctrl+X").clicked() {
                    ctx.copy_text(self.s.cut());
                }
                if ui.button("Copy  Ctrl+C").clicked() {
                    ctx.copy_text(self.s.copy());
                }
                if ui.button("Paste  Ctrl+V").clicked() {
                    let r = self.s.paste(None);
                    self.report(r);
                }
                if ui.button("Clear  Del").clicked() {
                    self.s.clear();
                }
                if ui.button("Go To…  F5").clicked() {
                    self.goto = Some(String::new());
                }
            });
            ui.menu_button("Range", |ui| {
                ui.menu_button("Number Format", |ui| {
                    for (name, code) in [
                        ("General", Some(0x71)),
                        ("Fixed 2", Some(0x02)),
                        ("Comma 0", Some(0x40)),
                        ("Comma 2", Some(0x42)),
                        ("Currency 2", Some(0x22)),
                        ("Percent 0", Some(0x30)),
                        ("Percent 2", Some(0x32)),
                        ("Scientific 2", Some(0x12)),
                        ("Date 31-Dec-99", Some(0x72)),
                        ("Date 12/31/99", Some(0x79)),
                        ("Time 11:59:59 PM", Some(0x77)),
                        ("Text (show formulas)", Some(0x75)),
                        ("Reset", None),
                    ] {
                        if ui.button(name).clicked() {
                            self.s.set_format(code);
                        }
                    }
                });
                ui.menu_button("Align Labels", |ui| {
                    for (name, p) in [
                        ("Left", LabelPrefix::Left),
                        ("Center", LabelPrefix::Center),
                        ("Right", LabelPrefix::Right),
                    ] {
                        if ui.button(name).clicked() {
                            self.s.align_labels(p);
                        }
                    }
                });
                // 1-2-3's Range > Version > Version Manager.
                if ui.button("Version Manager...").clicked() {
                    let names = self.s.range_names();
                    let at = self.s.selection().start;
                    // The named range the pointer is in, else the first
                    // with versions, else the first.
                    let v = self.s.versions();
                    let range = names
                        .iter()
                        .find(|n| self.s.name_block(n).is_some_and(|b| b.contains(at)))
                        .or_else(|| names.iter().find(|n| v.range(n).is_some()))
                        .or(names.first())
                        .cloned()
                        .unwrap_or_default();
                    self.version_window = Some(crate::versions_ui::VersionWindow::new(range));
                    ui.close();
                }
                // 1-2-3's Range > Version > Version Groups > Show.
                let groups = self.s.version_groups();
                if !groups.is_empty() {
                    ui.menu_button("Show Version Group", |ui| {
                        for g in groups {
                            if ui.button(&g).clicked() {
                                let r = self.s.show_version_group(&g);
                                self.report(r);
                            }
                        }
                    });
                }
            });
            ui.menu_button("Style", |ui| self.style_menu(ui));
            ui.menu_button("Macro", |ui| {
                let macros = self.s.macros();
                if macros.is_empty() {
                    ui.label("This file has no macros");
                }
                for (name, first) in macros {
                    let mut line: String = first.chars().take(40).collect();
                    if first.chars().count() > 40 {
                        line.push('…');
                    }
                    let key = match name.strip_prefix('\\') {
                        Some(k) if k.len() == 1 && k != "0" => format!("  Alt+{k}"),
                        _ => String::new(),
                    };
                    if ui.button(format!("{name}{key}    {line}")).clicked() {
                        let r = self.s.start_macro(&name);
                        self.report(r);
                        ui.close();
                    }
                }
                // The subs of the file's global script (LotusScript), as
                // 1-2-3's Edit > Scripts & Macros > Run lists them.
                let subs = self.s.script_subs();
                if self.s.has_opened_script() {
                    ui.separator();
                    if ui
                        .button("Run Opened Script")
                        .on_hover_text("Run the script 1-2-3 runs when this file opens")
                        .clicked()
                    {
                        let r = self.s.run_opened_script();
                        self.report(r);
                        ui.close();
                    }
                }
                if !subs.is_empty() {
                    ui.separator();
                    ui.menu_button("Run Script", |ui| {
                        for name in subs {
                            if ui.button(&name).clicked() {
                                let r = self.s.start_script(&name);
                                self.report(r);
                                ui.close();
                            }
                        }
                    });
                }
            });
            ui.menu_button("Chart", |ui| {
                ui.menu_button("New Chart of Selection", |ui| {
                    for (t, name) in crate::chart_ui::TYPES {
                        if ui.button(name).clicked() {
                            let r = self.s.new_chart(t);
                            self.report(r);
                            ui.close();
                        }
                    }
                });
                let k = self.s.chart;
                if ui
                    .add_enabled(k.is_some(), egui::Button::new("Chart Properties…"))
                    .clicked()
                {
                    self.open_chart_window();
                }
                if ui
                    .add_enabled(k.is_some(), egui::Button::new("Delete Chart"))
                    .clicked()
                {
                    if let Some(k) = k {
                        self.s.delete_chart(k);
                    }
                }
            });
            ui.menu_button("Sheet", |ui| {
                if ui.button("Insert Sheet").clicked() {
                    let result = self.s.insert_sheet();
                    self.report(result);
                }
                if ui.button("Delete Sheet").clicked() {
                    self.s.delete_sheet();
                }
                ui.separator();
                if ui.button("Insert Rows").clicked() {
                    let r = self.s.insert_rows();
                    self.report(r);
                }
                if ui.button("Delete Rows").clicked() {
                    self.s.delete_rows();
                }
                if ui.button("Insert Columns").clicked() {
                    let r = self.s.insert_columns();
                    self.report(r);
                }
                if ui.button("Delete Columns").clicked() {
                    self.s.delete_columns();
                }
            });
            // Menus a script added to 1-2-3's menu bar (as scripts.123's
            // Opened script adds its Script menu), after 1-2-3's own.
            let mut chosen = None;
            for id in self.s.script_menus.added() {
                let m = &self.s.script_menus.menus[id];
                ui.menu_button(lotus_macro::menus::plain(&m.text), |ui| {
                    chosen = script_menu(ui, &self.s.script_menus, id).or(chosen.take());
                })
                .response
                .on_hover_text(m.prompt.as_str());
            }
            if let Some(sub) = chosen {
                let r = self.s.start_script(&sub);
                self.report(r);
            }
        });
    }

    /// 1-2-3 Classic's control panel: the menu's items with the highlight,
    /// or the command's prompt and what is being typed.
    fn control_panel(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.s.menu.clone() else {
            return;
        };
        let mono = |t: String| egui::RichText::new(t).monospace();
        ui.horizontal(|ui| {
            ui.add_sized([90.0, 20.0], egui::Label::new(self.s.pointer.to_string()));
            match &m.prompt {
                Some((q, typed)) => {
                    ui.label(mono(format!("{} — {q}", m.path)));
                    ui.label(
                        mono(typed.clone())
                            .strong()
                            .background_color(Color32::WHITE),
                    );
                }
                None => {
                    let mut chosen = None;
                    for (i, item) in m.items.iter().enumerate() {
                        let on = i == m.highlight;
                        if ui.selectable_label(on, mono(item.to_string())).clicked() {
                            chosen = Some(*item);
                        }
                    }
                    if let Some(item) = chosen {
                        // As typing the item's first letter.
                        if let Some(c) = item.chars().next() {
                            self.s.menu_keys(&macro_char(c));
                        }
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(94.0);
            let hint = if m.prompt.is_some() {
                "ENTER accepts, ESC goes back; arrow keys point, . anchors"
            } else {
                "Type an item's first letter, or move with ← → and press ENTER; ESC goes back"
            };
            ui.label(egui::RichText::new(format!("{}   {hint}", m.path)).weak());
        });
    }

    fn style_menu(&mut self, ui: &mut egui::Ui) {
        let cur = self.s.current_style();
        let mut change = None;
        for (label, bit) in [
            ("Bold  Ctrl+B", 1),
            ("Italic  Ctrl+I", 2),
            ("Underline  Ctrl+U", 4),
        ] {
            let mut on = cur.attributes & bit != 0;
            if ui.checkbox(&mut on, label).clicked() {
                let r = self.s.toggle(bit);
                self.report(r);
            }
        }
        ui.menu_button("Font Size", |ui| {
            for pt in [8u16, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36] {
                if ui.button(pt.to_string()).clicked() {
                    change = Some(StyleChange::Size(pt));
                }
            }
        });
        ui.menu_button("Text Colour", |ui| {
            if let Some(c) = palette(ui) {
                change = Some(StyleChange::Color(c));
            }
        });
        ui.menu_button("Fill Colour", |ui| {
            if ui.button("No Fill").clicked() {
                change = Some(StyleChange::Fill(None));
            }
            if let Some(c) = palette(ui) {
                change = Some(StyleChange::Fill(Some(Fill {
                    pattern_color: 0xEF,
                    background: c,
                    pattern: 2,
                })));
            }
        });
        ui.menu_button("Alignment", |ui| {
            for (label, a) in [
                ("General", HAlign::General),
                ("Left", HAlign::Left),
                ("Center", HAlign::Center),
                ("Right", HAlign::Right),
            ] {
                if ui.button(label).clicked() {
                    change = Some(StyleChange::HAlign(a));
                }
            }
        });
        ui.separator();
        ui.menu_button("Borders", |ui| {
            for (label, e) in [
                ("Outline", Edges::Outline),
                ("All", Edges::All),
                ("Inside", Edges::Inside),
                ("Top", Edges::Top),
                ("Bottom", Edges::Bottom),
                ("Left", Edges::Left),
                ("Right", Edges::Right),
            ] {
                if ui.button(label).clicked() {
                    self.s.set_borders(e, Some(self.border));
                }
            }
            if ui.button("No Borders").clicked() {
                self.s.set_borders(Edges::All, None);
            }
            ui.separator();
            ui.menu_button("Line Style", |ui| {
                for (label, st) in [
                    ("Thin", LineStyle::Thin),
                    ("Double", LineStyle::Double),
                    ("Thick", LineStyle::Thick),
                    ("Short Dashes", LineStyle::FineDash),
                    ("Dots", LineStyle::Dotted),
                    ("Long Dashes", LineStyle::Dashed),
                    ("Dash Dot", LineStyle::DashDot),
                ] {
                    ui.radio_value(&mut self.border.style, st, label);
                }
            });
            ui.menu_button("Line Colour", |ui| {
                if let Some(c) = palette(ui) {
                    self.border.color = c;
                }
            });
        });
        if let Some(c) = change {
            let r = self.s.restyle(c);
            self.report(r);
            ui.close();
        }
    }

    // ----------------------------------------------------------- grid --

    fn grid(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let (top_row, top_col) = self.top();
        // Columns and rows that fit.
        let mut xs = vec![rect.left() + ROW_HEADER_W];
        let mut cols = Vec::new();
        let mut c = top_col as u32;
        while *xs.last().unwrap() < rect.right() && c <= LAST_COL as u32 {
            cols.push(c as u8);
            let w = self.col_px(c as u8);
            xs.push(xs.last().unwrap() + w);
            c += 1;
        }
        let mut ys = vec![rect.top() + COL_HEADER_H];
        let mut rows = Vec::new();
        let mut r = top_row as u32;
        while *ys.last().unwrap() < rect.bottom() && r <= LAST_ROW as u32 {
            rows.push(r as u16);
            ys.push(ys.last().unwrap() + self.row_px(r as u16));
            r += 1;
        }
        let sheet = self.s.sheet();
        let y_of = |i: usize| ys[i];
        let cell_rect = |ci: usize, ri: usize| {
            Rect::from_min_max(
                Pos2::new(xs[ci], y_of(ri)),
                Pos2::new(xs[ci + 1], y_of(ri + 1)),
            )
        };

        // Fills, under the grid as in 1-2-3.
        for (ri, &r) in rows.iter().enumerate() {
            for (ci, &c) in cols.iter().enumerate() {
                let a = Address::new(sheet, c, r);
                if let Some(f) = self.s.wb.style_at(a).and_then(|s| s.fill) {
                    if !paint::is_plain_white(&f) {
                        paint::fill(&painter, &mut self.tiles, cell_rect(ci, ri), f);
                    }
                }
            }
        }
        // Selection.
        let sel = self.s.selection();
        for (ri, &r) in rows.iter().enumerate() {
            for (ci, &c) in cols.iter().enumerate() {
                let a = Address::new(sheet, c, r);
                if (sel.contains(a) && sel.start != sel.end)
                    || self.s.also_selected.iter().any(|b| b.contains(a))
                {
                    painter.rect_filled(cell_rect(ci, ri), 0.0, SELECTION);
                }
            }
        }
        // Grid lines.
        for x in &xs {
            painter.line_segment(
                [Pos2::new(*x, rect.top()), Pos2::new(*x, rect.bottom())],
                Stroke::new(1.0, GRID),
            );
        }
        for i in 0..=rows.len() {
            let y = y_of(i);
            painter.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0, GRID),
            );
        }
        // Cells.
        let cached = std::mem::take(&mut self.s.repaint_cache);
        let eng = self
            .s
            .engine()
            .with_pointer(self.s.pointer)
            .with_cached_values(cached);
        for (ri, &r) in rows.iter().enumerate() {
            for (ci, &c) in cols.iter().enumerate() {
                let a = Address::new(sheet, c, r);
                if self.s.wb.get(a).is_none() {
                    continue;
                }
                self.draw_cell(
                    &painter,
                    &eng,
                    a,
                    ci,
                    ri,
                    &xs,
                    &cols,
                    rect,
                    cell_rect(ci, ri),
                );
            }
        }
        self.s.repaint_cache = eng.into_repaint_cache();
        // Headers.
        let hdr = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + COL_HEADER_H));
        painter.rect_filled(hdr, 0.0, HEADER_BG);
        painter.rect_filled(
            Rect::from_min_max(
                rect.min,
                Pos2::new(rect.left() + ROW_HEADER_W, rect.bottom()),
            ),
            0.0,
            HEADER_BG,
        );
        let hfont = FontId::proportional(12.0);
        for (ci, &c) in cols.iter().enumerate() {
            let on = sel.start.col <= c && c <= sel.end.col;
            painter.text(
                Pos2::new((xs[ci] + xs[ci + 1]) / 2.0, rect.top() + COL_HEADER_H / 2.0),
                Align2::CENTER_CENTER,
                letters(c),
                hfont.clone(),
                if on {
                    Color32::BLACK
                } else {
                    Color32::DARK_GRAY
                },
            );
            painter.line_segment(
                [
                    Pos2::new(xs[ci + 1], rect.top()),
                    Pos2::new(xs[ci + 1], rect.top() + COL_HEADER_H),
                ],
                Stroke::new(1.0, GRID),
            );
        }
        for (ri, &r) in rows.iter().enumerate() {
            if y_of(ri + 1) - y_of(ri) < 10.0 {
                continue; // a spacer row too thin for its number
            }
            painter.text(
                Pos2::new(
                    rect.left() + ROW_HEADER_W / 2.0,
                    (y_of(ri) + y_of(ri + 1)) / 2.0,
                ),
                Align2::CENTER_CENTER,
                (r as u32 + 1).to_string(),
                hfont.clone(),
                Color32::DARK_GRAY,
            );
        }
        painter.text(
            Pos2::new(
                rect.left() + ROW_HEADER_W / 2.0,
                rect.top() + COL_HEADER_H / 2.0,
            ),
            Align2::CENTER_CENTER,
            letters(sheet),
            hfont,
            Color32::DARK_GRAY,
        );
        // Borders: each cell's top and left lines, and the next row's and
        // column's for the bottom and right edges of the view.
        for ri in 0..=rows.len() {
            let Some(r) = rows
                .get(ri)
                .copied()
                .or_else(|| rows.last()?.checked_add(1))
            else {
                continue;
            };
            for ci in 0..=cols.len() {
                let Some(c) = cols
                    .get(ci)
                    .copied()
                    .or_else(|| cols.last()?.checked_add(1))
                else {
                    continue;
                };
                let b = self.s.wb.borders_at(Address::new(sheet, c, r));
                if let (Some(l), true) = (b.top, ci < cols.len()) {
                    let y = y_of(ri);
                    paint::line(&painter, Pos2::new(xs[ci], y), Pos2::new(xs[ci + 1], y), l);
                }
                if let (Some(l), true) = (b.left, ri < rows.len()) {
                    let x = xs[ci];
                    paint::line(
                        &painter,
                        Pos2::new(x, y_of(ri)),
                        Pos2::new(x, y_of(ri + 1)),
                        l,
                    );
                }
            }
        }
        // The cell pointer.
        if let (Some(ci), Some(ri)) = (
            cols.iter().position(|&c| c == self.s.pointer.col),
            rows.iter().position(|&r| r == self.s.pointer.row),
        ) {
            painter.rect_stroke(
                cell_rect(ci, ri),
                0.0,
                Stroke::new(2.0, Color32::BLACK),
                egui::StrokeKind::Inside,
            );
        }

        // Charts, over the cells, where 1-2-3 put them.
        let charts = self.s.wb.charts();
        let mut chart_rects: Vec<(usize, Rect)> = Vec::new();
        if !charts.is_empty() {
            let grid_area = Rect::from_min_max(
                Pos2::new(rect.left() + ROW_HEADER_W, rect.top() + COL_HEADER_H),
                rect.max,
            );
            let left: f32 = (0..top_col).map(|c| self.col_px(c)).sum();
            let up: f32 = (0..top_row).map(|r| self.row_px(r)).sum();
            let p = painter.with_clip_rect(grid_area);
            for (k, c) in charts.iter().enumerate() {
                let on_sheet = c.sheet;
                let Some([x0, y0, x1, y1]) = c.frame else {
                    continue;
                };
                if on_sheet != sheet {
                    continue;
                }
                let px = |t: u32| t as f32 / 15.0;
                let r = Rect::from_min_max(
                    grid_area.min + Vec2::new(px(x0) - left, px(y0) - up),
                    grid_area.min + Vec2::new(px(x1) - left, px(y1) - up),
                );
                if r.intersects(grid_area) {
                    let d = lotus_print::chart::data(&self.s.wb, c);
                    crate::chart_paint::draw(&p, r, &d, 1.0);
                    chart_rects.push((k, r));
                    if self.s.chart == Some(k) {
                        p.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(2.0, Color32::from_rgb(0, 90, 200)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
        }

        // Buttons (a script's ButtonControl), where 1-2-3 drew them.
        let mut button_rects: Vec<(usize, Rect)> = Vec::new();
        if self.s.wb.drawn.iter().any(|b| b.sheet == sheet) {
            let grid_area = Rect::from_min_max(
                Pos2::new(rect.left() + ROW_HEADER_W, rect.top() + COL_HEADER_H),
                rect.max,
            );
            let left: f32 = (0..top_col).map(|c| self.col_px(c)).sum();
            let up: f32 = (0..top_row).map(|r| self.row_px(r)).sum();
            let p = painter.with_clip_rect(grid_area);
            let px = |t: i32| t as f32 / 15.0;
            for (k, b) in self.s.wb.drawn.iter().enumerate() {
                if b.sheet != sheet {
                    continue;
                }
                let r = Rect::from_min_max(
                    grid_area.min + Vec2::new(px(b.left) - left, px(b.top) - up),
                    grid_area.min + Vec2::new(px(b.right) - left, px(b.bottom) - up),
                );
                if !r.intersects(grid_area) {
                    continue;
                }
                if b.kind == lotus_file::scripts::DrawnKind::Button {
                    draw_button(&p, r, &b.text);
                    button_rects.push((k, r));
                } else {
                    // A picture or other drawing Lotus 456 cannot draw
                    // yet: where it is.
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, Color32::from_gray(170)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        let on_button = resp
            .interact_pointer_pos()
            .and_then(|pos| button_rects.iter().rev().find(|(_, r)| r.contains(pos)))
            .map(|(k, _)| *k);
        if let (Some(k), true) = (on_button, resp.clicked()) {
            if self.s.running.is_none() {
                let r = self.s.click_button(k);
                self.report(r);
            }
        }

        // Mouse.
        let hit = |pos: Pos2| -> Option<Address> {
            let ci = xs.windows(2).position(|w| pos.x >= w[0] && pos.x < w[1])?;
            let ri = ys.windows(2).position(|w| pos.y >= w[0] && pos.y < w[1])?;
            Some(Address::new(sheet, cols[ci], *rows.get(ri)?))
        };
        let on_chart = resp
            .interact_pointer_pos()
            .filter(|_| on_button.is_none())
            .and_then(|pos| chart_rects.iter().rev().find(|(_, r)| r.contains(pos)))
            .map(|(k, _)| *k);
        if let (Some(k), true) = (on_chart, resp.clicked() || resp.drag_started()) {
            self.s.chart = Some(k);
            if resp.double_clicked() {
                self.open_chart_window();
            }
        } else if let Some(pos) = resp
            .interact_pointer_pos()
            .filter(|_| self.s.running.is_none() && on_chart.is_none() && on_button.is_none())
        {
            if resp.clicked() || resp.drag_started() {
                self.s.chart = None;
            }
            if let Some(a) = hit(pos) {
                let shift = ui.input(|i| i.modifiers.shift);
                if resp.drag_started() || resp.clicked() {
                    let r = self.s.commit();
                    self.report(r);
                    self.s.go(a, shift);
                } else if resp.dragged() {
                    self.s.go(a, true);
                }
                if resp.double_clicked() {
                    self.s.start_edit();
                }
            }
        }
        // Wheel: three rows a notch; shift scrolls columns.
        let wheel = ui.input(|i| i.smooth_scroll_delta);
        if resp.hovered() && wheel != Vec2::ZERO {
            let (mut tr, mut tc) = self.top();
            let rows_by = (-wheel.y / 20.0).round() as i32;
            let cols_by = (-wheel.x / 40.0).round() as i32;
            tr = (tr as i32 + rows_by).clamp(0, LAST_ROW as i32) as u16;
            tc = (tc as i32 + cols_by).clamp(0, LAST_COL as i32) as u8;
            self.set_top((tr, tc));
        }
        let rows_full = (rows.len().saturating_sub(1)).max(1) as u16;
        let cols_full = (cols.len().saturating_sub(1)).max(1) as u8;
        self.visible = (rows_full, cols_full);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cell(
        &self,
        painter: &egui::Painter,
        eng: &Engine,
        a: Address,
        ci: usize,
        ri: usize,
        xs: &[f32],
        cols: &[u8],
        area: Rect,
        cell: Rect,
    ) {
        let wb = &self.s.wb;
        let style = wb.style_at(a);
        let size = style
            .and_then(|s| s.size_points())
            .map_or(13.0, |p| (p as f32 * 1.1).clamp(7.0, 40.0));
        let typeface = style
            .and_then(|s| s.font)
            .and_then(|f| wb.fonts.get(&f))
            .map(String::as_str);
        let (family, bold) = self.faces.family(typeface, style.is_some_and(|s| s.bold()));
        let italic = style.is_some_and(|s| s.italic());
        let underline = style.is_some_and(|s| s.underline());
        let ink = match style.and_then(|s| s.color) {
            Some(c) => match paint::color(c) {
                Some(c) => c,
                None => return, // transparent text
            },
            None => Color32::BLACK,
        };
        let Some(t) = lotus_print::sheet::cell_text(wb, eng, a, self.col_chars(a.col)) else {
            return;
        };
        let align = match t.align {
            lotus_print::Align::Left => Align2::LEFT_CENTER,
            lotus_print::Align::Right => Align2::RIGHT_CENTER,
            lotus_print::Align::Center => Align2::CENTER_CENTER,
        };
        let (span, seen) = lotus_print::sheet::text_span(wb, a, ci, cols, &t);
        let text = t.text;
        let mut cell = cell;
        cell.max.x = xs[span.end];
        let mut clip = cell;
        clip.min.x = xs[seen.start].max(area.left() + ROW_HEADER_W);
        clip.max.x = xs[seen.end].min(area.right());
        let clip = clip.intersect(area);
        let pad = 3.0;
        let pos = match align {
            Align2::RIGHT_CENTER => Pos2::new(cell.right() - pad, cell.center().y),
            Align2::CENTER_CENTER => cell.center(),
            _ => Pos2::new(cell.left() + pad, cell.center().y),
        };
        let mut job = egui::text::LayoutJob::single_section(
            text,
            egui::TextFormat {
                font_id: FontId::new(size, family),
                color: ink,
                italics: italic,
                underline: if underline {
                    Stroke::new(1.0, ink)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            },
        );
        job.wrap.max_rows = 1;
        let galley = painter.layout_job(job);
        let p = painter.with_clip_rect(clip);
        let origin = align.anchor_size(pos, galley.size()).min;
        p.galley(origin, galley.clone(), ink);
        if bold {
            p.galley(origin + Vec2::new(0.7, 0.0), galley, ink);
        }
        let _ = ri;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if self.frames == 0 {
            // 1-2-3's look: a light window around a white sheet.
            ctx.set_visuals(egui::Visuals::light());
            self.faces = crate::fonts::install(ctx);
        }
        self.frames += 1;
        if self.frames == 1 {
            crate::updates::acknowledge(self.opened);
            if !self.opened && crate::updates::is_child() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        if let Some(rx) = &self.handoff {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            match rx.try_recv() {
                Ok(Ok(())) => self.exit_now = true,
                Ok(Err(e)) => self.message = Some(format!("Could not restart: {e}")),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.message = Some("Update restart interrupted".into())
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.label("Opening your workbook in the updated version…");
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
            }
            self.handoff = None;
        }
        let confirming_restart = matches!(self.confirm_close, Some(AfterClose::Restart));
        if confirming_restart || self.exit_now {
            ui.disable();
        }
        // A script's poll timers (Auto-Save): raise the due ones.
        if let Some(wait) = (!confirming_restart && !self.exit_now && self.after_close.is_none())
            .then(|| self.s.run_due_poll())
            .flatten()
        {
            ctx.request_repaint_after(wait);
        }
        screenshot_when_asked(ctx, self.frames);
        // For checking the menu in screenshots: LOTUS456_KEYS="/rf" opens
        // the Classic menu and types the rest (macro notation);
        // LOTUS456_KEYS="\\N" runs macro \N; "^P" opens File > Print; "@Sub"
        // runs script sub Sub; "!Name" clicks button Name; "^O" runs the
        // file's Opened script.
        if self.frames == 2 {
            if let Some(k) = std::env::var("LOTUS456_KEYS")
                .ok()
                .filter(|_| screenshot_asked())
            {
                if let Some(rest) = k.strip_prefix('/') {
                    self.s.open_menu();
                    self.s.menu_keys(rest);
                } else if k == "^P" {
                    self.open_print();
                } else if k == "^O" {
                    let r = self.s.run_opened_script();
                    self.report(r);
                } else if k.starts_with('\\') {
                    let r = self.s.start_macro(&k);
                    self.report(r);
                } else if let Some(sub) = k.strip_prefix('@') {
                    // "@Sub" runs a sub of the file's global script.
                    let r = self.s.start_script(sub);
                    self.report(r);
                } else if let Some(name) = k.strip_prefix('!') {
                    // "!Name" clicks the button called Name.
                    let r = match self.s.wb.drawn.iter().position(|b| b.name == name) {
                        Some(b) => self.s.click_button(b),
                        None => Err(format!("No button {name}")),
                    };
                    self.report(r);
                }
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.s.title()));
        if self.exit_now {
            self.exit_now = false;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.confirm_close.is_none()
                && self.confirm_loss.is_none()
                && self.after_close.is_none()
            {
                self.close_then(AfterClose::Exit);
            }
        }

        // A running macro: take in what it did, and answer its questions.
        if self.s.running.is_some() {
            if let Some(m) = self.s.poll_macro() {
                self.message = Some(m);
            }
        }
        self.close_step();
        if self.exit_now || self.allow_close || self.handoff.is_some() {
            ctx.request_repaint();
            return;
        }
        egui::Panel::top("menu").show(ui, |ui| {
            ui.add_enabled_ui(self.s.running.is_none(), |ui| self.menu(ui, ctx))
        });
        egui::Panel::top("editline").show(ui, |ui| {
            if self.s.in_menu() {
                self.control_panel(ui);
                return;
            }
            ui.horizontal(|ui| {
                let p = self.s.pointer;
                ui.add_sized([90.0, 20.0], egui::Label::new(p.to_string()));
                let has_focus = ui.memory(|m| m.focused()).is_some();
                if !has_focus {
                    self.edit_buf = self.s.edit_line();
                }
                let r = ui.add_sized(
                    [ui.available_width(), 20.0],
                    egui::TextEdit::singleline(&mut self.edit_buf).font(egui::TextStyle::Monospace),
                );
                if r.changed() {
                    self.s.set_entry(self.edit_buf.clone());
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let res = self.s.commit();
                    self.report(res);
                }
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(self.s.mode_name()).strong());
                if let Some(run) = self.s.running.as_mut() {
                    ui.label(format!("Running {}", run.name));
                    if ui
                        .button("Stop")
                        .on_hover_text("Stop the macro (Ctrl+Break)")
                        .clicked()
                    {
                        run.stop();
                    }
                }
                let restart_allowed = self.s.running.is_none()
                    && !self.s.in_menu()
                    && self.confirm_close.is_none()
                    && self.confirm_loss.is_none()
                    && self.after_close.is_none()
                    && self.chart_window.is_none()
                    && self.print.is_none()
                    && self.prefs.is_none()
                    && self.version_window.is_none()
                    && self.goto.is_none();
                if self.updates.show(ui, restart_allowed) {
                    match self.s.commit() {
                        Ok(()) => self.close_then(AfterClose::Restart),
                        Err(e) => self.message = Some(e),
                    }
                }
                if self.end_mode {
                    ui.label("End");
                }
                ui.separator();
                if let Some(m) = &self.message {
                    ui.label(m.as_str());
                }
            });
        });
        if self.exit_now || self.handoff.is_some() {
            ctx.request_repaint();
            return;
        }
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for i in 0..self.s.sheet_count() {
                    let name = self
                        .s
                        .wb
                        .sheets
                        .get(i)
                        .map_or_else(|| letters(i as u8), |s| s.display_name(i as u8));
                    if ui
                        .selectable_label(i == self.s.sheet() as usize, name)
                        .clicked()
                    {
                        let r = self.s.go_sheet(i as u8);
                        self.report(r);
                    }
                }
                if ui.button("+").on_hover_text("Insert a sheet").clicked() {
                    let result = self.s.insert_sheet();
                    self.report(result);
                }
            });
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.grid(ui));

        let entering_token = self.updates.credential_dialog(ctx);
        if !entering_token
            && self.handoff.is_none()
            && !ctx.egui_wants_keyboard_input()
            && self.goto.is_none()
            && self.confirm_close.is_none()
            && self.print.is_none()
            && self.chart_window.is_none()
        {
            let before = (self.s.pointer, self.s.mode.clone());
            self.grid_keys(ctx);
            if (self.s.pointer, self.s.mode.clone()) != before {
                self.message = None;
            }
            let (rv, cv) = self.visible;
            self.scroll_to_pointer(rv, cv);
        }

        // A running macro's question, over the sheet.
        self.macro_dialog(ctx);

        if let Some(mut w) = self.chart_window.take() {
            use crate::chart_ui::Outcome as C;
            match w.show(ctx, &self.s.wb) {
                C::Open => self.chart_window = Some(w),
                C::Closed => {}
                C::Change(spec) => self.s.change_chart(w.index, spec),
                C::Delete => self.s.delete_chart(w.index),
            }
        }

        if let Some(mut w) = self.print.take() {
            match w.show(ctx, &self.s, &self.faces, &mut self.tiles) {
                Outcome::Open => self.print = Some(w),
                Outcome::Closed(setup) => self.s.set_page_setup(setup),
                Outcome::Done(setup, message) => {
                    self.s.set_page_setup(setup);
                    self.message = Some(message);
                }
            }
        }

        if let Some(mut target) = self.goto.take() {
            let mut keep = true;
            egui::Window::new("Go To")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Address or range name:");
                    let r = ui.text_edit_singleline(&mut target);
                    r.request_focus();
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        let res = self.s.goto(&target);
                        self.report(res);
                        keep = false;
                    }
                    if ui.input(|i| i.key_pressed(Key::Escape)) || ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            if keep {
                self.goto = Some(target);
            }
        }

        self.prefs_window(ctx);
        self.versions_window(ctx);

        if let Some((path, lose)) = self.confirm_loss.clone() {
            egui::Window::new("Some things will not be saved")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    let name = path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    ui.label(format!(
                        "This file has {}. Saving it as {name} will leave {} out.",
                        lose.join(" and "),
                        if lose.len() == 1 && lose[0] == "1 chart" {
                            "it"
                        } else {
                            "them"
                        }
                    ));
                    let as_123 = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("123"));
                    ui.label(if as_123 {
                        "Lotus 456 cannot keep them in this file yet. Save under \
                         a new name to keep the original as it is."
                    } else {
                        "Save as a .123 file to keep everything."
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Save As…").clicked() {
                            self.confirm_loss = None;
                            self.save(true);
                            if self.confirm_loss.is_none() {
                                self.complete_close_save();
                            }
                        }
                        if !matches!(self.confirm_close, Some(AfterClose::Restart))
                            && ui.button("Save Anyway").clicked()
                        {
                            self.confirm_loss = None;
                            self.save_to(&path);
                            self.complete_close_save();
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_loss = None;
                            self.confirm_close = None;
                        }
                    });
                });
        }

        if self.confirm_close.is_some() && self.confirm_loss.is_none() {
            egui::Window::new("Save changes?")
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "Save the changes to {}?",
                        self.s.title().trim_start_matches('*')
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            self.save(false);
                            if self.confirm_loss.is_none() {
                                self.complete_close_save();
                            }
                        }
                        if !matches!(self.confirm_close, Some(AfterClose::Restart))
                            && ui.button("Don't Save").clicked()
                        {
                            if let Some(action) = self.confirm_close.take() {
                                self.finish_close(action, Some(false));
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_close = None;
                        }
                    });
                });
        }
        if self.handoff.is_some() {
            ctx.request_repaint()
        }
    }
}

/// What closing the file is for.
enum AfterClose {
    Exit,
    Restart,
    New,
    Open(PathBuf),
}

/// 1-2-3's 240-colour palette as a grid of swatches; the clicked index.
fn palette(ui: &mut egui::Ui) -> Option<u16> {
    let mut picked = None;
    egui::Grid::new("palette")
        .spacing(Vec2::splat(1.0))
        .show(ui, |ui| {
            for row in 0..15u16 {
                for col in 0..16u16 {
                    let i = row * 16 + col;
                    let c = paint::color(i).unwrap_or(Color32::WHITE);
                    let b = egui::Button::new("")
                        .fill(c)
                        .min_size(Vec2::splat(14.0))
                        .corner_radius(0.0);
                    if ui.add(b).clicked() {
                        picked = Some(i);
                    }
                }
                ui.end_row();
            }
        });
    picked
}

/// A typed character in macro notation (`~`, `{` and `}` are special).
fn macro_char(c: char) -> String {
    match c {
        '~' | '{' | '}' => format!("{{{c}}}"),
        c => c.to_string(),
    }
}

fn screenshot_asked() -> bool {
    std::env::var_os("LOTUS456_SCREENSHOT").is_some()
}

/// The letter on a letter key.
fn key_letter(k: Key) -> Option<char> {
    let name = k.name();
    let mut c = name.chars();
    match (c.next(), c.next()) {
        (Some(l), None) if l.is_ascii_alphabetic() => Some(l.to_ascii_uppercase()),
        _ => None,
    }
}

/// 1-2-3 runs a file's \0 macro, and its Opened script, when it opens;
/// the app says they are there and leaves running them to the user.
/// The entries of script menu `id`; the sub of the item chosen, if one was.
fn script_menu(ui: &mut egui::Ui, menus: &lotus_macro::menus::Menus, id: usize) -> Option<String> {
    use lotus_macro::menus::{plain, Entry};
    let mut chosen = None;
    for e in &menus.menus[id].entries {
        match e {
            Entry::Separator => {
                ui.separator();
            }
            Entry::Menu(sub) => {
                let m = &menus.menus[*sub];
                ui.menu_button(plain(&m.text), |ui| {
                    chosen = script_menu(ui, menus, *sub).or(chosen.take());
                });
            }
            Entry::Item {
                text,
                prompt,
                sub,
                checked,
                enabled,
            } => {
                // "&Open...\tCtrl+O": the shortcut's text to the right.
                let (label, keys) = text.split_once('\t').unwrap_or((text, ""));
                let b = egui::Button::new(plain(label))
                    .shortcut_text(keys)
                    .selected(*checked);
                let r = ui.add_enabled(*enabled, b).on_hover_text(prompt.as_str());
                if r.clicked() {
                    chosen = Some(sub.clone());
                    ui.close();
                }
            }
        }
    }
    chosen
}

/// A sheet button as Windows draws a push button: grey, raised, its
/// text in the middle.
fn draw_button(p: &egui::Painter, r: Rect, text: &str) {
    p.rect_filled(r, 0.0, Color32::from_gray(212));
    let (tl, br) = (Color32::WHITE, Color32::from_gray(64));
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, tl));
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, tl));
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, br));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, br));
    // A caption wider than the button (the sample's buttons are 13 pixels
    // wide, their text naming a range) is left off rather than cut.
    let g = p.layout_no_wrap(
        text.into(),
        egui::FontId::proportional(11.0),
        Color32::BLACK,
    );
    if g.size().x <= r.width() - 4.0 {
        p.galley(r.center() - g.size() / 2.0, g, Color32::BLACK);
    }
}

fn autoexec_note(s: &Session) -> Option<String> {
    if s.wb.name("\\0").is_some() {
        return Some(
            "This file has an autoexec macro (\\0); run it from the Macro menu if you trust it"
                .into(),
        );
    }
    s.has_opened_script().then(|| {
        "This file has a script that 1-2-3 runs when it opens; run it from Macro > Run Opened Script if you trust it".into()
    })
}

/// A key's name in macro notation, for {GET}.
fn key_name(k: Key) -> Option<&'static str> {
    Some(match k {
        Key::Enter => "~",
        Key::Escape => "{ESC}",
        Key::Backspace => "{BS}",
        Key::Delete => "{DEL}",
        Key::Tab => "{TAB}",
        Key::ArrowUp => "{UP}",
        Key::ArrowDown => "{DOWN}",
        Key::ArrowLeft => "{LEFT}",
        Key::ArrowRight => "{RIGHT}",
        Key::Home => "{HOME}",
        Key::End => "{END}",
        Key::PageUp => "{PGUP}",
        Key::PageDown => "{PGDN}",
        Key::F1 => "{HELP}",
        Key::F2 => "{EDIT}",
        Key::F3 => "{NAME}",
        Key::F4 => "{ABS}",
        Key::F5 => "{GOTO}",
        Key::F6 => "{WINDOW}",
        Key::F7 => "{QUERY}",
        Key::F8 => "{TABLE}",
        Key::F9 => "{CALC}",
        Key::F10 => "{GRAPH}",
        _ => return None,
    })
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn new_and_exit_validate_pending_cell_edits() {
        let mut app = App::new(None);
        app.s.set_entry("+A1+".into());
        app.close_then(AfterClose::Exit);
        assert!(!app.exit_now);
        assert_eq!(app.s.edit_line(), "+A1+");
        app.s.set_entry("Sales".into());
        app.close_then(AfterClose::New);
        assert!(matches!(app.confirm_close, Some(AfterClose::New)));
        assert!(app.s.dirty);
    }

    #[test]
    fn dirty_workbook_survives_new_and_open_until_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("next.123");
        Session::default().save(Some(&path)).unwrap();
        for action in [AfterClose::New, AfterClose::Open(path)] {
            let mut app = App::new(None);
            app.s.dirty = true;
            app.close_then(action);
            assert!(app.s.dirty);
        }
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn restart_commits_pending_input_and_preserves_dirty_work_even_when_script_says_discard() {
        let mut app = App::new(None);
        app.s.set_entry("pending entry".into());
        app.finish_close(AfterClose::Restart, Some(false));
        assert!(app.s.dirty);
        assert!(matches!(app.confirm_close, Some(AfterClose::Restart)));
        assert!(!app.exit_now);
        app.complete_close_save(); // cancelled or unsuccessful save
        assert!(app.s.dirty && !app.exit_now);
    }
    #[test]
    fn invalid_edit_stays_in_the_workbook_window_during_restart() {
        let mut app = App::new(None);
        app.s.set_entry("+A1+".into());
        app.finish_close(AfterClose::Restart, None);
        assert_eq!(app.s.edit_line(), "+A1+");
        assert!(app.handoff.is_none() && !app.exit_now);
        assert!(app.message.is_some());
    }
}
