//! `calcprobe OUT.123 FORMULAS.txt`: write a workbook whose `\A` macro (Z1
//! down) types each line of FORMULAS.txt into column A (A1 down), so
//! 1-2-3 calculates them when Ctrl+A is pressed, and saves them; `calcprobe --read SAVED.123
//! FORMULAS.txt` then prints, per line, the value 1-2-3 saved and the
//! value Lotus 456 calculates, marking the ones that differ.
use lotus_calc::{entry::parse_entry, Engine, Value};
use lotus_file::{Address, Cell, LabelPrefix, NamedRange, Workbook};

/// The formula lines; lines starting with `=` set up the sheet instead
/// (`=C1 text`, `=C2 12`, `=name SALES C1..E5`) and are not numbered.
fn lines(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('='))
        .map(str::to_string)
        .collect()
}

fn setup(path: &str, wb: &mut Workbook) {
    for l in std::fs::read_to_string(path).unwrap().lines() {
        let Some(l) = l.strip_prefix('=') else {
            continue;
        };
        let (what, rest) = l.split_once(' ').unwrap_or((l, ""));
        if what == "name" {
            let (name, range) = rest.split_once(' ').unwrap();
            let (a, b) = range.split_once("..").unwrap_or((range, range));
            let at = |s: &str| match lotus_file::parse::parse(s, Address::new(0, 0, 0)).unwrap() {
                lotus_file::formula::Expr::Cell(c) => c.addr,
                e => panic!("{s}: {e:?}"),
            };
            wb.names.push(NamedRange {
                name: name.into(),
                start: at(a),
                end: at(b),
            });
            continue;
        }
        let at = match lotus_file::parse::parse(what, Address::new(0, 0, 0)).unwrap() {
            lotus_file::formula::Expr::Cell(c) => c.addr,
            e => panic!("{what}: {e:?}"),
        };
        let cell = match rest.parse::<f64>() {
            Ok(n) => Cell::Number(n),
            Err(_) => Cell::Label {
                prefix: LabelPrefix::Left,
                text: rest.into(),
            },
        };
        wb.set(at, cell);
    }
}

/// English 1-2-3 saves Thai text as its TIS-620 bytes read as Western
/// European characters; turn those back into Thai.
fn thai(t: &str) -> String {
    t.chars()
        .map(|c| match c as u32 {
            0xA1..=0xFB => char::from_u32(c as u32 + 0x0D60).unwrap(),
            _ => c,
        })
        .collect()
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Text(x), Value::Text(y))
            if y.chars().any(|c| ('\u{0E01}'..='\u{0E5B}').contains(&c)) =>
        {
            thai(x) == *y
        }
        (Value::Number(x), Value::Number(y)) => {
            (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
        }
        _ => a == b,
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "--read" {
        let file = lotus_file::read(&std::fs::read(&a[1]).unwrap()).unwrap();
        let wb = &file.workbook;
        let eng = Engine::with_mode(wb, lotus_calc::Mode::Recalc);
        let mut differ = 0;
        for (r, text) in lines(&a[2]).iter().enumerate() {
            let at = Address::new(0, 0, r as u16);
            let saved = match wb.get(at) {
                Some(Cell::Formula {
                    cached: Some(n), ..
                }) => match n.to_bits() {
                    lotus_file::SAVED_ERR => Value::Err,
                    lotus_file::SAVED_NA => Value::Na,
                    _ => Value::Number(*n),
                },
                Some(Cell::Formula {
                    cached_text: Some(t),
                    ..
                }) => Value::Text(t.clone()),
                Some(Cell::Formula { .. }) => Value::Err,
                Some(Cell::Number(n)) => Value::Number(*n),
                Some(Cell::Label { text, .. }) => Value::Text(text.clone()),
                other => {
                    println!("?? {text}: {other:?}");
                    continue;
                }
            };
            let ours = eng.value(at);
            let mark = if same(&saved, &ours) {
                "  "
            } else {
                differ += 1;
                "!!"
            };
            println!("{mark} {text}  1-2-3={saved:?}  ours={ours:?}");
        }
        println!("{differ} differ");
        return;
    }
    // The formulas are typed in by the macro, so 1-2-3 calculates each one
    // as it is entered; A1 down starts empty. Each is checked first.
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    let label = |t: String| Cell::Label {
        prefix: LabelPrefix::Left,
        text: t,
    };
    for (r, text) in lines(&a[1]).iter().enumerate() {
        let at = Address::new(0, 0, r as u16);
        if std::env::var_os("CALCPROBE_UNCHECKED").is_none() {
            parse_entry(text, at).unwrap_or_else(|e| panic!("line {}: {text}: {e:?}", r + 1));
        }
        wb.set(
            Address::new(0, 25, r as u16),
            label(format!("{{GOTO}}A{}~{text}~", r + 1)),
        );
    }
    setup(&a[1], &mut wb);
    let z1 = Address::new(0, 25, 0);
    wb.names.push(NamedRange {
        name: "\\A".into(),
        start: z1,
        end: z1,
    });
    std::fs::write(
        &a[0],
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();
}
