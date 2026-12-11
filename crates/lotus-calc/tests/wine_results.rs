//! Results real Lotus 1-2-3 9.8 gave under Wine for formulas typed into it
//! (`tools/wine/calc-probe.sh`), checked without Wine. `data/wine-results.tsv`
//! holds about 680 of them: @CONVERT, the Thai and Japanese functions,
//! @RADIX, the distributions, bonds and day counts, and the help's
//! constant examples, and comparisons. Numbers must agree to 1e-14
//! (relative): the distributions use 1-2-3's own routines, so only the
//! last bit of a logarithm or exponential may differ; the same goes for
//! the searches in @IRATE, @YIELD and the inverse distributions, which
//! stop where 1-2-3's do.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Workbook};

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * a.abs().max(b.abs()).max(1.0)
}

#[test]
fn every_saved_result_matches() {
    let wb = Workbook::default();
    let eng = Engine::new(&wb);
    let data = include_str!("data/wine-results.tsv");
    let mut bad = Vec::new();
    let mut n = 0;
    for line in data
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let mut parts = line.splitn(3, '\t');
        let (f, kind, want) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap_or(""),
        );
        n += 1;
        // Each formula as if typed into a cell of its own.
        let got = eng
            .evaluate(f, Address::new(0, 0, 0))
            .unwrap_or_else(|e| panic!("{f}: {e}"));
        let tol = 1e-14;
        let ok = match (kind, &got) {
            ("number", Value::Number(x)) => close(*x, want.parse().unwrap(), tol),
            ("text", Value::Text(t)) => t == want,
            ("err", Value::Err) | ("na", Value::Na) => true,
            _ => false,
        };
        if !ok {
            bad.push(format!("{f}: 1-2-3 {kind} {want}, Lotus 456 {got:?}"));
        }
    }
    assert!(n > 600, "only {n} results read");
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
}

/// @SUBTOTALX over A1..A5 = 1, 2, 'x, 4, @NA, as typed into 1-2-3.
#[test]
fn subtotalx() {
    let mut wb = Workbook::default();
    for (row, text) in ["1", "2", "'x", "4", "@NA"].iter().enumerate() {
        let at = Address::new(0, 0, row as u16);
        wb.set(at, lotus_calc::entry::parse_entry(text, at).unwrap().cell);
    }
    let eng = Engine::new(&wb);
    let n = Value::Number;
    for (f, want) in [
        ("@SUBTOTALX(0;A1..A5)", Value::Err),
        ("@SUBTOTALX(0;A1..A2;A4)", Value::Err),
        ("@SUBTOTALX(1;A1..A5)", Value::Na),
        ("@SUBTOTALX(1;A1..A2;A4)", n(2.3333333333333335)),
        ("@SUBTOTALX(2;A1..A5)", n(4.0)),
        ("@SUBTOTALX(2;A1..A2;A4)", n(3.0)),
        ("@SUBTOTALX(3;A1..A5)", n(5.0)),
        ("@SUBTOTALX(3;A1..A2;A4)", n(3.0)),
        ("@SUBTOTALX(4;A1..A5)", Value::Na),
        ("@SUBTOTALX(4;A1..A2;A4)", n(4.0)),
        ("@SUBTOTALX(5;A1..A5)", Value::Na),
        ("@SUBTOTALX(5;A1..A2;A4)", n(1.0)),
        ("@SUBTOTALX(6;A1..A5)", Value::Na),
        ("@SUBTOTALX(6;A1..A2;A4)", n(8.0)),
        ("@SUBTOTALX(7;A1..A5)", Value::Na),
        ("@SUBTOTALX(7;A1..A2;A4)", n(1.5275252316519468)),
        ("@SUBTOTALX(8;A1..A5)", Value::Na),
        ("@SUBTOTALX(8;A1..A2;A4)", n(1.247219128924647)),
        ("@SUBTOTALX(9;A1..A5)", Value::Na),
        ("@SUBTOTALX(9;A1..A2;A4)", n(7.0)),
        ("@SUBTOTALX(10;A1..A5)", Value::Na),
        ("@SUBTOTALX(10;A1..A2;A4)", n(2.3333333333333335)),
        ("@SUBTOTALX(11;A1..A5)", Value::Na),
        ("@SUBTOTALX(11;A1..A2;A4)", n(1.5555555555555556)),
        ("@SUBTOTALX(12;A1..A5)", Value::Err),
        ("@SUBTOTALX(12;A1..A2;A4)", Value::Err),
        ("@SUBTOTALX(1.9;A1..A5)", Value::Na),
        ("@SUBTOTALX(1.9;A1..A2;A4)", n(2.3333333333333335)),
        ("@SUBTOTALX(\"x\";A1..A4)", Value::Err),
    ] {
        let got = eng.evaluate(f, Address::new(0, 1, 0)).unwrap();
        match (&got, &want) {
            (Value::Number(a), Value::Number(b)) => assert!(close(*a, *b, 1e-12), "{f}: {got:?}"),
            _ => assert_eq!(got, want, "{f}"),
        }
    }
}

