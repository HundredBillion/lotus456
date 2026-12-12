//! Runs 1-2-3 keystroke macros.
//!
//! A macro is text in label cells: 1-2-3 reads a cell left to right, then
//! the cell below, and stops at a blank cell or one without text. The
//! text is keystrokes (`Sales~` types "Sales" and presses ENTER), key
//! names in braces (`{DOWN}`, `{GOTO}`, `{EDIT}`) and macro commands
//! (`{LET TOTAL;A1+A2}`, `{BRANCH LOOP}`). A name in braces that is a
//! range name calls that range as a subroutine; range names take
//! precedence over command names, as in 1-2-3.
//!
//! Behaviour follows 1-2-3 9.8's macro help (`macrohlp.txt`); the tests
//! are its examples. Values are always up to date (the calculation
//! engine computes on demand), so 1-2-3's "deferred recalculation" after
//! {LET} and friends does not arise.
//!
//! 1-2-3 Classic slash-menu keystrokes (`/REA1..B5~`, `/C~D1~`) run the
//! worksheet, range and data commands listed in the `classic` module.
//! Not supported yet: the File, Print and Graph menus, and macro commands
//! that drive windows, charts, files, DDE or databases; they stop the
//! macro with [`ErrorKind::Unsupported`].
//!
//! Prompts, keystrokes, menus and messages go through a [`Host`], which a
//! user interface implements; [`Scripted`] replays answers for tests.

use lotus_calc::{display_in, entry::parse_entry, Engine, Value};
use lotus_file::formula::{format_number, Expr};
use lotus_file::{Address, Cell, LabelPrefix, NumberFormat, Workbook};
use std::collections::VecDeque;

mod classic;
pub use classic::MenuView;
mod files;
pub use files::macro_path;
mod print;
pub use print::PrintSettings;
pub mod dialogs;
mod drawn;
pub mod menus;
mod r9;
pub mod script;
pub mod session;
use classic::{Classic, Key};

/// What a running macro asks of the user interface.
pub trait Host {
    /// {GET-LABEL}, {GET-NUMBER}...: ask for text. None = Cancel.
    fn prompt(&mut self, prompt: &str, default: &str) -> Option<String>;
    /// {GET}: wait for one keystroke ("a", or a key name such as "{DOWN}").
    fn key(&mut self) -> Option<String>;
    /// {LOOK}: the next keystroke waiting, if any, without taking it.
    fn look(&mut self) -> Option<String> {
        None
    }
    /// {?}: let the user type until ENTER; returns what was typed.
    fn pause(&mut self) -> String;
    /// {MENUBRANCH} / {MENUCALL}: choose an item. None = ESC / Cancel.
    fn menu(&mut self, items: &[MenuItem]) -> Option<usize>;
    /// Called just before the macro asks for input ({GET-LABEL}, {GET},
    /// {?}, {MENUBRANCH}, {ALERT}...), with the workbook and cell pointer
    /// as the macro has left them, so the host can show them.
    fn show(&mut self, _wb: &Workbook, _pointer: Address) {}
    /// {BEEP}.
    fn beep(&mut self, _tone: i64) {}
    /// {INDICATE}: the mode indicator text ("" = back to normal).
    fn indicate(&mut self, _text: &str) {}
    /// {ALERT}: show a message; true = OK.
    fn alert(&mut self, _message: &str) -> bool {
        true
    }
    /// A script's MessageBox: show `message` titled `title` with the
    /// buttons `buttons` asks for ([`message_buttons`]) and give the code
    /// of the one pressed. Without a screen of its own a host answers
    /// through [`Host::alert`]: OK or Cancel, Yes or No.
    fn message_box(&mut self, message: &str, buttons: i32, _title: &str) -> i32 {
        let ok = self.alert(message);
        match (buttons & 7, ok) {
            (3 | 4, true) => 6,
            (3 | 4, false) => 7,
            (_, true) => 1,
            (_, false) => 2,
        }
    }
    /// A script's dialog box: show it as it is now and wait for what the
    /// user does in it.
    fn dialog(&mut self, _d: &dialogs::DialogState) -> dialogs::DialogAction {
        dialogs::DialogAction::Close
    }
    /// A script's file dialog (GetOpenFileName...): the files chosen.
    fn choose_files(&mut self, _ask: &script::FileQuestion) -> Option<Vec<std::path::PathBuf>> {
        None
    }
    /// The local file a script's path names, or None to refuse it.
    fn script_path(&mut self, _path: &str) -> Option<std::path::PathBuf> {
        None
    }
    /// Send `pdf` (`pages` pages) to the printer (/Print Printer Go).
    fn print(&mut self, _pdf: &[u8], _pages: usize) -> Result<(), String> {
        Err("there is no printer here".into())
    }
    /// File Retrieve is about to replace the open file with `name`.
    /// False holds it back: a host that runs the open file's close events
    /// first (its PreClose, which can refuse, as in 1-2-3) retrieves the
    /// file itself afterwards.
    fn may_retrieve(&mut self, _name: &str) -> bool {
        true
    }
    /// Read a file named by a macro (File Retrieve, {FILE-RETRIEVE}).
    /// Names are as the macro gives them; the host decides where they live.
    fn read_file(&mut self, name: &str) -> Result<Vec<u8>, String> {
        Err(format!("{name}: this host gives macros no file access"))
    }
    /// Write a file (File Save, {FILE-SAVE}, File Xtract).
    fn write_file(&mut self, name: &str, _bytes: &[u8]) -> Result<(), String> {
        Err(format!("{name}: this host gives macros no file access"))
    }
    fn file_exists(&mut self, _name: &str) -> bool {
        false
    }
    /// Keep a copy of a workbook before replacing it.
    fn write_with_backup(&mut self, from: &str, bytes: &[u8], to: &str) -> Result<(), String> {
        let previous = self.read_file(from)?;
        self.write_file(to, &previous)?;
        self.write_file(from, bytes)
    }
    /// Rename a file (for the backup made when replacing one).
    fn rename_file(&mut self, from: &str, _to: &str) -> Result<(), String> {
        Err(format!("{from}: this host gives macros no file access"))
    }
}

