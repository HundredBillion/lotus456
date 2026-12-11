//! Long chains of formulas, each depending on the one above.

use lotus_calc::{entry::parse_entry, Engine, Value};
use lotus_file::{Address, Workbook};

const ROWS: u16 = 20000;

fn set(wb: &mut Workbook, row: u16, text: &str) {
    let at = Address::new(0, 0, row);
    wb.set(at, parse_entry(text, at).unwrap().cell);
}

fn last() -> Address {
    Address::new(0, 0, ROWS - 1)
}

#[test]
fn a_chain_thousands_of_rows_long_is_calculated() {
    let mut wb = Workbook::default();
    set(&mut wb, 0, "1");
    for r in 1..ROWS {
        set(&mut wb, r, &format!("+A{r}+1"));
    }
    assert_eq!(Engine::new(&wb).value(last()), Value::Number(ROWS as f64));
}

#[test]
fn a_running_total_thousands_of_rows_long_is_calculated() {
    let mut wb = Workbook::default();
    set(&mut wb, 0, "1");
    for r in 1..ROWS {
        set(&mut wb, r, &format!("@IF(A{r}>0;A{r}+1;0)"));
    }
    let eng = Engine::new(&wb);
    assert_eq!(eng.value(last()), Value::Number(ROWS as f64));
    assert_eq!(eng.value(Address::new(0, 0, 99)), Value::Number(100.0));
}

#[test]
fn a_long_circle_ends_with_the_saved_value() {
    // A1 refers to the last row, which refers back down to A1: the cell that
    // closes the circle has no saved value, so the whole chain is ERR.
    let mut wb = Workbook::default();
    set(&mut wb, 0, &format!("+A{ROWS}+1"));
    for r in 1..ROWS {
        set(&mut wb, r, &format!("+A{r}+1"));
    }
    let eng = Engine::new(&wb);
    assert_eq!(eng.value(last()), Value::Err);
    assert_eq!(eng.value(Address::new(0, 0, 5)), Value::Err);
}
