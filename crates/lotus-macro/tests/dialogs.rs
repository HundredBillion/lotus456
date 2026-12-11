//! Dialog boxes of the sample scripts.123 run as in 1-2-3: shown by a
//! script, filled in by their Load scripts, and acted on through their
//! controls' Click scripts.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use lotus_file::scripts::ScriptOwner;
use lotus_file::{Address, Block, Cell, Workbook};
use lotus_macro::dialogs::{describe, DialogAction, DialogState};
use lotus_macro::script::{run_sub, ScriptUi, Workspace};

mod common;

/// What the "user" does: (control name, action) in turn; then closes.
#[derive(Default)]
struct Log {
    shown: Vec<Vec<String>>,
    messages: Vec<String>,
}

struct TestUi {
    steps: VecDeque<(&'static str, Option<&'static str>)>,
    log: Rc<RefCell<Log>>,
}

impl ScriptUi for TestUi {
    fn msg_box(&mut self, message: &str, _buttons: i32, _title: &str) -> i32 {
        self.log.borrow_mut().messages.push(message.to_string());
        1
    }
    fn dialog_action(&mut self, d: &DialogState) -> DialogAction {
        self.log.borrow_mut().shown.push(describe(d));
        let Some((name, text)) = self.steps.pop_front() else {
            return DialogAction::Close;
        };
        let c = d
            .control(name)
            .unwrap_or_else(|| panic!("no control {name}"));
        match text {
            Some(t) => DialogAction::Text(c, t.to_string()),
            None => DialogAction::Click(c),
        }
    }
}

fn number(wb: &Workbook, a: Address) -> Option<f64> {
    match wb.get(a)? {
        Cell::Number(x) => Some(*x),
        _ => None,
    }
}

#[test]
fn modify_range_dialog_runs() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap()
        .source
        .clone();
    let mut ws = Workspace {
        wb,
        ..Default::default()
    };
    // Three numbers far from the sample's own cells, selected.
    let at = |r: u16| Address::new(0, 20, r);
    for (k, x) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        ws.wb.set(at(200 + k as u16), Cell::Number(x));
    }
    ws.pointer = at(200);
    ws.selection = Some(Block::new(at(200), at(202)));
    let ws = Rc::new(RefCell::new(ws));
    let log = Rc::new(RefCell::new(Log::default()));
    let ui = TestUi {
        steps: VecDeque::from([
            ("Value", Some("10")),
            ("Evaluate", None),
            ("OKButton", None),
        ]),
        log: log.clone(),
    };
    let src = format!("{globals}\nSub ZzRunModify\n\tModifyRangeDlg.Show\nEnd Sub\n");
    let r = run_sub(&src, "ZzRunModify", ws.clone(), Box::new(ui));
    assert!(r.is_ok(), "{r:?} after {:?}", log.borrow().shown);
    let log = log.borrow();
    assert!(log.messages.is_empty(), "{:?}", log.messages);
    // The Load script filled the dialog in.
    let first = log.shown[0].join("\n");
    assert!(first.contains("Range: \"A:U201..A:U203\""), "{first}");
    assert!(first.contains("Operation: \"+\""), "{first}");
    assert!(first.contains("Value: \"0\""), "{first}");
    assert_eq!(log.shown.len(), 3, "{:?}", log.shown);
    let ws = ws.borrow();
    let got: Vec<Option<f64>> = (0..3u16).map(|k| number(&ws.wb, at(200 + k))).collect();
    assert_eq!(got, [Some(11.0), Some(12.0), Some(13.0)]);
}

/// A button on the sheet: clicking scripts.123's buttons runs their Click
/// script, which goes to the range their text names (GotoSampleScript).
#[test]
fn buttons_go_to_their_ranges() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let toc = wb.drawn.iter().position(|b| b.text == "TOC").unwrap();
    let want = wb.name("TOC").unwrap().start;
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        ..Default::default()
    }));
    let log = Rc::new(RefCell::new(Log::default()));
    let ui = TestUi {
        steps: VecDeque::new(),
        log: log.clone(),
    };
    let r = lotus_macro::script::click_button(toc, ws.clone(), Box::new(ui));
    assert!(r.is_ok(), "{r:?}");
    assert!(
        log.borrow().messages.is_empty(),
        "{:?}",
        log.borrow().messages
    );
    assert_eq!(ws.borrow().pointer, want);
}

/// Does what it is told to the controls with these captions (or, for
/// "FuncList", picks item n); then closes.
struct ByCaption {
    steps: VecDeque<(&'static str, Option<&'static str>)>,
    log: Rc<RefCell<Log>>,
}

