//! The workbook being edited, without any user interface: where the cell
//! pointer is, what is being typed, undo, and opening and saving. The
//! window (`ui.rs`) draws a `Session` and turns keys and clicks into calls.

use lotus_calc::entry::{parse_entry, typed_contents};
use lotus_calc::{display_in, Engine, Value};
use lotus_file::{Address, Block, Cell, Clip, LabelPrefix, SaveFormat, Workbook};
use std::path::{Path, PathBuf};

/// 1-2-3's limits: 256 columns, 65,536 rows, 256 sheets.
pub const LAST_COL: u8 = 255;
pub const LAST_ROW: u16 = u16::MAX;

/// What the keyboard is doing, as 1-2-3's mode indicator shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    Ready,
    /// Typing a new entry (LABEL or VALUE) or editing one (EDIT).
    Entry {
        text: String,
        editing: bool,
    },
}

enum UndoEntry {
    Workbook(Box<Workbook>),
    Cell(Address, Option<Cell>),
}

impl UndoEntry {
    fn swap(self, wb: &mut Workbook) -> Self {
        match self {
            Self::Workbook(mut previous) => {
                std::mem::swap(wb, &mut previous);
                Self::Workbook(previous)
            }
            Self::Cell(at, previous) => {
                let cells = &mut wb.sheet_mut(at.sheet).cells;
                let key = (at.row, at.col);
                Self::Cell(
                    at,
                    match previous {
                        Some(value) => cells.insert(key, value),
                        None => cells.remove(&key),
                    },
                )
            }
        }
    }
}

pub struct Session {
    pub wb: Workbook,
    pub repaint_cache: std::collections::HashMap<Address, Value>,
    pub path: Option<PathBuf>,
    /// The cell pointer; its sheet is the current sheet.
    pub pointer: Address,
    /// The other corner of the selection, when it is more than one cell.
    pub anchor: Option<Address>,
    pub mode: Mode,
    /// Changed since the last save.
    pub dirty: bool,
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    /// The last Copy or Cut, and the text it put on the system clipboard
    /// (so Paste can tell whether something else was copied since).
    clip: Option<(std::sync::Arc<Clip>, String)>,
    /// The Classic menu's state between keys (and the settings 1-2-3
    /// remembers between commands, such as the sort range).
    keyboard: lotus_macro::Keyboard,
    /// What the control panel shows while the menu is open.
    pub menu: Option<lotus_macro::MenuView>,
    /// A message from the last menu command (an error, or a beep).
    pub menu_message: Option<String>,
    /// Workbook before the current Classic command, macro or script.
    before_command: Option<Box<Workbook>>,
    /// A macro running on its own thread.
    pub running: Option<crate::macro_run::Running>,
    /// What the opened file has that Lotus 456 keeps only by saving it as
    /// .123 from the file itself (charts, versions), in words; see
    /// [`Session::would_lose`].
    pub unread: Vec<String>,
    /// The chart selected by clicking it (its place in `wb.charts()`).
    pub chart: Option<usize>,
    /// 1-2-3's menu bar as scripts left it (the menus they added show in
    /// the window's menu bar).
    pub script_menus: lotus_macro::menus::Menus,
    /// Ranges a script added to the selection (Range.AddToSelection),
    /// shown until the pointer moves.
    pub also_selected: Vec<Block>,
    /// Document.StartPoll's timers: poll number, period, when next due.
    pub polls: Vec<(i64, std::time::Duration, std::time::Instant)>,
    /// The file's scripts, loaded at the first script run and kept while
    /// the file is open.
    scripts: Option<crate::macro_run::ScriptThread>,
    /// What the file's scripts said about closing it, for the window.
    pub close_step: Option<CloseStep>,
    /// File Retrieve held back while the open file's PreClose runs: the
    /// file it is to retrieve.
    pending_retrieve: Option<String>,
    /// Retrieving it now: PreClose let it through.
    retrieving: bool,
}

/// What the file's scripts said about closing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseStep {
    /// The close events let it close: Some(save) when a script said
    /// whether to save the changes, None to ask as usual.
    Go(Option<bool>),
    /// The close events blocked it: the file stays open.
    Stay,
    /// A script closed the file (Document.Close) on its own.
    Asked(Option<bool>),
}

/// File access for menu commands (File Retrieve, Save, Xtract): names are
/// taken relative to the open file's folder. (Macros run with
/// [`crate::macro_run`], which can also ask the user things.)
struct AppHost {
    dir: PathBuf,
    beeped: bool,
    /// Hold File Retrieve back (the open file has scripts running, whose
    /// PreClose must run first): the name it was to retrieve.
    hold_retrieve: bool,
    held: Option<String>,
}

impl AppHost {
    fn path(&self, name: &str) -> PathBuf {
        lotus_macro::macro_path(&self.dir, name)
    }
}

impl lotus_macro::Host for AppHost {
    fn prompt(&mut self, _prompt: &str, _default: &str) -> Option<String> {
        None
    }
    fn key(&mut self) -> Option<String> {
        None
    }
    fn pause(&mut self) -> String {
        String::new()
    }
    fn menu(&mut self, _items: &[lotus_macro::MenuItem]) -> Option<usize> {
        None
    }
    fn print(&mut self, pdf: &[u8], pages: usize) -> Result<(), String> {
        crate::print_ui::send_to_printer(pdf, pages).map(|_| ())
    }
    fn beep(&mut self, _tone: i64) {
        self.beeped = true;
    }
    fn may_retrieve(&mut self, name: &str) -> bool {
        if self.hold_retrieve {
            self.held = Some(name.to_string());
        }
        !self.hold_retrieve
    }
    fn read_file(&mut self, name: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.path(name)).map_err(|e| format!("{name}: {e}"))
    }
    fn write_file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        lotus_file::save_bytes(&self.path(name), bytes).map_err(|e| format!("{name}: {e}"))
    }
    fn file_exists(&mut self, name: &str) -> bool {
        self.path(name).exists()
    }
    fn write_with_backup(&mut self, from: &str, bytes: &[u8], to: &str) -> Result<(), String> {
        lotus_file::save_bytes_with_backup(&self.path(from), bytes, &self.path(to))
            .map_err(|e| format!("{from}: {e}"))
    }
    fn rename_file(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(self.path(from), self.path(to)).map_err(|e| format!("{from}: {e}"))
    }
}

/// What `file` holds that Lotus 456 does not read, in words: its charts
/// and other embedded objects. Saving as .123
/// keeps them when Lotus 456 can save the file from itself
/// ([`lotus_file::keeps_original`]); other formats leave them out.
pub fn unread(file: &lotus_file::LotusFile) -> Vec<String> {
    let mut out = Vec::new();
    let charts = file
        .workbook
        .embedded
        .iter()
        .filter(|e| e.kind == ".cht")
        .count();
    match charts {
        0 => {}
        1 => out.push("1 chart".to_string()),
        n => out.push(format!("{n} charts")),
    }
    let others = file.workbook.embedded.len() - charts;
    if others > 0 {
        out.push(format!("{others} embedded object(s)"));
    }
    out
}

impl Default for Session {
    fn default() -> Self {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        Session::with(wb, None)
    }
}

