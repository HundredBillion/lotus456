//! A file's scripts in one lasting session (lotus_macro::session): module
//! variables keep their values between runs, and a button's script is
//! loaded once however often it is clicked.

use std::cell::RefCell;
use std::rc::Rc;

use lotus_file::scripts::{ScriptModule, ScriptOwner};
use lotus_file::{Address, Workbook};
use lotus_macro::script::{QuietUi, Workspace};
use lotus_macro::session::ScriptSession;
use lotus_script::Value;

fn workspace(wb: Workbook) -> Rc<RefCell<Workspace>> {
    Rc::new(RefCell::new(Workspace {
        wb,
        file_name: Some("scripts.123".into()),
        ..Default::default()
    }))
}

#[test]
fn global_variables_last_between_runs() {
    let mut wb = Workbook::default();
    wb.scripts.push(ScriptModule {
        owner: ScriptOwner::Globals,
        events: Vec::new(),
        source:
            "Dim Count As Integer\nSub Bump\n Count = Count + 1\n [A1].Contents = CStr(Count)\nEnd Sub"
                .into(),
    });
    let ws = workspace(wb);
    let mut s = ScriptSession::open(ws.clone(), Box::new(QuietUi::default())).unwrap();
    s.run_sub("Bump", Vec::new()).unwrap();
    // The program changes the workbook between runs: the session works
    // on the new one, with its variables as they were.
    let mut next = std::mem::take(&mut *ws.borrow_mut());
    next.wb.sheets[0].cells.clear();
    *s.workspace().borrow_mut() = next;
    s.set_ui(Box::new(QuietUi::default()));
    s.run_sub("Bump", Vec::new()).unwrap();
    assert!(matches!(s.global("Count"), Some(Value::Int(2))));
    let w = ws.borrow();
    let a1 = w.wb.sheets[0].cells.get(&(0, 0));
    assert!(
        matches!(a1, Some(lotus_file::Cell::Number(n)) if *n == 2.0),
        "{a1:?}"
    );
}

mod common;

/// scripts.123's document script: Opened sets its `IsMenuSet`, and its
/// PreClose, raised later in the same session, blocks the close because
/// of it (`$Block`). Without Opened it lets the file close (`$Continue`).
#[test]
fn document_script_remembers_opened() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let ws = workspace(wb.clone());
    let mut fresh = ScriptSession::open(ws, Box::new(QuietUi::default())).unwrap();
    let v = fresh
        .document_event("PreClose", vec![Value::Bool(false)])
        .unwrap();
    assert_eq!(v, Some(Value::str("$Continue")));

    let ws = workspace(wb);
    let mut s = ScriptSession::open(ws.clone(), Box::new(QuietUi::default())).unwrap();
    s.document_event("Opened", Vec::new()).unwrap();
    assert_eq!(ws.borrow().menus.added().len(), 1, "the Script menu");
    let v = s
        .document_event("PreClose", vec![Value::Bool(false)])
        .unwrap();
    assert_eq!(v, Some(Value::str("$Block")));
}

/// Clicking a button twice in one session runs its Click once each time
/// (its BindEvents, which attaches Click, runs only the first time).
#[test]
fn a_button_clicked_twice_runs_once_each_time() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        return;
    };
    // The Information button on the first sheet goes to the Information
    // sheet; a second click from elsewhere goes there again.
    let k = wb
        .drawn
        .iter()
        .position(|d| d.name == "GotoInfoBtn")
        .unwrap();
    let ws = workspace(wb);
    let mut s = ScriptSession::open(ws.clone(), Box::new(QuietUi::default())).unwrap();
    s.click_button(k).unwrap();
    let there = ws.borrow().pointer;
    assert_eq!(there.sheet, 1);
    ws.borrow_mut().pointer = Address::new(0, 3, 3);
    s.click_button(k).unwrap();
    assert_eq!(ws.borrow().pointer, there);
    assert_eq!(s.handlers(k, "Click"), 1, "Click attached once");
}

/// Answers every message box with `0` and counts them.
struct Answers(i32, Rc<RefCell<usize>>);

impl lotus_macro::script::ScriptUi for Answers {
    fn msg_box(&mut self, _message: &str, _buttons: i32, _title: &str) -> i32 {
        *self.1.borrow_mut() += 1;
        self.0
    }
}

/// scripts.123 closing after its Opened: PreClose blocks the close (its
/// menu is still up), PostClose takes the Script menu off the menu bar
/// and closes the file itself, first asking whether to save if it has
/// changed: Yes saves, No does not, Cancel keeps the file open (with the
/// menu). Closing it again then goes through.
#[test]
fn close_events_run_as_in_scripts_123() {
    use lotus_macro::session::CloseOutcome;
    let Some((_, wb)) = common::sample("scripts.123") else {
        return;
    };
    let opened = |answer: i32, changed: bool| {
        let ws = workspace(wb.clone());
        let asked = Rc::new(RefCell::new(0));
        let mut s =
            ScriptSession::open(ws.clone(), Box::new(Answers(answer, asked.clone()))).unwrap();
        s.document_event("Opened", Vec::new()).unwrap();
        ws.borrow_mut().changed = changed;
        (s, ws, asked)
    };
    // Unchanged: closes without saving, without asking; the menu is gone.
    let (mut s, ws, asked) = opened(1, false);
    assert_eq!(s.close().unwrap(), CloseOutcome::Close(Some(false)));
    assert_eq!(*asked.borrow(), 0);
    assert!(
        ws.borrow().menus.added().is_empty(),
        "the Script menu removed"
    );
    // Changed: Yes (6) saves, No (7) does not.
    let (mut s, _, asked) = opened(6, true);
    assert_eq!(s.close().unwrap(), CloseOutcome::Close(Some(true)));
    assert_eq!(*asked.borrow(), 1);
    let (mut s, _, _) = opened(7, true);
    assert_eq!(s.close().unwrap(), CloseOutcome::Close(Some(false)));
    // Cancel (2): stays open, menu and all; the next close asks again.
    let (mut s, ws, asked) = opened(2, true);
    assert_eq!(s.close().unwrap(), CloseOutcome::Stay);
    assert_eq!(ws.borrow().menus.added().len(), 1);
    assert_eq!(s.close().unwrap(), CloseOutcome::Stay);
    assert_eq!(*asked.borrow(), 2);
    // Without Opened (its menu never added), the file just closes.
    let ws = workspace(wb.clone());
    let mut s = ScriptSession::open(ws, Box::new(QuietUi::default())).unwrap();
    assert_eq!(s.close().unwrap(), CloseOutcome::Close(None));
}
