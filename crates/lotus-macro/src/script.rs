//! 1-2-3's objects for LotusScript: Application, Document, Sheets, Sheet,
//! Ranges and Range, the globals CurrentApplication, CurrentDocument and
//! Selection, and the bracket notation (`[A1..B4]`, `[SALES]`).
//!
//! Members follow the 1-2-3 9.8 script reference (sssn70en.hlp) and what
//! 1-2-3 itself returns (crates/lotus-script/tests/data/probes.txt). A
//! member Lotus 456 does not have yet is error 182, naming it.
//!
//! The workbook is shared ([`Workspace`] in an `Rc<RefCell<..>>`): a
//! script runs over it for as long as its interpreter lives, and the
//! caller takes the workbook back afterwards.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use lotus_calc::entry::{parse_entry, typed_contents};
use lotus_calc::{Engine, Value as CellValue};
use lotus_file::formula::Expr;
use lotus_file::{Address, Block, Cell, LabelPrefix, Workbook};
use lotus_script::error::{E_ARG_COUNT, E_NO_MEMBER, E_TYPE_MISMATCH};
use lotus_script::value::Array;
use lotus_script::{ProductObject, ProductRef, RunError, Value};

use crate::dialogs::{DialogAction, DialogState, Dialogs, DlgObj};

/// The workbook a script works on, and what goes with it.
#[derive(Debug, Default)]
pub struct Workspace {
    pub wb: Workbook,
    /// The cell pointer.
    pub pointer: Address,
    /// The selected range, if more than the pointer's cell.
    pub selection: Option<Block>,
    /// The file's path, as shown for Document.Name.
    pub file_name: Option<String>,
    /// Whether a script changed the workbook.
    pub changed: bool,
    /// 1-2-3's menu bar, with the menus scripts added to it.
    pub menus: crate::menus::Menus,
    /// What a script's Range.CopyToClipboard or Cut took.
    pub clipboard: Option<lotus_file::edit::Clip>,
    /// Document.StartPoll's timers: poll number to milliseconds. The app
    /// raises the document's Poll<n> event when one comes round.
    pub polls: std::collections::BTreeMap<i64, f64>,
    /// Whether a script saved the workbook (Document.Save).
    pub saved: bool,
    /// Application.UpdateSheetDisplay.
    pub no_display: bool,
    /// Ranges added to the selection with Range.AddToSelection.
    pub also_selected: Vec<Block>,
    /// Other files a script opened (Application.OpenDocument): their
    /// names as the script gave them, and their workbooks; None once
    /// closed.
    pub others: Vec<(String, Option<Workbook>)>,
    /// A drawn object a script copied (its CopyToClipboard): Range.Paste
    /// puts a copy of it at the range.
    pub drawn_clip: Option<lotus_file::scripts::DrawnObject>,
    /// The drawn object selected (by Paste or its Select), by its key:
    /// it is the Selection until a range is selected.
    pub selected_drawn: Option<u32>,
    /// The script closed the file (Document.Close): Some(Some(save))
    /// with its SaveChanges argument, Some(None) without (1-2-3 then asks
    /// whether to save a changed file).
    pub close: Option<Option<bool>>,
}

/// What a script's 1-2-3 needs from the program around it: the screen.
pub trait ScriptUi {
    /// Print without a file: 1-2-3 shows it in the status bar.
    fn print(&mut self, _line: &str) {}
    fn msg_box(&mut self, _message: &str, _buttons: i32, _title: &str) -> i32 {
        1
    }
    fn input_box(&mut self, _prompt: &str, _title: &str, _default: &str) -> Option<String> {
        None
    }
    fn should_stop(&mut self) -> bool {
        false
    }
    /// The local file a script's path names, or None to refuse it.
    fn map_path(&mut self, _path: &str) -> Option<std::path::PathBuf> {
        None
    }
    /// Show dialog `d` (or show it as it is now) and wait for what the
    /// user does in it.
    fn dialog_action(&mut self, _d: &DialogState) -> DialogAction {
        DialogAction::Close
    }
    /// The Windows Open or Save dialog a script asked for
    /// (GetOpenFileName / GetSaveFileName): the files chosen, or None
    /// for Cancel.
    fn choose_files(&mut self, _ask: &FileQuestion) -> Option<Vec<std::path::PathBuf>> {
        None
    }
}

/// What a script's file dialog asks (from its OPENFILENAME).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileQuestion {
    pub save: bool,
    pub title: String,
    /// (description, patterns such as `*.wk*;*.123`).
    pub filters: Vec<(String, String)>,
    pub multiple: bool,
    pub default_ext: String,
}

/// A local path as a script sees it: `Z:\home\...` (as Wine shows the
/// root), so that scripts can take it apart at backslashes.
pub fn script_path(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    if s.starts_with('/') {
        format!("Z:{}", s.replace('/', "\\"))
    } else {
        s.into_owned()
    }
}

/// A [`ScriptUi`] that keeps what was printed and says OK to everything;
/// in dialogs it does `actions` in turn, then closes them.
#[derive(Debug, Default)]
pub struct QuietUi {
    pub printed: Vec<String>,
    pub messages: Vec<String>,
    pub root: Option<std::path::PathBuf>,
    pub actions: std::collections::VecDeque<DialogAction>,
    /// The dialogs as they were shown, each time ([`crate::dialogs::describe`]).
    pub dialogs: Vec<Vec<String>>,
    /// What the file dialogs answer, in turn (then Cancel).
    pub files: std::collections::VecDeque<Vec<std::path::PathBuf>>,
}

impl ScriptUi for QuietUi {
    fn print(&mut self, line: &str) {
        self.printed.push(line.to_string());
    }
    fn msg_box(&mut self, message: &str, _buttons: i32, _title: &str) -> i32 {
        self.messages.push(message.to_string());
        1
    }
    fn dialog_action(&mut self, d: &DialogState) -> DialogAction {
        self.dialogs.push(crate::dialogs::describe(d));
        self.actions.pop_front().unwrap_or(DialogAction::Close)
    }
    fn choose_files(&mut self, _ask: &FileQuestion) -> Option<Vec<std::path::PathBuf>> {
        self.files.pop_front()
    }
    fn map_path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        let root = self.root.as_ref()?;
        let p = path.replace('\\', "/");
        let p = p
            .split_once(':')
            .map_or(p.as_str(), |(_, rest)| rest)
            .trim_start_matches('/');
        Some(root.join(p))
    }
}

/// The 1-2-3 objects a script can hold.
#[derive(Debug, Clone, PartialEq)]
pub enum Obj {
    Application,
    Documents,
    Document,
    Sheets,
    Sheet(u8),
    Ranges,
    /// A range, and the name it was reached by (for Range.Name).
    Range(Block, Option<String>),
    /// A range's Cells collection: each cell as a range.
    Cells(Block),
    /// An object drawn on a sheet (a ButtonControl, a picture...): its
    /// key in `wb.drawn` (see [`lotus_file::scripts::DrawnObject::key`]).
    Drawn(u32, lotus_file::scripts::DrawnKind),
    /// Document.DrawnObjects.
    DrawnObjects,
    /// A range's Font: the cell it is of.
    Font(Address),
    /// A range's Background: the cell it is of.
    Background(Address),
    /// Application.Windows: the open document windows (one: this file's).
    Windows,
    /// A document window.
    Window,
    /// A collection Lotus 456 has nothing for (DataLinks, Versions): it
    /// is empty.
    Empty(&'static str),
    /// Another file a script opened: its place in `others`.
    Doc(usize),
    /// A version group of the file, by name.
    VersionGroup(String),
    /// A version group's versions.
    GroupVersions(String),
    /// A version: its range's name and its own.
    Version(String, String),
}

/// Whoever runs the script, now: who makes or changes versions.
pub(crate) struct NowStamp {
    who: String,
    when: f64,
}

impl NowStamp {
    pub(crate) fn stamp(&self) -> lotus_file::versions::Stamp<'_> {
        lotus_file::versions::Stamp {
            who: &self.who,
            when: self.when,
        }
    }
}

/// Whoever runs the script, now.
pub(crate) fn now_stamp() -> NowStamp {
    let (who, when) = lotus_file::versions::user_now();
    NowStamp { who, when }
}

/// 1-2-3's message for AddVersion of a version that does not exist.
fn version_missing(e: &str) -> String {
    format!(
        "{e}\n\nDo one of the following:\n* Try the command again, specifying the name of a version that exists in the current file. Version names are case-sensitive.\n* Omit the argument that specifies the user name.\n* Check that the user and version names are correct, that the version you specified is in the current file, and that the user you specified created or last modified the version."
    )
}

/// The workbook's calculator, knowing the file's path (for
/// @SCENARIOLAST).
fn engine(ws: &Workspace) -> Engine<'_> {
    Engine::new(&ws.wb).with_session(lotus_calc::Session {
        path: ws.file_name.clone(),
        ..Default::default()
    })
}

/// The cells of `b`, sheet by sheet, row by row.
fn cells_of(b: Block) -> Vec<Address> {
    let mut v = Vec::new();
    for s in b.start.sheet..=b.end.sheet {
        for r in b.start.row..=b.end.row {
            for c in b.start.col..=b.end.col {
                v.push(Address::new(s, c, r));
            }
        }
    }
    v
}

impl ProductObject for Obj {
    fn class_name(&self) -> String {
        match self {
            Obj::Application => "Application",
            Obj::Documents => "Documents",
            Obj::Document => "Document",
            Obj::Sheets => "Sheets",
            Obj::Sheet(_) => "Sheet",
            Obj::Ranges => "Ranges",
            Obj::Range(..) => "Range",
            Obj::Cells(_) => "Cells",
            Obj::Drawn(_, lotus_file::scripts::DrawnKind::Button) => "ButtonControl",
            Obj::Drawn(_, lotus_file::scripts::DrawnKind::Picture) => "Picture",
            Obj::Drawn(..) => "DrawObject",
            Obj::DrawnObjects => "DrawnObjects",
            Obj::Font(_) => "Font",
            Obj::Background(_) => "Background",
            Obj::Windows => "DocWindows",
            Obj::Window => "DocWindow",
            Obj::Empty(c) => c,
            Obj::Doc(_) => "Document",
            Obj::VersionGroup(_) => "VersionGroup",
            Obj::GroupVersions(_) => "Versions",
            Obj::Version(..) => "Version",
        }
        .into()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn ProductObject) -> bool {
        other.as_any().downcast_ref::<Obj>() == Some(self)
    }
}