/// A script's screen through a macro [`Host`]: MessageBox is an alert,
/// InputBox a prompt, Print the mode indicator. Scripts run from macros
/// use it, and so can a program that runs scripts with its macro host.
/// `host` is the host or a reference to it (`&mut H`, `Box<H>`): a
/// script session that lasts owns its screen.
pub struct MacroUi<B> {
    pub host: B,
    /// Set to stop the script (Ctrl+Break).
    pub interrupt: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl<B, H> script::ScriptUi for MacroUi<B>
where
    B: std::ops::DerefMut<Target = H>,
    H: Host + ?Sized,
{
    fn print(&mut self, line: &str) {
        self.host.indicate(line);
    }
    fn msg_box(&mut self, message: &str, buttons: i32, title: &str) -> i32 {
        self.host.message_box(message, buttons, title)
    }
    fn input_box(&mut self, prompt: &str, _title: &str, default: &str) -> Option<String> {
        self.host.prompt(prompt, default)
    }
    fn dialog_action(&mut self, d: &dialogs::DialogState) -> dialogs::DialogAction {
        self.host.dialog(d)
    }
    fn choose_files(&mut self, ask: &script::FileQuestion) -> Option<Vec<std::path::PathBuf>> {
        self.host.choose_files(ask)
    }
    fn map_path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        self.host.script_path(path)
    }
    fn should_stop(&mut self) -> bool {
        self.interrupt
            .as_ref()
            .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
    }
}

/// One item of a macro menu (three rows: name, description, macro).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub name: String,
    pub description: String,
}

/// A [`Host`] that replays scripted answers and records what it was shown.
#[derive(Debug, Default)]
pub struct Scripted {
    pub answers: VecDeque<Option<String>>,
    pub keys: VecDeque<String>,
    pub menu_choices: VecDeque<Option<usize>>,
    pub beeps: usize,
    pub shown: Vec<String>,
    /// Files the macro can read and write, by name.
    pub files: std::collections::BTreeMap<String, Vec<u8>>,
    /// Print jobs sent to the printer: their page counts.
    pub printed: Vec<usize>,
}

impl Host for Scripted {
    fn prompt(&mut self, prompt: &str, _default: &str) -> Option<String> {
        self.shown.push(prompt.to_string());
        self.answers.pop_front().flatten()
    }
    fn key(&mut self) -> Option<String> {
        self.keys.pop_front()
    }
    fn look(&mut self) -> Option<String> {
        self.keys.front().cloned()
    }
    fn pause(&mut self) -> String {
        self.answers.pop_front().flatten().unwrap_or_default()
    }
    fn menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        self.shown.push(
            items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        self.menu_choices.pop_front().flatten()
    }
    fn beep(&mut self, _tone: i64) {
        self.beeps += 1;
    }
    fn indicate(&mut self, text: &str) {
        self.shown.push(text.to_string());
    }
    fn alert(&mut self, message: &str) -> bool {
        self.shown.push(message.to_string());
        true
    }
    fn print(&mut self, pdf: &[u8], pages: usize) -> Result<(), String> {
        assert!(pdf.starts_with(b"%PDF-"));
        self.printed.push(pages);
        Ok(())
    }
    fn read_file(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.files
            .get(&name.to_ascii_lowercase())
            .cloned()
            .ok_or_else(|| format!("{name}: no such file"))
    }
    fn write_file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.insert(name.to_ascii_lowercase(), bytes.to_vec());
        Ok(())
    }
    fn file_exists(&mut self, name: &str) -> bool {
        self.files.contains_key(&name.to_ascii_lowercase())
    }
    fn rename_file(&mut self, from: &str, to: &str) -> Result<(), String> {
        let b = self
            .files
            .remove(&from.to_ascii_lowercase())
            .ok_or_else(|| format!("{from}: no such file"))?;
        self.files.insert(to.to_ascii_lowercase(), b);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} (macro cell {at})")]
