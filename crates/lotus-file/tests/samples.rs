//! Reads real 1-2-3 files supplied locally.
//! Point LOTUS456_SAMPLES at a folder holding them
//! (searched recursively for .wk3, .wk4, .123 and .12m SmartMasters). Skipped when unset.

use lotus_file::{read, Cell};
use std::path::{Path, PathBuf};

fn sample_files() -> Option<Vec<PathBuf>> {
    let root = std::env::var_os("LOTUS456_SAMPLES")?;
    let mut out = Vec::new();
    walk(Path::new(&root), &mut out);
    out.sort();
    Some(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            ["wk3", "wk4", "123", "12m"].contains(&x.to_ascii_lowercase().as_str())
        }) {
            out.push(p);
        }
    }
}

#[test]
fn every_sample_reads_and_every_formula_decodes() {
    let Some(files) = sample_files() else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    assert!(!files.is_empty(), "no 1-2-3 files under LOTUS456_SAMPLES");

    let mut formulas = 0;
    let mut failures = Vec::new();
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        let file = match read(&bytes) {
            Ok(f) => f,
            Err(e) => {
                failures.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        for sheet in &file.workbook.sheets {
            for cell in sheet.cells.values() {
                if let Cell::Formula { expr, raw, .. } = cell {
                    formulas += 1;
                    if let Err(e) = expr {
                        failures.push(format!("{}: {e}; bytes {raw:02x?}", path.display()));
                    }
                }
            }
        }
    }
    eprintln!("{} files, {} formulas", files.len(), formulas);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every formula in the samples, printed in 1-2-3 syntax, parses back to a
/// formula that prints the same.
#[test]
fn every_sample_formula_parses_back() {
    let Some(files) = sample_files() else {
        return;
    };
    let mut checked = 0;
    let mut failures = Vec::new();
    for path in &files {
        let Ok(f) = lotus_file::read(&std::fs::read(path).unwrap()) else {
            continue;
        };
        for (si, s) in f.workbook.sheets.iter().enumerate() {
            for (&(row, col), cell) in &s.cells {
                let lotus_file::Cell::Formula { expr: Ok(e), .. } = cell else {
                    continue;
                };
                let home = lotus_file::Address::new(si as u8, col, row);
                let text = e.to_lotus(home);
                checked += 1;
                match lotus_file::parse::parse(&text, home) {
                    Ok(p) if p.to_lotus(home) == text => {}
                    Ok(p) => failures.push(format!("{text}  ->  {}", p.to_lotus(home))),
                    Err(err) => failures.push(format!("{text}: {err}")),
                }
            }
        }
    }
    eprintln!("{checked} formulas parsed back");
    failures.dedup();
    assert!(
        failures.is_empty(),
        "{}",
        failures[..failures.len().min(30)].join("\n")
    );
}

/// Every decoded formula in the .123 samples encodes back to tokens that
/// decode to the same formula (reference flags included), and almost all
/// to exactly the bytes 1-2-3 wrote. The rest differ only where 1-2-3 is
/// not consistent itself: small numbers (30 stored both as `3 x 10` and
/// as `30`) and an unknown bit 3 on a few references to other sheets.
#[test]
fn every_sample_formula_encodes_back() {
    use lotus_file::encode::encode;
    use lotus_file::formula::{decode, FormulaDialect};
    let Some(files) = sample_files() else {
        return;
    };
    let (mut checked, mut exact, mut failures) = (0, 0, Vec::new());
    let mut differ = Vec::new();
    for path in &files {
        let Ok(f) = read(&std::fs::read(path).unwrap()) else {
            continue;
        };
        let dialect = match f.format {
            lotus_file::FileFormat::Lotus123 { .. } => FormulaDialect::R97,
            _ => FormulaDialect::Wk3,
        };
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        for (si, s) in f.workbook.sheets.iter().enumerate() {
            for (&(row, col), cell) in &s.cells {
                let Cell::Formula {
                    expr: Ok(e), raw, ..
                } = cell
                else {
                    continue;
                };
                let home = lotus_file::Address::new(si as u8, col, row);
                checked += 1;
                match encode(e, dialect, home) {
                    Ok(b) if raw.starts_with(&b) => exact += 1,
                    Ok(b) => {
                        if decode(&b, dialect, home).as_ref() != Ok(e) {
                            failures.push(format!(
                                "{file} {home} {}: decodes differently",
                                e.to_lotus(home)
                            ));
                        }
                        differ.push(format!(
                            "{file} {home} {}\n  want {raw:02x?}\n  got  {b:02x?}",
                            e.to_lotus(home)
                        ));
                    }
                    Err(err) => failures.push(format!("{file} {home}: {err}")),
                }
            }
        }
    }
    eprintln!("{checked} formulas re-encoded, {exact} byte for byte");
    if let Some(p) = std::env::var_os("LOTUS456_DUMP") {
        std::fs::write(p, differ.join("\n")).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        differ.len() * 50 <= checked,
        "{} differ in bytes",
        differ.len()
    );
}

/// Every sample saved as .wk4 and .wk3 reads back with the same cells,
/// formulas, Release 2 number formats, column widths, names and sheet
/// names.
#[test]
fn every_sample_saves_and_reads_back() {
    use lotus_file::{write, SaveFormat};
    let Some(files) = sample_files() else {
        return;
    };
    let mut failures = Vec::new();
    let mut cells = 0;
    for path in &files {
        let Ok(f) = read(&std::fs::read(path).unwrap()) else {
            continue;
        };
        let wb = &f.workbook;
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        for format in [SaveFormat::Wk4, SaveFormat::Wk3, SaveFormat::Lotus123] {
            let back = match write(wb, format).map(|b| read(&b)) {
                Ok(Ok(b)) => b.workbook,
                Ok(Err(e)) => {
                    failures.push(format!("{file} {format:?}: reads back as {e}"));
                    continue;
                }
                Err(e) => {
                    failures.push(format!("{file} {format:?}: {e}"));
                    continue;
                }
            };
            for (si, s) in wb.sheets.iter().enumerate() {
                // .wk3 and .wk4 keep no empty sheets after the last used.
                let Some(bs) = back.sheets.get(si) else {
                    if !s.cells.is_empty() || format == SaveFormat::Lotus123 {
                        failures.push(format!("{file} {format:?}: sheet {si} lost"));
                    }
                    continue;
                };
                if bs.name != s.name
                    || (format != SaveFormat::Lotus123 && bs.col_widths != s.col_widths)
                {
                    failures.push(format!("{file} {format:?}: sheet {si} name or widths"));
                }
                for (&(row, col), cell) in &s.cells {
                    cells += 1;
                    let at = lotus_file::Address::new(si as u8, col, row);
                    let got = back.get(at);
                    let same = match (cell, got) {
                        (Cell::Formula { expr: a, .. }, Some(Cell::Formula { expr: b, .. })) => {
                            a == b
                        }
                        (a, Some(b)) => a == b,
                        _ => false,
                    };
                    if !same {
                        failures.push(format!("{file} {format:?} {at}: {cell:?} became {got:?}"));
                    }
                    let (fa, fb) = (
                        wb.format_at(at).release2_code(),
                        back.format_at(at).release2_code(),
                    );
                    if fa != fb && !(fa == 0xFF || fb == 0xFF) {
                        failures.push(format!(
                            "{file} {format:?} {at}: format {fa:#x} became {fb:#x}"
                        ));
                    }
                }
            }
            if back.names != wb.names {
                failures.push(format!("{file} {format:?}: names differ"));
            }
            if format == SaveFormat::Lotus123 {
                if !wb.style_records.is_empty() && back.style_records != wb.style_records {
                    failures.push(format!("{file}: style table differs"));
                }
                for (si, s) in wb.sheets.iter().enumerate() {
                    let runs = |x: &lotus_file::Ranges<u16>| {
                        x.runs()
                            .map(|(c, f, l, v)| (c, f, l, *v))
                            .collect::<Vec<_>>()
                    };
                    if runs(&s.styles) != runs(&back.sheets[si].styles) {
                        failures.push(format!("{file}: sheet {si} styles differ"));
                    }
                }
                for (l, layer) in &wb.layers {
                    let a: Vec<_> = layer
                        .values
                        .iter()
                        .map(|(s, r)| {
                            (
                                *s,
                                r.runs()
                                    .map(|(c, f, l, v)| (c, f, l, v.clone()))
                                    .collect::<Vec<_>>(),
                            )
                        })
                        .collect();
                    let b: Vec<_> = back
                        .layers
                        .get(l)
                        .map(|x| {
                            x.values
                                .iter()
                                .map(|(s, r)| {
                                    (
                                        *s,
                                        r.runs()
                                            .map(|(c, f, l, v)| (c, f, l, v.clone()))
                                            .collect::<Vec<_>>(),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if a != b && ![0x293u16, 0x284, 0x295].contains(l) {
                        failures.push(format!("{file}: layer {l:#x} differs"));
                    }
                }
            }
        }
    }
    eprintln!("{cells} cells saved and read back");
    let n = failures.len();
    let mut by_file = std::collections::BTreeMap::<String, usize>::new();
    for f in &failures {
        *by_file
            .entry(f.split(' ').next().unwrap().to_string())
            .or_default() += 1;
    }
    eprintln!("problems by file: {by_file:?}");
    failures.truncate(20);
    assert!(n == 0, "{n} problems:\n{}", failures.join("\n"));
}

/// Every .123 sample saved as .123 keeps what Lotus 456 does not model:
/// the save starts from the file itself, so its charts (streams, ranges
/// and frames) and the streams after its records come back as they were,
/// and the saved file's own layout is understood again.
#[test]
fn every_123_sample_saved_keeps_the_rest_of_the_file() {
    use lotus_file::{keeps_original, write, FileFormat, SaveFormat};
    let Some(files) = sample_files() else {
        return;
    };
    let mut failures = Vec::new();
    let (mut kept, mut identical, mut not_understood) = (0, 0, Vec::new());
    for path in &files {
        let original = std::fs::read(path).unwrap();
        let Ok(f) = read(&original) else {
            continue;
        };
        if !matches!(f.format, FileFormat::Lotus123 { .. }) {
            continue;
        }
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        let wb = &f.workbook;
        if !keeps_original(wb) {
            not_understood.push(file);
            continue;
        }
        kept += 1;
        let bytes = match write(wb, SaveFormat::Lotus123) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("{file}: {e}"));
                continue;
            }
        };
        identical += (bytes == original) as usize;
        let back = match read(&bytes) {
            Ok(b) => b.workbook,
            Err(e) => {
                failures.push(format!("{file}: reads back as {e}"));
                continue;
            }
        };
        if !keeps_original(&back) {
            failures.push(format!("{file}: the saved file's layout is not understood"));
        }
        if back.embedded != wb.embedded {
            failures.push(format!("{file}: embedded objects differ"));
        }
        if back.chart_ranges != wb.chart_ranges || back.chart_frames != wb.chart_frames {
            failures.push(format!("{file}: chart ranges or frames differ"));
        }
        if back.sheets.len() != wb.sheets.len() || back.names != wb.names {
            failures.push(format!("{file}: sheets or names differ"));
        }
    }
    eprintln!(
        "{kept} .123 files kept ({identical} byte for byte); layout not understood: {}",
        not_understood.join(", ")
    );
    let n = failures.len();
    failures.truncate(20);
    assert!(n == 0, "{n} problems:\n{}", failures.join("\n"));
}

/// The sample scripts workbook (Extra/123/Scripts/scripts.123): its
/// LotusScript modules are read with their owners and events.
#[test]
fn scripts_are_read() {
    use lotus_file::scripts::ScriptOwner;
    let Some(files) = sample_files() else {
        eprintln!("LOTUS456_SAMPLES not set; skipping");
        return;
    };
    let Some(path) = files.iter().find(|p| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("scripts.123"))
    }) else {
        return;
    };
    let wb = read(&std::fs::read(path).unwrap()).unwrap().workbook;
    let globals = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
        .unwrap();
    assert!(globals
        .source
        .contains("Sub CreateToc\n\tTocDlg.Show\nEnd Sub"));
    let doc = wb
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Document)
        .unwrap();
    assert_eq!(doc.events, ["POLL1", "Opened", "PreClose", "PostClose"]);
    let dialogs = wb
        .scripts
        .iter()
        .filter(|m| matches!(&m.owner, ScriptOwner::Dialog { control: None, .. }))
        .count();
    assert_eq!(dialogs, 8);
    let toc = wb
        .scripts
        .iter()
        .find(|m| {
            m.owner
                == ScriptOwner::Dialog {
                    dialog: "TocDlg".into(),
                    control: Some("(TocDlg Globals)".into()),
                }
        })
        .unwrap();
    assert!(toc.source.contains("Sub CreateTocProc"));
    assert_eq!(
        wb.scripts
            .iter()
            .filter(|m| matches!(m.owner, ScriptOwner::Object(_)))
            .count(),
        26
    );
}

/// The dialog boxes of scripts.123, as 1-2-3 reports them (Left, Top,
/// Width, Height, TabIndex, Default, Cancel; tools/wine/script-probe.sh).
#[test]
fn dialogs_are_read() {
    use lotus_file::scripts::ControlClass;
    let Some(files) = sample_files() else {
        return;
    };
    let Some(path) = files.iter().find(|p| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("scripts.123"))
    }) else {
        return;
    };
    let wb = read(&std::fs::read(path).unwrap()).unwrap().workbook;
    let names: Vec<&str> = wb.dialogs.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names.len(), 8, "{names:?}");
    let d = wb.dialogs.iter().find(|d| d.name == "AutoSaveDlg").unwrap();
    assert_eq!(
        (d.caption.as_str(), d.left, d.top, d.width, d.height),
        ("Auto Save", 2500, 2000, 4335, 2770)
    );
    let got: Vec<(String, &str, i32, i32, i32, i32, u32)> = d
        .tab_order()
        .into_iter()
        .map(|i| {
            let c = &d.controls[i];
            (
                c.class.script_name().to_ascii_uppercase(),
                c.name.as_str(),
                c.left,
                c.top,
                c.width,
                c.height,
                c.tab_index,
            )
        })
        .collect();
    let want = [
        ("LOTUSCOMMANDBUTTON", "ID_OK", 2760, 120, 1215, 375, 1),
        ("LOTUSCOMMANDBUTTON", "ID_Cancel", 2760, 600, 1215, 375, 2),
        ("LOTUSLABEL", "IDP_Timer", 240, 120, 2055, 255, 3),
        ("LOTUSTEXTBOX", "IDE_Minutes", 240, 360, 1095, 375, 4),
        ("LOTUSLABEL", "IDP_Minutes", 1440, 480, 855, 255, 5),
        ("LOTUSFRAME", "IDF_Activate", 240, 960, 2175, 1215, 6),
        ("LOTUSOPTIONBUTTON", "IDO_Enable", 240, 360, 1815, 255, 7),
        ("LOTUSOPTIONBUTTON", "IDO_Disable", 240, 720, 1935, 255, 8),
    ];
    let want: Vec<_> = want
        .iter()
        .map(|w| (w.0.to_string(), w.1, w.2, w.3, w.4, w.5, w.6))
        .collect();
    assert_eq!(got, want);
    let ok = d.controls.iter().find(|c| c.name == "ID_OK").unwrap();
    let cancel = d.controls.iter().find(|c| c.name == "ID_Cancel").unwrap();
    assert_eq!(
        (ok.default, ok.cancel, cancel.default, cancel.cancel),
        (true, false, false, true)
    );
    assert_eq!(
        d.controls
            .iter()
            .find(|c| c.name == "IDE_Minutes")
            .unwrap()
            .caption,
        "10"
    );
    let frame = d
        .controls
        .iter()
        .position(|c| c.class == ControlClass::Frame)
        .unwrap();
    assert_eq!(
        d.controls.iter().filter(|c| c.frame == Some(frame)).count(),
        2
    );
    let v = wb.dialogs.iter().find(|d| d.name == "ViewDocDlg").unwrap();
    assert_eq!(
        (v.caption.as_str(), v.left, v.top, v.width, v.height),
        ("Open/Save View", 2000, 1500, 4095, 1815)
    );
    let order: Vec<&str> = v
        .tab_order()
        .into_iter()
        .map(|i| v.controls[i].name.as_str())
        .collect();
    assert_eq!(
        order,
        ["ID_OK", "ID_Cancel", "IDO_Save", "IDO_Open", "IDF_View"]
    );
    let t = wb.dialogs.iter().find(|d| d.name == "TocDlg").unwrap();
    assert_eq!(
        (t.caption.as_str(), t.left, t.top, t.width, t.height),
        ("Table of Contents", 2000, 2000, 6010, 3850)
    );
    for d in &wb.dialogs {
        for c in &d.controls {
            assert!(
                !matches!(c.class, ControlClass::Other(_)),
                "{}.{}",
                d.name,
                c.name
            );
        }
    }
}