pub(crate) fn obj(o: Obj) -> Value {
    Value::Product(ProductRef::new(o))
}

const CLASSES: &[&str] = &[
    "APPLICATION",
    "DOCUMENT",
    "DOCUMENTS",
    "SHEET",
    "SHEETS",
    "RANGE",
    "RANGES",
    "BASEOBJECT",
    "BASECOLLECTION",
    "BUTTONCONTROL",
    "CHART",
    "DRAWOBJECT",
    "DRAWNOBJECT",
    "PICTURE",
    "BACKGROUND",
    "MENU",
    "MENUBAR",
    "LOTUSDIALOG",
    "LOTUSTEXTBOX",
    "LOTUSLISTBOX",
    "LOTUSCOMBOBOX",
    "LOTUSOPTIONBUTTON",
    "LOTUSCHECKBOX",
    "LOTUSBUTTON",
    "LOTUSCOMMANDBUTTON",
    "LOTUSLABEL",
    "LOTUSFRAME",
    "LOTUSIMAGE",
    "LOTUSCONTROL",
    "LOTUSCONTROLS",
    "LOTUSBASEOBJECT",
    "LOTUSSPINBUTTON",
    "LOTUSSLIDER",
    "LOTUSPROGRESSBAR",
    "DOCWINDOW",
    "WINDOW",
    "VERSION",
    "VERSIONGROUP",
    "FONT",
    "COLOR",
];

pub(crate) fn no_member(class: &str, name: &str) -> RunError {
    RunError::new(E_NO_MEMBER, format!("{class}.{name}: not in Lotus 456 yet"))
}

fn arg(args: &[Value], k: usize) -> Result<&Value, RunError> {
    args.get(k).ok_or_else(|| RunError::code(E_ARG_COUNT))
}

pub(crate) fn text_of(v: &Value) -> Result<String, RunError> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        Value::Empty => Ok(String::new()),
        Value::Int(n) => Ok(n.to_string()),
        Value::Long(n) => Ok(n.to_string()),
        Value::Double(x) => Ok(lotus_script::format_value(&Value::Double(*x), "")?),
        Value::Single(x) => Ok(lotus_script::format_value(&Value::Single(*x), "")?),
        Value::Bool(b) => Ok(if *b { "-1" } else { "0" }.into()),
        _ => Err(RunError::code(E_TYPE_MISMATCH)),
    }
}

pub(crate) fn int_of(v: &Value) -> Result<i64, RunError> {
    match v {
        Value::Int(n) => Ok(*n as i64),
        Value::Long(n) => Ok(*n as i64),
        Value::Double(x) => Ok(x.round() as i64),
        Value::Single(x) => Ok(x.round() as i64),
        Value::Bool(b) => Ok(if *b { -1 } else { 0 }),
        Value::Str(s) => s
            .trim()
            .parse()
            .map_err(|_| RunError::code(E_TYPE_MISMATCH)),
        _ => Err(RunError::code(E_TYPE_MISMATCH)),
    }
}

fn sheet_name(wb: &Workbook, s: u8) -> String {
    match wb.sheets.get(s as usize) {
        Some(sh) => sh.display_name(s),
        None => lotus_file::address::letters(s),
    }
}

/// A range's address as 1-2-3 writes it: `A:A1` or `A:A1..A:B3`.
pub fn block_text(b: Block) -> String {
    if b.start == b.end {
        b.start.to_string()
    } else {
        format!("{}..{}", b.start, b.end)
    }
}

/// The LotusScript host for 1-2-3's objects.
pub struct Session123<'h> {
    pub ws: Rc<RefCell<Workspace>>,
    pub ui: Box<dyn ScriptUi + 'h>,
    /// The workbook's dialog boxes.
    pub dialogs: Dialogs,
    /// Files the user chose in a script's file dialog: as the script has
    /// them, and where they are. Scripts may use these besides the files
    /// the screen allows.
    picked: Vec<(String, std::path::PathBuf)>,
    /// CurDir / ChDir: the folder a script thinks it is in (files are
    /// still found as the screen says).
    cur_dir: Option<String>,
    /// Drawn objects whose scripts are loaded (by key; shared with a
    /// [`crate::session::ScriptSession`]).
    pub(crate) loaded: Rc<RefCell<std::collections::HashSet<u32>>>,
    /// Object scripts to load before the next events run: the module's
    /// text and what its BindEvents is given.
    pub(crate) loads: Vec<(String, String)>,
}

impl<'h> Session123<'h> {
    pub fn new(ws: Rc<RefCell<Workspace>>, ui: Box<dyn ScriptUi + 'h>) -> Self {
        let dialogs = Dialogs::new(&ws.borrow().wb.dialogs);
        Session123 {
            ws,
            ui,
            dialogs,
            picked: Vec::new(),
            cur_dir: None,
            loaded: Default::default(),
            loads: Vec::new(),
        }
    }

    /// A range text (`A1..B4`, `A:C3`, `Sales:B2`, `SALES`) as a block.
    fn resolve(&self, text: &str) -> Option<(Block, Option<String>)> {
        let ws = self.ws.borrow();
        let t = text.trim();
        // A sheet's name before an address: its letters instead.
        let lettered;
        let t = if t.contains(':') {
            lettered = t
                .split("..")
                .map(|part| match part.split_once(':') {
                    Some((sheet, rest)) => {
                        let n = ws.wb.sheets.len() as u8;
                        match (0..n).find(|&k| sheet_name(&ws.wb, k).eq_ignore_ascii_case(sheet)) {
                            Some(k) => format!("{}:{rest}", lotus_file::address::letters(k)),
                            None => part.to_string(),
                        }
                    }
                    None => part.to_string(),
                })
                .collect::<Vec<_>>()
                .join("..");
            lettered.as_str()
        } else {
            t
        };
        if let Some(n) = ws.wb.name(t) {
            return Some((Block::new(n.start, n.end), Some(n.name.clone())));
        }
        match lotus_file::parse::parse(t, ws.pointer).ok()? {
            Expr::Cell(c) => Some((Block::new(c.addr, c.addr), None)),
            Expr::Range(a, b) => Some((Block::new(a.addr, b.addr), None)),
            Expr::Name { name, .. } => ws
                .wb
                .name(&name)
                .map(|n| (Block::new(n.start, n.end), Some(n.name.clone()))),
            _ => None,
        }
    }

    /// Whether `name` names the workbook (its file name, with or without
    /// its folder; Bind of it gives the Document, as for BindEvents).
    fn is_document(&self, name: &str) -> bool {
        let ws = self.ws.borrow();
        let n = name.trim();
        n.is_empty()
            || ws.file_name.as_deref().is_some_and(|f| {
                let base = f.rsplit(['/', '\\']).next().unwrap_or(f);
                f.eq_ignore_ascii_case(n) || base.eq_ignore_ascii_case(n)
            })
    }

