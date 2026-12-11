//! 1-2-3 9's long-form worksheet commands, with examples from 1-2-3 9.8's
//! macro help where it gives them.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Block, Cell, FormatKind, LabelPrefix, Workbook};
use lotus_macro::{Runner, Scripted};

fn a(s: &str) -> Address {
    s.parse().unwrap()
}

/// The macro goes on sheet B, out of the way of row and column edits.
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

fn run(wb: &mut Workbook) {
    let mut host = Scripted::default();
    let mut r = Runner::new(wb, &mut host, a("A1"));
    r.step_limit = 10_000;
    r.run(a("B:A1")).unwrap();
}

fn value(wb: &Workbook, at: &str) -> Value {
    Engine::new(wb).value(a(at))
}

#[test]
fn quick_copy_and_move() {
    // {EDIT-QUICK-COPY INTEREST;RATE}
    let mut wb = book(
        &[("A1", "0.05"), ("A2", "+A1*2")],
        &["{EDIT-QUICK-COPY INTEREST;RATE}", "{EDIT-QUICK-MOVE D9;A1}"],
    );
    wb.set_name("RATE", Block::new(a("A1"), a("A2")));
    wb.set_name("INTEREST", Block::cell(a("C1")));
    run(&mut wb);
    assert_eq!(value(&wb, "C2"), Value::Number(0.1));
    // A2 still refers to the moved cell.
    assert_eq!(value(&wb, "A2"), Value::Number(0.1));
    assert_eq!(wb.get(a("A1")), None);
}

#[test]
fn insert_and_delete_with_ranges_and_selection() {
    let mut wb = book(
        &[("A1", "1"), ("A5", "5"), ("E1", "e"), ("H1", "h")],
        &[
            "{INSERT-ROWS A:A5..A:D5;4}",
            "{DELETE-COLUMNS A:E2..A:G2}",
            "{SELECT B1..C1}{INSERT-COLUMNS}",
        ],
    );
    run(&mut wb);
    assert_eq!(value(&wb, "A9"), Value::Number(5.0));
    // E..G deleted: H1 moved to E1; then two columns inserted at B.
    assert_eq!(value(&wb, "G1"), Value::Text("h".into()));
}

#[test]
fn sort_with_keys_like_the_help() {
    // {SORT JULY;NAME;"ascend"}
    let mut wb = book(
        &[
            ("A1", "Pat"),
            ("B1", "3"),
            ("A2", "Kim"),
            ("B2", "1"),
            ("A3", "Lee"),
            ("B3", "2"),
        ],
        &[
            "{SORT JULY;NAME;\"ascend\"}",
            "{SORT-KEY-DEFINE 1;B1;\"descend\"}{SORT}",
        ],
    );
    wb.set_name("JULY", Block::new(a("A1"), a("B3")));
    wb.set_name("NAME", Block::new(a("A1"), a("A3")));
    run(&mut wb);
    // The second sort, by B descending, used the remembered range.
    let b: Vec<_> = (1..=3).map(|r| value(&wb, &format!("B{r}"))).collect();
    assert_eq!(b, [3.0, 2.0, 1.0].map(Value::Number));
    assert_eq!(value(&wb, "A1"), Value::Text("Pat".into()));
}

#[test]
fn fill_and_number_format_on_the_selection() {
    let mut wb = book(
        &[],
        &[
            "{SELECT TERM}{FILL ;36000;7;36030}",
            "{STYLE-NUMBER-FORMAT \"dd-mmm-yy\"}",
            "{STYLE-NUMBER-FORMAT \"comma\";0;;C1}",
        ],
    );
    wb.set_name("TERM", Block::new(a("A1"), a("A10")));
    run(&mut wb);
    assert_eq!(value(&wb, "A5"), Value::Number(36028.0));
    assert_eq!(wb.get(a("A6")), None);
    assert_eq!(wb.format_at(a("A3")).kind(), FormatKind::DayMonthYear);
    assert_eq!(wb.format_at(a("C1")).kind(), FormatKind::Comma(0));
}

#[test]
fn names_widths_sheet_names_and_values() {
    let mut wb = book(
        &[("A1", "2"), ("B1", "+A1*3")],
        &[
            "{RANGE-NAME-CREATE \"cities\";A1..B1}",
            "{COLUMN-WIDTH 25;CITIES}{HIDE-COLUMNS D4..F17}",
            "{SHEET-NAME \"August\"}",
            "{RANGE-VALUE A3;CITIES}",
            "{EDIT-CLEAR A1}",
        ],
    );
    run(&mut wb);
    assert_eq!(wb.name("CITIES").unwrap().end, a("B1"));
    assert_eq!(wb.sheets[0].col_widths.get(&1), Some(&25));
    assert_eq!(wb.sheets[0].col_widths.get(&4), Some(&0));
    assert_eq!(wb.sheets[0].name.as_deref(), Some("August"));
    assert_eq!(wb.get(a("B3")), Some(&Cell::Number(6.0)));
    assert_eq!(wb.get(a("A1")), None);
}