/// The buttons of scripts.123: the 21 buttons, each with its sheet, its
/// text (the range its Click goes to) and its script.
#[test]
fn buttons_are_read() {
    use lotus_file::scripts::ScriptOwner;
    let Some(files) = sample_files() else {
        return;
    };
    let Some(path) = files.iter().find(|p| {
        p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("scripts.123"))
    }) else {
        return;
    };
    let wb = read(&std::fs::read(path).unwrap()).unwrap().workbook;
    use lotus_file::scripts::DrawnKind;
    let buttons = wb
        .drawn
        .iter()
        .filter(|b| b.kind == DrawnKind::Button)
        .count();
    assert_eq!(buttons, 21);
    // And the pictures the Table of Contents copies.
    let pictures: Vec<&str> = wb
        .drawn
        .iter()
        .filter(|b| b.kind == DrawnKind::Picture)
        .map(|b| b.name.as_str())
        .collect();
    assert!(
        pictures.contains(&"DrawBmp") && pictures.contains(&"RangeBmp"),
        "{pictures:?}"
    );
    let toc = &wb.drawn[0];
    assert_eq!(
        (toc.name.as_str(), toc.text.as_str(), toc.sheet),
        ("Script_01", "TOC", 0)
    );
    assert_eq!(
        [toc.left, toc.top, toc.right, toc.bottom],
        [973, 1665, 1168, 1860]
    );
    // Each button's script is found by its index.
    for b in &wb.drawn {
        assert!(
            wb.scripts
                .iter()
                .any(|m| m.owner == ScriptOwner::Object(b.index)),
            "{} has no script",
            b.name
        );
    }
    // The Contents buttons are each on a sheet of their own.
    let sheets: Vec<u8> = wb
        .drawn
        .iter()
        .filter(|b| b.text == "Contents")
        .map(|b| b.sheet)
        .collect();
    let mut uniq = sheets.clone();
    uniq.dedup();
    assert_eq!(uniq, sheets, "{sheets:?}");
    assert!(sheets.iter().all(|&s| s > 0), "{sheets:?}");
}

