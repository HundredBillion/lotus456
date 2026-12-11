//! Print settings against files 1-2-3 9.8 saved (probes/print ps1, ps2:
//! a script set each setting and saved). The files are kept outside the
//! repository: point LOTUS456_PROBES at the probes folder.

use lotus_file::print::{fit, flags, what, PrintSetup};
use lotus_file::{Address, Cell, SaveFormat};

fn probe(name: &str) -> Option<Vec<u8>> {
    let root = std::env::var_os("LOTUS456_PROBES")?;
    Some(std::fs::read(std::path::Path::new(&root).join("print").join(name)).unwrap())
}

/// The 0x0400 and 0x0401 records, in order.
fn print_records(b: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let op = u16::from_le_bytes([b[i], b[i + 1]]);
        let n = u16::from_le_bytes([b[i + 2], b[i + 3]]) as usize;
        if op == 0x400 || op == 0x401 {
            out.push(b[i..i + 4 + n].to_vec());
        }
        if op == 0x01 {
            break;
        }
        i += 4 + n;
    }
    out
}

#[test]
fn reads_what_1_2_3_saved() {
    let Some(b) = probe("ps20.123") else {
        eprintln!("LOTUS456_PROBES not set; skipping");
        return;
    };
    let p = lotus_file::read(&b).unwrap().workbook.print;
    assert_eq!(p.margins, [1441, 1442, 1443, 1444]);
    assert!(p.landscape);
    assert_eq!((p.fit, p.scale), (fit::CUSTOM, 75));
    assert_eq!(p.pages, [1, 9999, 5]);
    let f = flags::GRID_LINES | flags::FRAME | flags::CENTER_ACROSS | flags::CENTER_DOWN;
    assert_eq!(p.flags & f, f);
    assert_eq!(p.what, what::SHEET);
    assert_eq!(p.texts, ["HL", "HC", "HR", "FL", "FC#", "FR@"]);
    assert_eq!(p.range.as_deref(), Some("A:A1..A:C5"));
    assert_eq!(p.column_titles.as_deref(), Some("A:A1..A:B1"));
    assert_eq!(p.row_titles.as_deref(), Some("A:A1..A:A2"));

    let p = lotus_file::read(&probe("pt8.123").unwrap())
        .unwrap()
        .workbook
        .print;
    assert_eq!(p.what, what::ALL_SHEETS);
    assert_eq!(p.pages, [2, 3, 1]);
    assert_eq!(p.flags & flags::ALL_PAGES, 0);
    assert_eq!(p.range.as_deref(), Some("A:B2..A:D9"));
    assert_eq!(p.column_titles.as_deref(), Some("A:B1..A:B7"));
    assert_eq!(p.row_titles.as_deref(), Some("A:A3..A:C4"));
    let blank = lotus_file::read(&probe("ps0.123").unwrap())
        .unwrap()
        .workbook;
    assert_eq!(blank.print, PrintSetup::default());
}

#[test]
fn saves_changed_settings() {
    let Some(b) = probe("ps20.123") else {
        return;
    };
    let mut wb = lotus_file::read(&b).unwrap().workbook;
    let same = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
    assert_eq!(print_records(&same), print_records(&b), "unchanged");

    let p = &mut wb.print;
    p.margins = [100, 200, 300, 400];
    p.landscape = false;
    p.texts[1] = "Page #".into();
    p.texts[3] = String::new();
    p.range = Some("A:B2..A:C3".into());
    p.row_titles = None;
    let saved = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
    let back = lotus_file::read(&saved).unwrap().workbook;
    assert_eq!(back.print, wb.print);

    // Inserting a row moves the ranges as it moves formulas.
    let mut wb = back;
    wb.insert_rows((0, 0), 0, 1).unwrap();
    assert_eq!(wb.print.range.as_deref(), Some("A:B3..A:C4"));
}

/// A new workbook: ranges get new range objects.
#[test]
fn new_workbook() {
    let mut wb = lotus_file::Workbook::default();
    wb.sheets.push(Default::default());
    wb.set(Address::new(0, 0, 0), Cell::Number(1.0));
    wb.print.range = Some("A:A1..A:C9".into());
    wb.print.what = what::SELECTION;
    wb.print.row_titles = Some("A:A1..A:A1".into());
    wb.print.texts[0] = "Left".into();
    let saved = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
    let back = lotus_file::read(&saved).unwrap().workbook;
    assert_eq!(back.print, wb.print);
    assert_eq!(back.get(Address::new(0, 0, 0)), Some(&Cell::Number(1.0)));
}