pub struct MacroError {
    pub kind: ErrorKind,
    /// The macro cell being run when the error happened.
    pub at: Address,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorKind {
    /// A key name or command 1-2-3 does not have, or broken braces
    /// (1-2-3's macro syntax error; {ONERROR} cannot catch it).
    #[error("unknown macro command or key name {{{0}}}")]
    Unknown(String),
    /// A real 1-2-3 command or key this engine does not run yet.
    #[error("{0} is not supported yet")]
    Unsupported(String),
    #[error("{{{command}}}: {message}")]
    Command { command: String, message: String },
    /// Typed data that 1-2-3 rejects ("Invalid expression").
    #[error("invalid entry {0:?}")]
    InvalidEntry(String),
    #[error("stopped after {0} steps (an endless loop?)")]
    StepLimit(usize),
    /// Stopped by the user (1-2-3's CTRL+BREAK).
    #[error("stopped (Ctrl+Break)")]
    Interrupted,
}

impl ErrorKind {
    fn cmd(command: &str, message: impl Into<String>) -> Self {
        ErrorKind::Command {
            command: command.to_string(),
            message: message.into(),
        }
    }
    fn trappable(&self) -> bool {
        !matches!(
            self,
            ErrorKind::Unknown(_) | ErrorKind::StepLimit(_) | ErrorKind::Interrupted
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pos {
    cell: Address,
    /// Character offset in the cell's text.
    offset: usize,
}

#[derive(Debug, Clone)]
enum Frame {
    Call {
        ret: Pos,
    },
    For {
        ret: Pos,
        counter: Address,
        value: f64,
        stop: f64,
        step: f64,
        start: Address,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Ready,
    /// Typing an entry for the current cell.
    Entry(String),
    /// After {GOTO}: typing an address or name.
    Goto(String),
    /// In the 1-2-3 Classic menu (after `/`).
    Menu(Box<Classic>),
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Char(char),
    Enter,
    Brace(String),
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Where the cell pointer is.
    pub pointer: Address,
    pub steps: usize,
}

/// What the keyboard is in the middle of, kept between keystrokes when a
/// person (not a macro) drives the Classic menu: see [`Runner::resume`]
/// and [`Runner::press`].
#[derive(Debug, Clone)]
pub struct Keyboard {
    mode: Mode,
    classic_settings: classic::Settings,
    end_mode: bool,
    selected: Option<(lotus_file::Block, Address)>,
    pub file_name: Option<String>,
}

impl Keyboard {
    /// READY, with nothing remembered.
    pub fn new(file_name: Option<String>) -> Self {
        Keyboard {
            mode: Mode::Ready,
            classic_settings: Default::default(),
            end_mode: false,
            selected: None,
            file_name,
        }
    }

    /// /Print's settings (shared with the app's File > Print).
    pub fn print_settings(&self) -> &PrintSettings {
        &self.classic_settings.print
    }

    pub fn print_settings_mut(&mut self) -> &mut PrintSettings {
        &mut self.classic_settings.print
    }

    /// Whether the Classic menu (or one of its commands) is open.
    pub fn in_menu(&self) -> bool {
        matches!(self.mode, Mode::Menu(_))
    }

    /// Open the Classic menu, as `/` does in READY mode.
    pub fn open_menu(&mut self, pointer: Address) {
        self.mode = Mode::Menu(Box::new(Classic::new(pointer)));
    }
}

/// A macro run over a workbook.
pub struct Runner<'a, H: Host> {
    pub wb: &'a mut Workbook,
    pub host: &'a mut H,
    /// The cell pointer.
    pub pointer: Address,
    /// Safety stop for endless loops (1-2-3 relies on CTRL+BREAK).
    pub step_limit: usize,
    /// Set from another thread to stop the macro, as CTRL+BREAK does.
    pub interrupt: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pos: Option<Pos>,
    stack: Vec<Frame>,
    args: Vec<String>,
    on_error: Option<(Address, Option<Address>)>,
    mode: Mode,
    end_mode: bool,
    steps: usize,
    classic_settings: classic::Settings,
    /// {SELECT}: the selected range, and where the pointer was put.
    selected: Option<(lotus_file::Block, Address)>,
    /// The current file's name, for File Save and {FILE-SAVE}.
    pub file_name: Option<String>,
}

const LAST_ROW: u16 = u16::MAX;
const LAST_COL: u8 = u8::MAX;

impl<'a, H: Host> Runner<'a, H> {
    pub fn new(wb: &'a mut Workbook, host: &'a mut H, pointer: Address) -> Self {
        Runner {
            wb,
            host,
            pointer,
            step_limit: 1_000_000,
            interrupt: None,
            pos: None,
            stack: Vec::new(),
            args: Vec::new(),
            on_error: None,
            mode: Mode::Ready,
            end_mode: false,
            steps: 0,
            classic_settings: classic::Settings::default(),
            selected: None,
            file_name: None,
        }
    }

    /// Run the macro whose first instruction is in `start`.
    /// A runner that carries on from `kb` (see [`Keyboard`]).
    pub fn resume(wb: &'a mut Workbook, host: &'a mut H, pointer: Address, kb: Keyboard) -> Self {
        let mut r = Runner::new(wb, host, pointer);
        r.mode = kb.mode;
        r.classic_settings = kb.classic_settings;
        r.end_mode = kb.end_mode;
        r.selected = kb.selected;
        r.file_name = kb.file_name;
        r
    }

    /// The keyboard state, to resume from later.
    pub fn keyboard(&self) -> Keyboard {
        Keyboard {
            mode: self.mode.clone(),
            classic_settings: self.classic_settings.clone(),
            end_mode: self.end_mode,
            selected: self.selected,
            file_name: self.file_name.clone(),
        }
    }

    /// Keys typed by a person, in macro notation: characters, `~` for
    /// ENTER and key names in braces (`{DOWN}`, `{ESC}`, `{BS}`...).
    pub fn press(&mut self, keys: &str) -> Result<(), ErrorKind> {
        let chars: Vec<char> = keys.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let (token, next) = next_token(&chars, i)?;
            i = next;
            if let Err(e) = self.execute(token) {
                // A failed command leaves the menu, as 1-2-3 does after
                // its error message.
                if matches!(self.mode, Mode::Menu(_)) {
                    let origin = self.classic().origin;
                    self.pointer = origin;
                }
                self.mode = Mode::Ready;
                return Err(e);
            }
        }
        Ok(())
    }

    pub fn run(&mut self, start: Address) -> Result<Outcome, MacroError> {
        self.pos = Some(Pos {
            cell: start,
            offset: 0,
        });
        while let Some(pos) = self.pos {
            self.steps += 1;
            if self
                .interrupt
                .as_ref()
                .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
            {
                return Err(MacroError {
                    kind: ErrorKind::Interrupted,
                    at: pos.cell,
                });
            }
            if self.steps > self.step_limit {
                return Err(MacroError {
                    kind: ErrorKind::StepLimit(self.step_limit),
                    at: pos.cell,
                });
            }
            let Some(text) = self.cell_text(pos.cell) else {
                self.end_routine();
                continue;
            };
            let chars: Vec<char> = text.chars().collect();
            if pos.offset >= chars.len() {
                // On to the next cell down; a blank one ends the routine.
                let next = Pos {
                    cell: Address::new(pos.cell.sheet, pos.cell.col, pos.cell.row + 1),
                    offset: 0,
                };
                if self.cell_text(next.cell).is_some() {
                    self.pos = Some(next);
                } else {
                    self.end_routine();
                }
                continue;
            }
            let (token, next) = match next_token(&chars, pos.offset) {
                Ok(t) => t,
                Err(k) => {
                    return Err(MacroError {
                        kind: k,
                        at: pos.cell,
                    })
                }
            };
            self.pos = Some(Pos {
                cell: pos.cell,
                offset: next,
            });
            if let Err(kind) = self.execute(token) {
                match self.on_error.take() {
                    Some((branch, message)) if kind.trappable() => {
                        if let Some(m) = message {
                            self.wb.set(m, label(&kind.to_string()));
                        }
                        self.mode = Mode::Ready;
                        self.goto(branch);
                    }
                    _ => return Err(MacroError { kind, at: pos.cell }),
                }
            }
        }
        // A macro that ends while typing completes the entry, as 1-2-3
        // leaves it in the edit line; here it is entered.
        if let Mode::Entry(buf) = std::mem::replace(&mut self.mode, Mode::Ready) {
            let at = self.pointer;
            self.enter(&buf, at)
                .map_err(|kind| MacroError { kind, at })?;
        }
        Ok(Outcome {
            pointer: self.pointer,
            steps: self.steps,
        })
    }

    // ------------------------------------------------------------ cells --

    /// Text of a macro cell: a label, or the text a formula gives.
    fn cell_text(&self, at: Address) -> Option<String> {
        match self.wb.get(at)? {
            Cell::Label { text, .. } if !text.is_empty() => Some(text.clone()),
            Cell::Formula { .. } => match self.engine().value(at) {
                Value::Text(t) if !t.is_empty() => Some(t),
                _ => None,
            },
            _ => None,
        }
    }

    fn engine(&self) -> Engine<'_> {
        Engine::new(self.wb)
            .with_pointer(self.pointer)
            .with_session(lotus_calc::Session {
                path: self.file_name.clone(),
                ..Default::default()
            })
    }

    fn goto(&mut self, cell: Address) {
        self.pos = Some(Pos { cell, offset: 0 });
    }

    /// The end of a routine: return from a call, run the next pass of a
    /// {FOR}, or end the macro.
    fn end_routine(&mut self) {
        match self.stack.pop() {
            None => self.pos = None,
            Some(Frame::Call { ret }) => self.pos = Some(ret),
            Some(Frame::For {
                ret,
                counter,
                value,
                stop,
                step,
                start,
            }) => {
                let value = value + step;
                self.wb.set(counter, Cell::Number(value));
                if value <= stop {
                    self.stack.push(Frame::For {
                        ret,
                        counter,
                        value,
                        stop,
                        step,
                        start,
                    });
                    self.goto(start);
                } else {
                    self.pos = Some(ret);
                }
            }
        }
    }

    fn enter(&mut self, text: &str, at: Address) -> Result<(), ErrorKind> {
        let e = parse_entry(text, at).map_err(|_| ErrorKind::InvalidEntry(text.to_string()))?;
        let mut cell = e.cell;
        // Worksheet Global Label sets the prefix of labels typed without one.
        if let (Some(p), Cell::Label { prefix, .. }) =
            (self.classic_settings.label_prefix, &mut cell)
        {
            if LabelPrefix::split(text).0 == LabelPrefix::None {
                *prefix = p;
            }
        }
        self.wb.set(at, cell);
        if let Some(f) = e.format {
            self.wb.set_format(at, f);
        }
        Ok(())
    }

    fn commit_entry(&mut self) -> Result<(), ErrorKind> {
        match std::mem::replace(&mut self.mode, Mode::Ready) {
            Mode::Entry(buf) => {
                let at = self.pointer;
                self.enter(&buf, at)
            }
            Mode::Goto(buf) => {
                let r = self.location(&buf, "GOTO")?;
                self.pointer = r.0;
                Ok(())
            }
            Mode::Ready => Ok(()),
            // Macro commands can run in the middle of a menu command.
            m @ Mode::Menu(_) => {
                self.mode = m;
                Ok(())
            }
        }
    }

    // ------------------------------------------------------- execution --

    fn execute(&mut self, token: Token) -> Result<(), ErrorKind> {
        match token {
            Token::Char(c) => {
                match &mut self.mode {
                    Mode::Entry(b) | Mode::Goto(b) => b.push(c),
                    Mode::Menu(_) => return self.menu_key(Key::Char(c)),
                    Mode::Ready => {
                        if c == '/' || c == '<' {
                            self.mode = Mode::Menu(Box::new(Classic::new(self.pointer)));
                        } else {
                            self.mode = Mode::Entry(c.to_string());
                        }
                    }
                }
                Ok(())
            }
            Token::Enter if matches!(self.mode, Mode::Menu(_)) => self.menu_key(Key::Enter),
            Token::Enter => self.commit_entry(),
            Token::Brace(text) => self.brace(&text),
        }
    }

    fn brace(&mut self, text: &str) -> Result<(), ErrorKind> {
        match text {
            "{" | "}" | "~" => return self.execute(Token::Char(text.chars().next().unwrap())),
            _ => {}
        }
        if text.starts_with("--") {
            return Ok(()); // {-- comment}
        }
        let (word, rest) = match text.find(' ') {
            Some(i) => (&text[..i], &text[i + 1..]),
            None => (text, ""),
        };
        let key = word.to_ascii_uppercase();
        let args = split_args(rest);
        // A range name calls a subroutine, even if it is also a command name.
        if self.wb.name(word).is_some() && key != "?" {
            return self.call_subroutine(word, args);
        }
        if matches!(self.mode, Mode::Menu(_)) {
            if let Some(r) = self.menu_brace(&key, &args)? {
                return Ok(r);
            }
        }
        if let Some(r) = self.movement(&key, &args)? {
            return Ok(r);
        }
        self.command(&key, &args)
    }

    /// Keys with a meaning of their own in the Classic menu. Some(()) =
    /// handled.
    fn menu_brace(&mut self, key: &str, args: &[String]) -> Result<Option<()>, ErrorKind> {
        let count = match args.first() {
            Some(a) => self.number(a, key)?.trunc().max(0.0) as usize,
            None => 1,
        };
        let k = match key {
            "ESCAPE" | "ESC" | "BREAK" => Key::Esc,
            "BACKSPACE" | "BS" => Key::Backspace,
            "CLEARENTRY" | "CE" => Key::Esc,
            "MENU" => return Ok(Some(())),
            _ if self.in_range_prompt() => {
                let moved = self.movement(key, args)?;
                if moved.is_some() {
                    self.pointer_moved_in_prompt();
                }
                return Ok(moved);
            }
            "LEFT" | "L" | "UP" | "U" if !self.in_text_prompt() => Key::Left,
            "RIGHT" | "R" | "DOWN" | "D" | "SPACE" if !self.in_text_prompt() => Key::Right,
            "HOME" if !self.in_text_prompt() => Key::First,
            "END" if !self.in_text_prompt() => Key::Last,
            // Editing keys in a text prompt: not modelled; ignored.
            "LEFT" | "L" | "RIGHT" | "R" | "UP" | "U" | "DOWN" | "D" | "HOME" | "END" => {
                return Ok(Some(()))
            }
            _ => return Ok(None),
        };
        let repeat = matches!(k, Key::Left | Key::Right | Key::Esc | Key::Backspace);
        for _ in 0..if repeat { count } else { 1 } {
            if !matches!(self.mode, Mode::Menu(_)) {
                break;
            }
            self.menu_key(k)?;
        }
        Ok(Some(()))
    }

    /// Pointer-movement and editing keys. Some(()) = handled.
    fn movement(&mut self, key: &str, args: &[String]) -> Result<Option<()>, ErrorKind> {
        let (dr, dc): (i32, i32) = match key {
            "DOWN" | "D" => (1, 0),
            "UP" | "U" => (-1, 0),
            "LEFT" | "L" => (0, -1),
            "RIGHT" | "R" => (0, 1),
            "PGDN" => (20, 0),
            "PGUP" => (-20, 0),
            "BIGRIGHT" | "TAB" => (0, 8),
            "BIGLEFT" | "BACKTAB" => (0, -8),
            "HOME" | "FIRSTCELL" | "FC" | "NEXTSHEET" | "NS" | "PREVSHEET" | "PS" | "END" => {
                self.commit_entry()?;
                let p = self.pointer;
                match key {
                    "HOME" => self.pointer = Address::new(p.sheet, 0, 0),
                    "FIRSTCELL" | "FC" => self.pointer = Address::new(0, 0, 0),
                    "NEXTSHEET" | "NS" => self.pointer.sheet = p.sheet.saturating_add(1),
                    "PREVSHEET" | "PS" => self.pointer.sheet = p.sheet.saturating_sub(1),
                    _ => self.end_mode = true,
                }
                return Ok(Some(()));
            }
            "ESCAPE" | "ESC" | "CLEARENTRY" | "CE" | "BREAK" => {
                self.mode = Mode::Ready;
                return Ok(Some(()));
            }
            "BACKSPACE" | "BS" => {
                if let Mode::Entry(b) | Mode::Goto(b) = &mut self.mode {
                    b.pop();
                }
                return Ok(Some(()));
            }
            "DELETE" | "DEL" => {
                if self.mode == Mode::Ready {
                    self.wb.clear(self.pointer);
                }
                return Ok(Some(()));
            }
            "EDIT" => {
                if self.mode == Mode::Ready {
                    self.mode = Mode::Entry(self.contents_as_typed(self.pointer));
                }
                return Ok(Some(()));
            }
            "MENU" => {
                self.commit_entry()?;
                self.mode = Mode::Menu(Box::new(Classic::new(self.pointer)));
                return Ok(Some(()));
            }
            "GOTO" => {
                self.commit_entry()?;
                self.mode = Mode::Goto(String::new());
                return Ok(Some(()));
            }
            // Values are always current, so recalculation keys do nothing.
            "CALC" | "RECALC" | "RECALCCOL" => {
                if let Mode::Entry(b) = &self.mode {
                    // F9 while typing a formula turns it into its value.
                    if let Ok(Value::Number(n)) = self.engine().evaluate(b, self.pointer) {
                        self.mode = Mode::Entry(format_number(n));
                    }
                }
                return Ok(Some(()));
            }
            _ => return Ok(None),
        };
        let count = match args.first() {
            Some(a) => self.number(a, key)?.trunc().max(0.0) as i32,
            None => 1,
        };
        self.commit_entry()?;
        for _ in 0..count {
            if std::mem::take(&mut self.end_mode) {
                self.end_move(dr.signum(), dc.signum());
            } else {
                let p = self.pointer;
                let row = (i32::from(p.row) + dr).clamp(0, i32::from(LAST_ROW)) as u16;
                let col = (i32::from(p.col) + dc).clamp(0, i32::from(LAST_COL)) as u8;
                self.pointer = Address::new(p.sheet, col, row);
            }
        }
        Ok(Some(()))
    }

    /// END then an arrow: to the edge of the block of filled cells.
    fn end_move(&mut self, dr: i32, dc: i32) {
        let filled = |wb: &Workbook, a: Address| wb.get(a).is_some();
        let step = |a: Address| -> Option<Address> {
            let r = i32::from(a.row) + dr;
            let c = i32::from(a.col) + dc;
            if !(0..=i32::from(LAST_ROW)).contains(&r) || !(0..=i32::from(LAST_COL)).contains(&c) {
                return None;
            }
            Some(Address::new(a.sheet, c as u8, r as u16))
        };
        let mut a = self.pointer;
        let start_filled = filled(self.wb, a);
        let next_filled = step(a).is_some_and(|n| filled(self.wb, n));
        if start_filled && next_filled {
            while let Some(n) = step(a) {
                if !filled(self.wb, n) {
                    break;
                }
                a = n;
            }
        } else {
            while let Some(n) = step(a) {
                a = n;
                if filled(self.wb, n) {
                    break;
                }
            }
        }
        self.pointer = a;
    }

    /// A cell's entry the way {EDIT} shows it.
    fn contents_as_typed(&self, at: Address) -> String {
        lotus_calc::entry::typed_contents(self.wb, at)
    }

    fn call_subroutine(&mut self, name: &str, args: Vec<String>) -> Result<(), ErrorKind> {
        let (start, _) = self.location(name, name)?;
        self.commit_entry()?;
        let ret = self.pos.expect("running");
        self.stack.push(Frame::Call { ret });
        self.args = args;
        self.goto(start);
        Ok(())
    }

    fn command(&mut self, key: &str, args: &[String]) -> Result<(), ErrorKind> {
        let arg = |i: usize| -> Result<&str, ErrorKind> {
            args.get(i)
                .map(String::as_str)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| ErrorKind::cmd(key, format!("argument {} is missing", i + 1)))
        };
        if self.r9_command(key, args)?.is_some() || self.file_command(key, args)?.is_some() {
            return Ok(());
        }
        match key {
            "QUIT" => {
                self.commit_entry()?;
                self.stack.clear();
                self.pos = None;
            }
            // In the main macro {RETURN} ends it; in a subroutine it returns;
            // in a {FOR} subroutine it starts the next pass (help).
            "RETURN" => {
                self.commit_entry()?;
                self.end_routine();
            }
            "RESTART" => self.stack.clear(),
            "BRANCH" => {
                let (to, _) = self.location(arg(0)?, key)?;
                self.goto(to);
            }
            "DISPATCH" => {
                let (cell, _) = self.location(arg(0)?, key)?;
                let target = match self.engine().value(cell) {
                    Value::Text(t) => t,
                    _ => {
                        return Err(ErrorKind::cmd(
                            key,
                            "the cell does not hold a name or address",
                        ))
                    }
                };
                let (to, _) = self.location(&target, key)?;
                self.goto(to);
            }
            // False: skip the rest of the cell.
            "IF" => {
                let v = self.value(arg(0)?);
                let true_ = matches!(v, Value::Number(n) if n != 0.0);
                if !true_ {
                    if let Some(p) = self.pos.as_mut() {
                        p.offset = usize::MAX;
                    }
                }
            }
            "FOR" => {
                let (counter, _) = self.location(arg(0)?, key)?;
                let start = self.number(arg(1)?, key)?;
                let stop = self.number(arg(2)?, key)?;
                let step = self.number(arg(3)?, key)?;
                let (sub, _) = self.location(arg(4)?, key)?;
                self.wb.set(counter, Cell::Number(start));
                if start <= stop {
                    let ret = self.pos.expect("running");
                    self.stack.push(Frame::For {
                        ret,
                        counter,
                        value: start,
                        stop,
                        step,
                        start: sub,
                    });
                    self.goto(sub);
                }
            }
            "FORBREAK" => {
                while let Some(f) = self.stack.pop() {
                    if let Frame::For { ret, .. } = f {
                        self.pos = Some(ret);
                        break;
                    }
                }
            }
            "DEFINE" => {
                let passed = std::mem::take(&mut self.args);
                if passed.len() > args.len() {
                    return Err(ErrorKind::cmd(
                        key,
                        "more arguments were passed than {DEFINE} names",
                    ));
                }
                for (loc, value) in args.iter().zip(passed) {
                    let (loc, suffix) = split_suffix(loc);
                    let (at, _) = self.location(loc, key)?;
                    // Arguments are stored as labels unless :v says evaluate.
                    let cell = if suffix == Some('v') {
                        value_cell(self.value(&value))
                    } else {
                        label(&unquote(&value))
                    };
                    self.wb.set(at, cell);
                }
            }
            "ONERROR" => {
                let (branch, _) = self.location(arg(0)?, key)?;
                let msg = match args.get(1).filter(|a| !a.is_empty()) {
                    Some(m) => Some(self.location(m, key)?.0),
                    None => None,
                };
                self.on_error = Some((branch, msg));
            }
            "LET" => {
                let (at, _) = self.location(arg(0)?, key)?;
                let cell = self.entry_value(arg(1)?);
                self.wb.set(at, cell);
            }
            "PUT" => {
                let (start, end) = self.location(arg(0)?, key)?;
                let col = self.number(arg(1)?, key)?.trunc();
                let row = self.number(arg(2)?, key)?.trunc();
                let at = Address::new(
                    start.sheet,
                    (f64::from(start.col) + col).clamp(0.0, 255.0) as u8,
                    (f64::from(start.row) + row).clamp(0.0, 65535.0) as u16,
                );
                if col < 0.0 || row < 0.0 || at.col > end.col || at.row > end.row {
                    return Err(ErrorKind::cmd(key, "offset outside the range"));
                }
                let cell = self.entry_value(arg(3)?);
                self.wb.set(at, cell);
            }
            "BLANK" => {
                let (s, e) = self.location(arg(0)?, key)?;
                for sheet in s.sheet..=e.sheet {
                    for col in s.col..=e.col {
                        for row in s.row..=e.row {
                            self.wb.clear(Address::new(sheet, col, row));
                        }
                    }
                }
            }
            "CONTENTS" => {
                let (target, _) = self.location(arg(0)?, key)?;
                let (source, _) = self.location(arg(1)?, key)?;
                let width = match args.get(2).filter(|a| !a.is_empty()) {
                    Some(w) => self.number(w, key)? as usize,
                    None => self.column_width(source),
                };
                let format = match args.get(3).filter(|a| !a.is_empty()) {
                    Some(f) => NumberFormat::from_code(self.number(f, key)? as u8 & 0x7F),
                    None => self.wb.format_at(source),
                };
                let text = self.contents_label(source, width, format);
                self.wb.set(target, label(&text));
            }
            "APPENDBELOW" | "APPENDRIGHT" => {
                let (ts, te) = self.location(arg(0)?, key)?;
                let (ss, se) = self.location(arg(1)?, key)?;
                let (col0, row0) = if key == "APPENDBELOW" {
                    (u32::from(ts.col), u32::from(te.row) + 1)
                } else {
                    (u32::from(te.col) + 1, u32::from(ts.row))
                };
                if col0 + u32::from(se.col - ss.col) > u32::from(u8::MAX)
                    || row0 + u32::from(se.row - ss.row) > u32::from(u16::MAX)
                {
                    return Err(ErrorKind::cmd(key, "destination does not fit on the sheet"));
                }
                let engine_values: Vec<(Address, Cell)> = {
                    let eng = self.engine();
                    let mut v = Vec::new();
                    for col in ss.col..=se.col {
                        for row in ss.row..=se.row {
                            let from = Address::new(ss.sheet, col, row);
                            let (dc, dr) = (col - ss.col, row - ss.row);
                            let to = Address::new(ts.sheet, col0 as u8 + dc, row0 as u16 + dr);
                            match self.wb.get(from) {
                                None => {}
                                Some(Cell::Formula { .. }) => {
                                    v.push((to, value_cell(eng.value(from))))
                                }
                                Some(c) => v.push((to, c.clone())),
                            }
                        }
                    }
                    v
                };
                for (to, c) in engine_values {
                    self.wb.set(to, c);
                }
            }
            "CELL-ENTER" => {
                let data = unquote(arg(0)?);
                let at = match args.get(1).filter(|a| !a.is_empty()) {
                    Some(t) => self.location(t, key)?.0,
                    None => self.pointer,
                };
                self.enter(&data, at)?;
            }
            // {GET-LABEL prompt;result;[default];[title]} and the 1-2-3 for
            // DOS {GETLABEL prompt;location}.
            "GET-LABEL" | "GETLABEL" | "WGETLABEL" | "GET-NUMBER" | "GETNUMBER" | "WGETNUMBER"
            | "GET-FORMULA" | "WGETFORMULA" => {
                let prompt = unquote(args.first().map(String::as_str).unwrap_or(""));
                let (at, _) = self.location(arg(1)?, key)?;
                let default = args.get(2).map(|d| unquote(d)).unwrap_or_default();
                self.host.show(self.wb, self.pointer);
                let Some(answer) = self.host.prompt(&prompt, &default) else {
                    return Ok(());
                };
                let cell = match key {
                    "GET-LABEL" | "GETLABEL" | "WGETLABEL" => label(&answer),
                    "GET-FORMULA" | "WGETFORMULA" => match parse_entry(&answer, at) {
                        Ok(e) => e.cell,
                        Err(_) => Cell::Error,
                    },
                    // A number, or a formula entered as its value; ERR otherwise.
                    _ => match self.engine().evaluate(&answer, at) {
                        Ok(Value::Number(n)) => Cell::Number(n),
                        _ => Cell::Error,
                    },
                };
                self.wb.set(at, cell);
            }
            "GET" => {
                let (at, _) = self.location(arg(0)?, key)?;
                self.host.show(self.wb, self.pointer);
                let k = self.host.key().unwrap_or_default();
                self.wb.set(at, label(&k));
            }
            "LOOK" => {
                let (at, _) = self.location(arg(0)?, key)?;
                let k = self.host.look().unwrap_or_default();
                self.wb.set(at, label(&k));
            }
            // {?}: the user's keystrokes are typed as if they were in the macro.
            "?" => {
                self.host.show(self.wb, self.pointer);
                let typed = self.host.pause();
                for c in typed.chars() {
                    self.execute(Token::Char(c))?;
                }
            }
            "MENUBRANCH" | "MENUCALL" => {
                let (at, _) = self.location(arg(0)?, key)?;
                let eng = self.engine();
                let text = |a: Address| match eng.value(a) {
                    Value::Text(t) => Some(t),
                    _ => None,
                };
                let mut items = Vec::new();
                for i in 0..8u8 {
                    let col = at.col + i;
                    let Some(name) = text(Address::new(at.sheet, col, at.row)) else {
                        break;
                    };
                    let description =
                        text(Address::new(at.sheet, col, at.row + 1)).unwrap_or_default();
                    items.push(MenuItem { name, description });
                }
                drop(eng);
                if items.is_empty() {
                    return Err(ErrorKind::cmd(key, "no menu items"));
                }
                self.host.show(self.wb, self.pointer);
                if let Some(i) = self.host.menu(&items).filter(|&i| i < items.len()) {
                    let start = Address::new(at.sheet, at.col + i as u8, at.row + 2);
                    if key == "MENUCALL" {
                        let ret = self.pos.expect("running");
                        self.stack.push(Frame::Call { ret });
                    }
                    self.goto(start);
                }
            }
            "BEEP" => {
                let tone = match args.first().filter(|a| !a.is_empty()) {
                    Some(t) => self.number(t, key)? as i64,
                    None => 1,
                };
                self.host.beep(tone);
            }
            "INDICATE" => {
                let t = args.first().map(|a| unquote(a)).unwrap_or_default();
                self.host.indicate(&t);
            }
            "ALERT" => {
                let t = unquote(arg(0)?);
                self.host.show(self.wb, self.pointer);
                self.host.alert(&t);
            }
            // Screen and break controls: nothing to do without a screen.
            "BREAKOFF" | "BREAKON" | "PANELOFF" | "PANELON" | "WINDOWSOFF" | "WINDOWSON"
            | "FRAMEOFF" | "FRAMEON" | "WAIT" => {}
            other => {
                // A name that is neither a command nor a range: a sub of
                // the workbook's global script ({GetData}, {Sub arg;arg}).
                if !is_known_command(other) {
                    if let Some(source) = script::global_sub(self.wb, other).map(str::to_string) {
                        return self.call_script(&source, other, args);
                    }
                }
                return Err(if is_known_command(other) {
                    ErrorKind::Unsupported(format!("{{{other}}}"))
                } else {
                    ErrorKind::Unknown(other.to_string())
                });
            }
        }
        Ok(())
    }

