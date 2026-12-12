//! 1-2-3 Classic slash-menu keystrokes in macros. The macros are written
//! the way 1-2-3 users wrote them; the expected results follow the
//! commands' descriptions in classen.dll and 1-2-3's documented rules for
//! range prompts.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Cell, FormatKind, LabelPrefix, Workbook};
use lotus_macro::{ErrorKind, Runner, Scripted};

fn a(s: &str) -> Address {
    s.parse().unwrap()
}

/// Cells typed as in 1-2-3; the macro goes in column Z from Z1 down.
fn book(cells: &[(&str, &str)], mac: &[&str]) -> Workbook {
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    for &(at, text) in cells {
        let at = a(at);
        let e = lotus_calc::entry::parse_entry(text, at).unwrap();
        wb.set(at, e.cell);
    }
    for (i, line) in mac.iter().enumerate() {
        wb.set(
            Address::new(0, 25, i as u16),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: (*line).into(),
            },
        );
    }
    wb
}

fn run(wb: &mut Workbook) -> Result<Address, lotus_macro::MacroError> {
    let mut host = Scripted::default();
    let mut r = Runner::new(wb, &mut host, a("A1"));
    r.step_limit = 10_000;
    r.run(a("Z1")).map(|o| o.pointer)
}

fn value(wb: &Workbook, at: &str) -> Value {
    Engine::new(wb).value(a(at))
}

fn num(wb: &Workbook, at: &str) -> f64 {
    match value(wb, at) {
        Value::Number(n) => n,
        other => panic!("{at}: {other:?}"),
    }
}

fn formula(wb: &Workbook, at: &str) -> String {
    match wb.get(a(at)) {
        Some(Cell::Formula { expr: Ok(e), .. }) => e.to_lotus(a(at)),
        other => panic!("{at}: {other:?}"),
    }
}

#[test]
fn range_erase_with_a_typed_range() {
    let mut wb = book(&[("A1", "1"), ("B2", "2"), ("C3", "3")], &["/REA1..B2~"]);
    assert_eq!(run(&mut wb).unwrap(), a("A1"));
    assert_eq!(wb.get(a("A1")), None);
    assert_eq!(wb.get(a("B2")), None);
    assert_eq!(num(&wb, "C3"), 3.0);
}

#[test]
fn copy_from_the_current_cell_to_a_pointed_cell() {
    // FROM starts anchored on A1 (ENTER takes it); TO starts unanchored,
    // so {DOWN 2} moves the pointer to A3. The pointer then returns to A1.
    let mut wb = book(&[("A1", "+B1*2"), ("B3", "5")], &["/C~{DOWN 2}~"]);
    assert_eq!(run(&mut wb).unwrap(), a("A1"));
    assert_eq!(formula(&wb, "A3"), "B3*2");
    assert_eq!(num(&wb, "A3"), 10.0);
}

#[test]
fn copy_one_cell_across_a_range_and_stretch_a_from_range() {
    let mut wb = book(
        &[("A1", "+B1+1"), ("A2", "7")],
        &["/C~C1..E1~", "/C{DOWN}~G5~"],
    );
    run(&mut wb).unwrap();
    assert_eq!(formula(&wb, "E1"), "F1+1");
    assert_eq!(formula(&wb, "G5"), "H5+1");
    assert_eq!(num(&wb, "G6"), 7.0);
}

#[test]
fn move_takes_references_with_it() {
    let mut wb = book(&[("A1", "4"), ("B1", "+A1*3")], &["/MA1~D5~"]);
    run(&mut wb).unwrap();
    assert_eq!(wb.get(a("A1")), None);
    assert_eq!(formula(&wb, "B1"), "D5*3");
    assert_eq!(num(&wb, "B1"), 12.0);
}

#[test]
fn range_format_and_reset() {
    let mut wb = book(
        &[("A1", "1234.5"), ("A2", "0.25"), ("A3", "3")],
        &[
            "/RFC0~A1~",
            "{LET B9;@CELL(\"format\";A1)}",
            "/RFP~A2~",
            "/RFF~~",
            "/RFD1A3~",
            "/RFR~",
        ],
    );
    run(&mut wb).unwrap();
    let f = |at: &str| wb.format_at(a(at));
    assert_eq!(f("A2").kind(), FormatKind::Percent(2));
    assert_eq!(lotus_calc::display(&value(&wb, "A2"), f("A2")), "25.00%");
    assert_eq!(value(&wb, "B9"), Value::Text("C0".into()));
    // The last command reset A1 again (the pointer is on A1).
    assert_eq!(f("A1").kind(), FormatKind::General);
    assert_eq!(lotus_calc::display(&value(&wb, "A3"), f("A3")), "03-Jan-00");
}

