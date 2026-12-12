//! Saving and retrieving files from macros.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Cell, LabelPrefix, Workbook};
use lotus_macro::{Runner, Scripted};

fn a(s: &str) -> Address {
    s.parse().unwrap()
}

fn book(cells: &[(&str, &str)], mac: &[&str]) -> Workbook {
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    wb.sheets.push(Default::default());
    for &(at, text) in cells {
        let at = a(at);
        wb.set(at, lotus_calc::entry::parse_entry(text, at).unwrap().cell);
    }
    for (i, line) in mac.iter().enumerate() {
        wb.set(
            Address::new(1, 0, i as u16),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: (*line).into(),
            },
        );
    }
    wb
}

fn run(wb: &mut Workbook, host: &mut Scripted) -> Result<(), lotus_macro::MacroError> {
    let mut r = Runner::new(wb, host, a("A1"));
    r.file_name = Some("budget.wk4".into());
    r.step_limit = 10_000;
    r.run(a("B:A1")).map(|_| ())
}

fn read(host: &Scripted, name: &str) -> Workbook {
    lotus_file::read(&host.files[name]).unwrap().workbook
}

#[test]
fn file_save_writes_a_123_with_current_values() {
    let mut wb = book(&[("A1", "2"), ("A2", "+A1*21")], &["/FSreport~"]);
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    let saved = read(&host, "report.123");
    assert_eq!(Engine::new(&saved).value(a("A2")), Value::Number(42.0));
    let Some(Cell::Formula { cached, .. }) = saved.get(a("A2")) else {
        panic!()
    };
    assert_eq!(*cached, Some(42.0));
}

#[test]
fn saving_over_a_file_asks_cancel_replace_or_backup() {
    let mut wb = book(
        &[("A1", "1")],
        &["/FS~R", "{LET A1;2}/FS~B", "{LET A1;3}/FS~C"],
    );
    let mut host = Scripted::default();
    host.files.insert("budget.wk4".into(), vec![0]);
    run(&mut wb, &mut host).unwrap();
    // R replaced the file; B renamed it to .bak and saved again; C kept it.
    assert_eq!(
        read(&host, "budget.wk4").get(a("A1")),
        Some(&Cell::Number(2.0))
    );
    assert_eq!(
        read(&host, "budget.bak").get(a("A1")),
        Some(&Cell::Number(1.0))
    );
}

#[test]
fn xtract_values_and_retrieve() {
    let mut wb = book(
        &[("C3", "5"), ("D3", "+C3*2")],
        &["/FXVpart~C3..D3~/FRpart.123~", "never~"],
    );
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    // The retrieved file replaced the workbook, which ended the macro.
    assert_eq!(wb.get(a("A1")), Some(&Cell::Number(5.0)));
    assert_eq!(wb.get(a("B1")), Some(&Cell::Number(10.0)));
    assert!(wb.sheets.len() == 1 || wb.sheets[1].cells.is_empty());
}

#[test]
fn file_save_and_extract_commands() {
    let mut wb = book(
        &[("A1", "7"), ("B1", "+A1+1")],
        &[
            "{FILE-SAVE \"copy.wk3\"}",
            "{FILE-EXTRACT \"sales.wk3\";;;\"backup\";B1;\"values\"}",
        ],
    );
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    assert!(lotus_file::read(&host.files["copy.wk3"]).is_ok());
    assert_eq!(
        read(&host, "sales.wk3").get(a("A1")),
        Some(&Cell::Number(8.0))
    );
}

#[test]
fn saving_as_123_keeps_sheets_and_names() {
    let mut wb = book(
        &[("A1", "3"), ("A2", "+A1*2")],
        &["{RANGE-NAME-CREATE \"total\";A2}/FSbudget.123~"],
    );
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    let saved = read(&host, "budget.123");
    assert_eq!(Engine::new(&saved).value(a("A2")), Value::Number(6.0));
    assert_eq!(saved.name("TOTAL").map(|n| n.start), Some(a("A2")));
    assert_eq!(saved.sheets.len(), 2);
}

#[test]
fn backup_save_serialization_failure_keeps_original_and_previous_backup() {
    let mut wb = book(&[("A1", "1")], &[r#"{FILE-SAVE "report.wk1";;;"backup"}"#]);
    let mut host = Scripted::default();
    host.files.insert("report.wk1".into(), vec![1]);
    host.files.insert("report.bak".into(), vec![2]);
    assert!(run(&mut wb, &mut host).is_err());
    assert_eq!(host.files.get("report.wk1"), Some(&vec![1]));
    assert_eq!(host.files.get("report.bak"), Some(&vec![2]));
}
