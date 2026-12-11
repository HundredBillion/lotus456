//! Windows' decimal, thousands and list separators, as 1-2-3 9.8 follows
//! them: the probes analysis/scripts/probes/locale/num-{us,de,ch,fr}.out
//! (numbers.lss on numfmt.123 under Wine with each setting).

use lotus_calc::entry::{parse_entry, typed_contents};
use lotus_calc::intl::{scoped, Intl};
use lotus_calc::{display, Engine, Value};
use lotus_file::{Address, NumberFormat, Workbook};

fn intl(decimal: char, thousands: char, list: char) -> Intl {
    Intl {
        decimal,
        thousands,
        list,
        ..Default::default()
    }
}

fn de() -> Intl {
    intl(',', '.', ';')
}
fn ch() -> Intl {
    intl('.', '\'', ';')
}
fn fr() -> Intl {
    intl(',', ' ', ',')
}

fn show(n: f64, code: u8) -> String {
    display(&Value::Number(n), NumberFormat::from_code(code))
}

fn us_dollar() -> NumberFormat {
    NumberFormat {
        code: 0x82,
        flags: 0,
        extended: lotus_file::ExtendedFormat::US_DOLLAR,
    }
}

#[test]
fn numbers_show_the_systems_separators() {
    // Fixed, Scientific, Comma, Percent, General; US Dollar.
    let rows = |i: Intl| {
        scoped(i, || {
            vec![
                show(1234567.891, 0x02),
                show(1234567.891, 0x12),
                show(-1234.5, 0x42),
                show(1234567.891, 0x32),
                show(-1234.5, 0x71),
                display(&Value::Number(1234567.891), us_dollar()),
            ]
        })
    };
    assert_eq!(
        rows(de()),
        [
            "1234567,89",
            "1,23E+006",
            "(1.234,50)",
            "123456789,10%",
            "-1234,5",
            "$1.234.567,89"
        ]
    );
    assert_eq!(rows(ch())[2], "(1'234.50)");
    assert_eq!(rows(fr())[5], "$1 234 567,89");
    assert_eq!(rows(Intl::default())[2], "(1,234.50)");
}

/// What typing `text` gives: the contents 1-2-3 shows back, or None for
/// "Invalid expression".
fn typed(text: &str) -> Option<String> {
    let at = Address::new(0, 7, 0);
    let e = parse_entry(text, at).ok()?;
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    wb.set(at, e.cell);
    Some(typed_contents(&wb, at))
}

#[test]
fn typing_follows_the_system() {
    scoped(de(), || {
        assert_eq!(typed("1,5").as_deref(), Some("1,5"));
        assert_eq!(typed("1.5").as_deref(), Some("'1.5"));
        assert_eq!(typed("1.234,5").as_deref(), Some("1234,5"));
        assert_eq!(typed("+1,5*2").as_deref(), Some("1,5*2"));
        assert_eq!(typed("+1.5*2"), None);
        assert_eq!(typed("@SUM(1;2,5)").as_deref(), Some("@SUM(1;2,5)"));
        assert_eq!(typed("@SUM(1,5,2)"), None);
        assert_eq!(typed("12,5%").as_deref(), Some("0,125"));
        assert_eq!(typed("1,5E3").as_deref(), Some("1500"));
        assert_eq!(
            typed("@SUM(A1..A3;\"1.5\")").as_deref(),
            Some("@SUM(A1..A3;\"1.5\")")
        );
    });
    scoped(ch(), || {
        assert_eq!(typed("1,5").as_deref(), Some("'1,5"));
        assert_eq!(typed("+1.5*2").as_deref(), Some("1.5*2"));
        assert_eq!(typed("@SUM(1,5,2)"), None);
        assert_eq!(typed("@SUM(1;5;2)").as_deref(), Some("@SUM(1;5;2)"));
    });
    scoped(fr(), || {
        assert_eq!(typed("1.234,5").as_deref(), Some("'1.234,5"));
        assert_eq!(typed("@SUM(1;2,5)").as_deref(), Some("@SUM(1,2,5)"));
        assert_eq!(typed("@SUM(1,5;2)").as_deref(), Some("@SUM(1,5,2)"));
        assert_eq!(typed("@SUM(1,5,2)"), None);
    });
    scoped(Intl::default(), || {
        assert_eq!(typed("1,234.5").as_deref(), Some("1234.5"));
        assert_eq!(typed("@SUM(1;2,5)").as_deref(), Some("@SUM(1,2,5)"));
    });
}

fn calc(formula: &str) -> Value {
    let at = Address::new(0, 0, 0);
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    wb.set(at, parse_entry(formula, at).unwrap().cell);
    let eng = Engine::new(&wb);
    eng.value(at)
}

#[test]
fn string_and_value_follow_the_system() {
    scoped(de(), || {
        assert_eq!(calc("@STRING(1234,5;2)"), Value::Text("1234,50".into()));
        assert_eq!(calc("@VALUE(\"1,5\")"), Value::Number(1.5));
        assert_eq!(calc("@VALUE(\"1.234,5\")"), Value::Number(1234.5));
        assert_eq!(calc("@VALUE(\"1.5\")"), Value::Err);
    });
    scoped(fr(), || {
        assert_eq!(calc("@VALUE(\"1.234,5\")"), Value::Err);
    });
    assert_eq!(calc("@VALUE(\"1.5\")"), Value::Number(1.5));
}
