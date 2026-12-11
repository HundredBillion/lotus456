//! LotusScript probes of 1-2-3's own objects (Range, Document...), run in
//! 1-2-3 9.8 under Wine (tools/wine/script-probe.sh); the answers are in
//! lotus-script's tests/data/probes.txt (the probes named o...). Lotus 456
//! must write the same.

use std::cell::RefCell;
use std::rc::Rc;

use lotus_file::Address;
use lotus_macro::script::{QuietUi, Session123, Workspace};
use lotus_script::Interp;

fn run(name: &str, decl: &str, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lotus-macro-probe-{}-{name}", std::process::id()));
    std::fs::create_dir_all(dir.join("probe")).unwrap();
    // A blank workbook, as script-probe.sh opens: the pointer on B1.
    let mut ws = Workspace {
        pointer: Address::new(0, 1, 0),
        file_name: Some("C:\\PROBE\\BLANK.123".into()),
        ..Default::default()
    };
    ws.wb.sheets.push(Default::default());
    let ws = Rc::new(RefCell::new(ws));
    let ui = QuietUi {
        root: Some(dir.clone()),
        ..Default::default()
    };
    let mut it = Interp::new(Box::new(Session123::new(ws, Box::new(ui))));
    let src = format!(
        "{decl}\nSub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{body}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err; Error$\nResume Next\nEnd Sub\n"
    );
    let r = lotus_script::compile(&src)
        .map_err(|e| e.to_string())
        .and_then(|m| it.load(m).map_err(|e| e.to_string()))
        .and_then(|_| {
            it.call("Probe", vec![])
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
    if let Err(e) = r {
        return format!("error: {e}");
    }
    let out = std::fs::read(dir.join("probe/out.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out)
        .replace("\r\n", "\n")
        .trim_end_matches('\n')
        .to_string()
}

/// The regional settings the probes ran under: Wine's US settings, whose
/// short date (M/d/yyyy) has a four-digit year (lotus_calc::intl).
fn wine_us() -> lotus_calc::intl::Intl {
    lotus_calc::intl::Intl {
        century: true,
        ..Default::default()
    }
}

#[test]
fn object_probes_match_1_2_3() {
    let data = include_str!("../../lotus-script/tests/data/probes.txt");
    let mut failures = Vec::new();
    let mut count = 0;
    for chunk in data.split("#### ").skip(1) {
        let (name, rest) = chunk.split_once('\n').unwrap();
        if !name.starts_with('o') {
            continue;
        }
        let (body, expected) = rest.split_once("==== 1-2-3\n").unwrap();
        let (decl, body) = body.split_once("==== probe\n").unwrap_or(("", body));
        let got =
            lotus_calc::intl::scoped(wine_us(), || run(name, decl, body.trim_end_matches('\n')));
        let exp: Vec<&str> = expected.trim_end_matches('\n').lines().collect();
        let got: Vec<&str> = got.lines().collect();
        for k in 0..exp.len().max(got.len()) {
            count += 1;
            let e = exp.get(k).copied().unwrap_or("<none>");
            let g = got.get(k).copied().unwrap_or("<none>");
            if e != g {
                failures.push(format!(
                    "{name} line {}:\n  1-2-3: {e:?}\n  ours:  {g:?}",
                    k + 1
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {count} lines differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// CurrentApplication's regional settings, as 1-2-3 gave them under
/// Wine with German settings and 4-digit years on (probes/locale/de.out),
/// and Display4DigitYear set by a script.
#[test]
fn regional_settings() {
    use lotus_calc::intl::{scoped, DateOrder, Intl};
    let de = Intl {
        order: DateOrder::Dmy,
        date_sep: '.',
        twelve_hour: false,
        four_digit_years: true,
        decimal: ',',
        thousands: '.',
        list: ';',
        ..Intl::default()
    };
    let out = scoped(de, || {
        run(
            "regional",
            "",
            "Dim a As Variant\nSet a = CurrentApplication\n\
             Print #1, (a.DateOrder = $DMY); \"|\"; a.DateSeparator; \"|\"; a.CenturyLongFormat; \"|\"; a.Display4DigitYear; \"|\"; a.TimeSeparator; \"|\"; (a.TimeCycle = $TwentyFourHour)\n\
             [E1].Contents = \"@DATESTRING(36174)\"\n\
             Print #1, [E1].CellDisplay\n\
             a.Display4DigitYear = False\n\
             [E2].Contents = \"@DATESTRING(36174)\"\n\
             Print #1, [E2].CellDisplay; \"|\"; a.Display4DigitYear\n\
             Print #1, a.DecimalSeparator; \"|\"; a.ThousandsSeparator\n\
             [E3].Contents = \"@SUM(1;2,5)\"\n\
             Print #1, [E3].Contents; \"|\"; [E3].CellDisplay",
        )
    });
    assert_eq!(
        out,
        "True|.|False|True|:|True\n14.01.1999\n14.01.99|False\n,|.\n@SUM(1;2,5)|3,5"
    );
}

/// A macro calls a sub of the workbook's global script by name, passing
/// arguments, as 1-2-3's help describes ("Calling a script from a
/// macro"); the script works on the same workbook.
#[test]
fn macros_call_script_subs() {
    use lotus_file::scripts::{ScriptModule, ScriptOwner};
    use lotus_file::{Cell, LabelPrefix, Workbook};
    let mut wb = Workbook::default();
    wb.sheets.push(Default::default());
    wb.scripts.push(ScriptModule {
        owner: ScriptOwner::Globals,
        events: vec![],
        source: "Sub FillDown(n As Variant)\n  Dim i As Integer\n  For i = 1 To n\n    [B1..B3].Cell(i - 1, 0).Contents = CStr(i * 10)\n  Next\nEnd Sub\n".into(),
    });
    let label = |t: &str| Cell::Label {
        prefix: LabelPrefix::Left,
        text: t.into(),
    };
    wb.set(Address::new(0, 0, 0), label("{FillDown 3}{GOTO}C1~"));
    let mut host = lotus_macro::Scripted::default();
    let mut r = lotus_macro::Runner::new(&mut wb, &mut host, Address::new(0, 0, 0));
    let out = r.run(Address::new(0, 0, 0)).unwrap();
    assert_eq!(out.pointer, Address::new(0, 2, 0));
    assert_eq!(wb.get(Address::new(0, 1, 0)), Some(&Cell::Number(10.0)));
    assert_eq!(wb.get(Address::new(0, 1, 2)), Some(&Cell::Number(30.0)));
}

/// The cells of a workbook as `l456 cells` lists them, formulas with the
/// value they calculate to.
fn cells(wb: &lotus_file::Workbook) -> String {
    use lotus_file::formula::format_number;
    use lotus_file::Cell;
    let eng = lotus_calc::Engine::new(wb);
    let mut out = Vec::new();
    for (si, s) in wb.sheets.iter().enumerate() {
        for (&(row, col), cell) in &s.cells {
            let at = Address::new(si as u8, col, row);
            let (kind, text) = match cell {
                Cell::Number(v) => ("number", format_number(*v)),
                Cell::Label { prefix, text } => (
                    "label",
                    format!(
                        "{}{}",
                        prefix.as_char().map(String::from).unwrap_or_default(),
                        text
                    ),
                ),
                Cell::Formula { expr: Ok(e), .. } => (
                    "formula",
                    match eng.value(at) {
                        lotus_calc::Value::Number(v) => {
                            format!("+{}  = {}", e.to_lotus(at), format_number(v))
                        }
                        lotus_calc::Value::Text(t) => format!("+{}  = {t:?}", e.to_lotus(at)),
                        other => format!("+{}  = {other:?}", e.to_lotus(at)),
                    },
                ),
                other => ("other", format!("{other:?}")),
            };
            out.push(format!("{at}\t{kind}\t{text}"));
        }
    }
    out.join("\n")
}

/// Scripts that build a workbook, run in 1-2-3 9.8 (which saved the
/// result; tests/data/script-workbooks.txt): Lotus 456 must print the same
/// and leave the same cells.
#[test]
fn script_workbooks_match_1_2_3() {
    let data = include_str!("data/script-workbooks.txt");
    let mut failures = Vec::new();
    for chunk in data.split("#### ").skip(1) {
        let (name, rest) = chunk.split_once('\n').unwrap();
        let (decl, rest) = rest.split_once("==== probe\n").unwrap();
        let (body, rest) = rest.split_once("==== out\n").unwrap();
        let (out, expected) = rest.split_once("==== cells\n").unwrap();
        let dir =
            std::env::temp_dir().join(format!("lotus-macro-wb-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("probe")).unwrap();
        let mut ws = Workspace {
            pointer: Address::new(0, 1, 0),
            file_name: Some("C:\\PROBE\\BLANK.123".into()),
            ..Default::default()
        };
        ws.wb.sheets.push(Default::default());
        let ws = Rc::new(RefCell::new(ws));
        let ui = QuietUi {
            root: Some(dir.clone()),
            ..Default::default()
        };
        let src = format!(
            "{decl}\nSub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{body}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err; Error$\nResume Next\nEnd Sub\n"
        );
        {
            let mut it = Interp::new(Box::new(Session123::new(ws.clone(), Box::new(ui))));
            it.load(lotus_script::compile(&src).unwrap()).unwrap();
            it.call("Probe", vec![]).unwrap();
        }
        let printed =
            String::from_utf8_lossy(&std::fs::read(dir.join("probe/out.txt")).unwrap_or_default())
                .replace("\r\n", "\n");
        if printed.trim_end() != out.trim_end() {
            failures.push(format!("{name} printed:\n{printed}\n1-2-3 printed:\n{out}"));
        }
        // The saved file reads back as what the script left.
        let saved = lotus_file::read(&std::fs::read(dir.join("probe/scripted.123")).unwrap())
            .unwrap()
            .workbook;
        let got = cells(&saved);
        if got.trim_end() != expected.trim_end() {
            failures.push(format!("{name} cells:\n{got}\n1-2-3:\n{expected}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
