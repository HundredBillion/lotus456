//! The menu bar a script sees, against 1-2-3 9.8 (probe menu/m1), and
//! scripts.123's Opened script adding its Script menu.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use lotus_macro::menus::{plain, Entry};
use lotus_macro::script::{document_event, run_sub, QuietUi, ScriptUi, Workspace};

/// Keeps what the script prints.
struct Printed(Rc<RefCell<Vec<String>>>);

impl ScriptUi for Printed {
    fn print(&mut self, line: &str) {
        self.0.borrow_mut().push(line.to_string());
    }
}

fn run(src: &str, ws: &Rc<RefCell<Workspace>>) -> Vec<String> {
    let printed = Rc::new(RefCell::new(Vec::new()));
    let r = run_sub(src, "T", ws.clone(), Box::new(Printed(printed.clone())));
    assert!(r.is_ok(), "{r:?} after {:?}", printed.borrow());
    let p = printed.borrow().clone();
    p
}

#[test]
fn menu_bar_as_in_1_2_3() {
    let ws = Rc::new(RefCell::new(Workspace::default()));
    let out = run(
        r#"Sub T
Dim mb As Variant, n As Variant, i As Integer
Set mb = CurrentApplication.CurrentMenubar
Print TypeName(mb); "|"; mb.GetMenu(1).MenuText; "|"; mb.GetMenu(-1).MenuText; "|"; mb.GetMenu(12).MenuText; "|"; mb.GetItemType(3)
Set n = CurrentApplication.NewMenu
n.MenuText = "Scrip&t"
Call n.AddItem(-1, "&Aaa", "Prompt a", ThisDocument, "SubA")
Call n.AddItem(-1, "&Bbb", "Prompt b", ThisDocument, "SubB")
Call n.AddItem(0, "&Ccc", "Prompt c", ThisDocument, "SubC")
Print n.GetItemText(1); "|"; n.GetItemText(2); "|"; n.GetItemText(9); "|"; TypeName(n)
Call mb.AddMenu(-1, n)
Print mb.GetMenu(9).MenuText
Call mb.AddMenu(2, n)
Print mb.GetMenu(2).MenuText; "|"; mb.GetMenu(3).MenuText
Call mb.RemoveItem(3)
Print CStr($block); "|"; CStr($continue); "|"; TypeName(ThisDocument)
On Error Resume Next
Set n = mb.GetMenu(0)
Print Err
Err = 0
Call CurrentApplication.ResetMenuBar
Print mb.GetMenu(9).MenuText
End Sub"#,
        &ws,
    );
    assert_eq!(
        out,
        [
            "MENUBAR|&File|&Help|&Help|$Menu",
            "&Ccc|&Aaa|&Bbb|MENU",
            "Scrip&t",
            "&Edit|Scrip&t",
            "$Block|$Continue|DOCUMENT",
            " 3000 ",
            "&Help",
        ]
    );
}

#[test]
fn opened_adds_the_script_menu() {
    let Some((path, wb)) = common::sample("scripts.123") else {
        return;
    };
    let ws = Rc::new(RefCell::new(Workspace {
        wb,
        file_name: Some(path.to_string_lossy().into_owned()),
        ..Default::default()
    }));
    document_event("Opened", ws.clone(), Box::new(QuietUi::default())).unwrap();
    let ws = ws.borrow();
    let added = ws.menus.added();
    assert_eq!(added.len(), 1);
    let m = &ws.menus.menus[added[0]];
    assert_eq!(plain(&m.text), "Script");
    let subs: Vec<&str> = m
        .entries
        .iter()
        .filter_map(|e| match e {
            Entry::Item { sub, .. } => Some(sub.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        subs,
        [
            "CreateToc",
            "BatchFileConvert",
            "AutoSave",
            "LabelsToNumbers",
            "RunAuditor",
            "SaveOpenView",
            "DelimitedTextFile",
            "ModifyRange"
        ]
    );
    // Opened a second time finds the menu and replaces it.
    drop(ws);
}