/// Lookups compare as 1-2-3's operators do, within 2^-52: C2 holds
/// 0.30000000000000004 and is found for 0.3, as 1-2-3 9.8 finds it.
#[test]
fn lookups_are_fuzzy() {
    let mut wb = Workbook::default();
    // Columns C and D (2 and 3), rows 1 to 3.
    for (col, row, v) in [
        (2, 0, 0.1),
        (2, 1, 0.30000000000000004),
        (2, 2, 0.5),
        (3, 0, 10.0),
        (3, 1, 20.0),
        (3, 2, 30.0),
    ] {
        wb.set(Address::new(0, col, row), lotus_file::Cell::Number(v));
    }
    let eng = Engine::new(&wb);
    for (f, want) in [
        ("@MATCH(0.3;C1..C3;0)", 1.0),
        ("@VLOOKUP(0.3;C1..D3;1)", 20.0),
        ("@COUNTIF(C1..C3;0.3)", 1.0),
        ("@COUNTIF(C1..C3;\"=0.3\")", 1.0),
        ("@SUMIF(C1..C3;0.3;D1..D3)", 20.0),
        ("@INDEX(D1..D3;0;@MATCH(0.3;C1..C3;1))", 20.0),
    ] {
        let got = eng.evaluate(f, Address::new(0, 0, 0)).unwrap();
        assert_eq!(got, Value::Number(want), "{f}");
    }
}

/// Labels in other scripts, written by Lotus 456 (LMBCS group 0x14 where
/// needed) and read by 1-2-3 9.8, which measured them and gave these
/// @LENGTHs and LMBCS @CODEs.
#[test]
fn text_in_other_scripts() {
    let mut wb = Workbook::default();
    let labels = [
        "日本語",
        "ภาษาไทย",
        "Привет",
        "αβγ",
        "שלום",
        "中文",
        "Ünïcødé",
        "€",
    ];
    for (row, text) in labels.iter().enumerate() {
        wb.set(
            Address::new(0, 2, row as u16),
            lotus_file::Cell::Label {
                prefix: lotus_file::LabelPrefix::Left,
                text: text.to_string(),
            },
        );
    }
    let eng = Engine::new(&wb);
    for (f, want) in [
        ("@LENGTH(C1)", 3.0),
        ("@LENGTH(C2)", 7.0),
        ("@LENGTH(C3)", 6.0),
        ("@LENGTH(C4)", 3.0),
        ("@LENGTH(C5)", 4.0),
        ("@LENGTH(C6)", 2.0),
        ("@LENGTH(C7)", 7.0),
        ("@LENGTH(C8)", 1.0),
        ("@CODE(C1)", 1336805.0),
        ("@CODE(C2)", 1314336.0),
        ("@CODE(C3)", 1311775.0),
        ("@CODE(C4)", 726.0),
        ("@CODE(C5)", 1312233.0),
        ("@CODE(C7)", 154.0),
        ("@CODE(C8)", 1319084.0),
    ] {
        let got = eng.evaluate(f, Address::new(0, 0, 0)).unwrap();
        assert_eq!(got, Value::Number(want), "{f}");
    }
    // And they survive Lotus 456 saving and reading them.
    let bytes = lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap();
    let back = lotus_file::read(&bytes).unwrap().workbook;
    for (row, text) in labels.iter().enumerate() {
        match back.get(Address::new(0, 2, row as u16)) {
            Some(lotus_file::Cell::Label { text: t, .. }) => assert_eq!(t, text),
            other => panic!("{text}: {other:?}"),
        }
    }
}
