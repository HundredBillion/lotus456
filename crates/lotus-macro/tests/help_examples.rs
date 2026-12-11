//! Macro examples from 1-2-3 9.8's macro help (`macrohlp.txt`), plus the
//! basic keystroke behaviour described in its main help.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Cell, LabelPrefix, NamedRange, Workbook};
use lotus_macro::{ErrorKind, Runner, Scripted};

fn a(s: &str) -> Address {
    s.parse().unwrap()
}

/// Cells (typed as in 1-2-3; macro text is given as labels with a
/// leading ') and names.
fn book(cells: &[(&str, &str)], names: &[(&str, &str)]) -> Workbook {
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    for &(at, text) in cells {
        let at = a(at);
        let e = lotus_calc::entry::parse_entry(text, at).unwrap();
        wb.set(at, e.cell);
        if let Some(f) = e.format {
            wb.set_format(at, f);
        }
    }
    for &(name, range) in names {
        let (s, e) = range.split_once("..").unwrap_or((range, range));
        wb.names.push(NamedRange {
            name: name.into(),
            start: a(s),
            end: a(e),
        });
    }
    wb
}

fn run(
    wb: &mut Workbook,
    host: &mut Scripted,
    start: &str,
) -> Result<Address, lotus_macro::MacroError> {
    let mut r = Runner::new(wb, host, a("A1"));
    r.step_limit = 10_000;
    r.run(a(start)).map(|o| o.pointer)
}

fn value(wb: &Workbook, at: &str) -> Value {
    Engine::new(wb).value(a(at))
}

fn text(wb: &Workbook, at: &str) -> String {
    match value(wb, at) {
        Value::Text(t) => t,
        other => panic!("{at}: {other:?}"),
    }
}

#[test]
fn typing_moving_and_goto() {
    let mut wb = book(
        &[(
            "Z1",
            "'Sales~{DOWN}123~{DOWN}+A2*2~{GOTO}C5~10 Main Street~",
        )],
        &[],
    );
    let p = run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(text(&wb, "A1"), "Sales");
    assert_eq!(value(&wb, "A2"), Value::Number(123.0));
    assert_eq!(value(&wb, "A3"), Value::Number(246.0));
    assert_eq!(text(&wb, "C5"), "10 Main Street");
    assert_eq!(p, a("C5"));

    // {RIGHT 3}, END + arrow, {EDIT}, {BS}, {ESC}.
    let mut wb = book(
        &[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "3"),
            ("Z1", "'{END}{DOWN}{RIGHT 2}{EDIT}9~{UP}abc{BS}{BS}{ESC}"),
        ],
        &[],
    );
    let p = run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(value(&wb, "C3"), Value::Number(9.0));
    assert_eq!(p, a("C2"));
    assert!(wb.get(a("C2")).is_none());
}

#[test]
fn let_and_its_suffixes() {
    let mut wb = book(
        &[
            ("A1", "200"),
            ("A2", "'Smith"),
            ("Z1", "'{LET QTR_2;1.5*QTR_1:v}"),
            ("Z2", "'{LET B2;\"1.5*QTR_1\"}"),
            ("Z3", "'{LET CUSTOMER;+\"Ms. \"&NAME:v}"),
            ("Z4", "'{LET B4;NEGATIVE:s}"),
        ],
        &[
            ("QTR_1", "A1"),
            ("QTR_2", "B1"),
            ("NAME", "A2"),
            ("CUSTOMER", "B3"),
        ],
    );
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(value(&wb, "B1"), Value::Number(300.0));
    assert_eq!(text(&wb, "B2"), "1.5*QTR_1");
    assert_eq!(text(&wb, "B3"), "Ms. Smith");
    assert_eq!(text(&wb, "B4"), "NEGATIVE");
}

#[test]
fn put_examples() {
    // COSTS is A1..D5; MONTH holds a formula.
    let cells = [
        ("F1", "+2+3"),
        ("Z1", "'{PUT COSTS;3;2;45}"),
        ("Z2", "'{PUT COSTS;2;0;MONTH}"),
    ];
    let mut wb = book(&cells, &[("COSTS", "A1..D5"), ("MONTH", "F1")]);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(value(&wb, "D3"), Value::Number(45.0));
    assert_eq!(value(&wb, "C1"), Value::Number(5.0));
    // {PUT COSTS;0;8;500} is an error: COSTS has only five rows.
    let mut wb = book(&[("Z1", "'{PUT COSTS;0;8;500}")], &[("COSTS", "A1..D5")]);
    let e = run(&mut wb, &mut Scripted::default(), "Z1").unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Command { .. }), "{e}");
}

