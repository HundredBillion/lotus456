//! 1-2-3 Classic's /Print menu in macros, written the way 1-2-3 users
//! wrote them (`/PPR...~G Q`). The menu stays open after each command
//! until Quit.

use lotus_file::{Address, Cell, LabelPrefix, Workbook};
use lotus_macro::{Runner, Scripted};

fn a(s: &str) -> Address {
    s.parse().unwrap()
}

/// A small table and the macro in column Z.
fn book(mac: &[&str]) -> Workbook {
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    let label = |t: &str| Cell::Label {
        prefix: LabelPrefix::Left,
        text: t.into(),
    };
    wb.set(a("A1"), label("Region"));
    wb.set(a("B1"), label("Sales"));
    wb.set(a("A2"), label("North"));
    wb.set(a("B2"), Cell::Number(120.0));
    wb.set(a("A3"), label("South"));
    wb.set(a("B3"), Cell::Number(95.0));
    for (i, line) in mac.iter().enumerate() {
        wb.set(Address::new(0, 25, i as u16), label(line));
    }
    wb
}

fn run(wb: &mut Workbook, host: &mut Scripted) -> Result<Address, lotus_macro::MacroError> {
    let mut r = Runner::new(wb, host, a("A1"));
    r.step_limit = 10_000;
    r.run(a("Z1")).map(|o| o.pointer)
}

#[test]
fn print_a_range_to_the_printer() {
    let mut wb = book(&["/PPRA1..B3~GQ"]);
    let mut host = Scripted::default();
    assert_eq!(run(&mut wb, &mut host).unwrap(), a("A1"));
    assert_eq!(host.printed, vec![1]);
}

#[test]
fn print_to_a_text_file_with_options() {
    // Options: no margins and unformatted (no headers or page breaks);
    // Options Quit goes back to the File menu, where Go prints.
    let mut wb = book(&["/PFreport~RA1..B3~OMN", "OUQGQ"]);
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    let text = String::from_utf8(host.files["report.prn"].clone()).unwrap();
    assert_eq!(
        text, "Region   Sales\nNorth         120\nSouth          95\n",
        "{text:?}"
    );
}

#[test]
fn header_and_formatted_pages() {
    let mut wb = book(&["/PFout.txt~RA1..B3~OH|Page #~QGQ"]);
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    let text = String::from_utf8(host.files["out.txt"].clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 66);
    assert_eq!(lines[2].trim(), "Page 1");
}

#[test]
fn encoded_writes_a_pdf_and_settings_are_remembered() {
    // The range set by the first /Print is used again by the second.
    let mut wb = book(&["/PEfirst~RA1..B3~Q", "/PEpages~GQ"]);
    let mut host = Scripted::default();
    run(&mut wb, &mut host).unwrap();
    assert!(host.files["pages.pdf"].starts_with(b"%PDF-"));
    assert!(!host.files.contains_key("first.pdf"));
}

#[test]
fn go_without_a_range_is_an_error() {
    let mut wb = book(&["/PPGQ"]);
    let mut host = Scripted::default();
    assert!(run(&mut wb, &mut host).is_err());
}