    /// Run sub `name` of the global script over the workbook, with the
    /// macro's arguments (numbers as numbers, the rest as text).
    fn call_script(&mut self, source: &str, name: &str, args: &[String]) -> Result<(), ErrorKind> {
        let values = args
            .iter()
            .map(|a| match a.trim().parse::<f64>() {
                Ok(n) => lotus_script::Value::Double(n),
                Err(_) => lotus_script::Value::str(unquote(a)),
            })
            .collect();
        let ws = std::rc::Rc::new(std::cell::RefCell::new(script::Workspace {
            wb: std::mem::take(self.wb),
            pointer: self.pointer,
            file_name: self.file_name.clone(),
            ..Default::default()
        }));
        let ui = MacroUi {
            host: &mut *self.host,
            interrupt: self.interrupt.clone(),
        };
        let r = script::run_sub_with(source, name, values, ws.clone(), Box::new(ui));
        let ws = std::rc::Rc::try_unwrap(ws)
            .map(|c| c.into_inner())
            .unwrap_or_default();
        *self.wb = ws.wb;
        self.pointer = ws.pointer;
        r.map_err(|e| ErrorKind::cmd(name, format!("script error: {e}")))
    }

    // -------------------------------------------------------- arguments --

    /// A location argument: an address, range or name, or a formula that
    /// gives one as text (e.g. @CELLPOINTER("coord")). (first, last) cell.
    fn location(&self, arg: &str, command: &str) -> Result<(Address, Address), ErrorKind> {
        let bad = || ErrorKind::cmd(command, format!("{arg:?} is not a valid range"));
        let arg = arg.trim();
        // Names first: backslash macro names (\A) are not formula syntax.
        if let Some(n) = self.wb.name(arg) {
            return Ok(ordered(n.start, n.end));
        }
        let e = lotus_file::parse::parse(arg, self.pointer).map_err(|_| bad())?;
        let eng = self.engine();
        match &e {
            Expr::Cell(c) => Ok((c.addr, c.addr)),
            Expr::Range(a, b) => Ok(ordered(a.addr, b.addr)),
            Expr::Name { name, .. } => match self.wb.name(name) {
                Some(n) => Ok(ordered(n.start, n.end)),
                None => Err(bad()),
            },
            _ => match eng.calculate(&e, self.pointer) {
                Value::Text(t) if t.trim() != arg => {
                    let t = t.trim_start_matches('$');
                    self.location(&t.replace('$', ""), command)
                }
                _ => Err(bad()),
            },
        }
    }