impl ScriptUi for ByCaption {
    fn msg_box(&mut self, message: &str, _buttons: i32, _title: &str) -> i32 {
        self.log.borrow_mut().messages.push(message.to_string());
        1
    }
    fn dialog_action(&mut self, d: &DialogState) -> DialogAction {
        self.log.borrow_mut().shown.push(describe(d));
        let Some((what, text)) = self.steps.pop_front() else {
            return DialogAction::Close;
        };
        if let Some(n) = what.strip_prefix("pick ") {
            let c = d.control("FuncList").unwrap();
            return DialogAction::Pick(c, n.parse().unwrap());
        }
        let c = d
            .controls
            .iter()
            .position(|k| k.caption == what || k.name == what)
            .unwrap_or_else(|| panic!("no control {what}"));
        match text {
            Some(t) => DialogAction::Text(c, t.to_string()),
            None => DialogAction::Click(c),
        }
    }
}

/// The Auditor's "Range names" reported to a range: each name of the file
/// and its range, written under a heading, as the sample's script does.
#[test]
fn auditor_reports_range_names() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let names = wb.names.len();
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap()
        .source
        .clone();
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        ..Default::default()
    }));
    let log = Rc::new(RefCell::new(Log::default()));
    // The report range's text box: the one after "to range:".
    let ui = ByCaption {
        steps: VecDeque::from([
            ("pick 4", None),
            ("to range:", None),
            ("pick 4", None),
            ("Range", Some("A:Z1..A:Z60")),
            ("OK", None),
        ]),
        log: log.clone(),
    };
    let src = format!("{globals}\nSub ZzAudit\n\tRunAuditor\nEnd Sub\n");
    let r = run_sub(&src, "ZzAudit", ws.clone(), Box::new(ui));
    assert!(r.is_ok(), "{r:?} after {:?}", log.borrow().shown);
    assert!(
        log.borrow().messages.is_empty(),
        "{:?}",
        log.borrow().messages
    );
    let ws = ws.borrow();
    let text = |r: u16| match ws.wb.get(Address::new(0, 25, r)) {
        Some(Cell::Label { text, .. }) => text.clone(),
        other => format!("{other:?}"),
    };
    assert!(text(0).starts_with("Auditor report for "), "{}", text(0));
    let lines: Vec<String> = (1..=names as u16).map(text).collect();
    assert!(lines.iter().all(|l| l.contains(": ")), "{lines:?}");
}

/// The sample's File Convert: its Load script asks for files with the
/// Windows Open dialog (GetOpenFileName through `Declare ... Lib`), lists
/// them, and Convert opens each and saves it as .123 beside it.
#[test]
fn file_convert_converts() {
    use lotus_macro::dialogs::DialogAction;
    use lotus_macro::script::QuietUi;
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("lotus-macro-convert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut small = Workbook::default();
    small.sheets.push(Default::default());
    small.set(Address::new(0, 0, 0), Cell::Number(42.0));
    let wk4 = dir.join("small.wk4");
    std::fs::write(
        &wk4,
        lotus_file::write(&small, lotus_file::SaveFormat::Wk4).unwrap(),
    )
    .unwrap();
    let convert = wb
        .dialogs
        .iter()
        .find(|d| d.name == "FileConvertDlg")
        .unwrap()
        .controls
        .iter()
        .position(|c| c.caption == "Convert")
        .unwrap();
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap()
        .source
        .clone();
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        ..Default::default()
    }));
    let ui = QuietUi {
        // `Z:\tmp\...` (how a script sees a local path) under / is the
        // file itself.
        root: Some("/".into()),
        files: VecDeque::from([vec![wk4.clone()]]),
        actions: VecDeque::from([DialogAction::Click(convert)]),
        ..Default::default()
    };
    let r = run_sub(&globals, "BatchFileConvert", ws, Box::new(ui));
    let out = std::fs::read(dir.join("small.123"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.is_ok(), "{r:?}");
    let back = lotus_file::read(&out.expect("small.123 written"))
        .unwrap()
        .workbook;
    assert_eq!(back.get(Address::new(0, 0, 0)), Some(&Cell::Number(42.0)));
}

/// Auto Save: OK starts poll 1 (10 minutes, the dialog's default), and
/// the document's Poll1 event saves the workbook when it has changed.
#[test]
fn auto_save_polls_and_saves() {
    use lotus_macro::dialogs::DialogAction;
    use lotus_macro::script::{document_event, QuietUi};
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let ok = wb
        .dialogs
        .iter()
        .find(|d| d.name == "AutoSaveDlg")
        .unwrap()
        .controls
        .iter()
        .position(|c| c.caption == "OK")
        .unwrap();
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap()
        .source
        .clone();
    let dir = std::env::temp_dir().join(format!("lotus-macro-autosave-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("auto.123");
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        file_name: Some(file.to_string_lossy().into_owned()),
        ..Default::default()
    }));
    let ui = QuietUi {
        actions: VecDeque::from([DialogAction::Click(ok)]),
        ..Default::default()
    };
    run_sub(&globals, "AutoSave", ws.clone(), Box::new(ui)).unwrap();
    assert_eq!(ws.borrow().polls.get(&1), Some(&600_000.0));
    // Unchanged: Poll1 does not save.
    let ui = || QuietUi {
        root: Some("/".into()),
        ..Default::default()
    };
    document_event("Poll1", ws.clone(), Box::new(ui())).unwrap();
    assert!(!file.exists());
    ws.borrow_mut().changed = true;
    document_event("Poll1", ws.clone(), Box::new(ui())).unwrap();
    let saved = file.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(saved);
    assert!(ws.borrow().saved && !ws.borrow().changed);
}

