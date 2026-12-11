//! `probecolors SHELLNEW.123 OUTDIR`: write probe files for decoding
//! .123 colours, fills and borders by opening them in 1-2-3.
//!
//! - `borders.123`: layer 0x294 values. Columns B-F (every other column)
//!   set the first pair to red (0x81) with flags 0x40/0x80/0xC0, columns
//!   H-L the second pair to blue (0x98); rows 2-16 (every other row)
//!   carry line style 0-7 in the low bits.
//! - `fills.123`: column B background colours, column D text colours,
//!   columns F-L fill patterns 0-81 (pattern colour red, background
//!   blue), and rows A14-A21 variants of a bold title style.
use lotus_file::{Address, Cell, LabelPrefix, Layer, Ranges, Workbook};

fn label(wb: &mut Workbook, at: &str, t: &str) {
    wb.set(
        at.parse::<Address>().unwrap(),
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: t.into(),
        },
    );
}

/// A cell style record (0x1B subtype 4050) with id 0x50 << 8 | index.
fn style(index: u8, text: u16, fill: (u16, u16, u8)) -> Vec<u8> {
    let mut r = vec![0xD2, 0x0F, index, 0x50, 1, 0, 0, 0];
    let mut d = vec![
        0xFF, 0x00, 0x24, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x01, 0x2D, 0x00, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0,
    ];
    d[4..6].copy_from_slice(&text.to_le_bytes());
    d[16..18].copy_from_slice(&fill.0.to_le_bytes());
    d[18..20].copy_from_slice(&fill.1.to_le_bytes());
    d[20] = fill.2;
    r.extend_from_slice(&d);
    r
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let base = lotus_file::read(&std::fs::read(&a[0]).unwrap())
        .unwrap()
        .workbook;
    let out = std::path::Path::new(&a[1]);

    // Borders.
    let mut wb = base.clone();
    let mut r = Ranges::default();
    for (i, flag) in [0x40u8, 0x80, 0xC0].into_iter().enumerate() {
        for s in 0..8u8 {
            let row = 1 + 2 * s as u16;
            r.assign(
                1 + 2 * i as u8,
                row,
                row,
                Some(vec![0x81, flag | s, 0, 0, 0, 0, 0, 0]),
            );
            r.assign(
                7 + 2 * i as u8,
                row,
                row,
                Some(vec![0, 0, 0x98, flag | s, 0, 0, 0, 0]),
            );
        }
    }
    for s in 0..8 {
        label(&mut wb, &format!("A:A{}", 2 + 2 * s), &format!("s{s}"));
    }
    for (c, t) in [
        ("B", "r40"),
        ("D", "r80"),
        ("F", "rC0"),
        ("H", "b40"),
        ("J", "b80"),
        ("L", "bC0"),
    ] {
        label(&mut wb, &format!("A:{c}1"), t);
    }
    let mut values = std::collections::BTreeMap::new();
    values.insert(0u8, r);
    wb.layers.insert(
        0x294,
        Layer {
            header: None,
            tree: base.layers[&0x294].tree.clone(),
            values,
        },
    );
    std::fs::write(
        out.join("borders.123"),
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();

    // Fills and text colours.
    let mut wb = base.clone();
    let mut idx = 0x40u8;
    let mut add = |wb: &mut Workbook, at: &str, text: u16, fill: (u16, u16, u8), t: &str| {
        wb.style_records.push(style(idx, text, fill));
        let a: Address = at.parse().unwrap();
        wb.sheet_mut(0)
            .styles
            .assign(a.col, a.row, a.row, Some(0x5000 | idx as u16));
        label(wb, at, t);
        idx += 1;
    };
    for (i, bg) in [
        0x00u16, 0x5F, 0x9F, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0x81,
    ]
    .into_iter()
    .enumerate()
    {
        add(
            &mut wb,
            &format!("A:B{}", 2 + i),
            0xEF,
            (0xEF, bg, 2),
            &format!("bg{bg:02x}"),
        );
    }
    for (i, fg) in [0x00u16, 0x81, 0x98, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5]
        .into_iter()
        .enumerate()
    {
        add(
            &mut wb,
            &format!("A:D{}", 2 + i),
            fg,
            (0xEF, 0x00, 2),
            &format!("WWWW{fg:02x}"),
        );
    }
    for p in 0..16u8 {
        add(
            &mut wb,
            &format!("A:F{}", 2 + p as u16),
            0xEF,
            (0x81, 0x98, p),
            &format!("p{p}"),
        );
    }
    for p in 16..82u8 {
        let (col, row) = (
            ["H", "J", "L"][(p as usize - 16) / 22],
            2 + (p as u16 - 16) % 22,
        );
        add(
            &mut wb,
            &format!("A:{col}{row}"),
            0xEF,
            (0x81, 0x98, p),
            &format!("p{p}"),
        );
    }
    // Attributes: ssdn15en's A1 title style, one field changed at a time.
    let a1: [u8; 27] = [
        0xFF, 0x00, 0xDE, 0x01, 0xEF, 0x00, 0xFF, 0xFF, 0x01, 0x00, 0xFE, 0xFF, 0x03, 0x02, 0x10,
        0x0E, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let variants: [(&str, usize, &[u8]); 8] = [
        ("as is", 0, &[]),
        ("size 0124", 2, &[0x24, 0x01]),
        ("size 013e", 2, &[0x3E, 0x01]),
        ("size ffff", 2, &[0xFF, 0xFF]),
        ("size 0109", 2, &[0x09, 0x01]),
        ("size 0190", 2, &[0x90, 0x01]),
        ("size 0160", 2, &[0x60, 0x01]),
        ("attr 0004", 8, &[0x04, 0x00, 0xFB, 0xFF]),
    ];
    for (row, (name, at, bytes)) in (14u16..).zip(variants) {
        let mut d = a1;
        d[at..at + bytes.len()].copy_from_slice(bytes);
        let mut r = vec![0xD2, 0x0F, idx, 0x50, 1, 0, 0, 0];
        r.extend_from_slice(&d);
        wb.style_records.push(r);
        let a: Address = format!("A:A{row}").parse().unwrap();
        wb.sheet_mut(0)
            .styles
            .assign(a.col, a.row, a.row, Some(0x5000 | idx as u16));
        label(&mut wb, &format!("A:A{row}"), name);
        idx += 1;
    }
    std::fs::write(
        out.join("fills.123"),
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();
}