    /// The local file a script's path names: a file the user chose in a
    /// script's file dialog, or what the screen allows (the text up to a
    /// NUL, as Windows reads a path from a buffer).
    fn path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        let p = path.split('\0').next().unwrap_or("").trim();
        if let Some(k) = self
            .picked
            .iter()
            .position(|(s, _)| s.eq_ignore_ascii_case(p))
        {
            return Some(self.picked[k].1.clone());
        }
        self.ui.map_path(p)
    }

    /// GetOpenFileName / GetSaveFileName on OPENFILENAME `r`: ask the
    /// screen, then fill in lpstrFile (the path, or with several files
    /// the folder and the names after it, space apart, then a NUL, in the
    /// buffer's length), nFileOffset and nFileExtension, as Windows does.
    fn file_dialog(
        &mut self,
        r: &Rc<RefCell<lotus_script::value::Record>>,
        save: bool,
    ) -> Result<Value, RunError> {
        let field = |name: &str| -> Value {
            r.borrow()
                .fields
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Empty)
        };
        let text = |v: Value| match v {
            Value::Str(s) => s.to_string(),
            _ => String::new(),
        };
        let flags = match field("FLAGS") {
            Value::Long(n) => n,
            Value::Int(n) => n as i32,
            Value::Double(x) => x as i32,
            _ => 0,
        };
        let parts: Vec<String> = text(field("LPSTRFILTER"))
            .split('\0')
            .map(String::from)
            .collect();
        let filters = parts
            .chunks(2)
            .filter(|p| p.len() == 2 && !p[0].is_empty())
            .map(|p| (p[0].clone(), p[1].clone()))
            .collect();
        let buffer = text(field("LPSTRFILE"));
        let ask = FileQuestion {
            save,
            title: text(field("LPSTRTITLE")),
            filters,
            multiple: flags & 0x200 != 0,
            default_ext: text(field("LPSTRDEFEXT")),
        };
        let Some(files) = self.ui.choose_files(&ask).filter(|f| !f.is_empty()) else {
            return Ok(Value::Int(0));
        };
        let files: Vec<std::path::PathBuf> = files
            .into_iter()
            .map(|f| std::path::absolute(&f).unwrap_or(f))
            .collect();
        let shown: Vec<String> = files.iter().map(|f| script_path(f)).collect();
        for (s, f) in shown.iter().zip(&files) {
            self.picked.push((s.clone(), f.clone()));
        }
        let (out, offset) = if shown.len() == 1 {
            let s = &shown[0];
            (s.clone(), s.rfind('\\').map_or(0, |k| k + 1))
        } else {
            let dir = shown[0]
                .rfind('\\')
                .map_or("", |k| &shown[0][..k])
                .to_string();
            let names: Vec<&str> = shown
                .iter()
                .map(|s| s.rsplit('\\').next().unwrap_or(s))
                .collect();
            (format!("{dir} {}", names.join(" ")), dir.len() + 1)
        };
        let ext = out[offset..]
            .find(' ')
            .map_or(&out[offset..], |k| &out[offset..offset + k])
            .rfind('.')
            .map_or(0, |k| offset + k + 1);
        let mut file = out;
        file.push('\0');
        while file.chars().count() < buffer.chars().count() {
            file.push(' ');
        }
        let mut rec = r.borrow_mut();
        for (n, v) in rec.fields.iter_mut() {
            match n.as_str() {
                "LPSTRFILE" => *v = Value::str(file.as_str()),
                "NFILEOFFSET" => *v = Value::Int(offset as i16),
                "NFILEEXTENSION" => *v = Value::Int(ext as i16),
                _ => {}
            }
        }
        Ok(Value::Int(1))
    }

    /// A member of another file a script opened.
    fn other_doc(&mut self, k: usize, m: &str, args: &[Value]) -> Result<Value, RunError> {
        let name = self.ws.borrow().others[k].0.clone();
        if self.ws.borrow().others[k].1.is_none() {
            return Err(RunError::new(
                13001,
                format!("{name}: the document is closed"),
            ));
        }
        Ok(match m.to_ascii_uppercase().as_str() {
            "NAME" => Value::str(format!("<<{name}>>")),
            "FILENAME" => Value::str(name.as_str()),
            "PATH" => {
                let cut = name.rfind(['\\', '/']).map_or(0, |k| k + 1);
                Value::str(&name[..cut])
            }
            "CHANGED" => Value::Bool(false),
            "PARENT" => obj(Obj::Application),
            "SAVE" | "SAVEAS" => {
                let to = match args.first() {
                    Some(v) => text_of(v)?,
                    None => name.clone(),
                };
                let path = self
                    .path(&to)
                    .ok_or_else(|| RunError::new(13011, format!("{to}: Could not save")))?;
                let bytes = {
                    let ws = self.ws.borrow();
                    let wb = ws.others[k].1.as_ref().expect("open");
                    let f = lotus_file::SaveFormat::for_path(&to)
                        .unwrap_or(lotus_file::SaveFormat::Lotus123);
                    lotus_file::write(wb, f)
                        .map_err(|e| RunError::new(13011, format!("{to}: {e}")))?
                };
                lotus_file::save_bytes(&path, &bytes)
                    .map_err(|e| RunError::new(13011, format!("{to}: {e}")))?;
                self.ws.borrow_mut().others[k].0 = to;
                Value::Empty
            }
            "CLOSE" => {
                self.ws.borrow_mut().others[k].1 = None;
                Value::Empty
            }
            _ => return Err(no_member("Document", m)),
        })
    }

    fn range(&self, text: &str) -> Result<Value, RunError> {
        match self.resolve(text) {
            Some((b, name)) => Ok(obj(Obj::Range(b, name))),
            None => Err(RunError::code(159)),
        }
    }

    /// A cell's value as Range.Value gives it: Empty, a String or a Double.
    fn cell_value(&self, at: Address) -> Value {
        let ws = self.ws.borrow();
        match ws.wb.get(at) {
            None => Value::Empty,
            Some(Cell::Label { text, .. }) => Value::str(text.as_str()),
            Some(_) => match engine(&ws).value(at) {
                CellValue::Number(n) => Value::Double(n),
                CellValue::Text(t) => Value::str(t),
                CellValue::Blank => Value::Double(0.0),
                CellValue::Err => Value::str("ERR"),
                CellValue::Na => Value::str("NA"),
                CellValue::Unsupported(_) => Value::str("ERR"),
            },
        }
    }

    fn cell_display(&self, at: Address) -> String {
        let ws = self.ws.borrow();
        match ws.wb.get(at) {
            None => String::new(),
            Some(Cell::Label { text, .. }) => text.clone(),
            Some(_) => {
                let v = engine(&ws).value(at);
                lotus_calc::display::display(&v, ws.wb.format_at(at))
                    .trim()
                    .to_string()
            }
        }
    }

    /// Type `text` into a cell, as Contents does.
    fn enter(&mut self, at: Address, text: &str) -> Result<(), RunError> {
        let mut ws = self.ws.borrow_mut();
        if text.is_empty() {
            ws.wb.clear(at);
            ws.changed = true;
            return Ok(());
        }
        let e = parse_entry(text, at)
            .map_err(|_| RunError::new(13005, format!("{text}: not a valid entry")))?;
        ws.wb.set(at, e.cell);
        if let Some(f) = e.format {
            ws.wb.set_format(at, f);
        }
        ws.changed = true;
        Ok(())
    }

    fn set_value(&mut self, at: Address, v: &Value) -> Result<(), RunError> {
        let mut ws = self.ws.borrow_mut();
        let cell = match v {
            Value::Empty => {
                ws.wb.clear(at);
                ws.changed = true;
                return Ok(());
            }
            Value::Str(s) => Cell::Label {
                prefix: LabelPrefix::None,
                text: s.to_string(),
            },
            other => match lotus_script::format_value(other, "General Number")
                .ok()
                .and_then(|t| t.parse::<f64>().ok())
            {
                Some(n) => Cell::Number(n),
                None => return Err(RunError::code(E_TYPE_MISMATCH)),
            },
        };
        ws.wb.set(at, cell);
        ws.changed = true;
        Ok(())
    }

    fn sheet_count(&self) -> usize {
        self.ws.borrow().wb.sheets.len().max(1)
    }

    fn sheet_index(&self, v: &Value) -> Result<u8, RunError> {
        let n = self.sheet_count();
        match v {
            Value::Str(s) => {
                let ws = self.ws.borrow();
                (0..n as u8)
                    .find(|&k| sheet_name(&ws.wb, k).eq_ignore_ascii_case(s))
                    .ok_or_else(|| RunError::new(13001, format!("{s}: no such sheet")))
            }
            other => {
                let k = int_of(other)?;
                if k < 0 || k as usize >= n {
                    return Err(RunError::new(13001, "Argument out of range"));
                }
                Ok(k as u8)
            }
        }
    }

    fn range_get(
        &mut self,
        b: Block,
        name: Option<&str>,
        m: &str,
        args: &[Value],
    ) -> Result<Value, RunError> {
        let at = b.start;
        Ok(match m.to_ascii_uppercase().as_str() {
            "CONTENTS" => Value::str(typed_contents(&self.ws.borrow().wb, at)),
            // An empty cell's CellValue is Long 0 (1-2-3 9.8).
            "CELLVALUE" => match self.cell_value(at) {
                Value::Empty => Value::Long(0),
                v => v,
            },
            "CELLDISPLAY" => Value::str(self.cell_display(at)),
            "VALUE" => {
                // A Variant array (row, column[, sheet]) from 1, even for
                // one cell (1-2-3 9.8).
                let rows = (b.end.row - b.start.row) as i32;
                let cols = (b.end.col - b.start.col) as i32;
                let sheets = (b.end.sheet - b.start.sheet) as i32;
                let mut dims = vec![(1, rows + 1), (1, cols + 1)];
                if sheets > 0 {
                    dims.push((1, sheets + 1));
                }
                let mut a = Array::new(lotus_script::value::Ty::Variant, dims, || Value::Empty);
                for s in 0..=sheets {
                    for r in 0..=rows {
                        for c in 0..=cols {
                            let addr = Address::new(
                                b.start.sheet + s as u8,
                                b.start.col + c as u8,
                                b.start.row + r as u16,
                            );
                            let mut subs = vec![r + 1, c + 1];
                            if sheets > 0 {
                                subs.push(s + 1);
                            }
                            let k = a.index(&subs).unwrap();
                            a.data[k] = self.cell_value(addr);
                        }
                    }
                }
                Value::Array(Rc::new(RefCell::new(a)))
            }
            // A range's name, or the name of a named range with the same
            // cells, or its address.
            "NAME" => Value::str(
                name.map(str::to_string)
                    .or_else(|| self.name_of(b))
                    .unwrap_or_else(|| block_text(b)),
            ),
            "COORDINATESTRING" => Value::str(block_text(b)),
            "CELLS" => obj(Obj::Cells(b)),
            // The address, then the names of exactly these cells.
            "ALLNAMES" => {
                let mut all = vec![block_text(b)];
                {
                    let ws = self.ws.borrow();
                    all.extend(
                        ws.wb
                            .names
                            .iter()
                            .filter(|n| Block::new(n.start, n.end) == b)
                            .map(|n| n.name.clone()),
                    );
                }
                if let Some(i) = args.first() {
                    let i = int_of(i)?;
                    return usize::try_from(i)
                        .ok()
                        .and_then(|i| all.get(i))
                        .map(|t| Value::str(t.as_str()))
                        .ok_or_else(|| RunError::code(9));
                }
                let mut a = Array::new(
                    lotus_script::value::Ty::Str(None),
                    vec![(0, all.len() as i32 - 1)],
                    || Value::str(""),
                );
                for (k, t) in all.iter().enumerate() {
                    a.data[k] = Value::str(t.as_str());
                }
                Value::Array(Rc::new(RefCell::new(a)))
            }
            "STARTROW" => Value::Long(b.start.row as i32),
            "ENDROW" => Value::Long(b.end.row as i32),
            "STARTCOLUMN" => Value::Long(b.start.col as i32),
            "ENDCOLUMN" => Value::Long(b.end.col as i32),
            "STARTSHEET" => Value::Long(b.start.sheet as i32),
            "ENDSHEET" => Value::Long(b.end.sheet as i32),
            "ISRANGENAMED" => Value::Bool(name.is_some() || self.name_of(b).is_some()),
            "PARENT" => obj(Obj::Document),
            "CELL" => {
                let r = int_of(arg(args, 0)?)?;
                let c = int_of(arg(args, 1)?)?;
                let s = args.get(2).map(int_of).transpose()?.unwrap_or(0);
                // Inside the range only (1-2-3 9.8: error 3000).
                let inside = r >= 0
                    && c >= 0
                    && s >= 0
                    && r <= (b.end.row - b.start.row) as i64
                    && c <= (b.end.col - b.start.col) as i64
                    && s <= (b.end.sheet - b.start.sheet) as i64;
                if !inside {
                    return Err(RunError::new(
                        3000,
                        "Invalid cell address\n\nThe cell address you specified is not in the current Cells collection.",
                    ));
                }
                let a = Address::new(
                    (b.start.sheet as i64 + s) as u8,
                    (b.start.col as i64 + c) as u8,
                    (b.start.row as i64 + r) as u16,
                );
                obj(Obj::Range(Block::new(a, a), None))
            }
            "SELECT" => {
                let mut ws = self.ws.borrow_mut();
                ws.pointer = b.start;
                ws.selection = (b.start != b.end).then_some(b);
                ws.also_selected.clear();
                ws.selected_drawn = None;
                Value::Empty
            }
            // A selection of several ranges: the first stays the
            // selection, the others are kept with it.
            "ADDTOSELECTION" => {
                let mut ws = self.ws.borrow_mut();
                ws.also_selected.push(b);
                Value::Empty
            }
            "GOTO" => {
                self.ws.borrow_mut().pointer = b.start;
                Value::Empty
            }
            "VERSIONS" => obj(Obj::Empty("Versions")),
            "COLUMNWIDTH" => {
                let ws = self.ws.borrow();
                let s = ws.wb.sheets.get(at.sheet as usize);
                let w = match s.and_then(|s| s.col_widths_twips.get(&at.col)) {
                    Some(t) => (*t as f64 / 120.0).round() as i32,
                    None => s
                        .and_then(|s| s.col_widths.get(&at.col).copied().or(s.default_col_width))
                        .unwrap_or(9) as i32,
                };
                Value::Long(w)
            }
            "ROWHEIGHT" => Value::Long(row_units(
                self.ws.borrow().wb.row_height_twips(at.sheet, at.row),
            )),
            "FONT" => obj(Obj::Font(at)),
            "BACKGROUND" => obj(Obj::Background(at)),
            "TEXTVERTICALALIGN" => {
                let ws = self.ws.borrow();
                let v = ws.wb.style_at(at).map(|s| s.valign).unwrap_or_default();
                Value::str(match v {
                    lotus_file::workbook::VAlign::Top => "$AlignTop",
                    lotus_file::workbook::VAlign::Middle => "$AlignMiddle",
                    lotus_file::workbook::VAlign::Bottom => "$AlignBottom",
                })
            }
            "COPYTOCLIPBOARD" | "COPY" => {
                let mut ws = self.ws.borrow_mut();
                ws.clipboard = Some(ws.wb.clip(b));
                ws.drawn_clip = None;
                Value::Empty
            }
            "CUTTOCLIPBOARD" | "CUT" => {
                let mut ws = self.ws.borrow_mut();
                ws.clipboard = Some(ws.wb.clip(b));
                ws.drawn_clip = None;
                ws.wb.erase(b);
                ws.changed = true;
                Value::Empty
            }
            // A drawn object copied: a copy of it at the first cell.
            "PASTE" if self.paste_drawn(b.start) => Value::Empty,
            "PASTE" => {
                let mut ws = self.ws.borrow_mut();
                let clip = ws
                    .clipboard
                    .clone()
                    .ok_or_else(|| RunError::new(13001, "The clipboard is empty"))?;
                ws.wb
                    .paste(&clip, b)
                    .map_err(|e| RunError::new(13001, e.to_string()))?;
                ws.changed = true;
                Value::Empty
            }
            "CLEAR" => {
                let mut ws = self.ws.borrow_mut();
                for s in b.start.sheet..=b.end.sheet {
                    for c in b.start.col..=b.end.col {
                        for r in b.start.row..=b.end.row {
                            ws.wb.clear(Address::new(s, c, r));
                        }
                    }
                }
                ws.changed = true;
                Value::Empty
            }
            // Version Manager (probes/versions/v8).
            "NEWVERSION" => {
                let range = self.versioned_name(b, name)?;
                let wanted = match args.first() {
                    Some(v) => Some(text_of(v)?),
                    None => None,
                };
                let by = now_stamp();
                let mut ws = self.ws.borrow_mut();
                let v = ws
                    .wb
                    .new_version(&range, wanted.as_deref(), by.stamp())
                    .map_err(|e| RunError::new(159, &e))?;
                ws.changed = true;
                obj(Obj::Version(range, v))
            }
            "CURRENTVERSION" => {
                let range = self.versioned_name(b, name)?;
                let ws = self.ws.borrow();
                let r = ws.wb.versions.range(&range);
                match r.and_then(|r| r.current.clone().map(|c| (r.name.clone(), c))) {
                    Some((r, c)) => obj(Obj::Version(r, c)),
                    None => return Err(RunError::code(159)),
                }
            }
            _ => return Err(no_member("Range", m)),
        })
    }

    fn range_set(&mut self, b: Block, m: &str, v: Value) -> Result<(), RunError> {
        match m.to_ascii_uppercase().as_str() {
            "CONTENTS" => match &v {
                Value::Str(t) => self.enter(b.start, t),
                // True / False go in as labels ('True), typed or not.
                Value::Bool(t) => self.enter(b.start, if *t { "True" } else { "False" }),
                _ => Err(RunError::code(E_TYPE_MISMATCH)),
            },
            // An array of two or three dimensions (row, column, sheet).
            "VALUE" => match &v {
                Value::Array(a) if (2..=3).contains(&a.borrow().dims.len()) => {
                    let a = a.borrow();
                    for k in 0..a.data.len() {
                        // Subscripts: row, column[, sheet] from the array's bounds.
                        let mut rest = k;
                        let mut subs = Vec::new();
                        for (l, u) in &a.dims {
                            let n = (u - l + 1) as usize;
                            subs.push((rest % n) as i32);
                            rest /= n;
                        }
                        let at = Address::new(
                            b.start.sheet + subs.get(2).copied().unwrap_or(0) as u8,
                            b.start.col + subs.get(1).copied().unwrap_or(0) as u8,
                            b.start.row + subs[0] as u16,
                        );
                        self.set_value(at, &a.data[k])?;
                    }
                    Ok(())
                }
                _ => Err(product_type_mismatch()),
            },
            "COLUMNWIDTH" => {
                let w = int_of(&v)?;
                if !(1..=240).contains(&w) {
                    return Err(RunError::new(13001, "Argument out of range"));
                }
                let mut ws = self.ws.borrow_mut();
                for s in b.start.sheet..=b.end.sheet {
                    for c in b.start.col..=b.end.col {
                        let sh = ws.wb.sheet_mut(s);
                        sh.col_widths.insert(c, w as u8);
                        sh.col_widths_twips.remove(&c);
                    }
                }
                ws.changed = true;
                Ok(())
            }
            "ROWHEIGHT" => {
                let h = int_of(&v)?;
                if !(1..=255).contains(&h) {
                    return Err(RunError::new(13001, "Argument out of range"));
                }
                let mut ws = self.ws.borrow_mut();
                for s in b.start.sheet..=b.end.sheet {
                    ws.wb
                        .set_row_height_twips(s, b.start.row, b.end.row, row_twips(h));
                }
                ws.changed = true;
                Ok(())
            }
            // `Set r.Font = other.Font`: the other cell's typeface, size,
            // colour, bold, italic and underline.
            "FONT" => {
                let src = match &v {
                    Value::Product(p) => match p.downcast::<Obj>() {
                        Some(Obj::Font(a)) => *a,
                        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                    },
                    _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                };
                use lotus_file::styling::StyleChange as C;
                let mut ws = self.ws.borrow_mut();
                let st = ws.wb.style_at(src).cloned().unwrap_or_default();
                let mut changes = vec![
                    C::Bold(st.bold()),
                    C::Italic(st.italic()),
                    C::Underline(st.underline()),
                ];
                changes.extend(st.font.map(C::Font));
                changes.extend(st.size_points().map(C::Size));
                changes.extend(st.color.map(C::Color));
                for c in changes {
                    ws.wb.restyle(b, c);
                }
                ws.changed = true;
                Ok(())
            }
            "TEXTVERTICALALIGN" => {
                use lotus_file::workbook::VAlign;
                // 2 is $AlignMiddle (1-2-3 9.8); the others by name.
                let a = match &v {
                    Value::Str(s) => match s.to_ascii_lowercase().trim_start_matches('$') {
                        "aligntop" => VAlign::Top,
                        "alignmiddle" => VAlign::Middle,
                        "alignbottom" => VAlign::Bottom,
                        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                    },
                    v if int_of(v)? == 2 => VAlign::Middle,
                    _ => {
                        return Err(RunError::new(
                            13001,
                            "Only $AlignMiddle is known to Lotus 456 by number",
                        ))
                    }
                };
                let mut ws = self.ws.borrow_mut();
                ws.wb
                    .restyle(b, lotus_file::styling::StyleChange::VAlign(a));
                ws.changed = true;
                Ok(())
            }
            _ => Err(no_member("Range", m)),
        }
    }

    /// A member of a range's Font.
    fn font_get(&mut self, at: Address, m: &str) -> Result<Value, RunError> {
        let ws = self.ws.borrow();
        let st = ws.wb.style_at(at).cloned().unwrap_or_default();
        Ok(match m.to_ascii_uppercase().as_str() {
            "FONTNAME" | "NAME" => Value::str(
                st.font
                    .and_then(|f| ws.wb.fonts.get(&f).cloned())
                    .unwrap_or_else(|| "Arial".into()),
            ),
            "SIZE" => Value::Long(st.size_points().unwrap_or(12) as i32),
            "BOLD" => Value::Bool(st.bold()),
            "ITALIC" => Value::Bool(st.italic()),
            "UNDERLINE" => Value::Bool(st.underline()),
            _ => return Err(no_member("Font", m)),
        })
    }

    /// A VersionGroup's members. MakeCurrent shows it
    /// (lotus_file::Workbook::show_version_group).
    fn version_group_get(&mut self, g: &str, m: &str, args: &[Value]) -> Result<Value, RunError> {
        let mut ws = self.ws.borrow_mut();
        let found = ws.wb.versions.group(g, None).cloned();
        let Some(group) = found else {
            return Err(RunError::new(
                3017,
                format!("Version group '{g}' does not exist."),
            ));
        };
        Ok(match m.to_ascii_uppercase().as_str() {
            "NAME" => Value::str(group.name),
            "DESCRIPTION" => Value::str(group.history.comment.unwrap_or_default()),
            "AUTHOR" => Value::str(group.history.creator),
            "LASTEDITOR" => Value::str(group.history.modifier),
            "MAKECURRENT" => {
                ws.wb
                    .show_version_group(g)
                    .map_err(|e| RunError::new(3017, &e))?;
                ws.changed = true;
                Value::Empty
            }
            "PARENT" => obj(Obj::Document),
            "SHARE" => Value::str("$Unprotected"),
            "VERSIONS" => obj(Obj::GroupVersions(group.name)),
            "ADDVERSION" => {
                let range = text_of(arg(args, 0)?)?;
                let version = text_of(arg(args, 1)?)?;
                let who = match args.get(2) {
                    Some(v) => Some(text_of(v)?),
                    None => None,
                };
                let by = now_stamp();
                ws.wb
                    .add_to_version_group(g, &range, &version, who.as_deref(), by.stamp())
                    .map_err(|e| RunError::new(3041, version_missing(&e)))?;
                ws.changed = true;
                Value::Empty
            }
            "REMOVEVERSION" => {
                let range = text_of(arg(args, 0)?)?;
                let by = now_stamp();
                ws.wb.remove_from_version_group(g, &range, by.stamp());
                ws.changed = true;
                Value::Empty
            }
            "DELETEVERSIONGROUP" => {
                ws.wb.delete_version_group(g);
                ws.changed = true;
                Value::Empty
            }
            _ => return Err(no_member("VersionGroup", m)),
        })
    }

    /// A version group's Versions collection.
    fn group_versions_get(&mut self, g: &str, m: &str, args: &[Value]) -> Result<Value, RunError> {
        let ws = self.ws.borrow();
        let members = ws
            .wb
            .versions
            .group(g, None)
            .map(|g| g.members.clone())
            .unwrap_or_default();
        Ok(match m.to_ascii_uppercase().as_str() {
            "COUNT" => Value::Long(members.len() as i32),
            "" | "ITEM" => {
                let k = int_of(arg(args, 0)?)?;
                let m = usize::try_from(k)
                    .ok()
                    .and_then(|k| members.get(k))
                    .ok_or_else(|| RunError::new(13001, "Argument out of range"))?;
                obj(Obj::Version(m.range.clone(), m.version.clone()))
            }
            "PARENT" => obj(Obj::VersionGroup(g.to_string())),
            _ => return Err(no_member("Versions", m)),
        })
    }

    /// A Version's members (probes/versions/v1, v2, v8).
    fn version_get(&mut self, r: &str, v: &str, m: &str) -> Result<Value, RunError> {
        let mut ws = self.ws.borrow_mut();
        let Some(ver) = ws
            .wb
            .versions
            .range(r)
            .and_then(|x| x.version(v, None))
            .cloned()
        else {
            return Err(RunError::code(159));
        };
        Ok(match m.to_ascii_uppercase().as_str() {
            "NAME" => Value::str(format!("{r}.{v}")),
            "VERSIONNAME" => Value::str(v),
            "AUTHOR" => Value::str(ver.history.creator),
            "LASTEDITOR" => Value::str(ver.history.modifier),
            "DESCRIPTION" => Value::str(ver.history.comment.unwrap_or_default()),
            "CREATIONDATE" => Value::Double(ver.history.created.unwrap_or(0.0)),
            "STYLESRETAINED" => Value::Bool(ver.styles_kept),
            "SHARE" => Value::str(if ver.hidden {
                "$Hidden"
            } else if ver.protected {
                "$Protected"
            } else {
                "$Unprotected"
            }),
            "MAKECURRENT" => {
                ws.wb
                    .show_range_version(r, v)
                    .map_err(|e| RunError::new(159, &e))?;
                ws.changed = true;
                Value::Empty
            }
            "DELETEVERSION" => {
                ws.wb
                    .delete_version(r, v)
                    .map_err(|e| RunError::new(159, &e))?;
                ws.changed = true;
                Value::Empty
            }
            "PARENT" => {
                let x = ws.wb.versions.range(r).map(|x| (x.start, x.end));
                match x {
                    Some((a, b)) => obj(Obj::Range(Block::new(a, b), Some(r.to_string()))),
                    None => return Err(RunError::code(159)),
                }
            }
            _ => return Err(no_member("Version", m)),
        })
    }

    /// Setting a Version's Description, Share or StylesRetained (which
    /// changes it, by whoever runs the script, now).
    fn version_set(&mut self, r: &str, v: &str, m: &str, value: &Value) -> Result<(), RunError> {
        let by = now_stamp();
        let mut ws = self.ws.borrow_mut();
        let Some(ver) = ws.wb.version_mut(r, v) else {
            return Err(RunError::code(159));
        };
        match m.to_ascii_uppercase().as_str() {
            "DESCRIPTION" => ver.history.comment = Some(text_of(value)?),
            "STYLESRETAINED" => {
                ver.styles_kept = match value {
                    Value::Bool(b) => *b,
                    v => int_of(v)? != 0,
                }
            }
            "SHARE" => {
                let t = text_of(value)?.to_ascii_lowercase();
                let (hidden, protected) = match t.as_str() {
                    "$hidden" => (true, true),
                    "$protected" => (false, true),
                    "$unprotected" => (false, false),
                    _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                };
                ver.hidden = hidden;
                ver.protected = protected;
            }
            _ => return Err(no_member("Version", m)),
        }
        ver.history.touch(by.stamp());
        ws.changed = true;
        Ok(())
    }

    /// The name of the named range `b` (reached by `name`), for versions.
    fn versioned_name(&self, b: Block, name: Option<&str>) -> Result<String, RunError> {
        name.map(str::to_string)
            .or_else(|| self.name_of(b))
            .ok_or_else(|| RunError::new(159, "Versions need a named range"))
    }

    fn document_get(&mut self, m: &str, args: &[Value]) -> Result<Value, RunError> {
        Ok(match m.to_ascii_uppercase().as_str() {
            // `<<C:\WORK\BUDGET.123>>`, as 1-2-3 writes a file reference.
            "NAME" => Value::str(format!(
                "<<{}>>",
                self.ws.borrow().file_name.clone().unwrap_or_default()
            )),
            "FILENAME" => Value::str(self.ws.borrow().file_name.clone().unwrap_or_default()),
            "SELECTION" => {
                if let Some(d) = self.selected_drawn() {
                    return Ok(d);
                }
                let ws = self.ws.borrow();
                let b = ws.selection.unwrap_or(Block::new(ws.pointer, ws.pointer));
                obj(Obj::Range(b, None))
            }
            "DRAWNOBJECTS" => match args.first() {
                Some(a) => return self.drawn_item(a),
                None => obj(Obj::DrawnObjects),
            },
            // Charts are not objects for scripts yet: a file with none
            // has an empty collection.
            "CHARTS" if self.ws.borrow().wb.chart_frames.is_empty() => obj(Obj::Empty("Charts")),
            "MAPS" => obj(Obj::Empty("Maps")),
            "OLEOBJECTS" => obj(Obj::Empty("OleObjects")),
            "PATH" => {
                let f = self.ws.borrow().file_name.clone().unwrap_or_default();
                let cut = f.rfind(['\\', '/']).map_or(0, |k| k + 1);
                Value::str(&f[..cut])
            }
            "SHEETS" => match args.first() {
                Some(a) => obj(Obj::Sheet(self.sheet_index(a)?)),
                None => obj(Obj::Sheets),
            },
            "SHEETCOUNT" => Value::Long(self.sheet_count() as i32),
            "RANGES" | "NAMEDRANGES" => match args.first() {
                // By number: the nth named range, as Ranges.Item(n).
                Some(a @ (Value::Int(_) | Value::Long(_) | Value::Double(_))) => {
                    return lotus_script::Host::get(
                        self,
                        &ProductRef::new(Obj::Ranges),
                        "ITEM",
                        std::slice::from_ref(a),
                    );
                }
                Some(a) => return self.range(&text_of(a)?),
                None => obj(Obj::Ranges),
            },
            "DATALINKS" | "OLEDATALINKS" => obj(Obj::Empty("DataLinks")),
            // Names are case-sensitive, as in 1-2-3 (probes/versions/v5).
            "VERSIONGROUP" => {
                let name = text_of(arg(args, 0)?)?;
                if self.ws.borrow().wb.versions.group(&name, None).is_none() {
                    return Err(RunError::new(
                        3017,
                        format!("Version group '{name}' does not exist."),
                    ));
                }
                obj(Obj::VersionGroup(name))
            }
            "NEWVERSIONGROUP" => {
                let wanted = match args.first() {
                    Some(v) => Some(text_of(v)?),
                    None => None,
                };
                let by = now_stamp();
                let mut ws = self.ws.borrow_mut();
                let name = ws.wb.new_version_group(wanted.as_deref(), by.stamp());
                ws.changed = true;
                obj(Obj::VersionGroup(name))
            }
            // The group last shown in this session.
            "LASTVERSIONGROUP" => match self.ws.borrow().wb.versions.shown.clone() {
                Some(g) => obj(Obj::VersionGroup(g)),
                None => return Err(RunError::code(159)),
            },
            "CURRENTSHEET" => obj(Obj::Sheet(self.ws.borrow().pointer.sheet)),
            "CHANGED" => Value::Bool(self.ws.borrow().changed),
            "PARENT" => obj(Obj::Application),
            "DOCWINDOWS" | "WINDOWS" => obj(Obj::Windows),
            "STARTPOLL" => {
                // StartPoll(n, milliseconds, ...): raise Poll<n> that often.
                let n = int_of(arg(args, 0)?)?;
                let ms = match arg(args, 1)? {
                    Value::Double(x) => *x,
                    v => int_of(v)? as f64,
                };
                if !(1..=10).contains(&n) || ms <= 0.0 {
                    return Err(RunError::new(13001, "Argument out of range"));
                }
                self.ws.borrow_mut().polls.insert(n, ms);
                Value::Empty
            }
            "ENDPOLL" => {
                let n = int_of(arg(args, 0)?)?;
                self.ws.borrow_mut().polls.remove(&n);
                Value::Empty
            }
            "CREATERANGENAME" => {
                let name = text_of(arg(args, 0)?)?;
                let target = match arg(args, 1)? {
                    Value::Product(p) => match p.downcast::<Obj>() {
                        Some(Obj::Range(b, _)) => *b,
                        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                    },
                    _ => return Err(RunError::code(E_TYPE_MISMATCH)),
                };
                let mut ws = self.ws.borrow_mut();
                ws.wb.set_name(&name, target);
                ws.changed = true;
                Value::Empty
            }
            "CLOSE" => {
                let save = match args.first() {
                    None | Some(Value::Empty) => None,
                    Some(Value::Bool(b)) => Some(*b),
                    Some(v) => Some(int_of(v)? != 0),
                };
                self.ws.borrow_mut().close = Some(save);
                Value::Empty
            }
            "SAVE" | "SAVEAS" => {
                // Save (or SaveAs name): write the workbook as .123 where
                // the screen says files go.
                let name = match args.first() {
                    Some(v) => text_of(v)?,
                    None => self.ws.borrow().file_name.clone().unwrap_or_default(),
                };
                let path = self
                    .path(&name)
                    .ok_or_else(|| RunError::new(13011, format!("{name}: Could not save")))?;
                let bytes = {
                    let ws = self.ws.borrow();
                    // In the format its name says (.wk4...), else .123.
                    let f = lotus_file::SaveFormat::for_path(name.split('\0').next().unwrap_or(""))
                        .unwrap_or(lotus_file::SaveFormat::Lotus123);
                    lotus_file::write(&ws.wb, f)
                        .map_err(|e| RunError::new(13011, format!("{name}: {e}")))?
                };
                lotus_file::save_bytes(&path, &bytes)
                    .map_err(|e| RunError::new(13011, format!("{name}: {e}")))?;
                let mut ws = self.ws.borrow_mut();
                ws.file_name = Some(name);
                ws.changed = false;
                ws.saved = true;
                Value::Empty
            }
            "DELETERANGENAME" => {
                let name = text_of(arg(args, 0)?)?;
                let mut ws = self.ws.borrow_mut();
                ws.wb.names.retain(|n| !n.name.eq_ignore_ascii_case(&name));
                ws.changed = true;
                Value::Empty
            }
            _ => return Err(no_member("Document", m)),
        })
    }

    fn application_get(&mut self, m: &str, _args: &[Value]) -> Result<Value, RunError> {
        Ok(match m.to_ascii_uppercase().as_str() {
            "NAME" => Value::str("Lotus123"),
            "ACTIVEDOCUMENT" => obj(Obj::Document),
            "DOCUMENTS" => obj(Obj::Documents),
            "PARENT" => obj(Obj::Application),
            "PRODUCTVERSION" => Value::str("9.8"),
            // The system's regional settings (lotus_calc::intl).
            "DATEORDER" => Value::str(match lotus_calc::intl::current().order {
                lotus_calc::intl::DateOrder::Mdy => "$MDY",
                lotus_calc::intl::DateOrder::Dmy => "$DMY",
                lotus_calc::intl::DateOrder::Ymd => "$YMD",
            }),
            "DATESEPARATOR" => Value::str(lotus_calc::intl::current().date_sep.to_string()),
            "TIMESEPARATOR" => Value::str(lotus_calc::intl::current().time_sep.to_string()),
            "DECIMALSEPARATOR" => Value::str(lotus_calc::intl::current().decimal.to_string()),
            "THOUSANDSSEPARATOR" => Value::str(lotus_calc::intl::current().thousands.to_string()),
            "CENTURYLONGFORMAT" => Value::Bool(lotus_calc::intl::current().century),
            "DISPLAY4DIGITYEAR" => Value::Bool(lotus_calc::intl::current().four_digit_years),
            "USESLIDINGYEAR" => Value::Bool(lotus_calc::intl::current().sliding_years),
            "TIMECYCLE" => Value::str(if lotus_calc::intl::current().twelve_hour {
                "$TwelveHour"
            } else {
                "$TwentyFourHour"
            }),
            "MORNINGSTRING" => Value::str(lotus_calc::intl::current().am),
            "EVENINGSTRING" => Value::str(lotus_calc::intl::current().pm),
            "CURRENTMENUBAR" => crate::menus::menu_obj(0),
            "UPDATESHEETDISPLAY" => Value::Bool(!self.ws.borrow().no_display),
            "DEFAULTPATH" | "PATH" => {
                // The workbook's folder, as Document.Path gives it.
                let f = self.ws.borrow().file_name.clone().unwrap_or_default();
                let cut = f.rfind(['\\', '/']).map_or(0, |k| k + 1);
                Value::str(&f[..cut])
            }
            "WINDOWS" | "DOCWINDOWS" => obj(Obj::Windows),
            "OPENDOCUMENT" => {
                let name = text_of(arg(_args, 0)?)?;
                let wb = self
                    .path(&name)
                    .and_then(|p| std::fs::read(p).ok())
                    .and_then(|b| lotus_file::read(&b).ok())
                    .ok_or_else(|| RunError::new(13011, format!("{name}: Could not open")))?
                    .workbook;
                let mut ws = self.ws.borrow_mut();
                ws.others.push((name, Some(wb)));
                obj(Obj::Doc(ws.others.len() - 1))
            }
            "GOTOCIRC" => {
                // Select the first cell of a circular reference, if any.
                let mut ws = self.ws.borrow_mut();
                if let Some(a) = circular(&ws.wb) {
                    ws.pointer = a;
                    ws.selection = None;
                }
                Value::Empty
            }
            // Members of the active document reached from the
            // application (`.Selection`, `.Sheets(n)`, as in 1-2-3).
            "SELECTION" | "SHEETS" | "CURRENTSHEET" | "RANGES" | "NAMEDRANGES" => {
                return self.document_get(m, _args)
            }
            "NEWMENU" => self.ws.borrow_mut().menus.new_menu(),
            "RESETMENUBAR" => {
                self.ws.borrow_mut().menus.reset();
                Value::Empty
            }
            _ => return Err(no_member("Application", m)),
        })
    }

    fn sheet_get(&mut self, s: u8, m: &str, _args: &[Value]) -> Result<Value, RunError> {
        Ok(match m.to_ascii_uppercase().as_str() {
            "NAME" | "SHEETNAME" => Value::str(sheet_name(&self.ws.borrow().wb, s)),
            "SHEETNUMBER" => Value::Long(s as i32),
            "PARENT" => obj(Obj::Document),
            "ACTIVECELL" => {
                let p = self.ws.borrow().pointer;
                let a = Address::new(s, p.col, p.row);
                obj(Obj::Range(Block::new(a, a), None))
            }
            "SELECT" | "TURNTO" | "GOTO" => {
                let mut ws = self.ws.borrow_mut();
                ws.pointer.sheet = s;
                ws.selection = None;
                Value::Empty
            }
            // The active area: A1 to the lowest, rightmost nonblank cell.
            "SELECTALL" => {
                let mut ws = self.ws.borrow_mut();
                let (rows, cols) = ws
                    .wb
                    .sheets
                    .get(s as usize)
                    .map(|sh| {
                        sh.cells
                            .keys()
                            .fold((0u16, 0u8), |(r, c), &(row, col)| (r.max(row), c.max(col)))
                    })
                    .unwrap_or_default();
                let a1 = Address::new(s, 0, 0);
                ws.pointer = a1;
                ws.selection = Some(Block::new(a1, Address::new(s, cols, rows)));
                Value::Empty
            }
            _ => return Err(no_member("Sheet", m)),
        })
    }
}

