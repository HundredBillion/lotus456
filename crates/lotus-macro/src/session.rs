//! A file's scripts while the file is open, as 1-2-3 keeps them: the
//! global script, the dialog boxes' scripts and the document's script are
//! loaded once, and every sub run, button clicked and event raised after
//! runs in that same session. Module variables keep their values from one
//! run to the next: scripts.123's Opened sets `IsMenuSet`, which its
//! PreClose reads when the file closes.
//!
//! A program that runs a file's scripts at different times (the app,
//! between the user's edits) gives the session the workbook as it is now
//! ([`ScriptSession::workspace`]) and the screen for this run
//! ([`ScriptSession::set_ui`]) each time.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lotus_file::scripts::ScriptOwner;
use lotus_script::{Interp, RunError, ScriptError, Value};

use crate::dialogs::{DialogAction, DialogState};
use crate::script::{load_dialog_scripts, obj, FileQuestion, Obj, ScriptUi, Session123, Workspace};

/// The session's screen, which can be changed between runs.
struct SharedUi<'h>(Rc<RefCell<Box<dyn ScriptUi + 'h>>>);

impl ScriptUi for SharedUi<'_> {
    fn print(&mut self, line: &str) {
        self.0.borrow_mut().print(line)
    }
    fn msg_box(&mut self, message: &str, buttons: i32, title: &str) -> i32 {
        self.0.borrow_mut().msg_box(message, buttons, title)
    }
    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Option<String> {
        self.0.borrow_mut().input_box(prompt, title, default)
    }
    fn should_stop(&mut self) -> bool {
        self.0.borrow_mut().should_stop()
    }
    fn map_path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        self.0.borrow_mut().map_path(path)
    }
    fn dialog_action(&mut self, d: &DialogState) -> DialogAction {
        self.0.borrow_mut().dialog_action(d)
    }
    fn choose_files(&mut self, ask: &FileQuestion) -> Option<Vec<std::path::PathBuf>> {
        self.0.borrow_mut().choose_files(ask)
    }
}

/// What closing a file comes to after its close events
/// ([`ScriptSession::close`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// Close it: with Some(save) a script said whether to save the
    /// changes (Document.Close's argument); with None ask as usual.
    Close(Option<bool>),
    /// A script blocked the close and left the file open.
    Stay,
}

/// An open file's scripts (see the module notes).
pub struct ScriptSession<'h> {
    it: Interp<'h>,
    ws: Rc<RefCell<Workspace>>,
    ui: Rc<RefCell<Box<dyn ScriptUi + 'h>>>,
    /// Drawn objects whose scripts are loaded (shared with the host).
    loaded: Rc<RefCell<HashSet<u32>>>,
    /// The modules of buttons loaded by a click, by key.
    buttons: HashMap<u32, usize>,
}

impl<'h> ScriptSession<'h> {
    /// Load the scripts of the workbook in `ws`, as 1-2-3 does when a file
    /// opens: the global script, the dialog boxes' scripts, and the
    /// document's script apart, its BindEvents run with the file's name.
    /// No event is raised (see [`ScriptSession::document_event`]).
    pub fn open(
        ws: Rc<RefCell<Workspace>>,
        ui: Box<dyn ScriptUi + 'h>,
    ) -> Result<Self, ScriptError> {
        let (modules, name) = {
            let w = ws.borrow();
            (
                w.wb.scripts.clone(),
                w.file_name.clone().unwrap_or_default(),
            )
        };
        let ui = Rc::new(RefCell::new(ui));
        let loaded: Rc<RefCell<HashSet<u32>>> = Rc::default();
        let mut host = Session123::new(ws.clone(), Box::new(SharedUi(ui.clone())));
        host.loaded = loaded.clone();
        let mut it = Interp::new(Box::new(host));
        if let Some(g) = modules.iter().find(|m| m.owner == ScriptOwner::Globals) {
            it.load(lotus_script::compile(&g.source)?)?;
        }
        load_dialog_scripts(&mut it, &modules)?;
        if let Some(d) = modules.iter().find(|m| m.owner == ScriptOwner::Document) {
            let m = it.load_private(lotus_script::compile(&d.source)?, None)?;
            if it.module_has_proc(m, "BindEvents") {
                it.call_in(m, "BindEvents", vec![Value::str(name.as_str())])?;
            }
        }
        Ok(ScriptSession {
            it,
            ws,
            ui,
            loaded,
            buttons: HashMap::new(),
        })
    }

    /// The workbook, pointer and the rest the scripts work on: replace
    /// its contents with the workbook as it is now before a run, and take
    /// them after.
    pub fn workspace(&self) -> &Rc<RefCell<Workspace>> {
        &self.ws
    }

    /// The screen for the runs from now on.
    pub fn set_ui(&mut self, ui: Box<dyn ScriptUi + 'h>) {
        *self.ui.borrow_mut() = ui;
    }

