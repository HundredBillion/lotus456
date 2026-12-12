//! Running a macro on its own thread, so the window keeps drawing and can
//! answer the macro's questions ({GET-LABEL}, {GET}, {?}, {MENUBRANCH},
//! {ALERT}): the macro thread sends a [`Request`] and waits; the window
//! shows a dialog and sends back an [`Answer`].

use lotus_file::{Address, Block, Workbook};
use lotus_macro::{Host, MenuItem};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// What the macro asks the window.
#[derive(Debug, Clone)]
pub enum Request {
    /// Text or a number: the prompt and the default answer.
    Prompt {
        prompt: String,
        default: String,
    },
    /// One keystroke ({GET}).
    Key,
    /// Typing until ENTER ({?}).
    Pause,
    Menu(Vec<MenuItem>),
    Alert(String),
    /// A script's MessageBox: its text, title and buttons (see
    /// lotus_macro::message_buttons).
    Message {
        text: String,
        title: String,
        buttons: i32,
    },
    /// A script's dialog box, as it is now.
    Dialog(Box<lotus_macro::dialogs::DialogState>),
    /// A script's Open or Save file dialog.
    Files(lotus_macro::script::FileQuestion),
}

#[derive(Debug, Clone)]
pub enum Answer {
    /// Text typed (None = Cancel); for Key, the key in macro notation.
    Text(Option<String>),
    /// A menu item (None = ESC).
    Choice(Option<usize>),
    /// Alert: OK (true) or Cancel.
    Ok(bool),
    /// MessageBox: the code of the button pressed.
    Button(i32),
    /// What the user did in a script's dialog box.
    Dialog(lotus_macro::dialogs::DialogAction),
    /// The files chosen (None = Cancel).
    Files(Option<Vec<PathBuf>>),
}

/// Messages from the macro thread.
pub enum Event {
    /// The workbook as the macro has left it, before a question.
    Show(Box<Workbook>, Address),
    Ask(Request),
    Beep,
    /// The macro ended: the workbook, the pointer, the keyboard state
    /// (the file name it last saved or retrieved, the print settings),
    /// and the message for the status line.
    Done {
        wb: Box<Workbook>,
        pointer: Address,
        keyboard: Box<lotus_macro::Keyboard>,
        /// The menu bar as a script left it (None from a macro).
        menus: Option<Box<lotus_macro::menus::Menus>>,
        /// What else a script left (None from a macro).
        script: Option<Box<ScriptEnd>>,
        message: String,
    },
}

/// A macro running on its thread.
pub struct Running {
    pub name: String,
    events: Receiver<Event>,
    answers: Sender<Answer>,
    /// The question waiting for an answer.
    pub asking: Option<Request>,
    /// Set to stop the macro (Ctrl+Break).
    interrupt: Arc<AtomicBool>,
}

struct ThreadHost {
    dir: PathBuf,
    events: Sender<Event>,
    answers: Receiver<Answer>,
}

impl ThreadHost {
    fn path(&self, name: &str) -> PathBuf {
        lotus_macro::macro_path(&self.dir, name)
    }

    fn ask(&mut self, r: Request) -> Option<Answer> {
        self.events.send(Event::Ask(r)).ok()?;
        // The window closing ends the wait (as Cancel).
        self.answers.recv().ok()
    }
}