/// Range.RowHeight in twips: 1-2-3 9.8 rounds the height times 1.16 to
/// whole pixels of 15 twips (probe rh2: 10 is 180 twips, 14 is 240, 30 is
/// 525, 100 is 1740).
fn row_twips(h: i64) -> u32 {
    (h as f64 * 1.16).round() as u32 * 15
}

/// Twips as Range.RowHeight gives them.
fn row_units(twips: u32) -> i32 {
    (twips as f64 / 15.0 / 1.16).round() as i32
}

/// 1-2-3's error 3000, with its message as 1-2-3 9.8 gives it.
fn product_type_mismatch() -> RunError {
    RunError::new(
        3000,
        "Type mismatch.\n\nCheck to be sure that the argument data type is acceptable for this method, then try again.",
    )
}

impl Session123<'_> {
    /// The name of a named range with exactly the cells of `b`.
    fn name_of(&self, b: Block) -> Option<String> {
        let ws = self.ws.borrow();
        ws.wb
            .names
            .iter()
            .find(|n| Block::new(n.start, n.end) == b)
            .map(|n| n.name.clone())
    }
}

impl lotus_script::Host for Session123<'_> {
    fn print(&mut self, line: &str) {
        self.ui.print(line);
    }
    fn msg_box(&mut self, message: &str, buttons: i32, title: &str) -> i32 {
        self.ui.msg_box(message, buttons, title)
    }
    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Option<String> {
        self.ui.input_box(prompt, title, default)
    }
    fn should_stop(&mut self) -> bool {
        self.ui.should_stop()
    }
    fn map_path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        self.path(path)
    }
    fn cur_dir(&mut self) -> String {
        if let Some(d) = &self.cur_dir {
            return d.clone();
        }
        // The workbook's folder, without its last backslash.
        let f = self.ws.borrow().file_name.clone().unwrap_or_default();
        let f = match std::path::Path::new(&f).parent() {
            Some(p) if f.starts_with('/') => script_path(p),
            _ => f.rfind('\\').map_or(String::new(), |k| f[..k].to_string()),
        };
        if f.is_empty() {
            "C:\\".into()
        } else {
            f
        }
    }
    fn change_dir(&mut self, path: &str) -> Result<(), RunError> {
        self.cur_dir = Some(path.trim_end_matches(['\\', '/']).to_string());
        Ok(())
    }
    fn external(&mut self, lib: &str, entry: &str, args: &mut [Value]) -> Result<Value, RunError> {
        let e = entry.to_ascii_uppercase();
        match e.as_str() {
            // 1-2-3's window: scripts only pass it on as an owner.
            "GETACTIVEWINDOW" | "GETFOCUS" | "GETFOREGROUNDWINDOW" => Ok(Value::Long(1)),
            "GETOPENFILENAMEA" | "GETOPENFILENAME" | "GETSAVEFILENAMEA" | "GETSAVEFILENAME" => {
                let Some(Value::Record(r)) = args.first() else {
                    return Err(RunError::code(E_TYPE_MISMATCH));
                };
                self.file_dialog(r, e.contains("SAVE"))
            }
            _ => Err(RunError::new(
                48,
                format!("{lib}: {entry}: Error in loading DLL (not in Lotus 456)"),
            )),
        }
    }
    fn is_product_class(&self, name: &str) -> bool {
        CLASSES.contains(&name.to_ascii_uppercase().as_str())
    }
    fn global(&mut self, name: &str, args: &[Value]) -> Result<Option<Value>, RunError> {
        // A dialog's name is a global variable holding it.
        if let Some(d) = self.dialogs.find(name) {
            return Ok(Some(crate::dialogs::dobj(DlgObj::Dialog(d))));
        }
        // 1-2-3's enumerations: `$Block`, `$Menu`... give their names.
        if let Some(e) = name.strip_prefix('$') {
            return Ok(enumeration(e).map(Value::str));
        }
        Ok(Some(match name.to_ascii_uppercase().as_str() {
            "CURRENTAPPLICATION" | "." => obj(Obj::Application),
            "CURRENTDOCUMENT" | "THISDOCUMENT" => obj(Obj::Document),
            "SELECTION" => {
                if let Some(d) = self.selected_drawn() {
                    return Ok(Some(d));
                }
                let ws = self.ws.borrow();
                let b = ws.selection.unwrap_or(Block::new(ws.pointer, ws.pointer));
                obj(Obj::Range(b, None))
            }
            "BIND" => {
                // `Bind Range(rg)` with a range already: that range.
                if let Value::Product(p) = arg(args, 0)? {
                    return Ok(Some(Value::Product(p.clone())));
                }
                let n = text_of(arg(args, 0)?)?;
                if let Some(v) = self.dialogs.bind(&n) {
                    return Ok(Some(v));
                }
                if let Some(k) = self.drawn_named(&n) {
                    return Ok(Some(self.drawn_value(k)));
                }
                if self.is_document(&n) {
                    return Ok(Some(obj(Obj::Document)));
                }
                return Ok(Some(self.range(&n)?));
            }
            _ => return Ok(None),
        }))
    }
    /// `[name]`: a drawn object of that name, else a range.
    fn bracket(&mut self, text: &str) -> Result<Value, RunError> {
        if let Some(k) = self.drawn_named(text) {
            return Ok(self.drawn_value(k));
        }
        // `[SALES.Best]`: a version of a range.
        if let Some((r, v)) = text.rsplit_once('.') {
            let ws = self.ws.borrow();
            if let Some(range) = ws.wb.versions.range(r.trim()) {
                return match range.version(v.trim(), None) {
                    Some(x) => Ok(obj(Obj::Version(range.name.clone(), x.name.clone()))),
                    None => Err(RunError::code(159)),
                };
            }
        }
        match self.range(text) {
            // `[Version Group A]`: a version group.
            Err(e) if self.ws.borrow().wb.versions.group(text, None).is_some() => {
                let _ = e;
                Ok(obj(Obj::VersionGroup(text.to_string())))
            }
            r => r,
        }
    }
    fn get(&mut self, o: &ProductRef, name: &str, args: &[Value]) -> Result<Value, RunError> {
        if let Some(d) = o.downcast::<DlgObj>() {
            return self.dialogs.get(d, name, args);
        }
        if let Some(m) = o.downcast::<crate::menus::MenuObj>() {
            return self.ws.borrow_mut().menus.get(m.0, name, args);
        }
        let Some(x) = o.downcast::<Obj>().cloned() else {
            return Err(no_member(&o.0.class_name(), name));
        };
        match x {
            Obj::Range(b, n) => self.range_get(b, n.as_deref(), name, args),
            Obj::Document => self.document_get(name, args),
            Obj::Application => self.application_get(name, args),
            Obj::Sheet(s) => self.sheet_get(s, name, args),
            Obj::Cells(b) => {
                let all = cells_of(b);
                match name.to_ascii_uppercase().as_str() {
                    "COUNT" => Ok(Value::Long(all.len() as i32)),
                    "" | "ITEM" => {
                        let k = int_of(arg(args, 0)?)?;
                        let at = usize::try_from(k)
                            .ok()
                            .and_then(|k| all.get(k))
                            .ok_or_else(|| RunError::new(13001, "Argument out of range"))?;
                        Ok(obj(Obj::Range(Block::new(*at, *at), None)))
                    }
                    _ => Err(no_member("Cells", name)),
                }
            }
            Obj::Drawn(key, kind) => self.drawn_get(key, kind, name, args),
            Obj::DrawnObjects => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(self.ws.borrow().wb.drawn.len() as i32)),
                "" | "ITEM" => self.drawn_item(arg(args, 0)?),
                "PARENT" => Ok(obj(Obj::Document)),
                _ => Err(no_member("DrawnObjects", name)),
            },
            Obj::Font(at) => self.font_get(at, name),
            Obj::Background(_) => Err(no_member("Background", name)),
            Obj::Doc(k) => self.other_doc(k, name, args),
            Obj::VersionGroup(g) => self.version_group_get(&g, name, args),
            Obj::GroupVersions(g) => self.group_versions_get(&g, name, args),
            Obj::Version(r, v) => self.version_get(&r, &v, name),
            Obj::Empty(c) => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(0)),
                "" | "ITEM" => Err(RunError::new(13001, "Argument out of range")),
                _ => Err(no_member(c, name)),
            },
            Obj::Windows => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(1)),
                "" | "ITEM" => match int_of(arg(args, 0)?)? {
                    0 => Ok(obj(Obj::Window)),
                    _ => Err(RunError::new(13001, "Argument out of range")),
                },
                "OPEN" | "ACTIVE" | "CURRENT" => Ok(obj(Obj::Window)),
                "PARENT" => Ok(obj(Obj::Application)),
                _ => Err(no_member("DocWindows", name)),
            },
            // The window's place on the screen: 1-2-3 9.8 gives it in
            // twips; Lotus 456 does not know its window's, so it says the
            // window fills a 640 x 480 screen.
            Obj::Window => match name.to_ascii_uppercase().as_str() {
                "DOCUMENT" | "PARENT" => Ok(obj(Obj::Document)),
                "LEFT" | "TOP" => Ok(Value::Long(0)),
                "WIDTH" => Ok(Value::Long(640 * 15)),
                "HEIGHT" => Ok(Value::Long(480 * 15)),
                "NAME" => Ok(Value::str("")),
                _ => Err(no_member("DocWindow", name)),
            },
            Obj::Sheets => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(self.sheet_count() as i32)),
                "" | "ITEM" => Ok(obj(Obj::Sheet(self.sheet_index(arg(args, 0)?)?))),
                "PARENT" => Ok(obj(Obj::Document)),
                "NAME" => Ok(Value::str("")),
                _ => Err(no_member("Sheets", name)),
            },
            Obj::Documents => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(1)),
                "" | "ITEM" => Ok(obj(Obj::Document)),
                "NAME" => Ok(Value::str("")),
                _ => Err(no_member("Documents", name)),
            },
            Obj::Ranges => match name.to_ascii_uppercase().as_str() {
                "COUNT" => Ok(Value::Long(self.ws.borrow().wb.names.len() as i32)),
                "" | "ITEM" => match arg(args, 0)? {
                    Value::Str(s) => self.range(s),
                    v => {
                        let k = int_of(v)?;
                        let ws = self.ws.borrow();
                        let n = ws
                            .wb
                            .names
                            .get(k as usize)
                            .ok_or_else(|| RunError::new(13001, "Argument out of range"))?;
                        Ok(obj(Obj::Range(
                            Block::new(n.start, n.end),
                            Some(n.name.clone()),
                        )))
                    }
                },
                "NAME" => Ok(Value::str("")),
                _ => Err(no_member("Ranges", name)),
            },
        }
    }
    fn set(
        &mut self,
        o: &ProductRef,
        name: &str,
        args: &[Value],
        value: Value,
    ) -> Result<(), RunError> {
        if let Some(d) = o.downcast::<DlgObj>() {
            return self.dialogs.set(d, name, value);
        }
        if let Some(m) = o.downcast::<crate::menus::MenuObj>() {
            return self.ws.borrow_mut().menus.set(m.0, name, &value);
        }
        let Some(x) = o.downcast::<Obj>().cloned() else {
            return Err(no_member(&o.0.class_name(), name));
        };
        match x {
            // `[A1] = 5`: a range's default member is Contents.
            Obj::Range(b, _) if name.is_empty() => self.range_set(b, "CONTENTS", value),
            Obj::Range(b, _) => self.range_set(b, name, value),
            Obj::Sheet(s)
                if name.eq_ignore_ascii_case("name") || name.eq_ignore_ascii_case("sheetname") =>
            {
                let t = text_of(&value)?;
                let mut ws = self.ws.borrow_mut();
                ws.wb.sheet_mut(s).name = Some(t);
                ws.changed = true;
                let _ = args;
                Ok(())
            }
            Obj::Application if name.eq_ignore_ascii_case("display4digityear") => {
                let on = match value {
                    Value::Bool(b) => b,
                    v => int_of(&v)? != 0,
                };
                lotus_calc::intl::update(|i| i.four_digit_years = on);
                Ok(())
            }
            Obj::Application if name.eq_ignore_ascii_case("useslidingyear") => {
                let on = match value {
                    Value::Bool(b) => b,
                    v => int_of(&v)? != 0,
                };
                lotus_calc::intl::update(|i| i.sliding_years = on);
                Ok(())
            }
            Obj::Application if name.eq_ignore_ascii_case("updatesheetdisplay") => {
                let on = match value {
                    Value::Bool(b) => b,
                    v => int_of(&v)? != 0,
                };
                self.ws.borrow_mut().no_display = !on;
                Ok(())
            }
            Obj::Drawn(key, kind) => self.drawn_set(key, kind, name, value),
            Obj::Version(r, v) => self.version_set(&r, &v, name, &value),
            Obj::VersionGroup(g) if name.eq_ignore_ascii_case("description") => {
                let by = now_stamp();
                let mut ws = self.ws.borrow_mut();
                let g = ws.wb.version_group_mut(&g).ok_or_else(|| {
                    RunError::new(3017, format!("Version group '{g}' does not exist."))
                })?;
                g.history.comment = Some(text_of(&value)?);
                g.history.touch(by.stamp());
                ws.changed = true;
                Ok(())
            }
            // 1-2-3 9.8 refuses a range's Background for a sheet's (probe
            // rh1: error 13).
            Obj::Sheet(_) if name.eq_ignore_ascii_case("background") => {
                Err(RunError::code(E_TYPE_MISMATCH))
            }
            other => Err(no_member(&other.class_name(), name)),
        }
    }
    fn set_from_variant(
        &mut self,
        o: &ProductRef,
        name: &str,
        args: &[Value],
        value: Value,
    ) -> Result<(), RunError> {
        // A Variant's number or truth value becomes text for Contents (a
        // typed one is error 13): `c.Contents = c.CellValue + 1` enters 1,
        // `c.Contents = True` the label 'True.
        let is_contents = matches!(o.downcast::<Obj>(), Some(Obj::Range(..)))
            && name.eq_ignore_ascii_case("contents");
        let value = match value {
            Value::Bool(b) if is_contents => Value::str(if b { "True" } else { "False" }),
            v @ (Value::Int(_)
            | Value::Long(_)
            | Value::Single(_)
            | Value::Double(_)
            | Value::Currency(_))
                if is_contents =>
            {
                Value::str(lotus_script::format_value(&v, "")?.trim())
            }
            v => v,
        };
        self.set(o, name, args, value)
    }
    fn items(&mut self, o: &ProductRef) -> Result<Vec<Value>, RunError> {
        if let Some(r) = o.downcast::<DlgObj>().and_then(|d| self.dialogs.items(d)) {
            return r;
        }
        match o.downcast::<Obj>() {
            Some(Obj::Sheets) => Ok((0..self.sheet_count() as u8)
                .map(|s| obj(Obj::Sheet(s)))
                .collect()),
            Some(Obj::Documents) => Ok(vec![obj(Obj::Document)]),
            Some(Obj::DrawnObjects) => Ok(self.drawn_items()),
            Some(Obj::Empty(_)) => Ok(Vec::new()),
            Some(Obj::Cells(b)) => Ok(cells_of(*b)
                .into_iter()
                .map(|a| obj(Obj::Range(Block::new(a, a), None)))
                .collect()),
            Some(Obj::Ranges) => {
                let ws = self.ws.borrow();
                Ok(ws
                    .wb
                    .names
                    .iter()
                    .map(|n| obj(Obj::Range(Block::new(n.start, n.end), Some(n.name.clone()))))
                    .collect())
            }
            _ => Err(RunError::code(205)),
        }
    }
    fn event_hooked(&mut self, source: &Value, event: &str) {
        self.dialogs.hook(source, event);
    }
    fn next_event(&mut self) -> Option<lotus_script::HostEvent> {
        self.dialogs.events.pop_front()
    }
    fn take_loads(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.loads)
    }
    fn take_modal(&mut self) -> Option<u64> {
        self.dialogs.modal.take().map(|d| d as u64)
    }
    fn modal_event(&mut self, token: u64) -> Option<lotus_script::HostEvent> {
        self.dialogs.modal_event(token as usize, &mut *self.ui)
    }
}