/// Every drawn object of every sample, written back unchanged, gives the
/// records the file had: saving starts from these.
#[test]
fn drawn_objects_rebuild_exactly() {
    let Some(files) = sample_files() else {
        return;
    };
    let mut seen = 0;
    for path in &files {
        let Ok(f) = read(&std::fs::read(path).unwrap()) else {
            continue;
        };
        for d in &f.workbook.drawn {
            assert!(
                !d.records.is_empty(),
                "{}: {} has no records",
                path.display(),
                d.name
            );
            assert_eq!(d.records_now(), d.records, "{}: {}", path.display(), d.name);
            seen += 1;
        }
    }
    eprintln!("{seen} drawn objects");
}

/// Drawn objects changed, deleted and copied are saved: scripts.123 with
/// its Contents button renamed and moved, a picture deleted, and a copy
/// of a button on its own sheet and of a picture on another sheet. `LOTUS456_DRAWN_OUT` keeps the file (to open in 1-2-3).
#[test]
fn drawn_objects_are_saved() {
    use lotus_file::scripts::DrawnKind;
    use lotus_file::{write, SaveFormat};
    let Some(dir) = std::env::var_os("LOTUS456_SAMPLES") else {
        return;
    };
    let path = std::path::Path::new(&dir).join("Extra/123/Scripts/scripts.123");
    let bytes = std::fs::read(&path).expect("the sample scripts.123");
    let mut wb = read(&bytes).unwrap().workbook;
    let before = wb.drawn.len();
    let toc = wb
        .drawn
        .iter()
        .position(|d| d.name == "ContentsBtn")
        .unwrap();
    wb.drawn[toc].name = "TocBtn".into();
    wb.drawn[toc].text = "Table".into();
    wb.drawn[toc].left += 150;
    wb.drawn[toc].right += 150;
    let ole = wb.drawn.iter().position(|d| d.name == "OleBmp").unwrap();
    let ole_sheet = wb.drawn[ole].sheet;
    wb.drawn.remove(ole);
    // A copy on the same sheet as the button, and one on a sheet with
    // nothing drawn.
    let mut a = wb.drawn[toc].clone();
    a.origin = None;
    a.name = "Copy1".into();
    a.top += 600;
    a.bottom += 600;
    // The picture to the first sheet (from the third).
    let other = 0;
    let mut b = wb
        .drawn
        .iter()
        .find(|d| d.name == "RangeBmp")
        .unwrap()
        .clone();
    b.origin = None;
    b.name = "Copy2".into();
    b.sheet = other;
    wb.drawn.push(a);
    wb.drawn.push(b);
    let out = write(&wb, SaveFormat::Lotus123).unwrap();
    if let Some(p) = std::env::var_os("LOTUS456_DRAWN_OUT") {
        std::fs::write(p, &out).unwrap();
    }
    let back = read(&out).unwrap().workbook;
    assert_eq!(back.drawn.len(), before + 1);
    let find = |n: &str| back.drawn.iter().find(|d| d.name == n);
    let t = find("TocBtn").expect("renamed");
    assert_eq!((t.text.as_str(), t.left), ("Table", wb.drawn[toc].left));
    assert!(find("ContentsBtn").is_none() && find("OleBmp").is_none());
    let c1 = find("Copy1").expect("copy on its sheet");
    assert_eq!(
        (c1.kind, c1.sheet, c1.top),
        (DrawnKind::Button, t.sheet, t.top + 600)
    );
    let c2 = find("Copy2").expect("copy on another sheet");
    assert_eq!((c2.kind, c2.sheet), (DrawnKind::Picture, other));
    assert!(back
        .drawn
        .iter()
        .all(|d| d.sheet != ole_sheet || d.name != "OleBmp"));
    // The copied button keeps its script.
    assert!(back
        .scripts
        .iter()
        .any(|m| m.owner == lotus_file::scripts::ScriptOwner::Object(c1.index)));
    // Saved again unchanged, the same bytes.
    let again = write(&back, SaveFormat::Lotus123).unwrap();
    if let Some(p) = std::env::var_os("LOTUS456_DRAWN_OUT") {
        std::fs::write(format!("{}.again", p.to_string_lossy()), &again).unwrap();
    }
    let first = again.iter().zip(&out).position(|(a, b)| a != b);
    assert!(
        again == out,
        "saved again: differs at {first:?} ({} and {} bytes)",
        again.len(),
        out.len()
    );
}