#[test]
fn contents_examples() {
    // INCOME: +GROSSEXP = 167.24 in Currency 2, column width 9.
    let cells = [
        ("A1", "167.24"),
        ("B1", "+A1"),
        ("Z1", "'{CONTENTS REPORT;INCOME}"),
        ("Z2", "'{CONTENTS C3;INCOME;3;}"),
        ("Z3", "'{CONTENTS C4;INCOME;;113}"),
    ];
    let mut wb = book(
        &cells,
        &[("GROSSEXP", "A1"), ("INCOME", "B1"), ("REPORT", "C2")],
    );
    wb.set_format(a("B1"), lotus_file::NumberFormat::from_code(0xA2));
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(text(&wb, "C2"), " $167.24 ");
    assert_eq!(text(&wb, "C3"), "***");
    assert_eq!(text(&wb, "C4"), "  167.24 ");
}

#[test]
fn dispatch_example() {
    // {IF BALANCE<0}{LET SWITCH;NEGATIVE:s} ... {DISPATCH SWITCH}
    for (balance, want) in [("-5", "neg"), ("0", "zero"), ("7", "pos")] {
        let cells = [
            ("A1", balance),
            ("Z1", "'{IF BALANCE<0}{LET SWITCH;NEGATIVE:s}"),
            ("Z2", "'{IF BALANCE=0}{LET SWITCH;ZERO:s}"),
            ("Z3", "'{IF BALANCE>0}{LET SWITCH;POSITIVE:s}"),
            ("Z4", "'{DISPATCH SWITCH}"),
            ("Y1", "'{LET RESULT;\"neg\"}"),
            ("Y3", "'{LET RESULT;\"zero\"}"),
            ("Y5", "'{LET RESULT;\"pos\"}"),
        ];
        let names = [
            ("BALANCE", "A1"),
            ("SWITCH", "B1"),
            ("RESULT", "C1"),
            ("NEGATIVE", "Y1"),
            ("ZERO", "Y3"),
            ("POSITIVE", "Y5"),
        ];
        let mut wb = book(&cells, &names);
        run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
        assert_eq!(text(&wb, "C1"), want, "balance {balance}");
    }
}

#[test]
fn define_examples() {
    // \A {SUBR1 @TODAY;"Closing Price:";CLOSE}: stored as labels.
    let cells = [
        ("Z1", "'{SUBR1 @TODAY;\"Closing Price:\";CLOSE}"),
        ("Y1", "'{DEFINE ONE;TWO;THREE}"),
        ("Y2", "'{LET @CELLPOINTER(\"coord\");ONE}{R}"),
        ("Y3", "'{LET @CELLPOINTER(\"coord\");TWO}{R}"),
        ("Y4", "'{LET @CELLPOINTER(\"coord\");THREE}"),
        ("X9", "42"),
    ];
    let names = [
        ("SUBR1", "Y1"),
        ("ONE", "X1"),
        ("TWO", "X2"),
        ("THREE", "X3"),
        ("CLOSE", "X9"),
    ];
    let mut wb = book(&cells, &names);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(text(&wb, "A1"), "@TODAY");
    assert_eq!(text(&wb, "B1"), "Closing Price:");
    assert_eq!(text(&wb, "C1"), "CLOSE");

    // With :v the arguments are evaluated: the date, the text, CLOSE's value.
    let mut cells = cells.to_vec();
    cells[1] = ("Y1", "'{DEFINE ONE:V;TWO;THREE:V}");
    let mut wb = book(&cells, &names);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert!(matches!(value(&wb, "A1"), Value::Number(n) if n > 40000.0));
    assert_eq!(value(&wb, "C1"), Value::Number(42.0));
}

#[test]
fn for_loops_return_and_forbreak() {
    // {FOR COUNT;1;10;1;BALANCE}: BALANCE adds COUNT to TOTAL.
    let cells = [
        ("A2", "0"),
        ("Z1", "'{FOR COUNT;1;10;1;BALANCE}"),
        ("Z2", "'{LET DONE;\"yes\"}"),
        ("Y1", "'{LET TOTAL;TOTAL+COUNT}"),
    ];
    let names = [
        ("COUNT", "A1"),
        ("TOTAL", "A2"),
        ("DONE", "A3"),
        ("BALANCE", "Y1"),
    ];
    let mut wb = book(&cells, &names);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(value(&wb, "A2"), Value::Number(55.0));
    assert_eq!(value(&wb, "A1"), Value::Number(11.0));
    assert_eq!(text(&wb, "A3"), "yes");

    // {RETURN} starts the next pass; {FORBREAK} leaves the loop.
    let cells = [
        ("A2", "0"),
        ("Z1", "'{FOR COUNT;1;10;1;BODY}"),
        ("Y1", "'{IF COUNT=5}{FORBREAK}"),
        ("Y2", "'{IF COUNT=2}{RETURN}"),
        ("Y3", "'{LET TOTAL;TOTAL+COUNT}"),
    ];
    let names = [("COUNT", "A1"), ("TOTAL", "A2"), ("BODY", "Y1")];
    let mut wb = book(&cells, &names);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    // 1 + 3 + 4 (2 skipped, stopped at 5)
    assert_eq!(value(&wb, "A2"), Value::Number(8.0));
}