/// Run sub `name` of `source` (a script module's text) over `ws`.
pub fn run_sub<'h>(
    source: &str,
    name: &str,
    ws: Rc<RefCell<Workspace>>,
    ui: Box<dyn ScriptUi + 'h>,
) -> Result<(), lotus_script::ScriptError> {
    run_sub_with(source, name, Vec::new(), ws, ui)
}

/// As [`run_sub`], passing `args`.
pub fn run_sub_with<'h>(
    source: &str,
    name: &str,
    args: Vec<Value>,
    ws: Rc<RefCell<Workspace>>,
    ui: Box<dyn ScriptUi + 'h>,
) -> Result<(), lotus_script::ScriptError> {
    let module = lotus_script::compile(source)?;
    let modules = ws.borrow().wb.scripts.clone();
    let mut it = lotus_script::Interp::new(Box::new(Session123::new(ws, ui)));
    it.load(module)?;
    load_dialog_scripts(&mut it, &modules)?;
    it.call(name, args)?;
    Ok(())
}

/// The first cell (lowest address) of a chain of formulas
/// that refers back to itself.
fn circular(wb: &Workbook) -> Option<Address> {
    use std::collections::HashMap;
    fn refs(wb: &Workbook, e: &Expr, out: &mut Vec<Address>) {
        let mut block = |a: Address, b: Address| {
            // Large ranges: only the formula cells in them matter.
            for s in a.sheet.min(b.sheet)..=a.sheet.max(b.sheet) {
                let Some(sh) = wb.sheets.get(s as usize) else {
                    continue;
                };
                let (r0, r1) = (a.row.min(b.row), a.row.max(b.row));
                let (c0, c1) = (a.col.min(b.col), a.col.max(b.col));
                for (&(r, c), cell) in sh.cells.range((r0, 0)..=(r1, u8::MAX)) {
                    if c >= c0 && c <= c1 && matches!(cell, Cell::Formula { .. }) {
                        out.push(Address::new(s, c, r));
                    }
                }
            }
        };
        match e {
            Expr::Cell(c) => block(c.addr, c.addr),
            Expr::Range(a, b) => block(a.addr, b.addr),
            Expr::Name { name, .. } => {
                if let Some(n) = wb.name(name) {
                    block(n.start, n.end)
                }
            }
            Expr::Unary(_, x) | Expr::Paren(x) => refs(wb, x, out),
            Expr::Binary(_, x, y) => {
                refs(wb, x, out);
                refs(wb, y, out);
            }
            Expr::Function { args, .. } => args.iter().for_each(|x| refs(wb, x, out)),
            _ => {}
        }
    }
    // 0 unseen, 1 on the path, 2 done.
    let mut state: HashMap<Address, u8> = HashMap::new();
    let mut found: Option<Address> = None;
    let formulas: Vec<Address> = wb
        .sheets
        .iter()
        .enumerate()
        .flat_map(|(s, sh)| {
            sh.cells
                .iter()
                .filter(|(_, c)| matches!(c, Cell::Formula { .. }))
                .map(move |(&(r, c), _)| Address::new(s as u8, c, r))
        })
        .collect();
    for &start in &formulas {
        if state.get(&start).copied().unwrap_or(0) != 0 {
            continue;
        }
        // Depth-first, without recursion: (cell, its references, next).
        let mut stack: Vec<(Address, Vec<Address>, usize)> = Vec::new();
        let deps = |a: Address| -> Vec<Address> {
            let mut v = Vec::new();
            if let Some(Cell::Formula { expr: Ok(e), .. }) = wb.get(a) {
                refs(wb, e, &mut v);
            }
            v
        };
        state.insert(start, 1);
        stack.push((start, deps(start), 0));
        while let Some((a, ds, k)) = stack.last_mut() {
            if *k == ds.len() {
                state.insert(*a, 2);
                stack.pop();
                continue;
            }
            let d = ds[*k];
            *k += 1;
            match state.get(&d).copied().unwrap_or(0) {
                1 => {
                    // Back to a cell on the path: the cycle is from d on.
                    let at = stack.iter().position(|(x, _, _)| *x == d).unwrap_or(0);
                    let first = stack[at..].iter().map(|(x, _, _)| *x).min();
                    found = match (found, first) {
                        (Some(f), Some(g)) => Some(f.min(g)),
                        (f, g) => f.or(g),
                    };
                }
                0 => {
                    state.insert(d, 1);
                    let dd = deps(d);
                    stack.push((d, dd, 0));
                }
                _ => {}
            }
        }
    }
    found
}