/// Range objects (record 0x642) carry a version: 3 in the blank workbook,
/// 4 in scripts.123. An added sheet and a new chart take the file's own,
/// or 1-2-3 crashes opening the file (checked in 1-2-3 9.8: scripts.123
/// with a sheet added after the first, one at the end, and a chart, all
/// open, and 1-2-3's own sheet added there has 4).
#[test]
fn added_sheets_and_charts_take_the_files_range_version() {
    use lotus_file::{Address, Block, ChartSpec, ChartType, SaveFormat};
    let Some(dir) = std::env::var_os("LOTUS456_SAMPLES") else {
        return;
    };
    let path = std::path::Path::new(&dir).join("Extra/123/Scripts/scripts.123");
    let original = read(&std::fs::read(path).unwrap()).unwrap().workbook;
    let versions = |bytes: &[u8]| {
        let tag = [0x42, 0x06, 4, 0];
        let n = |v: u8| {
            bytes
                .windows(8)
                .filter(|w| w[..4] == tag && w[4..] == [v, 0, 0, 0])
                .count()
        };
        (n(3), n(4))
    };
    let mut wb = original.clone();
    wb.insert_sheets(1, 1).unwrap();
    wb.insert_sheets(11, 1).unwrap();
    let bytes = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
    // Two range objects in each of the 12 sheets, and one shared.
    assert_eq!(versions(&bytes), (0, 25));
    if let Some(p) = std::env::var_os("LOTUS456_SHEETS_OUT") {
        std::fs::write(p, &bytes).unwrap();
    }
    let mut wb = original;
    for r in 59..63u16 {
        for c in 1..5u8 {
            wb.sheets[9].cells.insert(
                (r, c),
                lotus_file::Cell::Number(f64::from(r) * f64::from(c)),
            );
        }
    }
    let b = Block::new(Address::new(9, 1, 59), Address::new(9, 4, 62));
    let spec = ChartSpec::of_block(&wb, b, ChartType::Bar);
    wb.add_chart(spec);
    let bytes = lotus_file::write(&wb, SaveFormat::Lotus123).unwrap();
    assert_eq!(versions(&bytes), (0, 21 + 7));
}