#[test]
fn get_example() {
    // The help's \A: {GET CHOICE}, branch on d / m, otherwise beep and retry.
    let cells = [
        ("Z1", "'{INDICATE \"Choose (D)aily or (M)onthly\"}"),
        ("Z2", "'{GET CHOICE}"),
        ("Z3", "'{IF CHOICE=\"d\"}{BRANCH DAYS}"),
        ("Z4", "'{IF CHOICE=\"m\"}{BRANCH MONTHS}"),
        ("Z5", "'{BEEP}{BRANCH \\A}"),
        ("Y1", "'{LET PICKED;\"daily\"}"),
        ("Y3", "'{LET PICKED;\"monthly\"}"),
    ];
    let names = [
        ("\\A", "Z1"),
        ("CHOICE", "A1"),
        ("PICKED", "A2"),
        ("DAYS", "Y1"),
        ("MONTHS", "Y3"),
    ];
    let mut wb = book(&cells, &names);
    let mut host = Scripted::default();
    host.keys.extend(["x".to_string(), "M".to_string()]);
    run(&mut wb, &mut host, "Z1").unwrap();
    assert_eq!(text(&wb, "A2"), "monthly");
    assert_eq!(host.beeps, 1);
}

#[test]
fn prompts_menus_and_errors() {
    let cells = [
        ("Z1", "'{GET-LABEL \"Name?\";A1}{GET-NUMBER \"Cost?\";A2}"),
        ("Z2", "'{MENUBRANCH MENU}"),
        ("M1", "'Add"),
        ("N1", "'Quit"),
        ("M2", "'Add one"),
        ("N2", "'Stop"),
        ("M3", "'{LET A3;A2+1}"),
        ("N3", "'{QUIT}"),
    ];
    let mut wb = book(&cells, &[("MENU", "M1")]);
    let mut host = Scripted::default();
    host.answers
        .extend([Some("Ann".to_string()), Some("2*21".to_string())]);
    host.menu_choices.push_back(Some(0));
    run(&mut wb, &mut host, "Z1").unwrap();
    assert_eq!(text(&wb, "A1"), "Ann");
    assert_eq!(value(&wb, "A2"), Value::Number(42.0));
    assert_eq!(value(&wb, "A3"), Value::Number(43.0));
    assert!(host.shown.contains(&"Add Quit".to_string()));

    // {ONERROR} catches a failing command and records the message.
    let cells = [
        ("Z1", "'{ONERROR FIX;MSG}{PUT COSTS;0;9;1}"),
        ("Y1", "'{LET A1;\"recovered\"}"),
    ];
    let mut wb = book(&cells, &[("FIX", "Y1"), ("MSG", "A2"), ("COSTS", "A5..B6")]);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(text(&wb, "A1"), "recovered");
    assert!(text(&wb, "A2").contains("PUT"));

    // Unknown, unsupported, and endless.
    let mut wb = book(&[("Z1", "'{NOSUCH}")], &[]);
    let e = run(&mut wb, &mut Scripted::default(), "Z1").unwrap_err();
    assert_eq!(e.kind, ErrorKind::Unknown("NOSUCH".into()));
    let mut wb = book(&[("Z1", "'{CHART-NEW A1}")], &[]);
    let e = run(&mut wb, &mut Scripted::default(), "Z1").unwrap_err();
    assert!(matches!(e.kind, ErrorKind::Unsupported(_)));
    let mut wb = book(&[("Z1", "'{BRANCH Z1}")], &[]);
    let e = run(&mut wb, &mut Scripted::default(), "Z1").unwrap_err();
    assert!(matches!(e.kind, ErrorKind::StepLimit(_)));
}

#[test]
fn literal_braces_and_comments() {
    let mut wb = book(&[("Z1", "'{-- a comment}a{{}b{}}c{~}~")], &[]);
    run(&mut wb, &mut Scripted::default(), "Z1").unwrap();
    assert_eq!(
        wb.get(a("A1")),
        Some(&Cell::Label {
            prefix: LabelPrefix::Left,
            text: "a{b}c~".into()
        })
    );
}