    /// Run sub `name` of the global script with `args`.
    pub fn run_sub(&mut self, name: &str, args: Vec<Value>) -> Result<(), ScriptError> {
        self.it.call(name, args)?;
        Ok(())
    }

    /// The value of a variable of the global script (for tests).
    pub fn global(&self, name: &str) -> Option<Value> {
        self.it.global(name)
    }

    /// How many handlers are attached to `event` of drawn object `k` (its
    /// place in `wb.drawn`).
    pub fn handlers(&self, k: usize, event: &str) -> usize {
        let Some(key) = self.ws.borrow().wb.drawn.get(k).map(|d| d.key) else {
            return 0;
        };
        self.it
            .events
            .iter()
            .filter(|h| h.event.eq_ignore_ascii_case(event))
            .filter(|h| match &h.source {
                Value::Product(p) => {
                    matches!(p.downcast::<Obj>(), Some(Obj::Drawn(x, _)) if *x == key)
                }
                _ => false,
            })
            .count()
    }

    /// Raise the document's `event` with the Document as Source, then
    /// `args`. Gives what its handler returned (PreClose's `$Block` or
    /// `$Continue`), None when the file has no handler for it.
    pub fn document_event(
        &mut self,
        event: &str,
        args: Vec<Value>,
    ) -> Result<Option<Value>, ScriptError> {
        let doc = obj(Obj::Document);
        if !self.it.hooked(&doc, event) {
            return Ok(None);
        }
        let mut all = vec![doc.clone()];
        all.extend(args);
        let v = self.it.fire_value(&doc, event, all)?;
        self.it.pump()?;
        Ok(v)
    }

    /// The file is about to close: raise its PreClose event. If that
    /// gives `$Block` the close is blocked and PostClose raised (with
    /// `$Block`), as in 1-2-3; the file then closes only if PostClose
    /// closes it itself (Document.Close), as scripts.123's does after
    /// taking its menu off the menu bar. Without a PreClose handler, or
    /// with `$Continue`, the file closes.
    pub fn close(&mut self) -> Result<CloseOutcome, ScriptError> {
        let v = self.document_event("PreClose", vec![Value::Bool(false)])?;
        let blocked = matches!(&v, Some(Value::Str(s)) if s.eq_ignore_ascii_case("$Block"));
        if !blocked {
            return Ok(CloseOutcome::Close(None));
        }
        self.ws.borrow_mut().close = None;
        self.document_event("PostClose", vec![Value::str("$Block")])?;
        Ok(match self.ws.borrow_mut().close.take() {
            Some(save) => CloseOutcome::Close(save),
            None => CloseOutcome::Stay,
        })
    }

    /// Another file is about to replace this one (Classic File Retrieve):
    /// raise PreClose only. True when it blocked (`$Block`): 1-2-3 9.8
    /// then leaves the file open and drops the retrieve without raising
    /// PostClose (probes/close/fr.sh: scripts.123's Script menu stays).
    pub fn pre_close(&mut self) -> Result<bool, ScriptError> {
        let v = self.document_event("PreClose", vec![Value::Bool(false)])?;
        Ok(matches!(&v, Some(Value::Str(s)) if s.eq_ignore_ascii_case("$Block")))
    }

    /// Click button `k` (its place in `wb.drawn`), as 1-2-3 does: its own
    /// script is loaded apart the first time (its BindEvents run with the
    /// button), and its Click event raised. A button script that attaches
    /// no Click event but has a Click sub has that sub called.
    pub fn click_button(&mut self, k: usize) -> Result<(), ScriptError> {
        let (button, source) = {
            let w = self.ws.borrow();
            let button =
                w.wb.drawn
                    .get(k)
                    .cloned()
                    .ok_or_else(|| RunError::new(13001, "No such button"))?;
            let source =
                w.wb.scripts
                    .iter()
                    .find(|m| m.owner == ScriptOwner::Object(button.index))
                    .map(|m| m.source.clone());
            (button, source)
        };
        let Some(source) = source else {
            return Ok(());
        };
        if self.loaded.borrow_mut().insert(button.key) {
            let m = self
                .it
                .load_private(lotus_script::compile(&source)?, None)?;
            if self.it.module_has_proc(m, "BindEvents") {
                let name = crate::drawn::key_name(button.key);
                self.it
                    .call_in(m, "BindEvents", vec![Value::str(name.as_str())])?;
            }
            self.buttons.insert(button.key, m);
        }
        let me = obj(Obj::Drawn(button.key, button.kind));
        if self.it.hooked(&me, "Click") {
            self.it.fire(&me, "Click", vec![me.clone()])?;
            self.it.pump()?;
        } else if let Some(&m) = self.buttons.get(&button.key) {
            if self.it.module_has_proc(m, "Click") {
                self.it.call_in(m, "Click", vec![me])?;
            }
        }
        Ok(())
    }
}