impl Session {
    fn with(wb: Workbook, path: Option<PathBuf>) -> Self {
        Session {
            wb,
            path,
            pointer: Address::new(0, 0, 0),
            anchor: None,
            mode: Mode::Ready,
            dirty: false,
            repaint_cache: Default::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            clip: None,
            keyboard: lotus_macro::Keyboard::new(None),
            menu: None,
            menu_message: None,
            before_command: None,
            running: None,
            script_menus: Default::default(),
            also_selected: Vec::new(),
            polls: Vec::new(),
            scripts: None,
            close_step: None,
            pending_retrieve: None,
            retrieving: false,
            unread: Vec::new(),
            chart: None,
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = lotus_file::read(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let unread = unread(&file);
        let mut wb = file.workbook;
        if wb.sheets.is_empty() {
            wb.sheets.push(Default::default());
        }
        let mut s = Session::with(wb, Some(path.to_path_buf()));
        s.unread = unread;
        // The file's page setup (a .123 file's print settings).
        let setup = lotus_print::PageSetup::from_file(&s.wb.print, &s.wb.names);
        s.keyboard.print_settings_mut().setup = setup;
        Ok(s)
    }

    /// The file a save to `path` (or the current file) writes, and its
    /// format; a name without an extension gets .123.
    pub fn save_target(&self, path: Option<&Path>) -> Result<(PathBuf, SaveFormat), String> {
        let mut path = match path.or(self.path.as_deref()) {
            Some(p) => p.to_path_buf(),
            None => return Err("choose a file name".into()),
        };
        if path.extension().is_none() {
            path.set_extension("123");
        }
        let format = SaveFormat::for_path(&path.to_string_lossy())
            .ok_or_else(|| format!("{}: save as .123, .wk4, .wk3 or .wk1", path.display()))?;
        Ok((path, format))
    }

    /// What saving in `format` would leave out of the opened file: nothing
    /// for .123 when it can be saved from the file itself, else
    /// [`Session::unread`].
    pub fn would_lose(&self, format: SaveFormat) -> Vec<String> {
        if format == SaveFormat::Lotus123 {
            if lotus_file::keeps_original(&self.wb) {
                return Vec::new();
            }
            return self.unread.clone();
        }
        // Only .123 has room for versions.
        let mut out = self.unread.clone();
        let v = &self.wb.versions;
        if !v.ranges.is_empty() || !v.groups.is_empty() {
            out.push("Version Manager versions".to_string());
        }
        out
    }

    /// Save to `path` (or the current file), in the format its extension
    /// names; a name without one gets .123.
    pub fn save(&mut self, path: Option<&Path>) -> Result<PathBuf, String> {
        self.commit()?;
        let (path, format) = self.save_target(path)?;
        self.repaint_cache.clear();
        lotus_calc::commands::store_values_for_file(&mut self.wb, Some(&path.to_string_lossy()));
        let setup = &self.keyboard.print_settings().setup;
        setup.to_file(&mut self.wb.print, &self.wb.names);
        let bytes = lotus_file::write(&self.wb, format).map_err(|e| e.to_string())?;
        lotus_file::save_bytes(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.path = Some(path.clone());
        self.dirty = false;
        Ok(path)
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
        format!("{}{name} - Lotus 456", if self.dirty { "*" } else { "" })
    }

    pub fn sheet(&self) -> u8 {
        self.pointer.sheet
    }

    pub fn sheet_count(&self) -> usize {
        self.wb.sheets.len().max(1)
    }

    /// The selected block (the pointer's cell when nothing else is).
    pub fn selection(&self) -> Block {
        if let Some(r) = self.menu.as_ref().and_then(|m| m.range) {
            return r;
        }
        Block::new(self.anchor.unwrap_or(self.pointer), self.pointer)
    }

    pub fn mode_name(&self) -> &'static str {
        match &self.menu {
            Some(m) if m.range.is_some() => return "Point",
            Some(_) => return "Menu",
            None => {}
        }
        match &self.mode {
            Mode::Ready => "Ready",
            Mode::Entry { editing: true, .. } => "Edit",
            Mode::Entry { text, .. } => match parse_entry(text, self.pointer) {
                Ok(e) if matches!(e.cell, lotus_file::Cell::Label { .. }) => "Label",
                _ => "Value",
            },
        }
    }

    /// What the edit line shows: the entry being typed, or the current
    /// cell's contents.
    pub fn edit_line(&self) -> String {
        match &self.mode {
            Mode::Entry { text, .. } => text.clone(),
            Mode::Ready => typed_contents(&self.wb, self.pointer),
        }
    }

    // ------------------------------------------------------- changes --

    /// Record the state before a change, for Undo.
    fn checkpoint(&mut self) {
        self.record(UndoEntry::Workbook(Box::new(self.wb.clone())));
    }

    fn checkpoint_cell(&mut self, at: Address, changes_format: bool) {
        if changes_format || self.wb.sheets.get(at.sheet as usize).is_none() {
            self.checkpoint();
        } else {
            self.record(UndoEntry::Cell(at, self.wb.get(at).cloned()));
        }
    }

    fn record(&mut self, entry: UndoEntry) {
        if self.in_menu() {
            self.before_command = None;
        }
        self.repaint_cache.clear();
        self.undo.push(entry);
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn finish_command(&mut self) {
        if let Some(previous) = self.before_command.take() {
            if *previous != self.wb {
                self.record(UndoEntry::Workbook(previous));
            }
        }
    }

    pub fn undo(&mut self) {
        self.mode = Mode::Ready;
        if let Some(wb) = self.undo.pop() {
            if self.in_menu() {
                self.before_command = None;
            }
            self.repaint_cache.clear();
            self.redo.push(wb.swap(&mut self.wb));
            self.dirty = true;
            self.clamp_pointer();
        }
    }

    pub fn redo(&mut self) {
        if let Some(wb) = self.redo.pop() {
            if self.in_menu() {
                self.before_command = None;
            }
            self.repaint_cache.clear();
            self.undo.push(wb.swap(&mut self.wb));
            self.dirty = true;
            self.clamp_pointer();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    fn clamp_pointer(&mut self) {
        let last = (self.sheet_count() - 1) as u8;
        if self.pointer.sheet > last {
            self.pointer.sheet = last;
            self.anchor = None;
        }
    }

    // ------------------------------------------------------- typing --

    /// A typed character: starts an entry in READY mode.
    pub fn type_char(&mut self, c: char) {
        match &mut self.mode {
            Mode::Entry { text, .. } => text.push(c),
            Mode::Ready => {
                self.anchor = None;
                self.mode = Mode::Entry {
                    text: c.to_string(),
                    editing: false,
                }
            }
        }
    }

    pub fn backspace(&mut self) {
        if let Mode::Entry { text, .. } = &mut self.mode {
            text.pop();
        }
    }

    /// F2: edit the current cell's contents.
    pub fn start_edit(&mut self) {
        if self.mode == Mode::Ready {
            self.anchor = None;
            self.mode = Mode::Entry {
                text: typed_contents(&self.wb, self.pointer),
                editing: true,
            };
        }
    }

    /// Replace the entry text (typing in the edit line).
    pub fn set_entry(&mut self, new: String) {
        match &mut self.mode {
            Mode::Entry { text, .. } => *text = new,
            Mode::Ready => {
                self.mode = Mode::Entry {
                    text: new,
                    editing: true,
                }
            }
        }
    }

    pub fn cancel(&mut self) {
        self.mode = Mode::Ready;
    }

    /// ENTER: store what was typed in the current cell. An entry 1-2-3
    /// would refuse stays in the edit line with an error.
    pub fn commit(&mut self) -> Result<(), String> {
        let Mode::Entry { text, .. } = &self.mode else {
            return Ok(());
        };
        let text = text.clone();
        let at = self.pointer;
        if text.is_empty() {
            self.checkpoint_cell(at, false);
            self.wb.clear(at);
            self.mode = Mode::Ready;
            return Ok(());
        }
        let entry = parse_entry(&text, at).map_err(|e| format!("{e}"))?;
        self.checkpoint_cell(at, entry.format.is_some());
        self.wb.set(at, entry.cell);
        if let Some(f) = entry.format {
            self.wb.set_format(at, f);
        }
        self.mode = Mode::Ready;
        Ok(())
    }

    // ------------------------------------------------- Classic menu --

    pub fn in_menu(&self) -> bool {
        self.keyboard.in_menu()
    }

    /// `/`: open 1-2-3's Classic menu.
    pub fn open_menu(&mut self) {
        self.anchor = None;
        self.keyboard.open_menu(self.pointer);
        self.menu_keys("");
    }

    fn host(&self) -> AppHost {
        let dir = self
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        AppHost {
            dir,
            beeped: false,
            hold_retrieve: false,
            held: None,
        }
    }

    /// The file's macros: range names whose first cell is a label, with
    /// that label. `\A`-`\Z` and `\0` come first.
    pub fn macros(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self
            .wb
            .names
            .iter()
            .filter_map(|n| match self.wb.get(n.start) {
                Some(Cell::Label { text, .. }) => Some((n.name.clone(), text.clone())),
                _ => None,
            })
            .collect();
        v.sort_by_key(|(n, _)| (!n.starts_with('\\'), n.to_ascii_uppercase()));
        v
    }

    /// Start the macro named `name` on its own thread (one Undo step);
    /// [`Session::poll_macro`] follows it.
    pub fn start_macro(&mut self, name: &str) -> Result<(), String> {
        if self.running.is_some() {
            return Err("A macro is already running".into());
        }
        let start = self
            .wb
            .name(name)
            .map(|n| n.start)
            .ok_or_else(|| format!("No macro named {name}"))?;
        self.mode = Mode::Ready;
        self.anchor = None;
        self.before_command = Some(Box::new(self.wb.clone()));
        let host = self.host();
        let mut kb = lotus_macro::Keyboard::new(
            self.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
        );
        *kb.print_settings_mut() = self.keyboard.print_settings().clone();
        self.running = Some(crate::macro_run::Running::start(
            name,
            self.wb.clone(),
            self.pointer,
            start,
            host.dir,
            kb,
        ));
        Ok(())
    }

    /// The subs of the file's global script that a user can run (no
    /// parameters), as written.
    pub fn script_subs(&self) -> Vec<String> {
        use lotus_file::scripts::ScriptOwner;
        let Some(m) = self
            .wb
            .scripts
            .iter()
            .find(|m| m.owner == ScriptOwner::Globals)
        else {
            return Vec::new();
        };
        let Ok(module) = lotus_script::compile(&m.source) else {
            return Vec::new();
        };
        let mut v: Vec<String> = module
            .procs
            .iter()
            .filter(|p| p.kind == lotus_script::ast::ProcKind::Sub && p.params.is_empty())
            .map(|p| p.name.text.clone())
            .collect();
        v.sort_by_key(|n| n.to_ascii_uppercase());
        v
    }

    /// Whether the file has a script for its Opened event.
    pub fn has_opened_script(&self) -> bool {
        self.wb.scripts.iter().any(|m| {
            m.owner == lotus_file::scripts::ScriptOwner::Document
                && m.events.iter().any(|e| e.eq_ignore_ascii_case("Opened"))
        })
    }

    /// Start sub `name` of the global script on its own thread (one Undo
    /// step); [`Session::poll_macro`] follows it.
    pub fn start_script(&mut self, name: &str) -> Result<(), String> {
        use lotus_file::scripts::ScriptOwner;
        if !self
            .wb
            .scripts
            .iter()
            .any(|m| m.owner == ScriptOwner::Globals)
        {
            return Err("This file has no scripts".into());
        }
        self.run_script(name, crate::macro_run::ScriptJob::Sub(name.to_string()))
    }

    /// Run the file's Opened script (1-2-3 runs it when the file opens;
    /// Lotus 456 when asked, as with an autoexec macro).
    pub fn run_opened_script(&mut self) -> Result<(), String> {
        self.run_script(
            "Opened",
            crate::macro_run::ScriptJob::Event("Opened".into()),
        )
    }

    /// The poll timers a script left: a new or changed one starts again.
    fn set_polls(&mut self, polls: std::collections::BTreeMap<i64, f64>) {
        let now = std::time::Instant::now();
        let old = std::mem::take(&mut self.polls);
        for (n, ms) in polls {
            let every = std::time::Duration::from_secs_f64((ms / 1000.0).max(1.0));
            let next = old
                .iter()
                .find(|(k, d, _)| *k == n && *d == every)
                .map_or(now + every, |(_, _, t)| *t);
            self.polls.push((n, every, next));
        }
    }

    /// Raise the document's Poll<n> event for a timer that has come round
    /// (when nothing else runs). Returns how long until the next one.
    pub fn run_due_poll(&mut self) -> Option<std::time::Duration> {
        let now = std::time::Instant::now();
        if self.running.is_none() && self.menu.is_none() && self.mode == Mode::Ready {
            if let Some(k) = self.polls.iter().position(|(_, _, t)| *t <= now) {
                let (n, every, _) = self.polls[k];
                self.polls[k].2 = now + every;
                let event = format!("Poll{n}");
                let _ = self.run_script(&event, crate::macro_run::ScriptJob::Event(event.clone()));
            }
        }
        self.polls
            .iter()
            .map(|(_, _, t)| t.saturating_duration_since(now))
            .min()
    }

    /// The file is about to close: if its scripts are loaded (a script
    /// has run since it opened), raise its close events and return true;
    /// [`Session::close_step`] then says what they decided. False when
    /// there is nothing to run (Lotus 456 runs no script the user did not
    /// start first) and the file can close now.
    pub fn begin_close(&mut self) -> bool {
        if self.scripts.is_none() || self.running.is_some() {
            return false;
        }
        self.run_script("Close", crate::macro_run::ScriptJob::Close)
            .is_ok()
    }

    /// Click button `k` (its place in `wb.drawn`): run its script.
    pub fn click_button(&mut self, k: usize) -> Result<(), String> {
        let name = self
            .wb
            .drawn
            .get(k)
            .map(|b| b.name.clone())
            .ok_or_else(|| "No such button".to_string())?;
        self.run_script(&name, crate::macro_run::ScriptJob::Button(k))
    }

    fn run_script(&mut self, name: &str, job: crate::macro_run::ScriptJob) -> Result<(), String> {
        if self.running.is_some() {
            return Err("A macro or script is already running".into());
        }
        self.mode = Mode::Ready;
        self.anchor = None;
        self.before_command = Some(Box::new(self.wb.clone()));
        let host = self.host();
        let file_name = self.path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let mut kb = lotus_macro::Keyboard::new(
            self.path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
        );
        *kb.print_settings_mut() = self.keyboard.print_settings().clone();
        let sel = self.selection();
        let ws = lotus_macro::script::Workspace {
            wb: self.wb.clone(),
            pointer: self.pointer,
            selection: (sel.start != sel.end).then_some(sel),
            changed: self.dirty,
            polls: self
                .polls
                .iter()
                .map(|(n, d, _)| (*n, d.as_secs_f64() * 1000.0))
                .collect(),
            file_name,
            menus: self.script_menus.clone(),
            ..Default::default()
        };
        // Another file's scripts (File Retrieve opened one): a new session.
        if self
            .scripts
            .as_ref()
            .is_some_and(|t| t.scripts != self.wb.scripts)
        {
            self.scripts = None;
        }
        let scripts = &self.wb.scripts;
        let thread = self
            .scripts
            .get_or_insert_with(|| crate::macro_run::ScriptThread::new(scripts.clone()));
        let running = match crate::macro_run::Running::start_script(
            thread,
            name,
            job,
            ws,
            host.dir.clone(),
            kb.clone(),
        ) {
            Ok(r) => r,
            // The thread has gone (a script panicked): a new session.
            Err(back) => {
                let (job, ws) = *back;
                let thread = crate::macro_run::ScriptThread::new(self.wb.scripts.clone());
                let r =
                    crate::macro_run::Running::start_script(&thread, name, job, ws, host.dir, kb)
                        .map_err(|_| "Scripts could not be started".to_string())?;
                self.scripts = Some(thread);
                r
            }
        };
        self.running = Some(running);
        Ok(())
    }

    /// Take in what the running macro has done. Returns a message when it
    /// ends or beeps.
    pub fn poll_macro(&mut self) -> Option<String> {
        use crate::macro_run::Event;
        let events = self.running.as_mut()?.events();
        let mut message = None;
        for e in events {
            match e {
                Event::Show(wb, pointer) => {
                    self.repaint_cache.clear();
                    self.wb = *wb;
                    self.pointer = pointer;
                }
                Event::Ask(_) => {}
                Event::Beep => message = Some("(beep)".to_string()),
                Event::Done {
                    wb,
                    pointer,
                    keyboard,
                    menus,
                    script,
                    message: m,
                } => {
                    if let Some(menus) = menus {
                        self.script_menus = *menus;
                    }
                    let file_name = keyboard.file_name.clone();
                    *self.keyboard.print_settings_mut() = keyboard.print_settings().clone();
                    self.repaint_cache.clear();
                    self.wb = *wb;
                    self.pointer = pointer;
                    let mut saved = None;
                    if let Some(end) = script {
                        // The script's selection, the pointer at its start.
                        self.anchor = end.selection.filter(|b| b.start == pointer).map(|b| b.end);
                        self.also_selected = end.also_selected;
                        self.set_polls(end.polls);
                        saved = end.saved;
                        use lotus_macro::session::CloseOutcome;
                        self.close_step = match (end.close, end.closed) {
                            (Some(CloseOutcome::Close(save)), _) => Some(CloseStep::Go(save)),
                            (Some(CloseOutcome::Stay), _) => Some(CloseStep::Stay),
                            (None, Some(save)) => Some(CloseStep::Asked(save)),
                            (None, None) => None,
                        };
                    }
                    let host = self.host();
                    let before = self
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned());
                    if file_name != before {
                        if let Some(n) = &file_name {
                            self.path = Some(host.path(n));
                        }
                    }
                    self.finish_command();
                    if let Some(changed) = saved {
                        // Document.Save wrote the file (Auto-Save's Poll1).
                        self.dirty = changed;
                    }
                    self.clamp_pointer();
                    self.running = None;
                    message = Some(m);
                    if let Some(name) = self.pending_retrieve.take() {
                        self.finish_retrieve(name);
                    }
                }
            }
        }
        message
    }

    /// File > Print's settings, shared with the Classic /Print menu.
    pub fn page_setup(&self) -> &lotus_print::PageSetup {
        &self.keyboard.print_settings().setup
    }

    pub fn set_page_setup(&mut self, setup: lotus_print::PageSetup) {
        // Saved with a .123 file.
        if self.keyboard.print_settings().setup != setup {
            self.dirty = true;
        }
        self.keyboard.print_settings_mut().setup = setup;
    }

    /// Keys for the open menu, in macro notation (`r`, `~`, `{DOWN}`).
    pub fn menu_keys(&mut self, keys: &str) {
        self.before_command
            .get_or_insert_with(|| Box::new(self.wb.clone()));
        let mut host = self.host();
        // A file whose scripts have run gets its PreClose before File
        // Retrieve replaces it, as in 1-2-3.
        host.hold_retrieve = self.scripts.is_some() && !self.retrieving;
        self.keyboard.file_name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let before = self.keyboard.file_name.clone();
        let kb = self.keyboard.clone();
        self.repaint_cache.clear();
        let mut r = lotus_macro::Runner::resume(&mut self.wb, &mut host, self.pointer, kb);
        let result = r.press(keys);
        self.pointer = r.pointer;
        self.menu = r.menu_view();
        self.keyboard = r.keyboard();
        self.menu_message = match result {
            Err(e) => Some(e.to_string()),
            Ok(()) if host.beeped => Some("(beep)".into()),
            Ok(()) => None,
        };
        // File Retrieve opened another file; File Save may have named one.
        if self.keyboard.file_name != before {
            if let Some(n) = &self.keyboard.file_name {
                self.path = Some(host.path(n));
            }
        }
        // A menu left without changing anything is no undo step.
        if !self.keyboard.in_menu() {
            self.finish_command();
        }
        self.clamp_pointer();
        if let Some(name) = host.held.take() {
            match self.run_script("PreClose", crate::macro_run::ScriptJob::PreClose) {
                Ok(()) => self.pending_retrieve = Some(name),
                Err(e) => self.menu_message = Some(e),
            }
        }
    }

    /// PreClose has run for a held File Retrieve: retrieve the file unless
    /// it blocked. 1-2-3 9.8 drops the retrieve without a word when
    /// PreClose blocks (probes/close/fr.sh).
    fn finish_retrieve(&mut self, name: String) {
        if matches!(self.close_step.take(), Some(CloseStep::Stay)) {
            return;
        }
        self.retrieving = true;
        self.open_menu();
        let typed: String = name
            .chars()
            .map(|c| match c {
                '~' => "{~}".to_string(),
                '{' => "{{}".to_string(),
                '}' => "{}}".to_string(),
                c => c.to_string(),
            })
            .collect();
        self.menu_keys(&format!("fr{typed}~"));
        self.retrieving = false;
    }

    // ---------------------------------------------------- clipboard --

    /// Copy the selection. Returns the text for the system clipboard: the
    /// values as shown, a tab between cells and a line per row.
    pub fn copy(&mut self) -> String {
        let b = self.selection();
        let text = self.clip_text(b);
        self.clip = Some((std::sync::Arc::new(self.wb.clip(b)), text.clone()));
        text
    }

    /// Cut: copy the selection, then erase its contents, formats and
    /// styles.
    pub fn cut(&mut self) -> String {
        let text = self.copy();
        let b = self.selection();
        self.checkpoint();
        self.wb.erase(b);
        for s in b.start.sheet..=b.end.sheet {
            let sheet = self.wb.sheet_mut(s);
            for c in b.start.col..=b.end.col {
                sheet.formats.assign(c, b.start.row, b.end.row, None);
                sheet.styles.assign(c, b.start.row, b.end.row, None);
            }
        }
        text
    }

    /// Paste at the selection. `system` is the system clipboard's text:
    /// when it is what the last Copy put there, the copied cells are
    /// pasted with their formulas, formats and styles (one copied cell
    /// fills the whole selection); otherwise the text is entered from the
    /// pointer, a cell per tab and a row per line.
    pub fn paste(&mut self, system: Option<&str>) -> Result<(), String> {
        let to = self.selection();
        let norm = |t: &str| t.replace("\r\n", "\n").trim_end_matches('\n').to_string();
        let ours = match (&self.clip, system) {
            (Some((clip, text)), sys) if sys.is_none_or(|t| norm(t) == norm(text)) => {
                Some(clip.clone())
            }
            _ => None,
        };
        match (ours, system) {
            (Some(clip), _) => {
                self.checkpoint();
                self.wb.paste(&clip, to).map_err(|e| e.to_string())
            }
            (None, Some(t)) => self.paste_text(&norm(t)),
            (None, None) => Ok(()),
        }
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        let start = self.selection().start;
        let rows = usize::from(u16::MAX - start.row) + 1;
        let cols = usize::from(u8::MAX - start.col) + 1;
        for (dr, line) in text.split('\n').enumerate() {
            if dr >= rows || line.split('\t').nth(cols).is_some() {
                return Err("The pasted text does not fit on the sheet".into());
            }
        }
        self.checkpoint();
        for (dr, line) in text.split('\n').enumerate() {
            for (dc, field) in line.split('\t').enumerate() {
                let at = Address::new(start.sheet, start.col + dc as u8, start.row + dr as u16);
                let field = field.trim_end_matches('\r');
                if field.is_empty() {
                    self.wb.clear(at);
                    continue;
                }
                match parse_entry(field, at) {
                    Ok(e) => {
                        self.wb.set(at, e.cell);
                        if let Some(f) = e.format {
                            self.wb.set_format(at, f);
                        }
                    }
                    // Anything 1-2-3 would refuse goes in as a label.
                    Err(_) => self.wb.set(
                        at,
                        Cell::Label {
                            prefix: LabelPrefix::Left,
                            text: field.to_string(),
                        },
                    ),
                }
            }
        }
        Ok(())
    }

    /// The workbook's calculator, knowing the file's path (for
    /// @SCENARIOLAST and @ISFILE).
    pub fn engine(&self) -> Engine<'_> {
        let path = self.path.as_ref().map(|p| p.to_string_lossy().into_owned());
        Engine::new(&self.wb).with_session(lotus_calc::Session {
            path,
            ..Default::default()
        })
    }

    /// The version groups saved in the file.
    pub fn version_groups(&self) -> Vec<String> {
        self.wb
            .versions
            .groups
            .iter()
            .map(|g| g.name.clone())
            .collect()
    }

    /// Range > Version Groups > a group: show it (each of its versions in
    /// its range), as an undoable change.
    pub fn show_version_group(&mut self, name: &str) -> Result<(), String> {
        let was = self.dirty;
        self.checkpoint();
        self.wb.show_version_group(name).inspect_err(|_| {
            self.undo.pop();
            self.dirty = was;
        })
    }

    /// A change to the versions (Range > Version Manager), undoable; on
    /// failure nothing changes.
    pub fn change_versions<T>(
        &mut self,
        f: impl FnOnce(&mut Workbook, lotus_file::versions::Stamp) -> Result<T, String>,
    ) -> Result<T, String> {
        let was = self.dirty;
        self.checkpoint();
        let (who, when) = lotus_file::versions::user_now();
        let by = lotus_file::versions::Stamp { who: &who, when };
        f(&mut self.wb, by).inspect_err(|_| {
            self.undo.pop();
            self.dirty = was;
        })
    }

    /// Do what the Version Manager window asked for.
    pub fn version_action(&mut self, a: crate::versions_ui::Action) -> Result<(), String> {
        use crate::versions_ui::Action as A;
        self.commit()?;
        self.change_versions(|wb, by| match a {
            A::NewVersion(r, n) => wb.new_version(&r, n.as_deref(), by).map(|_| ()),
            A::Show(r, v) => wb.show_range_version(&r, &v),
            A::Delete(r, v) => wb.delete_version(&r, &v),
            A::Comment(r, v, c) => {
                let ver = wb
                    .version_mut(&r, &v)
                    .ok_or_else(|| format!("Version '{v}' does not exist."))?;
                ver.history.comment = (!c.is_empty()).then_some(c);
                ver.history.touch(by);
                Ok(())
            }
            // A group of the versions showing in each range.
            A::NewGroup(n) => {
                let g = wb.new_version_group(n.as_deref(), by);
                let showing: Vec<(String, String)> = wb
                    .versions
                    .ranges
                    .iter()
                    .filter_map(|r| Some((r.name.clone(), r.current.clone()?)))
                    .collect();
                for (r, v) in showing {
                    wb.add_to_version_group(&g, &r, &v, None, by)?;
                }
                Ok(())
            }
            A::ShowGroup(g) => wb.show_version_group(&g),
            A::DeleteGroup(g) => {
                wb.delete_version_group(&g);
                Ok(())
            }
        })
    }

    /// The cells range name `n` names.
    pub fn name_block(&self, n: &str) -> Option<Block> {
        self.wb.name(n).map(|r| Block::new(r.start, r.end))
    }

    /// The workbook's range names.
    pub fn range_names(&self) -> Vec<String> {
        self.wb.names.iter().map(|n| n.name.clone()).collect()
    }

    /// The workbook's versions.
    pub fn versions(&self) -> &lotus_file::versions::Versions {
        &self.wb.versions
    }

    fn clip_text(&self, b: Block) -> String {
        let eng = self.engine();
        let mut out = String::new();
        for r in b.start.row..=b.end.row {
            let line: Vec<String> = (b.start.col..=b.end.col)
                .map(|c| {
                    let at = Address::new(b.start.sheet, c, r);
                    match eng.value(at) {
                        Value::Blank => String::new(),
                        Value::Text(t) => t,
                        v => display_in(&v, self.wb.format_at(at), 40).trim().to_string(),
                    }
                })
                .collect();
            out.push_str(&line.join("\t"));
            out.push('\n');
        }
        out
    }

    /// DEL: erase the selection's contents (formats stay).
    pub fn clear(&mut self) {
        if self.mode != Mode::Ready {
            return;
        }
        self.checkpoint();
        self.wb.erase(self.selection());
    }

    /// Label alignment for the selection's labels.
    pub fn align_labels(&mut self, prefix: LabelPrefix) {
        self.checkpoint();
        self.wb.align_labels(self.selection(), prefix);
    }

    /// Set a style property on the selection.
    pub fn restyle(&mut self, change: lotus_file::StyleChange) -> Result<(), String> {
        self.checkpoint();
        if self.wb.restyle(self.selection(), change) {
            Ok(())
        } else {
            Err("This file has no room for more styles (1-2-3 keeps 256)".into())
        }
    }

    /// The style of the pointer's cell.
    pub fn current_style(&self) -> lotus_file::Style {
        self.wb.style_at(self.pointer).copied().unwrap_or_default()
    }

    /// Bold, italic or underline on or off for the selection: on unless
    /// the pointer's cell already has it.
    pub fn toggle(&mut self, attribute: u16) -> Result<(), String> {
        use lotus_file::StyleChange::*;
        let on = self.current_style().attributes & attribute == 0;
        self.restyle(match attribute {
            1 => Bold(on),
            2 => Italic(on),
            _ => Underline(on),
        })
    }

    /// Lines on `edges` of the selection (`None` removes them).
    pub fn set_borders(
        &mut self,
        edges: lotus_file::Edges,
        line: Option<lotus_file::colors::Line>,
    ) {
        self.checkpoint();
        self.wb.set_borders(self.selection(), edges, line);
    }

    pub fn set_format(&mut self, code: Option<u8>) {
        self.checkpoint();
        let b = self.selection();
        self.wb.set_format_range(
            b.start,
            b.end,
            code.map(lotus_file::NumberFormat::from_code),
        );
    }

    /// Chart the selected cells (Create > Chart) and select the chart.
    pub fn new_chart(&mut self, kind: lotus_file::ChartType) -> Result<(), String> {
        self.commit()?;
        let b = self.selection();
        if b.start == b.end {
            return Err("select the cells to chart first".into());
        }
        self.checkpoint();
        let spec = lotus_file::ChartSpec::of_block(&self.wb, b, kind);
        self.wb.add_chart(spec);
        self.chart = Some(self.wb.charts().len() - 1);
        Ok(())
    }

    /// Change chart `k` (of `wb.charts()`); it stays selected.
    pub fn change_chart(&mut self, k: usize, spec: lotus_file::ChartSpec) {
        let Some(c) = self.wb.charts().get(k).cloned() else {
            return;
        };
        self.checkpoint();
        self.wb.change_chart(&c, spec);
        self.chart = Some(if c.added.is_some() {
            k
        } else {
            self.wb.charts().len() - 1
        });
    }

    /// Delete chart `k` (of `wb.charts()`).
    pub fn delete_chart(&mut self, k: usize) {
        let Some(c) = self.wb.charts().get(k).cloned() else {
            return;
        };
        self.checkpoint();
        self.wb.delete_chart(&c);
        self.chart = None;
    }

    pub fn insert_sheet(&mut self) -> Result<(), String> {
        if self.sheet_count() >= 256 {
            return Err("A workbook can contain at most 256 sheets".into());
        }
        let at = self
            .sheet()
            .checked_add(1)
            .ok_or("No room for another sheet")?;
        let previous = Box::new(self.wb.clone());
        self.wb.insert_sheets(at, 1).map_err(|e| e.to_string())?;
        self.record(UndoEntry::Workbook(previous));
        self.pointer = Address::new(at, 0, 0);
        self.anchor = None;
        Ok(())
    }

    pub fn delete_sheet(&mut self) {
        if self.sheet_count() <= 1 {
            return;
        }
        self.checkpoint();
        self.wb.delete_sheets(self.sheet(), 1);
        self.clamp_pointer();
    }

    pub fn insert_rows(&mut self) -> Result<(), String> {
        let b = self.selection();
        let n = u16::try_from(b.rows()).map_err(|_| lotus_file::EditError::OffSheet.to_string())?;
        let previous = Box::new(self.wb.clone());
        self.wb
            .insert_rows((b.start.sheet, b.end.sheet), b.start.row, n)
            .map_err(|e| e.to_string())?;
        self.record(UndoEntry::Workbook(previous));
        Ok(())
    }

    pub fn delete_rows(&mut self) {
        let b = self.selection();
        self.checkpoint();
        self.wb.delete_selected_rows(b);
    }

    pub fn insert_columns(&mut self) -> Result<(), String> {
        let b = self.selection();
        let n = u8::try_from(b.cols()).map_err(|_| lotus_file::EditError::OffSheet.to_string())?;
        let previous = Box::new(self.wb.clone());
        self.wb
            .insert_cols((b.start.sheet, b.end.sheet), b.start.col, n)
            .map_err(|e| e.to_string())?;
        self.record(UndoEntry::Workbook(previous));
        Ok(())
    }

    pub fn delete_columns(&mut self) {
        let b = self.selection();
        self.checkpoint();
        self.wb.delete_selected_cols(b);
    }

    // ------------------------------------------------------- moving --

    /// Move the pointer (finishing any entry first, as 1-2-3's arrow keys
    /// do). With `extend`, the selection grows from where it started.
    pub fn move_by(&mut self, dr: i32, dc: i32, extend: bool) -> Result<(), String> {
        if matches!(self.mode, Mode::Entry { editing: true, .. }) {
            return Ok(()); // arrow keys move the text cursor while editing
        }
        self.commit()?;
        let p = self.pointer;
        let row = (p.row as i32 + dr).clamp(0, LAST_ROW as i32) as u16;
        let col = (p.col as i32 + dc).clamp(0, LAST_COL as i32) as u8;
        self.go(Address::new(p.sheet, col, row), extend);
        Ok(())
    }

    pub fn go(&mut self, to: Address, extend: bool) {
        self.also_selected.clear();
        if extend {
            self.anchor.get_or_insert(self.pointer);
        } else {
            self.anchor = None;
        }
        self.pointer = to;
    }

    pub fn go_sheet(&mut self, sheet: u8) -> Result<(), String> {
        self.commit()?;
        let s = sheet.min((self.sheet_count() - 1) as u8);
        self.pointer = Address::new(s, 0, 0);
        self.anchor = None;
        Ok(())
    }

    /// END then an arrow: to the edge of the block of filled cells.
    pub fn end_move(&mut self, dr: i32, dc: i32, extend: bool) -> Result<(), String> {
        self.commit()?;
        let filled = |a: Address| self.wb.get(a).is_some();
        let step = |a: Address| -> Option<Address> {
            let r = a.row as i32 + dr;
            let c = a.col as i32 + dc;
            ((0..=LAST_ROW as i32).contains(&r) && (0..=LAST_COL as i32).contains(&c))
                .then(|| Address::new(a.sheet, c as u8, r as u16))
        };
        let mut a = self.pointer;
        if filled(a) && step(a).is_some_and(filled) {
            while let Some(n) = step(a).filter(|&n| filled(n)) {
                a = n;
            }
        } else {
            while let Some(n) = step(a) {
                a = n;
                if filled(n) {
                    break;
                }
            }
        }
        self.go(a, extend);
        Ok(())
    }

    /// GOTO: an address or range name.
    pub fn goto(&mut self, target: &str) -> Result<(), String> {
        self.commit()?;
        let t = target.trim();
        let at = match self.wb.name(t) {
            Some(n) => n.start,
            None => match lotus_file::parse::parse(t, self.pointer) {
                Ok(lotus_file::formula::Expr::Cell(c)) => c.addr,
                Ok(lotus_file::formula::Expr::Range(a, _)) => a.addr,
                _ => return Err(format!("{t}: not an address or range name")),
            },
        };
        self.go(at, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn full_sheet_line_edits_preserve_extent_and_history() {
        for rows in [true, false] {
            let mut s = Session::default();
            let first = Address::new(0, 0, 0);
            let last = Address::new(1, u8::MAX, u16::MAX);
            let other = Address::new(2, 0, 0);
            for at in [first, last, other] {
                s.wb.set(at, Cell::Number(42.0));
            }
            s.go(first, false);
            s.go(last, true);
            let result = if rows {
                s.insert_rows()
            } else {
                s.insert_columns()
            };
            assert!(result.is_err());
            assert!(!s.dirty && !s.can_undo());
            if rows {
                s.delete_rows();
            } else {
                s.delete_columns();
            }
            assert!(s.wb.get(first).is_none() && s.wb.get(last).is_none());
            assert_eq!(s.wb.get(other), Some(&Cell::Number(42.0)));
            s.undo();
            assert_eq!(s.wb.get(last), Some(&Cell::Number(42.0)));
        }
    }

    #[test]
    fn sheet_limit_preserves_session_state() {
        let mut s = Session::default();
        s.wb.sheet_mut(254);
        s.go_sheet(254).unwrap();
        s.insert_sheet().unwrap();
        assert_eq!(s.sheet(), 255);
        s.dirty = false;
        let before = s.undo.len();
        for sheet in [255, 0] {
            s.go_sheet(sheet).unwrap();
            assert!(s.insert_sheet().is_err());
            assert_eq!(
                (s.sheet(), s.sheet_count(), s.undo.len(), s.dirty),
                (sheet, 256, before, false)
            );
        }
    }

    #[test]
    fn align_sparse_multisheet_selection_and_undo() {
        let mut s = Session::default();
        let label = |prefix| Cell::Label {
            prefix,
            text: "Sales".into(),
        };
        let first = Address::new(0, 1, 0);
        let last = Address::new(1, 254, u16::MAX);
        let outside = Address::new(0, 255, 400);
        let number = Address::new(1, 37, 1000);
        for at in [first, last, outside] {
            s.wb.set(at, label(LabelPrefix::Left));
        }
        s.wb.set(number, Cell::Number(7.0));
        s.go(first, false);
        s.go(last, true);
        s.align_labels(LabelPrefix::Right);
        assert!(s.dirty && s.can_undo());
        for at in [first, last] {
            assert_eq!(s.wb.get(at), Some(&label(LabelPrefix::Right)));
        }
        assert_eq!(s.wb.get(outside), Some(&label(LabelPrefix::Left)));
        assert_eq!(s.wb.get(number), Some(&Cell::Number(7.0)));
        assert_eq!(s.wb.sheets.iter().map(|s| s.cells.len()).sum::<usize>(), 4);
        s.undo();
        assert_eq!(s.wb.get(last), Some(&label(LabelPrefix::Left)));
        s.redo();
        assert_eq!(s.wb.get(first), Some(&label(LabelPrefix::Right)));
    }

    #[test]
    fn external_paste_overflow_is_atomic() {
        for (at, text) in [
            (Address::new(0, 0, u16::MAX), "1\n2"),
            (Address::new(0, u8::MAX, 0), "1\t2"),
        ] {
            let mut s = Session {
                pointer: at,
                ..Default::default()
            };
            s.wb.set(at, Cell::Number(17.0));
            let before = s.wb.clone();
            assert!(s.paste(Some(text)).is_err());
            assert_eq!(s.wb, before);
            assert!(!s.dirty && !s.can_undo());
        }
    }

    #[test]
    fn filename_formula_knows_open_workbook() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("formula.123");
        Session::default().save(Some(&path)).unwrap();
        let session = Session::open(&path).unwrap();
        let value = session
            .engine()
            .evaluate(r#"@CELL("filename";A1)"#, a("A2"))
            .unwrap();
        assert_eq!(value, Value::Text(path.to_string_lossy().into_owned()));
    }

    #[test]
    fn failed_save_preserves_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workbook.123");
        std::fs::write(&path, b"original").unwrap();
        assert!(lotus_file::replace_file(&path, |file| {
            std::io::Write::write_all(file, b"partial")?;
            Err(std::io::Error::other("write failed"))
        })
        .is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn charts_are_named_before_a_save_leaves_them_out() {
        let mut wb = Workbook::default();
        wb.embedded.push(lotus_file::Embedded {
            kind: ".cht".into(),
            name: "Lotus Chart".into(),
            stream: Vec::new(),
            stream_name: String::new(),
        });
        let file = lotus_file::LotusFile {
            format: lotus_file::FileFormat::Lotus123 { version: 0x1005 },
            workbook: wb,
            skipped: vec![(0x0A00, 1)],
            warnings: Vec::new(),
        };
        assert_eq!(unread(&file), vec!["1 chart"]);
    }

    /// Range > Version Manager: a version made of a named range, another
    /// shown, a comment, a group of the versions showing; each can be
    /// undone, and saving as .wk4 warns that versions are left out.
    /// A .123 file's print settings are the page setup when it is
    /// opened, and the page setup is saved with it.
    #[test]
    fn page_setup_saved_with_the_file() {
        let dir = std::env::temp_dir().join(format!("lotus456-ps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.123");
        let mut s = Session::default();
        s.go(a("A1"), false);
        type_str(&mut s, "1");
        s.commit().unwrap();
        let mut setup = s.page_setup().clone();
        setup.landscape = true;
        setup.header = "|Page #".into();
        setup.range = Some(Block::new(a("A1"), a("C9")));
        setup.title_rows = Some((0, 0));
        s.set_page_setup(setup.clone());
        assert!(s.dirty);
        s.save(Some(&path)).unwrap();
        assert_eq!(s.wb.print.texts[1], "Page #");
        let back = Session::open(&path).unwrap();
        assert_eq!(*back.page_setup(), setup);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn versions_made_shown_and_undone() {
        use crate::versions_ui::Action as A;
        let mut s = Session::default();
        s.go(a("A1"), false);
        type_str(&mut s, "10");
        s.commit().unwrap();
        s.wb.set_name("SALES", Block::new(a("A1"), a("A1")));
        s.version_action(A::NewVersion("SALES".into(), Some("Best".into())))
            .unwrap();
        s.go(a("A1"), false);
        type_str(&mut s, "11");
        s.commit().unwrap();
        s.version_action(A::NewVersion("SALES".into(), None))
            .unwrap();
        let r = s.versions().range("SALES").unwrap();
        let names: Vec<&str> = r.versions.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["Best", "Original", "Version 1"]);
        assert_eq!(r.current.as_deref(), Some("Version 1"));
        s.version_action(A::Show("SALES".into(), "Best".into()))
            .unwrap();
        assert_eq!(s.wb.get(a("A1")), Some(&Cell::Number(11.0)), "Best got 11");
        s.version_action(A::Show("SALES".into(), "Original".into()))
            .unwrap();
        assert_eq!(s.wb.get(a("A1")), Some(&Cell::Number(10.0)));
        s.version_action(A::Comment("SALES".into(), "Best".into(), "hi".into()))
            .unwrap();
        s.version_action(A::NewGroup(Some("Plan".into()))).unwrap();
        let g = s.versions().group("Plan", None).unwrap();
        assert_eq!(g.members[0].version, "Original");
        assert!(s
            .version_action(A::Show("SALES".into(), "Nope".into()))
            .is_err());
        assert!(s
            .would_lose(SaveFormat::Wk4)
            .contains(&"Version Manager versions".to_string()));
        assert!(s.would_lose(SaveFormat::Lotus123).is_empty());
        s.undo();
        assert!(s.versions().groups.is_empty());
        s.undo();
        s.undo();
        assert_eq!(s.wb.get(a("A1")), Some(&Cell::Number(11.0)));
    }

    #[test]
    fn charts_are_made_changed_deleted_and_undone() {
        let mut s = Session::default();
        for (i, row) in ["x,Q1,Q2", "North,1,2", "South,3,4"].iter().enumerate() {
            for (j, v) in row.split(',').enumerate() {
                s.go(Address::new(0, j as u8, i as u16), false);
                type_str(&mut s, v);
                s.commit().unwrap();
            }
        }
        assert!(s.new_chart(lotus_file::ChartType::Bar).is_err());
        s.go(a("A1"), false);
        s.go(a("C3"), true);
        s.new_chart(lotus_file::ChartType::Bar).unwrap();
        let c = &s.wb.charts()[0];
        assert_eq!(s.chart, Some(0));
        assert_eq!(c.series.len(), 2);
        assert_eq!(c.x, Some(Block::new(a("B1"), a("C1"))));
        let mut spec = c.spec();
        spec.kind = lotus_file::ChartType::Pie;
        spec.title[0] = Some("Sales".into());
        s.change_chart(0, spec);
        assert_eq!(s.wb.charts()[0].kind, lotus_file::ChartType::Pie);
        // Saved and read again, the chart is in the file.
        let bytes = lotus_file::write(&s.wb, SaveFormat::Lotus123).unwrap();
        let back = lotus_file::read(&bytes).unwrap().workbook;
        let c = &back.charts()[0];
        assert_eq!(c.kind, lotus_file::ChartType::Pie);
        assert_eq!(c.title[0].as_deref(), Some("Sales"));
        assert_eq!(c.series.len(), 2);
        assert!(c.stream.is_some());
        s.delete_chart(0);
        assert!(s.wb.charts().is_empty());
        s.undo();
        assert_eq!(s.wb.charts().len(), 1);
    }

    #[test]
    fn only_saving_as_123_from_the_file_itself_keeps_charts() {
        let mut wb = Workbook::default();
        wb.sheets.push(Default::default());
        let bytes = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
        let file = lotus_file::read(&bytes).unwrap();
        let mut s = Session::with(file.workbook, None);
        s.unread = vec!["1 chart".into()];
        assert!(s.would_lose(SaveFormat::Lotus123).is_empty());
        assert_eq!(s.would_lose(SaveFormat::Wk4), ["1 chart"]);
        // A workbook not read from a .123 file has nothing to keep it from.
        s.wb.original = Default::default();
        assert_eq!(s.would_lose(SaveFormat::Lotus123), ["1 chart"]);
    }

    use super::*;
    use lotus_calc::{Engine, Value};

    fn a(s: &str) -> Address {
        s.parse().unwrap()
    }

    fn type_str(s: &mut Session, text: &str) {
        for c in text.chars() {
            s.type_char(c);
        }
    }

    #[test]
    fn copy_and_paste_shift_references() {
        let mut s = Session::default();
        s.wb.set(a("A1"), Cell::Number(2.0));
        s.go(a("B1"), false);
        type_str(&mut s, "+A1*10");
        s.commit().unwrap();
        let text = s.copy();
        assert_eq!(text, "20\n");
        // One copied cell fills the whole selection.
        s.wb.set(a("A2"), Cell::Number(3.0));
        s.wb.set(a("A3"), Cell::Number(4.0));
        s.go(a("B2"), false);
        s.go(a("B3"), true);
        s.paste(Some("20\r\n")).unwrap();
        assert_eq!(s.edit_line(), "+A3*10");
        assert_eq!(Engine::new(&s.wb).value(a("B2")), Value::Number(30.0));
    }

    #[test]
    fn cut_erases_and_text_from_elsewhere_is_typed_in() {
        let mut s = Session::default();
        type_str(&mut s, "Sales");
        s.commit().unwrap();
        s.cut();
        assert!(s.wb.get(a("A1")).is_none());
        s.go(a("C2"), false);
        s.paste(Some("Region\t2024\nNorth\t+(2\n")).unwrap();
        let eng = Engine::new(&s.wb);
        assert_eq!(eng.value(a("C2")), Value::Text("Region".into()));
        assert_eq!(eng.value(a("D2")), Value::Number(2024.0));
        assert_eq!(eng.value(a("C3")), Value::Text("North".into()));
        // An entry 1-2-3 would refuse goes in as a label.
        assert_eq!(eng.value(a("D3")), Value::Text("+(2".into()));
        s.undo();
        assert!(s.wb.get(a("C2")).is_none());
    }

    #[test]
    fn styling_the_selection_and_undo() {
        let mut s = Session::default();
        s.go(a("B2"), false);
        s.go(a("C3"), true);
        s.toggle(1).unwrap();
        assert!(s.current_style().bold());
        assert!(s.wb.style_at(a("C3")).unwrap().bold());
        s.toggle(1).unwrap();
        assert!(!s.current_style().bold());
        s.set_borders(
            lotus_file::Edges::Outline,
            Some(lotus_file::colors::Line {
                color: 0xEF,
                style: lotus_file::colors::LineStyle::Thin,
            }),
        );
        assert!(s.wb.borders_at(a("B2")).top.is_some());
        s.undo();
        assert!(s.wb.borders_at(a("B2")).top.is_none());
    }

    #[test]
    fn classic_menu_from_the_keyboard() {
        let mut s = Session::default();
        type_str(&mut s, "5");
        s.commit().unwrap();
        s.dirty = false;
        // /Copy A1 to B1..B3.
        s.open_menu();
        assert!(s.menu.as_ref().unwrap().items.contains(&"Copy"));
        s.menu_keys("c");
        s.menu_keys("~");
        s.menu_keys("{RIGHT}");
        s.menu_keys(".");
        s.menu_keys("{DOWN}{DOWN}");
        assert_eq!(s.selection(), Block::new(a("B1"), a("B3")));
        s.menu_keys("~");
        assert!(!s.in_menu());
        assert_eq!(s.pointer, a("A1"));
        assert_eq!(Engine::new(&s.wb).value(a("B3")), Value::Number(5.0));
        assert!(s.dirty);
        s.undo();
        assert!(s.wb.get(a("B3")).is_none());
        // Opening the menu and backing out changes nothing.
        s.dirty = false;
        s.open_menu();
        s.menu_keys("{ESC}");
        assert!(!s.in_menu() && !s.dirty);
        s.redo();
        assert_eq!(Engine::new(&s.wb).value(a("B3")), Value::Number(5.0));
        s.open_menu();
        s.undo();
        s.menu_keys("{ESC}");
        s.redo();
        assert_eq!(Engine::new(&s.wb).value(a("B3")), Value::Number(5.0));
    }

    #[test]
    fn running_a_macro() {
        let mut s = Session::default();
        // \A: put 7 in B1, then add 1 to it.
        s.wb.set(
            a("D1"),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "{GOTO}B1~7~{LET B1;B1+1}".into(),
            },
        );
        s.wb.names.push(lotus_file::NamedRange {
            name: "\\A".into(),
            start: a("D1"),
            end: a("D1"),
        });
        assert_eq!(s.macros()[0].0, "\\A");
        s.start_macro("\\A").unwrap();
        let msg = loop {
            if let Some(m) = s.poll_macro().filter(|_| s.running.is_none()) {
                break m;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(msg.contains("ended"), "{msg}");
        assert_eq!(Engine::new(&s.wb).value(a("B1")), Value::Number(8.0));
        s.undo();
        assert!(s.wb.get(a("B1")).is_none());
    }

    /// Scripts keep their variables while the file is open: a sub run
    /// twice counts to 2, and works on the workbook as the user left it
    /// in between.
    #[test]
    fn scripts_keep_their_variables_between_runs() {
        let mut s = Session::default();
        s.wb.scripts.push(lotus_file::scripts::ScriptModule {
            owner: lotus_file::scripts::ScriptOwner::Globals,
            events: Vec::new(),
            source: "Dim N As Integer\nSub Bump\n N = N + 1\n [A1].Contents = CStr(N)\nEnd Sub"
                .into(),
        });
        let run = |s: &mut Session| {
            s.start_script("Bump").unwrap();
            loop {
                if let Some(m) = s.poll_macro().filter(|_| s.running.is_none()) {
                    break m;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let m = run(&mut s);
        assert!(m.contains("ended"), "{m}");
        s.wb.set(a("B1"), Cell::Number(5.0));
        run(&mut s);
        assert_eq!(Engine::new(&s.wb).value(a("A1")), Value::Number(2.0));
        assert_eq!(s.wb.get(a("B1")), Some(&Cell::Number(5.0)));
    }

    /// scripts.123 closing after its Opened script ran: its PreClose
    /// blocks, its PostClose takes its menu off the menu bar and closes
    /// the file itself, asking first whether to save if it changed.
    #[test]
    fn closing_runs_the_files_close_events() {
        use crate::macro_run::{Answer, Request};
        let Some(root) = std::env::var_os("LOTUS456_SAMPLES") else {
            return;
        };
        let path = std::path::Path::new(&root).join("Extra/123/Scripts/scripts.123");
        // `answer`: the MessageBox button to press (6 Yes, 7 No, 2 Cancel).
        let finish = |s: &mut Session, answer: Option<i32>| {
            let start = std::time::Instant::now();
            while s.running.is_some() {
                assert!(
                    start.elapsed().as_secs() < 20,
                    "asking {:?}",
                    s.running.as_ref().unwrap().asking
                );
                if let Some(m) = s.poll_macro() {
                    eprintln!("{m}");
                }
                if let (Some(Request::Message { buttons, .. }), Some(b)) =
                    (&s.running.as_ref().and_then(|r| r.asking.clone()), answer)
                {
                    // scripts.123 asks Yes/No/Cancel.
                    assert_eq!(buttons & 7, 3);
                    s.running.as_mut().unwrap().answer(Answer::Button(b));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // No script run yet: nothing to raise, the file just closes.
        let mut s = Session::open(&path).unwrap();
        assert!(!s.begin_close());
        // After Opened: closes without saving, the Script menu gone.
        s.run_opened_script().unwrap();
        finish(&mut s, None);
        assert!(!s.dirty, "Opened changed nothing");
        assert_eq!(s.script_menus.added().len(), 1);
        assert!(s.begin_close());
        finish(&mut s, None);
        assert_eq!(s.close_step, Some(CloseStep::Go(Some(false))));
        assert!(s.script_menus.added().is_empty());
        // Changed: its own question, answered Yes, says to save.
        let mut s = Session::open(&path).unwrap();
        s.run_opened_script().unwrap();
        finish(&mut s, None);
        s.dirty = true;
        assert!(s.begin_close());
        finish(&mut s, Some(6));
        assert_eq!(s.close_step, Some(CloseStep::Go(Some(true))));
        // Answered Cancel: the file stays open, with its Script menu.
        let mut s = Session::open(&path).unwrap();
        s.run_opened_script().unwrap();
        finish(&mut s, None);
        s.dirty = true;
        assert!(s.begin_close());
        finish(&mut s, Some(2));
        assert_eq!(s.close_step, Some(CloseStep::Stay));
        assert_eq!(s.script_menus.added().len(), 1);
    }

    /// Run the macro thread until the run (and any retrieve after it) ends.
    fn settle(s: &mut Session) {
        let start = std::time::Instant::now();
        while s.running.is_some() {
            assert!(start.elapsed().as_secs() < 20);
            s.poll_macro();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Classic File Retrieve over a file whose scripts have run raises its
    /// PreClose first: a script without one lets the other file in.
    #[test]
    fn file_retrieve_raises_pre_close_first() {
        let dir = std::env::temp_dir().join(format!("lotus456-fr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut other = Session::default();
        other.wb.set(a("A1"), Cell::Number(42.0));
        other.save(Some(&dir.join("other.123"))).unwrap();
        let mut s = Session {
            path: Some(dir.join("first.123")),
            ..Default::default()
        };
        s.wb.scripts.push(lotus_file::scripts::ScriptModule {
            owner: lotus_file::scripts::ScriptOwner::Globals,
            events: Vec::new(),
            source: "Sub Hello\n [B1].Contents = \"hi\"\nEnd Sub".into(),
        });
        s.start_script("Hello").unwrap();
        settle(&mut s);
        s.open_menu();
        s.menu_keys("fr");
        s.menu_keys("other~");
        assert!(s.running.is_some(), "PreClose raised before the retrieve");
        settle(&mut s);
        assert_eq!(s.path, Some(dir.join("other.123")), "{:?}", s.menu_message);
        assert!(matches!(s.wb.get(a("A1")), Some(Cell::Number(n)) if *n == 42.0));
        assert_eq!(s.close_step, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// scripts.123 after its Opened: its PreClose blocks, so 1-2-3 keeps it
    /// open, Script menu and all, and drops the retrieve
    /// (probes/close/fr.sh).
    #[test]
    fn file_retrieve_blocked_by_pre_close() {
        let Some(root) = std::env::var_os("LOTUS456_SAMPLES") else {
            return;
        };
        let path = std::path::Path::new(&root).join("Extra/123/Scripts/scripts.123");
        let dir = std::env::temp_dir().join(format!("lotus456-frb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let blank = dir.join("blank.123");
        Session::default().save(Some(&blank)).unwrap();
        let mut s = Session::open(&path).unwrap();
        s.run_opened_script().unwrap();
        settle(&mut s);
        s.open_menu();
        s.menu_keys("fr");
        s.menu_keys(&format!("{}~", blank.display()));
        assert!(s.running.is_some(), "PreClose raised");
        settle(&mut s);
        assert_eq!(s.path.as_deref(), Some(path.as_path()));
        assert_eq!(s.script_menus.added().len(), 1);
        assert_eq!(s.close_step, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_endless_macro_is_stopped_with_ctrl_break() {
        let mut s = Session::default();
        // \L counts up in B1 forever.
        s.wb.set(
            a("D1"),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "{LET B1;B1+1}{BRANCH D1}".into(),
            },
        );
        s.wb.names.push(lotus_file::NamedRange {
            name: "\\L".into(),
            start: a("D1"),
            end: a("D1"),
        });
        s.start_macro("\\L").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.running.as_mut().unwrap().stop();
        let msg = loop {
            if let Some(m) = s.poll_macro().filter(|_| s.running.is_none()) {
                break m;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(msg.contains("Ctrl+Break"), "{msg}");
        assert!(matches!(Engine::new(&s.wb).value(a("B1")), Value::Number(n) if n > 0.0));
    }

    #[test]
    fn stopping_cancels_a_question() {
        let mut s = Session::default();
        s.wb.set(
            a("D1"),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "{GET-LABEL \"Name?\";B2}{LET B3;1}".into(),
            },
        );
        s.wb.names.push(lotus_file::NamedRange {
            name: "\\N".into(),
            start: a("D1"),
            end: a("D1"),
        });
        s.start_macro("\\N").unwrap();
        while s.running.as_ref().unwrap().asking.is_none() {
            s.poll_macro();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.running.as_mut().unwrap().stop();
        while s.running.is_some() {
            s.poll_macro();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(s.wb.get(a("B3")).is_none());
    }

    #[test]
    fn a_macro_asks_and_the_window_answers() {
        use crate::macro_run::{Answer, Request};
        let mut s = Session::default();
        s.wb.set(
            a("D1"),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "{LET B1;1}{GET-LABEL \"Name?\";B2}".into(),
            },
        );
        s.wb.names.push(lotus_file::NamedRange {
            name: "\\N".into(),
            start: a("D1"),
            end: a("D1"),
        });
        s.start_macro("\\N").unwrap();
        // Wait for the question; the sheet shows B1 already set.
        loop {
            s.poll_macro();
            if s.running.as_ref().unwrap().asking.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(
            s.running.as_ref().unwrap().asking,
            Some(Request::Prompt { ref prompt, .. }) if prompt == "Name?"
        ));
        assert_eq!(s.wb.get(a("B1")), Some(&Cell::Number(1.0)));
        s.running
            .as_mut()
            .unwrap()
            .answer(Answer::Text(Some("Ada".into())));
        while s.running.is_some() {
            s.poll_macro();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(Engine::new(&s.wb).value(a("B2")), Value::Text("Ada".into()));
    }

    #[test]
    fn typing_entries_and_moving() {
        let mut s = Session::default();
        type_str(&mut s, "Sales");
        assert_eq!(s.mode_name(), "Label");
        s.move_by(1, 0, false).unwrap();
        type_str(&mut s, "12");
        assert_eq!(s.mode_name(), "Value");
        s.move_by(1, 0, false).unwrap();
        type_str(&mut s, "+A2*2");
        s.commit().unwrap();
        assert_eq!(Engine::new(&s.wb).value(a("A3")), Value::Number(24.0));
        assert_eq!(s.edit_line(), "+A2*2");
        assert!(s.dirty);
    }

    #[test]
    fn bad_entries_stay_in_the_edit_line() {
        let mut s = Session::default();
        type_str(&mut s, "+A1+");
        assert!(s.commit().is_err());
        assert_eq!(s.mode_name(), "Value");
        s.cancel();
        assert_eq!(s.wb.get(a("A1")), None);
    }

    #[test]
    fn edit_undo_redo() {
        let mut s = Session::default();
        type_str(&mut s, "5");
        s.commit().unwrap();
        s.start_edit();
        s.type_char('0');
        s.commit().unwrap();
        assert_eq!(s.wb.get(a("A1")), Some(&lotus_file::Cell::Number(50.0)));
        s.undo();
        assert_eq!(s.wb.get(a("A1")), Some(&lotus_file::Cell::Number(5.0)));
        s.redo();
        assert_eq!(s.wb.get(a("A1")), Some(&lotus_file::Cell::Number(50.0)));
    }

    #[test]
    fn selection_clear_and_end_moves() {
        let mut s = Session::default();
        for r in 0..5u16 {
            s.wb.set(Address::new(0, 0, r), lotus_file::Cell::Number(r as f64));
        }
        s.end_move(1, 0, false).unwrap();
        assert_eq!(s.pointer, a("A5"));
        s.move_by(-1, 0, true).unwrap();
        s.move_by(0, 1, true).unwrap();
        assert_eq!(s.selection(), Block::new(a("A5"), a("B4")));
        s.clear();
        assert_eq!(s.wb.get(a("A4")), None);
        assert!(s.wb.get(a("A3")).is_some());
    }

    #[test]
    fn sheets_and_saving() {
        let dir = std::env::temp_dir().join(format!("lotus456-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::default();
        type_str(&mut s, "one");
        s.insert_sheet().unwrap();
        assert_eq!(s.sheet(), 1);
        type_str(&mut s, "two");
        let saved = s.save(Some(&dir.join("book"))).unwrap();
        assert_eq!(saved.extension().unwrap(), "123");
        let back = Session::open(&saved).unwrap();
        assert_eq!(back.sheet_count(), 2);
        assert_eq!(back.wb.get(a("B:A1")), s.wb.get(a("B:A1")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
