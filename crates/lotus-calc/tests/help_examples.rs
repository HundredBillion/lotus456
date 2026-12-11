//! The examples in 1-2-3 9.8's @function help (`atfunhlp.txt`), as tests.
//! Each expected value is compared at the precision the help prints it.

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Cell, LabelPrefix, NamedRange, Workbook};

/// A workbook from (address, entry) pairs: numbers, formulas (starting
/// with + @ or =) and labels, plus named ranges.
fn book(cells: &[(&str, &str)], names: &[(&str, &str)]) -> Workbook {
    let mut wb = Workbook::default();
    for &(at, entry) in cells {
        let a: Address = at.parse().unwrap();
        while wb.sheets.len() <= a.sheet as usize {
            wb.sheets.push(Default::default());
        }
        let cell = if let Ok(n) = entry.parse::<f64>() {
            Cell::Number(n)
        } else if entry.starts_with(['+', '@', '=']) {
            Cell::Formula {
                expr: Ok(lotus_file::parse::parse(entry, a).unwrap()),
                cached: None,
                cached_text: None,
                raw: vec![],
            }
        } else {
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: entry.to_string(),
            }
        };
        wb.sheets[a.sheet as usize]
            .cells
            .insert((a.row, a.col), cell);
    }
    if wb.sheets.is_empty() {
        wb.sheets.push(Default::default());
    }
    for &(name, range) in names {
        let (s, e) = range.split_once("..").unwrap_or((range, range));
        wb.names.push(NamedRange {
            name: name.into(),
            start: s.parse().unwrap(),
            end: e.parse().unwrap(),
        });
    }
    wb
}

/// A column of values starting at `at` (e.g. "A1").
fn column(at: &str, values: &[&str]) -> Vec<(String, String)> {
    let a: Address = at.parse().unwrap();
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                Address::new(a.sheet, a.col, a.row + i as u16).to_string(),
                v.to_string(),
            )
        })
        .collect()
}