/// The 1-2-3 enumeration value `$name`, as its name (1-2-3 prints
/// `CStr($block)` as `$Block`).
fn enumeration(name: &str) -> Option<String> {
    const NAMES: &[&str] = &[
        "Block",
        "Continue",
        "Menu",
        "Item",
        "Separator",
        "FileMenu",
        "EditMenu",
        "ViewMenu",
        "CreateMenu",
        "WindowMenu",
        "HelpMenu",
        "MDY",
        "DMY",
        "YMD",
        "TwelveHour",
        "TwentyFourHour",
    ];
    NAMES
        .iter()
        .find(|n| n.eq_ignore_ascii_case(name))
        .map(|n| format!("${n}"))
}

/// Raise the document's `event` (Opened...) in a session of its own
/// (see [`crate::session::ScriptSession`]): with the global script and
/// dialog boxes loaded, the document's script loaded apart and its
/// BindEvents run with the file's name, the event is raised with the
/// Document as Source. Nothing happens when the file has no handler.
pub fn document_event<'h>(
    event: &str,
    ws: Rc<RefCell<Workspace>>,
    ui: Box<dyn ScriptUi + 'h>,
) -> Result<(), lotus_script::ScriptError> {
    let mut s = crate::session::ScriptSession::open(ws, ui)?;
    s.document_event(event, Vec::new())?;
    Ok(())
}