impl Host for ThreadHost {
    fn show(&mut self, wb: &Workbook, pointer: Address) {
        let _ = self.events.send(Event::Show(Box::new(wb.clone()), pointer));
    }
    fn prompt(&mut self, prompt: &str, default: &str) -> Option<String> {
        match self.ask(Request::Prompt {
            prompt: prompt.into(),
            default: default.into(),
        }) {
            Some(Answer::Text(t)) => t,
            _ => None,
        }
    }
    fn key(&mut self) -> Option<String> {
        match self.ask(Request::Key) {
            Some(Answer::Text(t)) => t,
            _ => None,
        }
    }
    fn pause(&mut self) -> String {
        match self.ask(Request::Pause) {
            Some(Answer::Text(t)) => t.unwrap_or_default(),
            _ => String::new(),
        }
    }
    fn menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        match self.ask(Request::Menu(items.to_vec())) {
            Some(Answer::Choice(c)) => c,
            _ => None,
        }
    }
    fn alert(&mut self, message: &str) -> bool {
        matches!(
            self.ask(Request::Alert(message.into())),
            Some(Answer::Ok(true))
        )
    }
    fn message_box(&mut self, message: &str, buttons: i32, title: &str) -> i32 {
        let ask = Request::Message {
            text: message.into(),
            title: title.into(),
            buttons,
        };
        match self.ask(ask) {
            Some(Answer::Button(b)) => b,
            _ => lotus_macro::message_escape(buttons).unwrap_or(2),
        }
    }
    fn dialog(
        &mut self,
        d: &lotus_macro::dialogs::DialogState,
    ) -> lotus_macro::dialogs::DialogAction {
        match self.ask(Request::Dialog(Box::new(d.clone()))) {
            Some(Answer::Dialog(a)) => a,
            _ => lotus_macro::dialogs::DialogAction::Close,
        }
    }
    fn choose_files(&mut self, ask: &lotus_macro::script::FileQuestion) -> Option<Vec<PathBuf>> {
        match self.ask(Request::Files(ask.clone())) {
            Some(Answer::Files(f)) => f,
            _ => None,
        }
    }
    /// A script's file: in the workbook's folder, by its name (as for
    /// macros' files and on the command line).
    fn script_path(&mut self, path: &str) -> Option<PathBuf> {
        let name = path.rsplit(['\\', '/']).next()?.trim();
        (!name.is_empty()).then(|| self.dir.join(name))
    }
    fn beep(&mut self, _tone: i64) {
        let _ = self.events.send(Event::Beep);
    }
    fn print(&mut self, pdf: &[u8], pages: usize) -> Result<(), String> {
        crate::print_ui::send_to_printer(pdf, pages).map(|_| ())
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

/// What a script leaves besides the workbook.
pub struct ScriptEnd {
    /// The selection: the range, and others added to it.
    pub selection: Option<Block>,
    pub also_selected: Vec<Block>,
    /// Document.StartPoll's timers: poll number to milliseconds.
    pub polls: std::collections::BTreeMap<i64, f64>,
    /// Saved by the script: Some(changed since).
    pub saved: Option<bool>,
    /// The script closed the file (Document.Close): Some(save), None to
    /// ask whether to save.
    pub closed: Option<Option<bool>>,
    /// What the close events decided ([`ScriptJob::Close`] only).
    pub close: Option<lotus_macro::session::CloseOutcome>,
}

/// What a script run does.
pub enum ScriptJob {
    /// Run this sub of the global script.
    Sub(String),
    /// Click the button at this place in `wb.drawn`.
    Button(usize),
    /// Raise this event of the document (Opened).
    Event(String),
    /// The file is closing: raise its PreClose (and PostClose) events.
    Close,
    /// Another file is replacing it (Classic File Retrieve): raise its
    /// PreClose only; [`ScriptEnd::close`] is Stay when it blocked.
    PreClose,
}

/// One run, as sent to a file's script thread.
struct ScriptRun {
    label: String,
    job: ScriptJob,
    ws: lotus_macro::script::Workspace,
    dir: PathBuf,
    kb: lotus_macro::Keyboard,
    events: Sender<Event>,
    answers: Receiver<Answer>,
    interrupt: Arc<AtomicBool>,
}

/// An open file's scripts, on a thread of their own for as long as the
/// file is open: its global, dialog and document scripts are loaded at
/// its first run and stay loaded, so their variables keep their values
/// from one run to the next, as in 1-2-3 (scripts.123's Opened sets a
/// variable its PreClose reads). Dropping it ends the thread.
pub struct ScriptThread {
    runs: Sender<ScriptRun>,
    /// The scripts it was started for: another file's need a new one.
    pub scripts: Vec<lotus_file::scripts::ScriptModule>,
}

impl ScriptThread {
    pub fn new(scripts: Vec<lotus_file::scripts::ScriptModule>) -> Self {
        let (tx, rx) = channel::<ScriptRun>();
        std::thread::spawn(move || {
            let mut session = None;
            while let Ok(run) = rx.recv() {
                script_run(&mut session, run);
            }
        });
        ScriptThread { runs: tx, scripts }
    }
}

/// Do `run` in the file's script session, loading the scripts first if
/// they are not yet, and send the workbook back with Event::Done.
fn script_run(session: &mut Option<lotus_macro::session::ScriptSession<'static>>, run: ScriptRun) {
    use lotus_macro::session::ScriptSession;
    use std::cell::RefCell;
    use std::rc::Rc;
    let ScriptRun {
        label,
        job,
        ws,
        dir,
        kb,
        events,
        answers,
        interrupt,
    } = run;
    let job_kind = match job {
        ScriptJob::Close | ScriptJob::PreClose => JobKind::Close,
        _ => JobKind::Other,
    };
    let host = ThreadHost {
        dir,
        events: events.clone(),
        answers,
    };
    let ui = Box::new(lotus_macro::MacroUi {
        host: Box::new(host),
        interrupt: Some(interrupt),
    });
    let shared = match session {
        Some(s) => s.workspace().clone(),
        None => Rc::new(RefCell::new(lotus_macro::script::Workspace::default())),
    };
    *shared.borrow_mut() = ws;
    let r = (|| {
        let s = match session {
            Some(s) => {
                s.set_ui(ui);
                s
            }
            None => session.insert(ScriptSession::open(shared.clone(), ui)?),
        };
        match job {
            ScriptJob::Sub(sub) => s.run_sub(&sub, Vec::new()).map(|_| None),
            ScriptJob::Button(k) => s.click_button(k).map(|_| None),
            ScriptJob::Event(e) => s.document_event(&e, Vec::new()).map(|_| None),
            ScriptJob::Close => s.close().map(Some),
            ScriptJob::PreClose => s.pre_close().map(|blocked| {
                use lotus_macro::session::CloseOutcome;
                Some(if blocked {
                    CloseOutcome::Stay
                } else {
                    CloseOutcome::Close(None)
                })
            }),
        }
    })();
    let closing = matches!(job_kind, JobKind::Close);
    let (r, close) = match r {
        Ok(c) => (Ok(()), c),
        // A close event's error does not keep the file open.
        Err(e) if closing => (
            Err(e),
            Some(lotus_macro::session::CloseOutcome::Close(None)),
        ),
        Err(e) => (Err(e), None),
    };
    let message = match r {
        Ok(()) => format!("Script {label} ended."),
        Err(e) => format!("Script {label} stopped: {e}."),
    };
    let mut ws = std::mem::take(&mut *shared.borrow_mut());
    // A close the close events made is in `close`.
    let closed = if closing { None } else { ws.close.take() };
    let _ = events.send(Event::Done {
        wb: Box::new(ws.wb),
        pointer: ws.pointer,
        keyboard: Box::new(kb),
        menus: Some(Box::new(ws.menus)),
        script: Some(Box::new(ScriptEnd {
            selection: ws.selection,
            also_selected: ws.also_selected,
            polls: ws.polls,
            saved: ws.saved.then_some(ws.changed),
            closed,
            close,
        })),
        message,
    });
}

enum JobKind {
    Close,
    Other,
}

impl Running {
    /// Run `job` (`label` names it in messages) on `ws` (a copy of the
    /// workbook, the pointer, the file's name and the menu bar) in the
    /// file's script session on `thread`. Err when the thread has gone
    /// (a script panicked): start a new one.
    pub fn start_script(
        thread: &ScriptThread,
        label: &str,
        job: ScriptJob,
        ws: lotus_macro::script::Workspace,
        dir: PathBuf,
        kb: lotus_macro::Keyboard,
    ) -> Result<Self, Box<(ScriptJob, lotus_macro::script::Workspace)>> {
        let (ev_tx, ev_rx) = channel();
        let (ans_tx, ans_rx) = channel();
        let interrupt = Arc::new(AtomicBool::new(false));
        let run = ScriptRun {
            label: label.to_string(),
            job,
            ws,
            dir,
            kb,
            events: ev_tx,
            answers: ans_rx,
            interrupt: interrupt.clone(),
        };
        if let Err(e) = thread.runs.send(run) {
            return Err(Box::new((e.0.job, e.0.ws)));
        }
        Ok(Running {
            name: label.to_string(),
            events: ev_rx,
            answers: ans_tx,
            asking: None,
            interrupt,
        })
    }

    /// Start the macro at `start` on a copy of `wb`, carrying on from `kb`.
    pub fn start(
        name: &str,
        mut wb: Workbook,
        pointer: Address,
        start: Address,
        dir: PathBuf,
        kb: lotus_macro::Keyboard,
    ) -> Self {
        let (ev_tx, ev_rx) = channel();
        let (ans_tx, ans_rx) = channel();
        let label = name.to_string();
        let interrupt = Arc::new(AtomicBool::new(false));
        let flag = interrupt.clone();
        std::thread::spawn(move || {
            let mut host = ThreadHost {
                dir,
                events: ev_tx.clone(),
                answers: ans_rx,
            };
            let (pointer, keyboard, message) = {
                let mut r = lotus_macro::Runner::resume(&mut wb, &mut host, pointer, kb);
                // The user can stop it, so no step limit is needed.
                r.step_limit = usize::MAX;
                r.interrupt = Some(flag);
                let result = r.run(start);
                let message = match result {
                    Ok(o) => format!("Macro {label} ended ({} steps).", o.steps),
                    Err(e) => format!("Macro {label} stopped: {e}."),
                };
                (r.pointer, r.keyboard(), message)
            };
            let _ = ev_tx.send(Event::Done {
                wb: Box::new(wb),
                pointer,
                keyboard: Box::new(keyboard),
                menus: None,
                script: None,
                message,
            });
        });
        Running {
            name: name.to_string(),
            events: ev_rx,
            answers: ans_tx,
            asking: None,
            interrupt,
        }
    }

    /// The events waiting, without blocking.
    pub fn events(&mut self) -> Vec<Event> {
        let mut v = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            if let Event::Ask(r) = &e {
                self.asking = Some(r.clone());
            }
            v.push(e);
        }
        v
    }

    /// Stop the macro, as CTRL+BREAK does: a question it is waiting on is
    /// cancelled, and it stops before its next step.
    pub fn stop(&mut self) {
        self.interrupt.store(true, Ordering::Relaxed);
        let cancel = match &self.asking {
            Some(Request::Menu(_)) => Some(Answer::Choice(None)),
            Some(Request::Alert(_)) => Some(Answer::Ok(false)),
            Some(Request::Message { buttons, .. }) => Some(Answer::Button(
                lotus_macro::message_escape(*buttons).unwrap_or(2),
            )),
            Some(Request::Dialog(_)) => {
                Some(Answer::Dialog(lotus_macro::dialogs::DialogAction::Close))
            }
            Some(_) => Some(Answer::Text(None)),
            None => None,
        };
        if let Some(a) = cancel {
            self.answer(a);
        }
    }

    pub fn answer(&mut self, a: Answer) {
        self.asking = None;
        let _ = self.answers.send(a);
    }
}