    fn value(&self, arg: &str) -> Value {
        match self.engine().evaluate(arg.trim(), self.pointer) {
            Ok(Value::Blank) => Value::Number(0.0),
            Ok(v) => v,
            Err(_) => Value::Err,
        }
    }

    fn number(&self, arg: &str, command: &str) -> Result<f64, ErrorKind> {
        self.value(arg)
            .as_number()
            .map_err(|_| ErrorKind::cmd(command, format!("{arg:?} is not a number")))
    }

    /// The entry of {LET} and {PUT}: `:s` stores the text, `:v` the value;
    /// with no suffix a formula is evaluated and anything else stored as
    /// text (help).
    fn entry_value(&self, arg: &str) -> Cell {
        let (arg, suffix) = split_suffix(arg);
        match suffix {
            Some('s') => label(&unquote(arg)),
            Some(_) => value_cell(self.value(arg)),
            None => match lotus_file::parse::parse(arg.trim(), self.pointer) {
                Ok(Expr::Name { name, .. }) if self.wb.name(&name).is_none() => label(arg),
                Ok(_) => value_cell(self.value(arg)),
                Err(_) => label(&unquote(arg)),
            },
        }
    }

    fn column_width(&self, at: Address) -> usize {
        let Some(s) = self.wb.sheets.get(at.sheet as usize) else {
            return 9;
        };
        s.col_widths
            .get(&at.col)
            .copied()
            .or(s.default_col_width)
            .unwrap_or(9) as usize
    }