/// Click button `k` (its place in `wb.drawn`) in a session of its own
/// (see [`crate::session::ScriptSession::click_button`]).
pub fn click_button<'h>(
    k: usize,
    ws: Rc<RefCell<Workspace>>,
    ui: Box<dyn ScriptUi + 'h>,
) -> Result<(), lotus_script::ScriptError> {
    crate::session::ScriptSession::open(ws, ui)?.click_button(k)
}

/// Load the scripts of the workbook's dialog boxes (`modules`: the
/// workbook's script modules): each dialog's globals, its own script and
/// its controls', each module apart, and run each one's BindEvents with
/// the object's name (`Dlg` or `Dlg.Control`) to attach its events.
pub fn load_dialog_scripts(
    it: &mut lotus_script::Interp<'_>,
    modules: &[lotus_file::scripts::ScriptModule],
) -> Result<(), lotus_script::ScriptError> {
    use lotus_file::scripts::ScriptOwner;
    // Each dialog's globals first: the others use them.
    let mut order: Vec<&lotus_file::scripts::ScriptModule> = modules
        .iter()
        .filter(|m| matches!(&m.owner, ScriptOwner::Dialog { control: Some(c), .. } if c.starts_with('(')))
        .collect();
    order.extend(modules.iter().filter(|m| {
        matches!(&m.owner, ScriptOwner::Dialog { control, .. } if !control.as_deref().is_some_and(|c| c.starts_with('(')))
    }));
    // A dialog's globals module: its other scripts see its names.
    let mut parents: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for m in order {
        let ScriptOwner::Dialog { dialog, control } = &m.owner else {
            continue;
        };
        let module = lotus_script::compile(&m.source)?;
        let is_globals = control.as_deref().is_some_and(|c| c.starts_with('('));
        let parent = if is_globals {
            None
        } else {
            parents.get(&dialog.to_ascii_uppercase()).copied()
        };
        let k = it.load_private(module, parent)?;
        if is_globals {
            parents.insert(dialog.to_ascii_uppercase(), k);
            continue;
        }
        let object = match control {
            Some(c) => format!("{dialog}.{c}"),
            None => dialog.clone(),
        };
        if it.module_has_proc(k, "BindEvents") {
            it.call_in(k, "BindEvents", vec![Value::str(object.as_str())])?;
        }
    }
    Ok(())
}

/// The workbook's global script, if it has a sub or function `name`.
pub fn global_sub<'w>(wb: &'w Workbook, name: &str) -> Option<&'w str> {
    let m = wb
        .scripts
        .iter()
        .find(|m| m.owner == lotus_file::scripts::ScriptOwner::Globals)?;
    let module = lotus_script::compile(&m.source).ok()?;
    module
        .procs
        .iter()
        .any(|p| p.name.text.eq_ignore_ascii_case(name))
        .then_some(m.source.as_str())
}
