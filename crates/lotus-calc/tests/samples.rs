//! Recalculates every formula in real 1-2-3 files and compares the result
//! with the value 1-2-3 saved. Point LOTUS456_SAMPLES at a folder of
//! .wk1/.wk3/.wk4/.123/.12m files (not in this repository). Skipped when unset.
//!
//! Each formula is checked on its own (Mode::UseSavedValues), so a function
//! we get wrong shows up once instead of spreading to every dependent cell.

use lotus_calc::{Engine, Mode, Value};
use lotus_file::formula::Expr;
use lotus_file::{functions, read, Address, Cell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            ["wk1", "wk3", "wk4", "123", "12m"].contains(&x.to_ascii_lowercase().as_str())
        }) {
            out.push(p);
        }
    }
}

fn functions_in(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Function { name, args } => {
            out.push(name.to_ascii_uppercase());
            args.iter().for_each(|a| functions_in(a, out));
        }
        Expr::Unary(_, a) | Expr::Paren(a) => functions_in(a, out),
        Expr::Binary(_, a, b) => {
            functions_in(a, out);
            functions_in(b, out);
        }
        _ => {}
    }
}

/// Whether the formula refers to its own cell (a circular reference, which
/// 1-2-3 resolves by iterating; the saved value depends on how often).
fn refers_to(e: &Expr, at: Address) -> bool {
    let inside = |a: Address, b: Address| {
        (a.sheet.min(b.sheet)..=a.sheet.max(b.sheet)).contains(&at.sheet)
            && (a.col.min(b.col)..=a.col.max(b.col)).contains(&at.col)
            && (a.row.min(b.row)..=a.row.max(b.row)).contains(&at.row)
    };
    match e {
        Expr::Cell(c) => c.addr == at,
        Expr::Range(a, b) => inside(a.addr, b.addr),
        Expr::Function { args, .. } => args.iter().any(|a| refers_to(a, at)),
        Expr::Unary(_, a) | Expr::Paren(a) => refers_to(a, at),
        Expr::Binary(_, a, b) => refers_to(a, at) || refers_to(b, at),
        _ => false,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

#[test]
fn recalculated_values_match_saved_values() {
    let Some(root) = std::env::var_os("LOTUS456_SAMPLES") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let mut files = Vec::new();
    walk(Path::new(&root), &mut files);
    files.sort();

    let (mut checked, mut matched, mut volatile, mut circular) = (0, 0, 0, 0);
    let mut seen = std::collections::HashSet::new();
    let mut full_matched = 0;
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut mismatches: Vec<String> = Vec::new();

    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        // The disc holds two copies of many files; check each once.
        if !seen.insert(bytes.clone()) {
            continue;
        }
        let Ok(file) = read(&bytes) else {
            continue;
        };
        let wb = &file.workbook;
        let engine = Engine::with_mode(wb, Mode::UseSavedValues);
        let full = Engine::with_mode(wb, Mode::Recalc);
        for (si, sheet) in wb.sheets.iter().enumerate() {
            for (&(row, col), cell) in &sheet.cells {
                let (e, saved) = match cell {
                    Cell::Formula {
                        expr: Ok(e),
                        cached: Some(n),
                        ..
                    } => (
                        e,
                        match n.to_bits() {
                            lotus_file::SAVED_ERR => Value::Err,
                            lotus_file::SAVED_NA => Value::Na,
                            _ => Value::Number(*n),
                        },
                    ),
                    Cell::Formula {
                        expr: Ok(e),
                        cached_text: Some(t),
                        ..
                    } => (e, Value::Text(t.clone())),
                    _ => continue,
                };
                let mut fns = Vec::new();
                functions_in(e, &mut fns);
                if fns
                    .iter()
                    .any(|f| functions::by_name(f).is_some_and(|f| f.is_volatile()))
                {
                    volatile += 1;
                    continue;
                }
                let home = Address::new(si as u8, col, row);
                if refers_to(e, home) {
                    circular += 1;
                    continue;
                }
                checked += 1;
                match (engine.calculate(e, home), &saved) {
                    (Value::Number(n), Value::Number(m)) if close(n, *m) => {
                        matched += 1;
                        if matches!(full.value(home), Value::Number(f) if close(f, *m)) {
                            full_matched += 1;
                        }
                    }
                    (Value::Text(t), Value::Text(u)) if &t == u => {
                        matched += 1;
                        if full.value(home) == Value::Text(u.clone()) {
                            full_matched += 1;
                        }
                    }
                    (v @ (Value::Err | Value::Na), w) if v == *w => {
                        matched += 1;
                        if full.value(home) == v {
                            full_matched += 1;
                        }
                    }
                    (Value::Unsupported(f), _) => *unsupported.entry(f).or_default() += 1,
                    (other, _) => mismatches.push(format!(
                        "{} {home}: +{} = {other:?}, 1-2-3 saved {saved:?}",
                        path.file_name().unwrap().to_string_lossy(),
                        e.to_lotus(home)
                    )),
                }
            }
        }
    }

    let unsupported_total: usize = unsupported.values().sum();
    eprintln!(
        "{} files, {checked} formulas checked: {matched} match, {} differ, {unsupported_total} use functions not calculated yet; skipped {volatile} volatile, {circular} circular",
        seen.len(),
        mismatches.len()
    );
    eprintln!("full recalculation from constants: {full_matched} of {matched} still match");
    let mut top: Vec<_> = unsupported.into_iter().collect();
    top.sort_by_key(|t| std::cmp::Reverse(t.1));
    eprintln!("not calculated yet: {top:?}");
    for m in mismatches.iter().take(40) {
        eprintln!("  {m}");
    }
    // Every supported formula must reproduce 1-2-3's own result.
    assert!(
        mismatches.is_empty(),
        "{} formulas differ",
        mismatches.len()
    );
}

fn find(root: &Path, name: &str) -> Option<PathBuf> {
    let mut files = Vec::new();
    walk(root, &mut files);
    files.into_iter().find(|p| p.ends_with(name))
}

/// Cells whose display is known from the templates' own labels and the
/// 1-2-3 help: the format records must give these results.
#[test]
fn templates_show_their_number_formats() {
    let Some(root) = std::env::var_os("LOTUS456_SAMPLES") else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let root = Path::new(&root);
    let cases = [
        // "Loan Principal Amount" 165000, US Dollar 2 decimals
        ("smasters/123/loan.12m", "A:E6", "$165,000.00"),
        // "Annual Interest Rate" 0.0775, Percent 2
        ("smasters/123/loan.12m", "A:E7", "7.75%"),
        // "Base Year of Loan": Automatic, shown plainly
        ("smasters/123/loan.12m", "A:E9", "1996"),
        // "Starting Date:" 35247, Date Short International (12/31)
        ("smasters/123/timesht.12m", "A:C11", "07/01"),
        // "Mileage Rate:" 0.32, US Dollar
        ("smasters/123/expense.12m", "A:I9", "$0.32"),
        // "DOH" (date of hire) 32368 in a .wk4 FORMAT record: D4
        ("samples/123/employee.wk4", "A:F3", "08/13/88"),
        // 1-2-3 97 file: its US Dollar id is one lower than 9.x's
        ("Lotus/123/sc8en.123", "A:B6", "$23,500.00"),
    ];
    for (file, cell, want) in cases {
        let path = find(root, file).unwrap_or_else(|| panic!("{file} not in samples"));
        let f = read(&std::fs::read(&path).unwrap()).unwrap();
        let at: Address = cell.parse().unwrap();
        let engine = Engine::with_mode(&f.workbook, Mode::UseSavedValues);
        let shown = lotus_calc::display(&engine.value(at), f.workbook.format_at(at));
        assert_eq!(shown, want, "{file} {cell}");
    }
}

/// Every extended format id stored in a sample is one 1-2-3 9.8 defines.
#[test]
fn every_sample_format_is_known() {
    let Some(root) = std::env::var_os("LOTUS456_SAMPLES") else {
        return;
    };
    let mut files = Vec::new();
    walk(Path::new(&root), &mut files);
    let (mut runs, mut styled) = (0, 0);
    for path in files {
        let Ok(f) = read(&std::fs::read(&path).unwrap()) else {
            continue;
        };
        for s in &f.workbook.sheets {
            for (_, _, _, fmt) in s.formats.runs() {
                runs += 1;
                if fmt.extended != 0 {
                    assert!(
                        fmt.extended_format().is_some(),
                        "{}: unknown format id {}",
                        path.display(),
                        fmt.extended
                    );
                }
            }
            for (_, _, _, id) in s.styles.runs() {
                styled += 1;
                assert!(
                    f.workbook.styles.contains_key(id),
                    "{}: style {id:#x} not defined",
                    path.display()
                );
            }
        }
    }
    eprintln!("{runs} format runs, {styled} style runs");
    assert!(runs > 0);
}