    /// {CONTENTS}: the cell as 1-2-3 would show it in `width` characters
    /// (numbers right-aligned, one space kept at the right).
    fn contents_label(&self, at: Address, width: usize, format: NumberFormat) -> String {
        if format.kind() == lotus_file::FormatKind::Text && format.extended == 0 {
            return format!("{} ", self.contents_as_typed(at));
        }
        let v = match self.engine().value(at) {
            Value::Blank => return " ".repeat(width),
            v => v,
        };
        match v {
            Value::Number(_) => {
                let t = display_in(&v, format, width);
                if t.chars().all(|c| c == '*') {
                    "*".repeat(width)
                } else {
                    format!("{t:>w$} ", w = width.saturating_sub(1))
                }
            }
            other => lotus_calc::display(&other, format),
        }
    }
}

fn ordered(a: Address, b: Address) -> (Address, Address) {
    (
        Address::new(a.sheet.min(b.sheet), a.col.min(b.col), a.row.min(b.row)),
        Address::new(a.sheet.max(b.sheet), a.col.max(b.col), a.row.max(b.row)),
    )
}

fn label(t: &str) -> Cell {
    Cell::Label {
        prefix: LabelPrefix::Left,
        text: t.to_string(),
    }
}

fn value_cell(v: Value) -> Cell {
    match v {
        Value::Number(n) => Cell::Number(n),
        Value::Text(t) => label(&t),
        Value::Blank => Cell::Number(0.0),
        Value::Na => Cell::NotAvailable,
        Value::Err | Value::Unsupported(_) => Cell::Error,
    }
}

/// `"text"` without its quotes ("" inside = one quote); other text as is.
fn unquote(s: &str) -> String {
    let t = s.trim();
    match t.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(inner) if t.len() >= 2 => inner.replace("\"\"", "\""),
        _ => s.to_string(),
    }
}

