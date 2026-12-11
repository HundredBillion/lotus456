//! `styledemo OUTDIR [SAMPLE.123]`: write `new.123`, a new workbook styled
//! by Lotus 456 (bold, italic, colours, fills, borders), and, given a
//! sample, `restyled.123` with more styles added on top of its own. For
//! checking in 1-2-3 that it accepts styles Lotus 456 makes. `new.123`
//! also has two macros, \N ({GET-LABEL}) and \M ({MENUBRANCH}).
use lotus_file::colors::{Fill, Line, LineStyle};
use lotus_file::{Address, Block, Cell, Edges, LabelPrefix, StyleChange, Workbook};

fn b(s: &str, e: &str) -> Block {
    Block::new(s.parse().unwrap(), e.parse().unwrap())
}

fn decorate(wb: &mut Workbook) {
    let solid = |c| {
        Some(Fill {
            pattern_color: 0xEF,
            background: c,
            pattern: 2,
        })
    };
    wb.restyle(b("A:B2", "A:E2"), StyleChange::Bold(true));
    wb.restyle(b("A:B2", "A:E2"), StyleChange::Fill(solid(0x5F)));
    wb.restyle(b("A:B3", "A:B6"), StyleChange::Italic(true));
    wb.restyle(b("A:C3", "A:E6"), StyleChange::Color(0x98));
    wb.restyle(b("A:E6", "A:E6"), StyleChange::Fill(solid(0x32)));
    wb.restyle(b("A:B8", "A:B8"), StyleChange::Size(18));
    wb.restyle(b("A:B8", "A:B8"), StyleChange::Color(0x81));
    let thin = Line {
        color: 0xEF,
        style: LineStyle::Thin,
    };
    let thick = Line {
        color: 0x81,
        style: LineStyle::Thick,
    };
    wb.set_borders(b("A:B2", "A:E6"), Edges::All, Some(thin));
    wb.set_borders(b("A:B2", "A:E6"), Edges::Outline, Some(thick));
    wb.set_borders(
        b("A:B8", "A:D8"),
        Edges::Bottom,
        Some(Line {
            color: 0xEF,
            style: LineStyle::Double,
        }),
    );
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::Path::new(&a[0]);
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    let put = |wb: &mut Workbook, at: &str, c: Cell| wb.set(at.parse::<Address>().unwrap(), c);
    let label = |t: &str| Cell::Label {
        prefix: LabelPrefix::Left,
        text: t.into(),
    };
    for (i, h) in ["Region", "Q1", "Q2", "Q3"].iter().enumerate() {
        put(
            &mut wb,
            &format!("A:{}2", (b'B' + i as u8) as char),
            label(h),
        );
    }
    for (r, name) in ["North", "South", "East", "West"].iter().enumerate() {
        put(&mut wb, &format!("A:B{}", r + 3), label(name));
        for c in 0..3u8 {
            put(
                &mut wb,
                &format!("A:{}{}", (b'C' + c) as char, r + 3),
                Cell::Number((r * 10 + c as usize) as f64),
            );
        }
    }
    put(&mut wb, "A:B8", label("Styled in Lotus 456"));
    // Two macros for trying the app's macro dialogs.
    for (at, t) in [
        ("A:H2", "{GET-LABEL \"Your name?\";B10}"),
        ("A:H4", "{MENUBRANCH J4}"),
        ("A:J4", "Hello"),
        ("A:K4", "Goodbye"),
        ("A:J5", "Put Hello in B11"),
        ("A:K5", "Put Goodbye in B11"),
        ("A:J6", "{LET B11;\"Hello\"}"),
        ("A:K6", "{LET B11;\"Goodbye\"}"),
    ] {
        put(&mut wb, at, label(t));
    }
    for (name, at) in [("\\N", "A:H2"), ("\\M", "A:H4")] {
        let at: Address = at.parse().unwrap();
        wb.names.push(lotus_file::NamedRange {
            name: name.into(),
            start: at,
            end: at,
        });
    }
    decorate(&mut wb);
    std::fs::write(
        out.join("new.123"),
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();
    if let Some(sample) = a.get(1) {
        let mut wb = lotus_file::read(&std::fs::read(sample).unwrap())
            .unwrap()
            .workbook;
        decorate(&mut wb);
        lotus_calc::commands::store_values(&mut wb);
        std::fs::write(
            out.join("restyled.123"),
            lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
        )
        .unwrap();
    }
}