#[test]
fn range_names_and_label_alignment() {
    let mut wb = book(
        &[("A1", "Jan"), ("A2", "Feb"), ("B1", "10"), ("B2", "20")],
        &[
            "/RNCTOTAL~B1..B2~",
            "/RNLRA1..A2~",
            "/RLRA1..A2~",
            "{LET C1;@SUM(TOTAL)+FEB}",
        ],
    );
    run(&mut wb).unwrap();
    assert_eq!(num(&wb, "C1"), 50.0);
    assert_eq!(wb.name("jan").unwrap().start, a("B1"));
    assert!(matches!(
        wb.get(a("A2")),
        Some(Cell::Label {
            prefix: LabelPrefix::Right,
            ..
        })
    ));
}

#[test]
fn insert_rows_moves_the_macro_too() {
    // As in 1-2-3, inserting rows also moves macro text on the same sheet:
    // the next macro line is pushed down, and the blank row ends the macro.
    let mut wb = book(
        &[("A1", "1"), ("A2", "2"), ("A3", "@SUM(A1..A2)")],
        &["{DOWN}/WIR~", "never~"],
    );
    // {DOWN} moves to A2; the insert range is A2; the pointer stays there.
    assert_eq!(run(&mut wb).unwrap(), a("A2"));
    assert_eq!(formula(&wb, "A4"), "@SUM(A1..A3)");
    assert_eq!(num(&wb, "A4"), 3.0);
    assert_eq!(value(&wb, "Z3"), Value::Text("never~".into()));
}

#[test]
fn delete_columns_and_sheets() {
    let mut wb = book(
        &[
            ("A1", "1"),
            ("B1", "2"),
            ("C1", "+A1+B1"),
            ("D1", "@SUM(A1..C1)"),
            ("E1", "+C1"),
        ],
        &["/WDC~"],
    );
    run(&mut wb).unwrap();
    // A was deleted: C1 is now B1 and refers to a deleted cell.
    assert_eq!(formula(&wb, "B1"), "ERR+A1");
    assert_eq!(formula(&wb, "C1"), "@SUM(A1..B1)");
    assert_eq!(formula(&wb, "D1"), "B1");
}

#[test]
fn column_widths() {
    let mut wb = book(
        &[],
        &[
            "/WCS20~",
            "{RIGHT}/WCCSB1..D1~5~",
            "/WGC12~",
            "/WCH{RIGHT}~",
        ],
    );
    run(&mut wb).unwrap();
    let w = &wb.sheets[0].col_widths;
    assert_eq!(w.get(&0), Some(&20));
    assert_eq!(w.get(&1), Some(&0)); // hidden last
    assert_eq!(w.get(&3), Some(&5));
    assert_eq!(wb.sheets[0].default_col_width, Some(12));
}

#[test]
fn data_fill_uses_start_step_and_stop() {
    let mut wb = book(&[], &["/DFA1..A10~10~5~30~", "/DFB1..B3~~~~"]);
    run(&mut wb).unwrap();
    assert_eq!(num(&wb, "A5"), 30.0);
    assert_eq!(wb.get(a("A6")), None);
    // The second fill offers the last Start, Step and Stop again.
    assert_eq!(num(&wb, "B3"), 20.0);
}

#[test]
fn data_sort_by_primary_and_secondary_keys() {
    let mut wb = book(
        &[
            ("A1", "Smith"),
            ("B1", "3"),
            ("A2", "Jones"),
            ("B2", "1"),
            ("A3", "Smith"),
            ("B3", "2"),
            ("A4", "Adams"),
            ("B4", "9"),
        ],
        &["/DSDA1..B4~PA1~A~SB1~D~G"],
    );
    run(&mut wb).unwrap();
    let names: Vec<_> = (1..=4)
        .map(|r| match value(&wb, &format!("A{r}")) {
            Value::Text(t) => t,
            v => panic!("{v:?}"),
        })
        .collect();
    assert_eq!(names, ["Adams", "Jones", "Smith", "Smith"]);
    assert_eq!(num(&wb, "B3"), 3.0);
    assert_eq!(num(&wb, "B4"), 2.0);
}

#[test]
fn range_value_and_transpose() {
    let mut wb = book(
        &[("A1", "2"), ("B1", "+A1*10")],
        &["/RVA1..B1~A3~", "/RTA1..B1~D1~"],
    );
    run(&mut wb).unwrap();
    assert_eq!(wb.get(a("B3")), Some(&Cell::Number(20.0)));
    assert_eq!(wb.get(a("D2")), Some(&Cell::Number(20.0)));
}

#[test]
fn escape_backs_out_and_the_highlight_selects() {
    // {ESC} twice leaves the menu; then "Hi" is typed into A1. In the main
    // menu {RIGHT 2} highlights Copy.
    let mut wb = book(&[("B5", "8")], &["/R{ESC}{ESC}Hi~", "/{RIGHT 2}~B5~C5~"]);
    run(&mut wb).unwrap();
    assert_eq!(value(&wb, "A1"), Value::Text("Hi".into()));
    assert_eq!(num(&wb, "C5"), 8.0);
}