/// Split off a `:v`/`:value` or `:s`/`:string` suffix.
fn split_suffix(arg: &str) -> (&str, Option<char>) {
    let lower = arg.to_ascii_lowercase();
    for (suf, c) in [(":value", 'v'), (":string", 's'), (":v", 'v'), (":s", 's')] {
        if lower.ends_with(suf) && !in_quotes_at_end(arg) {
            return (&arg[..arg.len() - suf.len()], Some(c));
        }
    }
    (arg, None)
}

fn in_quotes_at_end(arg: &str) -> bool {
    arg.chars().filter(|&c| c == '"').count() % 2 == 1
}

/// Arguments separated by ; or , outside quotes and parentheses.
fn split_args(s: &str) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let (mut cur, mut depth, mut quoted) = (String::new(), 0i32, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            '(' if !quoted => {
                depth += 1;
                cur.push(c);
            }
            ')' if !quoted => {
                depth -= 1;
                cur.push(c);
            }
            ';' | ',' if !quoted && depth == 0 => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// The next keystroke, key name or command at `i`.
fn next_token(chars: &[char], i: usize) -> Result<(Token, usize), ErrorKind> {
    match chars[i] {
        '~' => Ok((Token::Enter, i + 1)),
        '{' => {
            // {{} and {}} are literal braces; {~} a literal tilde.
            if chars.get(i + 1) == Some(&'}') && chars.get(i + 2) == Some(&'}') {
                return Ok((Token::Brace("}".into()), i + 3));
            }
            let mut quoted = false;
            let mut j = i + 1;
            while j < chars.len() {
                match chars[j] {
                    '"' => quoted = !quoted,
                    '}' if !quoted && j > i + 1 => break,
                    _ => {}
                }
                j += 1;
            }
            if j >= chars.len() {
                let text: String = chars[i..].iter().collect();
                return Err(ErrorKind::Unknown(text));
            }
            let inner: String = chars[i + 1..j].iter().collect();
            Ok((Token::Brace(inner), j + 1))
        }
        c => Ok((Token::Char(c), i + 1)),
    }
}

/// Command names in 1-2-3 9.8's macro help (so that an unsupported one is
/// reported as such rather than as unknown).
fn is_known_command(name: &str) -> bool {
    KNOWN.binary_search(&name).is_ok()
}

include!("known.rs");

/// The buttons of a MessageBox with `buttons` (its low three bits, as in
/// Windows): their text and the code each gives (OK 1, Cancel 2, Abort 3,
/// Retry 4, Ignore 5, Yes 6, No 7).
pub fn message_buttons(buttons: i32) -> &'static [(&'static str, i32)] {
    match buttons & 7 {
        1 => &[("OK", 1), ("Cancel", 2)],
        2 => &[("Abort", 3), ("Retry", 4), ("Ignore", 5)],
        3 => &[("Yes", 6), ("No", 7), ("Cancel", 2)],
        4 => &[("Yes", 6), ("No", 7)],
        5 => &[("Retry", 4), ("Cancel", 2)],
        _ => &[("OK", 1)],
    }
}