/// Table of Contents (the sample's CreateToc): at A41 of the last sheet
/// (below what is on it), with Drawings and Range names ticked and OK,
/// it lists each other sheet with its drawn objects and range names, each
/// with a copy of the sample's Goto button (and of a picture for each
/// object), and a copy of its ExecuteGoto button, which the Goto buttons
/// work through (by renaming it, which raises its NameChange). It stops at
/// its last step, setting the sheet's Background, with error 13, as in
/// 1-2-3 9.8 (probe rh1). Clicking a Goto button then goes to its sheet.
#[test]
fn table_of_contents_is_made() {
    let Some((_, wb)) = common::sample("scripts.123") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let toc = wb.sheets.len() as u8 - 1;
    let controls = &wb
        .dialogs
        .iter()
        .find(|d| d.name == "TocDlg")
        .unwrap()
        .controls;
    let at = |n: &str| {
        controls
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(n))
            .unwrap_or_else(|| panic!("{n}"))
    };
    let actions = VecDeque::from([
        DialogAction::Click(at("IDC_Draw")),
        DialogAction::Click(at("IDC_RangeNames")),
        DialogAction::Click(at("ID_OK")),
    ]);
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap()
        .source
        .clone();
    // What it lists: the drawn objects and range names of the other
    // sheets (less the ExecuteGoto it removes first).
    let names = wb.names.iter().filter(|n| n.start.sheet != toc).count();
    let objects = wb
        .drawn
        .iter()
        .filter(|d| d.sheet != toc && d.name != "ExecuteGoto")
        .count();
    let cells_before = wb.sheets[toc as usize].cells.len();
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        pointer: Address::new(toc, 0, 40),
        file_name: Some("scripts.123".into()),
        ..Default::default()
    }));
    let ui = lotus_macro::script::QuietUi {
        actions,
        ..Default::default()
    };
    let r = run_sub(&globals, "CreateToc", ws.clone(), Box::new(ui));
    let e = r.expect_err("stops at the sheet's Background");
    assert!(e.to_string().contains("Type mismatch"), "{e}");
    let (gotos, pictures, rows) = {
        let w = ws.borrow();
        let on_toc: Vec<_> = w.wb.drawn.iter().filter(|d| d.sheet == toc).collect();
        assert_eq!(
            w.wb.drawn
                .iter()
                .filter(|d| d.name == "ExecuteGoto")
                .count(),
            1,
            "one ExecuteGoto"
        );
        let gotos = on_toc
            .iter()
            .filter(|d| d.name.starts_with("TocBtn_"))
            .count();
        let pictures = on_toc
            .iter()
            .filter(|d| d.name.starts_with("TocBmp_"))
            .count();
        let rows = w.wb.sheets[toc as usize].cells.len() - cells_before;
        (gotos, pictures, rows)
    };
    // A row and a Goto button for each of the 9 other sheets, each of
    // their drawn objects and each range name; a picture for each object
    // and range name.
    assert_eq!(pictures, objects + names);
    assert_eq!(gotos, 9 + objects + names);
    assert_eq!(rows, gotos);
    // `LOTUS456_TOC_OUT` keeps the workbook (to open in 1-2-3).
    if let Some(p) = std::env::var_os("LOTUS456_TOC_OUT") {
        let w = ws.borrow();
        let bytes = lotus_file::write(&w.wb, lotus_file::SaveFormat::Lotus123).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    // Click the Goto button of the Information sheet's row.
    let k = {
        let w = ws.borrow();
        let row = w.wb.sheets[toc as usize]
            .cells
            .iter()
            .find(|((r, _), c)| {
                *r >= 40 && matches!(c, Cell::Label { text, .. } if text == "Information")
            })
            .map(|((r, _), _)| *r)
            .unwrap();
        let top = w.wb.row_top_twips(toc, row) as i32;
        let bottom = top + w.wb.row_height_twips(toc, row) as i32;
        w.wb.drawn
            .iter()
            .position(|d| {
                d.sheet == toc && d.name.starts_with("TocBtn_") && d.top >= top && d.top < bottom
            })
            .unwrap()
    };
    assert_eq!(ws.borrow().wb.drawn[k].text, "R_Information:A1");
    let ui = lotus_macro::script::QuietUi::default();
    lotus_macro::script::click_button(k, ws.clone(), Box::new(ui)).unwrap();
    let w = ws.borrow();
    assert_eq!(w.pointer, Address::new(1, 0, 0), "went to Information:A1");
    assert!(
        w.wb.drawn.iter().any(|d| d.name == "ExecuteGoto"),
        "named back"
    );
}
