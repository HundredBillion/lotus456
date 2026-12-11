//! `chartprobe OUT.123 MACRO...`: write a workbook with a small table
//! (A1..E5: quarters across, regions down) and the macro lines given as
//! `\A` (from H10 down), for making charts in 1-2-3 by pressing Ctrl+A and
//! decoding how it saves them.
use lotus_file::{Address, Cell, LabelPrefix, NamedRange, Workbook};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    let label = |t: &str| Cell::Label {
        prefix: LabelPrefix::Left,
        text: t.into(),
    };
    for (i, q) in ["Q1", "Q2", "Q3", "Q4"].iter().enumerate() {
        wb.set(Address::new(0, 1 + i as u8, 0), label(q));
    }
    for (r, name) in ["North", "South", "East", "West"].iter().enumerate() {
        wb.set(Address::new(0, 0, 1 + r as u16), label(name));
        for c in 0..4u8 {
            let v = 10.0 * (r as f64 + 1.0) + 3.0 * c as f64;
            wb.set(Address::new(0, 1 + c, 1 + r as u16), Cell::Number(v));
        }
    }
    for (i, line) in a[1..].iter().enumerate() {
        wb.set(Address::new(0, 7, 9 + i as u16), label(line));
    }
    let at = Address::new(0, 7, 9);
    wb.names.push(NamedRange {
        name: "\\A".into(),
        start: at,
        end: at,
    });
    std::fs::write(
        &a[0],
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();
}
