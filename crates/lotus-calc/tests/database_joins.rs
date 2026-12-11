//! Database @functions with criteria formulas, criteria ranges and joins
//! over several tables, checked against the results real 1-2-3 9.8 gave
//! under Wine (`data/database-joins.tsv`, made with
//! `tools/wine/calc-probe.sh` from the same lines).

use lotus_calc::{Engine, Value};
use lotus_file::formula::Expr;
use lotus_file::parse::parse;
use lotus_file::{Address, Cell, LabelPrefix, NamedRange, Workbook};

fn address(s: &str) -> Address {
    match parse(s, Address::new(0, 0, 0)).unwrap() {
        Expr::Cell(c) => c.addr,
        e => panic!("{s}: {e:?}"),
    }
}

#[test]
fn as_1_2_3_calculates_them() {
    let data = include_str!("data/database-joins.tsv");
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    for l in data.lines().filter_map(|l| l.strip_prefix('=')) {
        let (what, rest) = l.split_once(' ').unwrap();
        if what == "name" {
            let (name, range) = rest.split_once(' ').unwrap();
            let (a, b) = range.split_once("..").unwrap();
            wb.names.push(NamedRange {
                name: name.into(),
                start: address(a),
                end: address(b),
            });
        } else {
            let cell = match rest.parse::<f64>() {
                Ok(n) => Cell::Number(n),
                Err(_) => Cell::Label {
                    prefix: LabelPrefix::Left,
                    text: rest.into(),
                },
            };
            wb.set(address(what), cell);
        }
    }
    let eng = Engine::new(&wb);
    let mut bad = Vec::new();
    let mut n = 0;
    for line in data.lines().filter(|l| l.contains('\t')) {
        let mut parts = line.split('\t');
        let (f, kind, want) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap_or(""),
        );
        n += 1;
        let got = eng
            .evaluate(f, Address::new(0, 0, 30))
            .unwrap_or_else(|e| panic!("{f}: {e}"));
        let ok = match (kind, &got) {
            ("number", Value::Number(x)) => {
                let w: f64 = want.parse().unwrap();
                (x - w).abs() <= 1e-9 * w.abs().max(1.0)
            }
            ("err", Value::Err) => true,
            _ => false,
        };
        if !ok {
            bad.push(format!("{f}: 1-2-3 {kind} {want}, Lotus 456 {got:?}"));
        }
    }
    assert!(n > 80, "only {n} results read");
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
}
