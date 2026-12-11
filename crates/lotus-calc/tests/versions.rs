//! The Version Manager @functions against files 1-2-3 9.8 saved: scripts
//! made versions of a range and entered @VERSIONCURRENT, @VERSIONINFO,
//! @VERSIONDATA, @SCENARIOINFO and @SCENARIOLAST formulas, and 1-2-3 saved
//! each formula's result with it. Lotus 456 must calculate the same.
//!
//! The files (vers1-3.123, made by analysis/scripts/probes/versions
//! v1-v3) hold the name of the user who made them, so they are kept
//! outside the repository: point LOTUS456_PROBES at the probes folder
//! (the one holding versions/).

use lotus_calc::{Engine, Value};
use lotus_file::{Address, Cell};

#[test]
fn version_functions_match_1_2_3() {
    let Some(root) = std::env::var_os("LOTUS456_PROBES") else {
        eprintln!("LOTUS456_PROBES not set; skipping");
        return;
    };
    let dir = std::path::Path::new(&root).join("versions");
    let mut checked = 0;
    let mut failures = Vec::new();
    for file in ["vers1.123", "vers2.123", "vers3.123"] {
        let bytes = std::fs::read(dir.join(file)).expect(file);
        let wb = lotus_file::read(&bytes).unwrap().workbook;
        assert!(!wb.versions.ranges.is_empty(), "{file}: no versions read");
        let eng = Engine::new(&wb);
        // Wine's US settings: M/d/yyyy, h:mm:ss tt.
        let wine = lotus_calc::intl::Intl {
            century: true,
            ..Default::default()
        };
        for (&(row, col), cell) in &wb.sheets[0].cells {
            let Cell::Formula {
                expr: Ok(e),
                cached,
                cached_text,
                ..
            } = cell
            else {
                continue;
            };
            let at = Address::new(0, col, row);
            let text = e.to_lotus(at);
            if !["VERSION", "SCENARIO"].iter().any(|f| text.contains(f)) {
                continue;
            }
            let want = match (cached_text, cached) {
                (Some(t), _) => Value::Text(t.clone()),
                (None, Some(n)) if n.is_nan() => Value::Err,
                (None, Some(n)) => Value::Number(*n),
                (None, None) => continue,
            };
            let got = lotus_calc::intl::scoped(wine.clone(), || eng.value(at));
            checked += 1;
            let same = match (&got, &want) {
                (Value::Number(a), Value::Number(b)) => (a - b).abs() < 1e-6,
                (a, b) => a == b,
            };
            if !same {
                failures.push(format!("{file} {at}: {text}: 1-2-3 {want:?}, ours {got:?}"));
            }
        }
    }
    assert!(checked >= 50, "only {checked} formulas checked");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// vers4.123 (probes/versions/v4): groups Plan (SALES Best, COSTS Low)
/// and Other (SALES Worst). Showing Plan puts 11 in A1 and 7 in D1, as
/// 1-2-3 showed (v5); @SCENARIOLAST of the file then names it.
#[test]
fn version_groups_match_1_2_3() {
    let Some(root) = std::env::var_os("LOTUS456_PROBES") else {
        return;
    };
    let path = std::path::Path::new(&root).join("versions/vers4.123");
    let bytes = std::fs::read(&path).unwrap();
    let mut wb = lotus_file::read(&bytes).unwrap().workbook;
    let members = |g: &str| -> Vec<(String, String)> {
        let g = wb.versions.group(g, None).unwrap();
        g.members
            .iter()
            .map(|m| (m.range.clone(), m.version.clone()))
            .collect()
    };
    let pair = |r: &str, v: &str| (r.to_string(), v.to_string());
    assert_eq!(
        members("Plan"),
        [pair("SALES", "Best"), pair("COSTS", "Low")]
    );
    assert_eq!(members("Other"), [pair("SALES", "Worst")]);
    let session = lotus_calc::Session {
        path: Some(path.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let formula = format!("@SCENARIOLAST(\"{}\")", path.with_extension("").display());
    let g1 = Address::new(0, 6, 0);
    wb.set(
        g1,
        lotus_calc::entry::parse_entry(&formula, g1).unwrap().cell,
    );
    let eng = Engine::new(&wb).with_session(session.clone());
    assert_eq!(eng.value(g1), Value::Err);
    wb.show_version_group("Plan").unwrap();
    let eng = Engine::new(&wb).with_session(session);
    assert_eq!(eng.value(Address::new(0, 0, 0)), Value::Number(11.0));
    assert_eq!(eng.value(Address::new(0, 3, 0)), Value::Number(7.0));
    assert_eq!(eng.value(g1), Value::Text("Plan".into()));
}

/// Saving after showing a group writes the versions as they are now: the
/// ranges' current versions, the shown version's cells as typed since,
/// and the replaced version's cells; an untouched file's version records
/// are kept byte for byte.
#[test]
fn saving_after_showing_a_group() {
    let Some(root) = std::env::var_os("LOTUS456_PROBES") else {
        return;
    };
    let bytes = std::fs::read(std::path::Path::new(&root).join("versions/vers4.123")).unwrap();
    let records = |b: &[u8]| -> Vec<u8> {
        // The version records' bytes, in order.
        let mut out = Vec::new();
        let mut i = 0;
        while i + 4 <= b.len() {
            let op = u16::from_le_bytes([b[i], b[i + 1]]);
            let n = u16::from_le_bytes([b[i + 2], b[i + 3]]) as usize;
            if (0x0A00..=0x0A1F).contains(&op) {
                out.extend_from_slice(&b[i..i + 4 + n]);
            }
            i += 4 + n;
        }
        out
    };
    let mut wb = lotus_file::read(&bytes).unwrap().workbook;
    let same = lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap();
    assert_eq!(records(&same), records(&bytes), "untouched versions kept");

    wb.show_version_group("Plan").unwrap();
    wb.set(Address::new(0, 0, 0), Cell::Number(55.0));
    let saved = lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap();
    // 1-2-3 goes by the current version's place (Best is the first).
    let place = b"SALES\0\x01Best\0\x01\x00";
    assert!(records(&saved).windows(place.len()).any(|w| w == place));
    let back = lotus_file::read(&saved).unwrap().workbook;
    let v = &back.versions;
    let sales = v.range("SALES").unwrap();
    assert_eq!(sales.current.as_deref(), Some("Best"));
    assert_eq!(v.range("COSTS").unwrap().current.as_deref(), Some("Low"));
    let a1 = |name: &str| {
        sales
            .version(name, None)
            .unwrap()
            .cells
            .iter()
            .find(|(a, _)| *a == Address::new(0, 0, 0))
            .map(|(_, c)| c.clone())
    };
    use lotus_file::versions::VersionCell::Number;
    assert_eq!(a1("Best"), Some(Number(55.0)));
    assert_eq!(a1("Worst"), Some(Number(11.0)));
    assert_eq!(v.groups.len(), 2);
    assert_eq!(back.get(Address::new(0, 0, 0)), Some(&Cell::Number(55.0)));
}

/// Versions made in Lotus 456 (as probes/versions/v8 made them in 1-2-3):
/// the first version of a range comes with Original, a name in use makes
/// nothing, an unnamed one is `Version 1`, the current version cannot be
/// deleted, and a group holds one version of each range. Saved in a new
/// file and read back, all of it is there.
#[test]
fn making_versions_and_groups() {
    use lotus_file::versions::{Stamp, VersionCell};
    let (a1, b1, a2) = (
        Address::new(0, 0, 0),
        Address::new(0, 1, 0),
        Address::new(0, 0, 1),
    );
    let mut wb = lotus_file::Workbook::default();
    wb.sheets.push(Default::default());
    wb.set(a1, Cell::Number(10.0));
    wb.set(b1, Cell::Number(20.0));
    let e = lotus_calc::entry::parse_entry("+A1*2", a2).unwrap().cell;
    wb.set(a2, e);
    wb.set_name("SALES", lotus_file::Block::new(a1, Address::new(0, 1, 1)));
    let by = Stamp {
        who: "someone",
        when: 46356.5,
    };
    assert_eq!(wb.new_version("sales", Some("Best"), by).unwrap(), "Best");
    assert_eq!(wb.new_version("SALES", Some("Best"), by).unwrap(), "Best");
    assert_eq!(wb.new_version("SALES", None, by).unwrap(), "Version 1");
    wb.set(a1, Cell::Number(11.0));
    wb.new_version("SALES", Some("Worst"), by).unwrap();
    wb.set(a1, Cell::Number(12.0));
    wb.version_mut("SALES", "Worst").unwrap().history.comment = Some("bad".into());
    wb.show_range_version("SALES", "Best").unwrap();
    assert_eq!(wb.get(a1), Some(&Cell::Number(10.0)));
    wb.delete_version("SALES", "Best").unwrap();
    assert!(wb
        .versions
        .range("SALES")
        .unwrap()
        .version("Best", None)
        .is_some());
    assert!(wb.delete_version("SALES", "Nope").is_err());
    let g = wb.new_version_group(Some("Grp"), by);
    wb.add_to_version_group(&g, "SALES", "Worst", None, by)
        .unwrap();
    wb.add_to_version_group(&g, "SALES", "Original", None, by)
        .unwrap();
    assert!(wb
        .add_to_version_group(&g, "SALES", "Nope", None, by)
        .is_err());
    assert_eq!(wb.new_version_group(None, by), "VersionGroup 1");
    wb.delete_version_group("VersionGroup 1");

    let saved = lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap();
    let back = lotus_file::read(&saved).unwrap().workbook;
    let r = back.versions.range("SALES").unwrap();
    let names: Vec<&str> = r.versions.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Best", "Original", "Version 1", "Worst"]);
    assert_eq!(r.current.as_deref(), Some("Best"));
    let a1_of = |v: &str| r.version(v, None).unwrap().cells[0].1.clone();
    assert_eq!(a1_of("Version 1"), VersionCell::Number(11.0));
    assert_eq!(a1_of("Worst"), VersionCell::Number(12.0));
    assert_eq!(a1_of("Original"), VersionCell::Number(10.0));
    let w = r.version("Worst", None).unwrap();
    assert_eq!(w.history.comment.as_deref(), Some("bad"));
    assert_eq!(w.history.creator, "someone");
    assert_eq!(w.cells.len(), 4, "every cell, the blank B2 too");
    assert!(r.version("Original", None).unwrap().styles_kept);
    assert_eq!(back.versions.groups.len(), 1);
    let g = &back.versions.groups[0];
    assert_eq!(g.members.len(), 1);
    assert_eq!(g.members[0].version, "Original");
    // Saved again unchanged, the version records stay as they are.
    let again = lotus_file::write(&back, lotus_file::SaveFormat::Lotus123).unwrap();
    assert_eq!(
        lotus_file::read(&again).unwrap().workbook.versions,
        back.versions
    );
}