#[test]
fn quit_yes_ends_the_macro() {
    let mut wb = book(&[], &["/QY", "never~"]);
    run(&mut wb).unwrap();
    assert_eq!(wb.get(a("A1")), None);
}

#[test]
fn global_label_prefix_applies_to_typed_labels() {
    let mut wb = book(&[], &["/WGLRabc~"]);
    run(&mut wb).unwrap();
    assert!(matches!(
        wb.get(a("A1")),
        Some(Cell::Label { prefix: LabelPrefix::Right, text }) if text == "abc"
    ));
}

#[test]
fn single_dot_ranges_and_erase_all() {
    let mut wb = book(&[("A1", "1"), ("B2", "2"), ("C9", "3")], &["/REA1.B2~"]);
    run(&mut wb).unwrap();
    assert_eq!(wb.get(a("B2")), None);
    assert_eq!(num(&wb, "C9"), 3.0);
}

#[test]
fn unsupported_commands_name_themselves() {
    let mut wb = book(&[], &["/GTB"]);
    let err = run(&mut wb).unwrap_err();
    match err.kind {
        ErrorKind::Unsupported(what) => assert!(what.contains("/Graph"), "{what}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn release_1a_x_commands() {
    let mut wb = book(
        &[("A1", "5")],
        &["/XNHow many?~B1~/XIB1>3~/XGBIG~", "small~", "", ""],
    );
    // BIG: at Z5.
    wb.set(
        a("Z5"),
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: "/XCSUB~big~/XQnever~".into(),
        },
    );
    wb.set(
        a("Z7"),
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: "{DOWN}sub~/XR".into(),
        },
    );
    wb.set_name("BIG", lotus_file::Block::cell(a("Z5")));
    wb.set_name("SUB", lotus_file::Block::cell(a("Z7")));
    let mut host = Scripted::default();
    host.answers.push_back(Some("7".into()));
    let mut r = Runner::new(&mut wb, &mut host, a("A1"));
    r.run(a("Z1")).unwrap();
    assert_eq!(num(&wb, "B1"), 7.0);
    assert_eq!(value(&wb, "A1"), Value::Number(5.0));
    // The subroutine typed "sub" in A2 and returned; "big" then went over
    // it, and /XQ ended the macro before "never".
    assert_eq!(value(&wb, "A2"), Value::Text("big".into()));
    assert_eq!(wb.get(a("A3")), None);
}

/// A person at the keyboard: one key at a time, the state kept between
/// keys, and the control panel read back after each.
#[test]
fn typed_one_key_at_a_time() {
    use lotus_macro::Keyboard;
    let mut wb = book(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("A4", "4")], &[]);
    let mut host = Scripted::default();
    let mut kb = Keyboard::new(None);
    kb.open_menu(a("A1"));
    let mut pointer = a("A1");
    let mut views = Vec::new();
    for key in ["r", "e", "{DOWN}", "{DOWN}", "~"] {
        let mut r = Runner::resume(&mut wb, &mut host, pointer, kb);
        r.press(key).unwrap();
        views.push(r.menu_view());
        pointer = r.pointer;
        kb = r.keyboard();
    }
    assert_eq!(views[0].as_ref().unwrap().path, "/Range");
    assert!(views[0].as_ref().unwrap().items.contains(&"Erase"));
    let v = views[3].as_ref().unwrap();
    assert_eq!(v.prompt.as_ref().unwrap().1, "A:A1..A:A3");
    assert_eq!(v.range.unwrap().end, a("A3"));
    // ENTER erases A1..A3 and leaves the menu with the pointer back home.
    assert!(views[4].is_none());
    assert!(!kb.in_menu());
    assert_eq!(pointer, a("A1"));
    assert!(wb.get(a("A3")).is_none());
    assert!(wb.get(a("A4")).is_some());
}

#[test]
fn append_obeys_both_sheet_edges_without_partial_writes() {
    for cmd in [
        "{APPENDBELOW A65535;B1..B2}",
        "{APPENDRIGHT IU1;B1..C1}",
        "{APPENDBELOW IV1;B1..C1}",
        "{APPENDRIGHT A65536;B1..B2}",
    ] {
        let mut wb = book(
            &[("A1", "10"), ("B1", "1"), ("C1", "2"), ("B2", "3")],
            &[cmd],
        );
        let before = wb.clone();
        assert!(run(&mut wb).is_err());
        assert_eq!(wb, before);
    }
    let mut wb = book(&[("B1", "9")], &["{APPENDRIGHT IU65536;B1}"]);
    run(&mut wb).unwrap();
    assert_eq!(num(&wb, "IV65536"), 9.0);
}