fn owned(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

fn eval(wb: &Workbook, formula: &str) -> Value {
    Engine::new(wb)
        .evaluate(formula, Address::new(0, 25, 9998))
        .unwrap_or_else(|e| panic!("{formula}: {e}"))
}

/// The value rounded to the decimals `want` is written with.
fn check(wb: &Workbook, formula: &str, want: &str) {
    match eval(wb, formula) {
        Value::Number(n) => {
            let w: f64 = want.parse().unwrap();
            let decimals = want.split_once('.').map_or(0, |(_, f)| f.len()) as i32;
            let f = 10f64.powi(decimals);
            let tol = 0.5 / f + 1e-12 * w.abs();
            assert!(
                ((n * f).round() / f - w).abs() <= tol,
                "{formula} = {n}, help says {want}"
            );
        }
        Value::Text(t) => assert_eq!(t, want, "{formula}"),
        other => panic!("{formula} = {other:?}, help says {want}"),
    }
}

fn empty() -> Workbook {
    book(&[], &[])
}

#[test]
fn math() {
    let wb = empty();
    for (f, want) in [
        ("@ACOT(1.732051)", "0.523599"),
        ("@ACOTH(2)", "0.549306"),
        ("@ACSC(1.743447)", "0.610865"),
        ("@ACSCH(1.54)", "0.61068"),
        ("@ASEC(2)", "1.047198"),
        ("@ASECH(0.5)", "1.316958"),
        ("@COTH(@DEGTORAD(30))", "2.081283"),
        ("@CSCH(@DEGTORAD(30))", "1.825306"),
        ("@SECH(@DEGTORAD(30))", "0.87701"),
        ("@EXP2(0.7)", "0.612626"),
        ("@FACTLN(0)", "0"),
        ("@FACTLN(5)", "4.787492"),
        ("@GAMMA(0.5)", "1.772454"),
        ("@GAMMA(5)", "24"),
        ("@GAMMALN(0.5)", "0.572365"),
        ("@GAMMALN(5)", "3.178054"),
        ("@BETA(0.5;0.5)", "3.141593"),
        ("@COMBIN(5;3)", "10"),
        ("@PERMUT(5;3)", "60"),
        ("@MOD(9;4)", "1"),
        ("@MODULO(9;4)", "1"),
        ("@MOD(-14;3)", "-2"),
        ("@MODULO(-14;3)", "1"),
        ("@ROUNDM(25.37;0.05;1)", "25.40"),
        ("@ROUNDM(25.37;0.05;-1)", "25.35"),
    ] {
        check(&wb, f, want);
    }
    let wb = book(
        &[("A1", "0.2"), ("A2", "0.7"), ("A3", "1.3")],
        &[("DATA", "A1..A3")],
    );
    check(&wb, "@SERIESSUM(3.5;2;1;DATA)", "227.5438");
}

const SCORES: [&str; 10] = ["87", "85", "90", "80", "82", "92", "79", "85", "95", "86"];

#[test]
fn ranks_and_percentiles() {
    let wb = book(&owned(&column("A1", &SCORES)), &[("SCORES", "A1..A10")]);
    check(&wb, "@LARGE(SCORES;3)", "90");
    check(&wb, "@SMALL(SCORES;3)", "82");
    check(&wb, "@PRANK(90;SCORES)", "0.78");
    check(&wb, "@PERCENTILE(0.9;SCORES)", "92.3");

    let data = column("A1", &["34", "12", "60", "128", "67", "350", "206"]);
    let wb = book(&owned(&data), &[("DATA", "A1..A7")]);
    for (f, want) in [
        ("@QUARTILE(0;DATA)", "12"),
        ("@QUARTILE(1;DATA)", "47"),
        ("@QUARTILE(2;DATA)", "67"),
        ("@QUARTILE(3;DATA)", "167"),
        ("@QUARTILE(4;DATA)", "350"),
        ("@DECILE(0;DATA)", "12.0"),
        ("@DECILE(1;DATA)", "25.2"),
        ("@DECILE(2;DATA)", "39.2"),
    ] {
        check(&wb, f, want);
    }

    let sales = column("A1", &["5000", "4900", "5150", "4800", "4900"]);
    let wb = book(&owned(&sales), &[("SALES", "A1..A5")]);
    check(&wb, "@RANK(4900;SALES)", "3");
    check(&wb, "@RANK(4900;SALES;1)", "2");
}

#[test]
fn moments_and_regression() {
    let wb = empty();
    check(&wb, "@MODE(3;1;4;5;5)", "5");

    let a = column("A1", &["-62", "7", "18", "6", "14", "965"]);
    check(&book(&owned(&a), &[]), "@TRIMMEAN(A1..A6;0.4)", "11.25");

    let t = column("A1", &["2", "6", "8", "5", "3", "9", "1", "2"]);
    check(
        &book(&owned(&t), &[("TEST", "A1..A8")]),
        "@SEMEAN(TEST)",
        "1.052209",
    );

    let k = column("A1", &["2", "5", "5", "9", "1", "2", "4"]);
    let wb = book(&owned(&k), &[("DATA", "A1..A7")]);
    check(&wb, "@KURTOSIS(DATA;1)", "1.021488");
    check(&wb, "@KURTOSIS(DATA)", "-0.32438");
    let s = column("A1", &["2", "5", "6", "9", "1", "2", "4"]);
    check(
        &book(&owned(&s), &[("DATA", "A1..A7")]),
        "@SKEWNESS(DATA)",
        "0.584816",
    );

    // Heights and weights (help, @COV and @CORREL).
    let h = [
        "190.50", "187.96", "175.26", "175.26", "180.34", "180.34", "187.96", "172.72", "177.80",
        "179.07",
    ];
    let w = [
        "72.73", "86.36", "68.18", "76.37", "77.27", "72.73", "75.00", "68.18", "70.46", "86.36",
    ];
    let mut cells = column("A2", &h);
    cells.extend(column("B2", &w));
    let wb = book(&owned(&cells), &[]);
    check(&wb, "@COV(A2..A11;B2..B11)", "13.8872");
    check(&wb, "@CORREL(A2..A11;B2..B11)", "0.384947");

    let mut cells = column("A1", &["3", "4", "8", "9", "2", "7", "6"]);
    cells.extend(column("B1", &["5", "4", "13", "15", "3", "8", "7"]));
    check(
        &book(&owned(&cells), &[]),
        "@RSQ(A1..A7;B1..B7)",
        "0.8766536",
    );

    let mut cells = column("A1", &["2", "3", "9", "1", "8", "7", "5"]);
    cells.extend(column("B1", &["6", "5", "11", "7", "5", "4", "4"]));
    check(
        &book(&owned(&cells), &[]),
        "@STEYX(A1..A7;B1..B7)",
        "3.305719",
    );

    let mut cells = column("A1", &["250", "545", "550", "450", "605", "615"]);
    cells.extend(column("B1", &["3", "5", "5", "6", "6", "7"]));
    let wb = book(
        &owned(&cells),
        &[("YRANGE", "A1..A6"), ("XRANGE", "B1..B6")],
    );
    check(&wb, "@FORECAST(-1;YRANGE;XRANGE)", "-26.786");
    check(&wb, "@FORECAST(0;YRANGE;XRANGE)", "56.786");
}

#[test]
fn pairs_of_ranges() {
    let mut cells = column("A1", &["5", "4", "7"]);
    cells.extend(column("B1", &["3", "4", "8"]));
    let wb = book(&owned(&cells), &[("TUES", "A1..A3"), ("WED", "B1..B3")]);
    check(&wb, "@SUMXMY2(TUES;WED)", "5");

    let mut cells = column("A1", &["1", "2", "3", "4"]);
    cells.extend(column("B1", &["2", "3", "4", "5"]));
    let wb = book(&owned(&cells), &[("TUES", "A1..A4"), ("WED", "B1..B4")]);
    check(&wb, "@SUMX2MY2(TUES;WED)", "-24");

    let mut cells = column("A1", &["25000", "34580", "77325"]);
    cells.extend(column("B1", &["0.04", "0.05", "0.04"]));
    let wb = book(&owned(&cells), &[("SOLD", "A1..A3"), ("COMM", "B1..B3")]);
    check(&wb, "@WEIGHTAVG(SOLD;COMM)", "44784.62");
}

#[test]
fn conditional_counts_and_sums() {
    let d1 = column("A1", &["-20", "-10", "0", "10", "20", "30", "40", "50"]);
    let mut cells = d1.clone();
    cells.extend(column(
        "B1",
        &["1", "1000", "3", "cat", "canary", "camel", "dog"],
    ));
    cells.extend(column("C1", &["10", "20", "30", "40", "50", "60", "70"]));
    let wb = book(
        &owned(&cells),
        &[
            ("DATA1", "A1..A8"),
            ("DATA2", "B1..B7"),
            ("DATA3", "C1..C7"),
        ],
    );
    check(&wb, "@COUNTIF(DATA1;\"<=10\")", "4");
    check(&wb, "@COUNTIF(DATA2;\">=cat\")", "2");
    check(&wb, "@COUNTIF(DATA2;\"=ca*\")", "3");
    check(&wb, "@SUMIF(DATA1;\"<10\")", "-30");
    check(&wb, "@SUMIF(DATA2;\"=ca*\";DATA3)", "150");

    let mut cells = column("A1", &["1", "", "", "x", "5", "6", "7", "8", "9", "10"]);
    cells.retain(|(_, v)| !v.is_empty());
    check(&book(&owned(&cells), &[]), "@COUNTBLANK(A1..A10)", "2");

    let wb = empty();
    check(&wb, "@ISBETWEEN(123;100;200)", "1");
    check(&wb, "@ISBETWEEN(\"ABC\";\"AAA\";\"BBB\")", "1");
    check(&wb, "@ISBETWEEN(100;100;200;0)", "1");
    check(&wb, "@ISBETWEEN(100;100;200;3)", "0");
}

#[test]
fn positions_and_references() {
    let wb = book(&[], &[("SCORES", "B3..C45"), ("Q_2", "B:B3..E:C45")]);
    check(&wb, "@COLUMN(D9..J25)", "4");
    check(&wb, "@COLUMN(SCORES)", "2");
    check(&wb, "@SHEET(Q_2)", "2");
    check(&wb, "@ROW(SCORES)", "3");

    let nsum = column(
        "B5",
        &["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11"],
    );
    // B6 + B9 + B12 + B15 = 2 + 5 + 8 + 11
    check(&book(&owned(&nsum), &[]), "@NSUM(1;3;B5..B15)", "26");
}

#[test]
fn dates() {
    let wb = empty();
    for (f, want) in [
        ("@DATEDIF(@DATE(90;2;15);@DATE(93;9;15);\"m\")", "43"),
        ("@DATEDIF(@DATE(90;2;15);@DATE(93;9;15);\"md\")", "0"),
        ("@DATEDIF(@DATE(90;2;15);@DATE(93;9;15);\"ym\")", "7"),
        ("@DAYS(@DATE(93;4;16);@DATE(93;9;25))", "159"),
        ("@DAYS(@DATE(93;4;16);@DATE(93;9;25);1)", "162"),
        ("@NEXTMONTH(@DATE(94;4;7);1;2)", "34485"),
        ("@YEARFRAC(\"1/1/97\";\"8/24/97\";2)", "0.652778"),
        ("@TIMEVALUE(\"08:19:27 AM\")", "0.34684"),
        ("@DATESTRING(34635)", "10/28/94"),
    ] {
        check(&wb, f, want);
    }
    let h = [("A1", "@DATE(94;11;24)"), ("A2", "@DATE(94;11;25)")];
    let wb = book(&h, &[("HOLIDAYS", "A1..A2")]);
    check(
        &wb,
        "@NETWORKDAYS(@DATE(94;11;1);@DATE(94;12;1);HOLIDAYS)",
        "21",
    );
    check(&wb, "@WORKDAY(@DATE(94;11;1);30;HOLIDAYS)", "34683");
}

#[test]
fn text_and_number_bases() {
    let wb = empty();
    for (f, want) in [
        (
            "@SETSTRING(\"Element Nine, Inc.\";24)",
            "Element Nine, Inc.      ",
        ),
        (
            "@SETSTRING(\"Element Nine, Inc.\";24;1)",
            "   Element Nine, Inc.   ",
        ),
        (
            "@SETSTRING(\"Element Nine, Inc.\";24;2)",
            "      Element Nine, Inc.",
        ),
        ("@REFCONVERT(10)", "J"),
        ("@REFCONVERT(\"J\")", "10"),
        ("@COORD(3;7;25;8)", "C:G25"),
        ("@COORD(1;1;1;1)", "$A:$A$1"),
        ("@COORD(1;1;1;6)", "A:A$1"),
        ("@DECIMAL(\"1A\")", "26"),
        ("@DECIMAL(\"FFFFFFFE\")", "-2"),
        ("@HEX(-2)", "FFFFFFFE"),
        ("@BIN2DEC(1010101010)", "-342"),
        ("@BIN2DEC(\"10010100\")", "148"),
        ("@DEC2BIN(-8)", "1111111000"),
        ("@DEC2BIN(162;10)", "0010100010"),
        ("@HEX2DEC(48)", "72"),
        ("@HEX2DEC(\"1A\")", "26"),
        ("@HEX2DEC(\"FFFFFFF000\")", "-4096"),
        ("@DEC2FRAC(1.3125;16)", "1.05"),
        ("@DEC2FRAC(101.125;32)", "101.04"),
        ("@FRAC2DEC(101.04;32)", "101.125"),
        ("@LEFTB(\"Single byte\";8)", "Single b"),
        ("@FINDB(\"P\";\"Accounts Payable\";0)", "9"),
        // Not in the help: what 1-2-3 9.8 gives under Wine. Bases 2, 8
        // and 16 keep the sign in the leftmost digit.
        ("@RADIX(\"FF\";16;2)", "11"),
        ("@RADIX(\"255\";10;16)", "0FF"),
        ("@RADIX(0;10;2)", "00"),
        ("@RADIX(-8;10;8)", "770"),
        ("@RADIX(-129;10;16)", "F7F"),
        ("@RADIX(-100.25;10;2;0;1)", "10011011.11"),
        ("@RADIX(-100.25;10;16;0;1)", "F9B.C"),
        ("@RADIX(100.25;10;2;0;1)", "01100100.01"),
        ("@RADIX(-8;10;7)", "-11"),
        ("@RADIX(-300;10;20)", " - 15 00"),
        ("@RADIX(\"80\";16;10)", "-128"),
        ("@RADIX(\"077\";8;10)", "63"),
        ("@RADIX(\"F.8\";16;10;0;1)", "-0.5"),
        ("@RADIX(\" 15 00\";20;10)", "300"),
        ("@ISNUMBER(@RADIX(\"21\";3;10))", "1"),
    ] {
        check(&wb, f, want);
    }
}

#[test]
fn references_and_counts() {
    let wb = book(
        &[("A1", "D8"), ("D8", "42"), ("A:A2", "5")],
        &[("SALES", "A:A1..A:A3")],
    );
    check(&wb, "@@(A1)", "42");
    check(&wb, "@RANGENAME(A:A2)", "SALES");
    check(&wb, "@ISRANGE(A1)", "1");
    check(&wb, "@ISRANGE(+A1)", "0");
    check(&wb, "@ISRANGE(A1..C3)", "1");
    check(&wb, "@ISRANGE(SALES)", "1");
    check(&wb, "@ISRANGE(PRICE)", "0");
    check(&wb, "@ISRANGE(3)", "0");
    check(&wb, "@ISRANGE(\"COMMISSION\")", "0");
    // A5 counts although blank: it is a single-cell address.
    check(&wb, "@COUNT(B2..B3;B5)", "1");
}

#[test]
fn annuities_and_loans() {
    let wb = empty();
    for (f, want) in [
        ("@FV(2000;0.075;20)", "86609.36"),
        ("@FVAL(2000;0.075;20;1)", "93105.06"),
        ("@FV2(500000;0.075;20)", "23276266"),
        ("@PV(50000;0.08;20)", "490907"),
        ("@PVAL(50000;0.08;20;1)", "530180"),
        ("@PV2(50000;0.08;20)", "530180"),
        ("@PMT(8000;0.105/12;36)", "260.02"),
        ("@PAYMT(8000;0.105/12;36;1;-2500)", "198.90"),
        ("@PMT2(8000;0.105/12;36)", "257.76"),
        ("@PMTC(8000;0.105;36)", "259.18"),
        ("@TERM(2000;0.075;100000)", "21.5"),
        ("@NPER(2000;0.075;100000;1)", "20.76"),
        ("@ABS(@TERM(1174;0.1;-10000))", "20"),
        ("@IRATE(96;100;6000;0;0;0.01)", "0.010623"),
        ("@PMTI(8000;0.105/12;36;1)", "70"),
        ("@IPAYMT(8000;0.105/12;36;1)", "70"),
        ("@SPI(8000;0.105/12;36;0)", "70"),
        ("@SPI(8000;0.105/12;36;0)+8000/36", "292.22"),
        ("@FVAMOUNT(100;10%;8)", "214.36"),
        ("@PVAMOUNT(10000;10%;10)", "3855.43"),
        ("@DB(10000;1200;8;5)", "806.51"),
    ] {
        check(&wb, f, want);
    }
    // Interest and principal together are the payments.
    let ip =
        "@IPAYMT(8000;0.105/12;36;1;36)+@PPAYMT(8000;0.105/12;36;1;36)-36*@PMT(8000;0.105/12;36)";
    check(&wb, ip, "0.000000");
}

#[test]
fn depreciation_schedule() {
    let wb = empty();
    for (s, e, want) in [
        ("0", "0.875", "1312.50"),
        ("0.875", "1.875", "1303.13"),
        ("1.875", "2.875", "1107.66"),
        ("2.875", "3.875", "941.51"),
        ("3.875", "4.875", "800.28"),
        ("4.875", "5.875", "767.79"),
        ("5.875", "6.875", "767.79"),
        ("8.875", "9.875", "767.79"),
        ("9.875", "10", "95.97"),
        ("0", "10", "9400.00"),
    ] {
        check(&wb, &format!("@VDB(10000;600;10;{s};{e};1.5)"), want);
    }
}

#[test]
fn cash_flows() {
    let income = column(
        "A1",
        &[
            "-100000", "-100000", "45500", "47000", "48500", "50000", "50000",
        ],
    );
    let wb = book(&owned(&income), &[("INCOME", "A1..A7")]);
    check(&wb, "@MIRR(INCOME;0.095;0.11)", "0.0796");
    check(&wb, "@MIRR(INCOME;0.095;0.11;1)", "0.0770");

    let d = column(
        "A1",
        &[
            "0", "0", "2500", "2500", "3000", "5000", "6000", "9000", "3000", "2500", "0", "7500",
        ],
    );
    let mut cells = d;
    cells.push(("B1".into(), "+0.115/12".into()));
    let wb = book(
        &owned(&cells),
        &[("DISTRIBUTIONS", "A1..A12"), ("DISCOUNT", "B1")],
    );
    check(&wb, "@NPV(DISCOUNT;DISTRIBUTIONS)", "38084.13");
    check(&wb, "@NPV(DISCOUNT;DISTRIBUTIONS;1)", "38449.10");

    let flows = [
        "0", "250000", "250000", "300000", "500000", "600000", "900000", "300000", "250000",
        "750000",
    ];
    let dates = [
        "@DATE(96;1;1)",
        "@DATE(96;4;1)",
        "@DATE(96;5;1)",
        "@DATE(96;6;1)",
        "@DATE(96;7;1)",
        "@DATE(96;8;1)",
        "@DATE(96;9;1)",
        "@DATE(96;10;1)",
        "@DATE(96;11;1)",
        "@DATE(97;1;1)",
    ];
    let mut cells = column("A1", &flows);
    cells.extend(column("B1", &dates));
    let wb = book(
        &owned(&cells),
        &[("DISTRIBUTIONS", "A1..A10"), ("DATES", "B1..B10")],
    );
    check(&wb, "@XNPV(0.115;DISTRIBUTIONS;DATES)", "3821809.20");

    let mut cells = column("A1", &["-50000", "1000", "53000"]);
    cells.extend(column(
        "B1",
        &["@DATE(96;9;13)", "@DATE(97;1;31)", "@DATE(97;6;14)"],
    ));
    let wb = book(
        &owned(&cells),
        &[("CASHFLOW", "A1..A3"), ("DATES", "B1..B3")],
    );
    check(&wb, "@XIRR(0.1;CASHFLOW;DATES)", "0.1090");
}

#[test]
fn distributions() {
    let wb = empty();
    for (f, want) in [
        ("@BINOMIAL(10;7;0.5)", "0.117188"),
        ("@BINOMIAL(10;7;0.5;2)", "0.171875"),
        ("@CRITBINOMIAL(100;0.85;0.01)", "76"),
        ("@CHIDIST(12.592;6)", "0.05"),
        ("@CHIDIST(0.05;6;1)", "12.59159"),
        ("@EXPONDIST(0.09;50;0)", "0.5554498"),
        ("@EXPONDIST(0.05;50;1)", "0.917915"),
        ("@FDIST(3.07;8;10)", "0.05"),
        ("@FDIST(0.05;8;10)", "0.999865"),
        ("@GAMMAI(7.5;12.497;1)", "0.050024"),
        ("@BETAI(5;0.5;0.668271)", "0.050012"),
        ("@HYPGEOMDIST(0;5;3;9)", "0.047619"),
        ("@LOGNORMDIST(3;2;0.5)", "0.0357117"),
        ("@NEGBINOMDIST(90;10;0.10)", "0.0131865"),
        ("@NORMAL(1.96)", "0.9750"),
        ("@NORMAL(0.975;0;1;1)", "1.96"),
        ("@NORMAL(1.96;0;1;2)", "0.058441"),
        ("@POISSON(4;6;1)", "0.285057"),
        ("@POISSON(4;6)", "0.133853"),
        ("@TDIST(2.228;10)", "0.05"),
        ("@TDIST(0.05;10;1)", "2.228"),
        ("@WEIBULL(70;2;50;1)", "0.8591416"),
    ] {
        check(&wb, f, want);
    }
    // 1-2-3's inverse normal is an approximation ("within +/-4.5*10^-4",
    // help); its examples differ from the exact values in the 7th digit.
    for (f, help, tol) in [
        ("@NORMSINV(0.9772499)", 1.9999993, 2e-6),
        ("@LOGINV(0.0357117;2;0.5)", 3.0000002, 2e-6),
        ("@CONFIDENCE(0.05;4;100)", 0.7839851, 2e-6),
    ] {
        match eval(&wb, f) {
            Value::Number(n) => assert!((n - help).abs() <= tol, "{f} = {n}, help says {help}"),
            other => panic!("{f} = {other:?}"),
        }
    }
}

#[test]
fn statistical_tests() {
    let z = column("A1", &["12", "19", "21", "22", "18", "16", "15", "17"]);
    check(
        &book(&owned(&z), &[]),
        "@ZTEST(A1..A8;16;3.041381;1)",
        "0.081512",
    );

    let s1 = [
        "84.5", "80.7", "34.5", "54.6", "50.5", "33.7", "46.8", "47.6", "22.8", "15.5", "60.6",
        "80.5",
    ];
    let t2 = [
        "65.1", "85.4", "62.4", "73.4", "80.3", "66.7", "87.2", "70.4", "30.2", "60.1", "56.3",
        "70.5",
    ];
    let mut cells = column("A2", &s1);
    cells.extend(column("B2", &t2));
    check(
        &book(&owned(&cells), &[]),
        "@TTEST(A2..A13;B2..B13)",
        "0.050022",
    );

    let f2 = [
        "1.65", "4.58", "42.6", "4.37", "30.8", "97.7", "87.2", "40.7", "38.4", "10.6", "56.3",
        "70.5", "9.04", "97.3",
    ];
    let mut cells = column("A2", &s1);
    cells.extend(column("B2", &f2));
    check(
        &book(&owned(&cells), &[]),
        "@FTEST(A2..A13;B2..B15)",
        "0.157348",
    );

    let mut cells = column("A2", &["25", "34", "87", "91", "34", "23", "56", "70"]);
    cells.extend(column(
        "B2",
        &["23", "35", "91", "88", "34", "22", "60", "68"],
    ));
    check(
        &book(&owned(&cells), &[]),
        "@CHITEST(A2..A9;B2..B9)",
        "0.996882",
    );
    let mut cells = column("B3", &["42", "25", "85"]);
    cells.extend(column("C3", &["51", "37", "68"]));
    check(&book(&owned(&cells), &[]), "@CHITEST(B3..C5)", "0.080809");

    let mut cells = column("B2", &["0", "1", "2", "3"]);
    cells.extend(column("C2", &["0.1", "0.2", "0.3", "0.4"]));
    cells.push(("B7".into(), "1".into()));
    cells.push(("B8".into(), "2".into()));
    check(
        &book(&owned(&cells), &[]),
        "@PROB(B2..B5;C2..C5;B7;B8)",
        "0.5",
    );

    let mut cells = column("A2", &["250", "545", "550", "450", "605", "615"]);
    cells.extend(column("B2", &["3", "5", "5", "6", "6", "7"]));
    cells.extend(column("C2", &["84", "91", "89", "85", "90", "88"]));
    cells.extend(column("D2", &["10", "7", "8", "10", "11", "9"]));
    let wb = book(&owned(&cells), &[]);
    check(&wb, "@REGRESSION(B2..D7;A2..A7;3)", "0.977225");
    check(&wb, "@REGRESSION(B2..D7;A2..A7;4)", "6");
    check(&wb, "@REGRESSION(B2..D7;A2..A7;5)", "2");
}

/// The help's house-sales table (B3 has no broker, as in "Evaluating
/// blank fields").
fn sales(blank_b3: bool) -> Vec<(String, String)> {
    let mut cells = column(
        "A1",
        &[
            "ADDRESS",
            "467 Brattle",
            "183 Hillside",
            "64 N. Gate",
            "80 Mt. Auburn",
            "14 Charles",
            "1160 Memorial",
            "130 Crescent",
            "12 Trenton",
        ],
    );
    let brokers = [
        "BROKER", "Higle", "Levine", "Higle", "Smith", "Dunbar", "Levine", "Dunbar", "Higle",
    ];
    cells.extend(column("B1", &brokers));
    cells.extend(column(
        "C1",
        &[
            "COMM", "28800", "12720", "19920", "11120", "9600", "13620", "15880", "12120",
        ],
    ));
    if blank_b3 {
        cells.retain(|(a, _)| a != "A:B3");
    }
    cells
}

#[test]
fn database_functions() {
    let wb = book(&owned(&sales(false)), &[("SALES", "A1..C9")]);
    check(&wb, "@DSUM(SALES;\"COMM\";BROKER=\"Dunbar\")", "25480");
    check(&wb, "@DGET(SALES;\"COMM\";ADDRESS=\"12 Trenton\")", "12120");
    check(&wb, "@DCOUNT(SALES;\"COMM\";BROKER=\"higle\")", "3");
    // The help gives 28800 for BROKER="H*", but 1-2-3 9.8 takes no
    // wildcards in a criteria formula: no broker is named H*, so ERR.
    assert_eq!(eval(&wb, "@DMAX(SALES;2;BROKER=\"H*\")"), Value::Err);
    check(&wb, "@DMAX(SALES;2;BROKER=\"Higle\")", "28800");
    check(&wb, "@DSUM(SALES;\"COMM\")", "123780");

    // A blank broker counts as 0 in a criteria formula, and 0 = "Dunbar".
    let mut cells = sales(true);
    cells.push(("D1".into(), "BROKER".into()));
    cells.push(("D2".into(), "Dunbar".into()));
    let wb = book(&owned(&cells), &[("SALES", "A1..C9")]);
    check(&wb, "@DSUM(SALES;\"COMM\";BROKER=\"Dunbar\")", "38200");
    check(&wb, "@DSUM(SALES;\"COMM\";D1..D2)", "25480");

    let h = [
        "HEIGHT", "190.50", "187.96", "175.26", "175.26", "180.34", "180.34", "187.96", "172.72",
        "177.80", "179.07",
    ];
    let w = [
        "WEIGHT", "72.73", "86.36", "68.18", "76.37", "77.27", "72.73", "75.00", "68.18", "70.46",
        "86.36",
    ];
    let mut cells = column("A1", &h);
    cells.extend(column("B1", &w));
    let wb = book(&owned(&cells), &[]);
    check(&wb, "@DVAR(A1..B11;\"WEIGHT\";HEIGHT>180)", "25.59654");
    check(&wb, "@DVARS(A1..B11;\"WEIGHT\";HEIGHT>180)", "31.99567");
}

#[test]
fn securities() {
    let wb = empty();
    for (f, want) in [
        ("@ACCRUED(@DATE(93;7;1);@DATE(92;12;1);@DATE(93;6;1);0.055;100;2;0)", "0.458333"),
        (
            "@ACCRUED2(@DATE(96;6;14);@DATE(2000;6;20);0.09;100000;2;@DATE(90;5;1);@DATE(90;12;21))",
            "4339",
        ),
        ("@COUPDAYBS(\"11/9/97\";\"11/15/99\";2)", "174"),
        ("@COUPDAYBS(@DATE(97;11;9);@DATE(99;11;15);2;1)", "178"),
        ("@COUPNCD(@DATE(97;5;15);@DATE(99;11;15);2;1)", "35749"),
        ("@COUPNUM(\"5/19/97\";\"11/15/99\";2)", "5"),
        ("@DISC(\"6/19/97\";\"11/15/97\";97.8125;100;2)", "0.0529"),
        ("@INTRATE(\"5/7/82\";\"12/9/92\";4900;10000;0)", "0.0983"),
        ("@PRICE(@DATE(93;7;1);@DATE(98;12;1);0.055;0.0561;100;2;0)", "99.49"),
        ("@PRICE2(@DATE(96;7;18);@DATE(100;6;20);0.055;0.0561;100)", "99.65"),
        ("@PRICEDISC(\"2/7/97\";\"3/1/97\";0.0535;100;2)", "99.67"),
        ("@PRICEMAT(\"6/1/97\";\"6/1/98\";\"4/1/97\";0.035;0.0425;1)", "99.26"),
        // The help says 12,946.54 (as if 29 February 1996 were not
        // counted); 1-2-3 9.8 itself gives 12,949.05 under Wine.
        ("@RECEIVED(\"3/1/94\";\"9/15/98\";9800.25;0.0535;3)", "12949.05"),
        ("@TBILLEQ(@DATE(94;3;1);@DATE(94;9;1);0.05)", "0.0520239"),
        ("@TBILLPRICE(@DATE(94;3;1);@DATE(94;9;1);0.05)", "97.444444"),
        ("@TBILLYIELD(@DATE(94;3;1);@DATE(94;9;1);97.50)", "0.0501672"),
        ("@YIELD(@DATE(93;7;1);@DATE(2003;12;1);0.055;99.5;100;2;0)", "0.055632"),
        ("@YIELDDISC(\"2/7/97\";\"3/1/97\";99.50;100;2)", "0.0822"),
        ("@YIELDMAT(\"6/1/97\";\"6/1/98\";\"4/1/97\";0.035;95.75;1)", "0.0804"),
    ] {
        check(&wb, f, want);
    }
    // The help says 0.056072; 1-2-3 9.8 itself gives 0.0562037 under Wine
    // (the Japanese simple yield, as for every @YIELD2 checked there).
    check(
        &wb,
        "@YIELD2(@DATE(93;7;1);@DATE(98;12;1);0.055;99.5;100)",
        "0.0562037",
    );
}

#[test]
fn clock_random_and_aliases() {
    let wb = empty();
    let e = Engine::new(&wb).with_clock(31050.5);
    let home = Address::new(0, 0, 0);
    assert_eq!(e.evaluate("@NOW", home).unwrap(), Value::Number(31050.5));
    assert_eq!(e.evaluate("@TODAY", home).unwrap(), Value::Number(31050.0));
    for _ in 0..50 {
        let Value::Number(r) = eval(&wb, "@RANDBETWEEN(1;10)") else {
            panic!()
        };
        assert!((1.0..=10.0).contains(&r) && r.fract() == 0.0);
    }
    check(&wb, "@YEAR(20181)", "55");
    check(&wb, "@YEAR(20181;1)", "1955");
    check(&wb, "@YEAR(@DATEVALUE(\"14-Feb-92\"))", "92");
    check(&wb, "@TDIGIT(\"2024\")", "\u{0E52}\u{0E50}\u{0E52}\u{0E54}");
    check(&wb, "@EDIGIT(@TDIGIT(\"95\"))", "95");
    // ก + mark ั counts as one logical character.
    check(&wb, "@TLENGTH(\"\u{0E01}\u{0E31}\u{0E01}\")", "2");
    check(&wb, "@HALFP(@FULLP(\"A1 b\"))", "A1 b");
}

#[test]
fn mode_handles_a_full_column_and_preserves_first_ties() {
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut wb = Workbook::default();
        for row in 0..=u16::MAX {
            wb.set(Address::new(0, 0, row), Cell::Number(f64::from(row)));
        }
        let home = Address::new(0, 1, 0);
        let mode = |wb: &Workbook| Engine::new(wb).evaluate("@MODE(A1..A65536)", home).unwrap();
        assert_eq!(mode(&wb), Value::Err);
        wb.set(Address::new(0, 0, 0), Cell::Number(-0.0));
        wb.set(Address::new(0, 0, 2), Cell::Number(1.0));
        wb.set(Address::new(0, 0, 3), Cell::Number(0.0));
        let Value::Number(n) = mode(&wb) else {
            panic!("expected a mode")
        };
        assert_eq!(n.to_bits(), (-0.0_f64).to_bits());
        done.send(()).unwrap();
    });
    result
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("full-column MODE must finish within ten seconds");
}