/// The code of the button ENTER presses: the first, or the second or
/// third with MB_DEFBUTTON2 (256) or MB_DEFBUTTON3 (512).
pub fn message_default(buttons: i32) -> i32 {
    let all = message_buttons(buttons);
    let k = match buttons & 0x300 {
        0x100 => 1,
        0x200 => 2,
        _ => 0,
    };
    all.get(k).unwrap_or(&all[0]).1
}

/// The code ESC gives: Cancel where there is one, OK in an OK box; Yes/No
/// and Abort/Retry/Ignore boxes ignore ESC, as in Windows.
pub fn message_escape(buttons: i32) -> Option<i32> {
    let all = message_buttons(buttons);
    if let Some(&(_, c)) = all.iter().find(|(_, c)| *c == 2) {
        return Some(c);
    }
    (all.len() == 1).then_some(1)
}

#[cfg(test)]
mod message_box_tests {
    use super::*;

    #[test]
    fn buttons_as_in_windows() {
        // vbYesNoCancel + vbQuestion, as scripts.123's PostClose asks.
        assert_eq!(
            message_buttons(3 + 32),
            &[("Yes", 6), ("No", 7), ("Cancel", 2)]
        );
        assert_eq!(message_default(3), 6);
        assert_eq!(message_default(3 + 256), 7);
        assert_eq!(message_default(3 + 512), 2);
        assert_eq!(message_escape(3), Some(2));
        assert_eq!(message_escape(0), Some(1));
        assert_eq!(message_escape(4), None);
        assert_eq!(message_escape(2), None);
    }
}
