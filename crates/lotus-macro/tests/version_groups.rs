//! Showing a version group from a script (VersionGroup.MakeCurrent) and
//! @SCENARIOLAST, as 1-2-3 9.8 does them (analysis/scripts/probes/
//! versions, v4 and v5): the group's versions go onto the sheet, what was
//! typed under the version replaced goes back into it, and @SCENARIOLAST
//! of the file names the group, ERR before one has been shown. And making,
//! changing and deleting versions and groups from a script, as 1-2-3 did
//! in probe v8.

use std::cell::RefCell;
use std::rc::Rc;

use lotus_file::versions::{
    GroupMember, History, Version, VersionCell, VersionGroup, VersionedRange,
};
use lotus_file::{Address, Cell};
use lotus_macro::script::{QuietUi, Session123, Workspace};
use lotus_script::Interp;

fn version(name: &str, a1: f64) -> Version {
    Version {
        name: name.into(),
        history: History::default(),
        hidden: false,
        protected: false,
        styles_kept: false,
        cells: vec![(Address::new(0, 0, 0), VersionCell::Number(a1))],
        styles: Vec::new(),
    }
}

fn group(name: &str, v: &str) -> VersionGroup {
    VersionGroup {
        name: name.into(),
        history: History {
            comment: Some(format!("{name} comment")),
            ..History::default()
        },
        members: vec![GroupMember {
            range: "SALES".into(),
            version: v.into(),
            creator: String::new(),
        }],
    }
}

#[test]
fn make_current_and_scenariolast() {
    let a1 = Address::new(0, 0, 0);
    // A real file, so that @SCENARIOLAST can match its argument against
    // the workbook's path on every system (on Windows "/probe/vers4" has
    // no drive and is not absolute).
    let dir = std::env::temp_dir().join(format!("lotus-macro-vg-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("probe")).unwrap();
    let wb_path = dir.join("probe").join("vers4.123");
    std::fs::write(&wb_path, b"").unwrap();
    let wb_path = wb_path.to_str().unwrap().to_string();
    let mut ws = Workspace {
        file_name: Some(wb_path.clone()),
        ..Default::default()
    };
    ws.wb.sheets.push(Default::default());
    ws.wb.set(a1, Cell::Number(11.0));
    ws.wb.versions.ranges.push(VersionedRange {
        name: "SALES".into(),
        start: a1,
        end: Address::new(0, 1, 0),
        current: Some("Worst".into()),
        versions: vec![version("Best", 10.0), version("Worst", 11.0)],
    });
    ws.wb.versions.groups = vec![group("Plan", "Best"), group("Other", "Worst")];
    let ws = Rc::new(RefCell::new(ws));
    let ui = QuietUi {
        root: Some(dir.clone()),
        ..Default::default()
    };
    let mut it = Interp::new(Box::new(Session123::new(ws.clone(), Box::new(ui))));
    let wb = wb_path.trim_end_matches(".123");
    let body = r#"
[G1].Contents = "@SCENARIOLAST(""{wb}"")"
Print #1, "G1|"; [G1].CellDisplay
Dim g As Variant
Set g = CurrentDocument.VersionGroup("Plan")
Print #1, "VG|"; g.Name; "|"; g.Description
[A1].Contents = "99"
g.MakeCurrent
Print #1, "PLAN|"; [A1].CellDisplay; "|"; [G1].CellDisplay
CurrentDocument.VersionGroup("Other").MakeCurrent
Print #1, "OTHER|"; [A1].CellDisplay; "|"; [G1].CellDisplay
Set g = CurrentDocument.VersionGroup("plan")
"#;
    let src = format!(
        "Sub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err\nResume Next\nEnd Sub\n",
        body.replace("{wb}", wb)
    );
    let m = lotus_script::compile(&src).unwrap();
    it.load(m).unwrap();
    it.call("Probe", vec![]).unwrap();
    let out = std::fs::read_to_string(dir.join("probe/out.txt")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        out.replace("\r\n", "\n").trim_end(),
        "G1|ERR\nVG|Plan|Plan comment\nPLAN|10|Plan\nOTHER|99|Other\nERR 3017"
    );
    assert_eq!(ws.borrow().wb.versions.shown.as_deref(), Some("Other"));
}

/// Runs `body` as probe v8 ran it in 1-2-3 (on a blank sheet) and gives
/// what it printed.
fn run_probe(body: &str) -> String {
    let mut ws = Workspace::default();
    ws.wb.sheets.push(Default::default());
    let ws = Rc::new(RefCell::new(ws));
    let dir = std::env::temp_dir().join(format!("lotus-macro-v8-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("probe")).unwrap();
    let ui = QuietUi {
        root: Some(dir.clone()),
        ..Default::default()
    };
    let mut it = Interp::new(Box::new(Session123::new(ws, Box::new(ui))));
    let src = format!(
        "Sub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{body}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err\nResume Next\nEnd Sub\n"
    );
    let m = lotus_script::compile(&src).unwrap();
    it.load(m).unwrap();
    it.call("Probe", vec![]).unwrap();
    let out = std::fs::read_to_string(dir.join("probe/out.txt")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out.replace("\r\n", "\n").trim_end().to_string()
}

/// Probe v8's script (its Share and Author lines left out), and what 1-2-3
/// 9.8 printed for it.
#[test]
fn making_versions_as_in_1_2_3() {
    let out = run_probe(
        r#"
[A1].Contents = "10"
[B1].Contents = "20"
[A2].Contents = "+A1*2"
CurrentDocument.CreateRangeName "SALES", [A:A1..A:B2]
Dim v As Variant, w As Variant, g As Variant, x As Variant
Set v = [SALES].NewVersion("Best")
Print #1, "NV1|"; v.Name; "|"; v.VersionName; "|"; v.StylesRetained; "|"; [SALES].CurrentVersion.Name
Set x = [SALES.Original]
Print #1, "ORIG|"; x.Name; "|"; x.StylesRetained
Set w = [SALES].NewVersion("Best")
Print #1, "DUP|"; w.Name
Set w = [SALES].NewVersion()
Print #1, "NONAME|"; w.Name; "|"; [SALES].CurrentVersion.Name
[A1].Contents = "11"
Set w = [SALES].NewVersion("Worst")
Print #1, "W|"; w.Name; "|"; [A1].CellValue
[A1].Contents = "12"
w.Description = "bad"
w.StylesRetained = True
Print #1, "WD|"; w.Description; "|"; w.StylesRetained
v.MakeCurrent
Print #1, "MC|"; [A1].CellValue; "|"; [SALES].CurrentVersion.Name
[SALES.Version 3].DeleteVersion
Print #1, "DEL3|"; [SALES].CurrentVersion.Name
v.DeleteVersion
Print #1, "DELCUR|"; [A1].CellValue
Print #1, "DELCUR2|"; [SALES].CurrentVersion.Name
Set g = CurrentDocument.NewVersionGroup("Grp")
Print #1, "G|"; g.Name
g.AddVersion "SALES", "Worst"
Print #1, "GA|"; g.Versions.Count
g.AddVersion "SALES", "Original"
Print #1, "GA2|"; g.Versions.Count
g.AddVersion "SALES", "Nope"
Print #1, "GA3|"; g.Versions.Count
Set x = CurrentDocument.NewVersionGroup()
Print #1, "GNONAME|"; x.Name
Set x = CurrentDocument.NewVersionGroup("Grp")
Print #1, "GDUP|"; x.Name
x.AddVersion "SALES", "Worst"
x.RemoveVersion "SALES"
Print #1, "REM|"; x.Versions.Count
x.DeleteVersionGroup
CurrentDocument.VersionGroup("VersionGroup 1").DeleteVersionGroup
Print #1, "GDEL|"; CurrentDocument.VersionGroup("Grp").Name
g.MakeCurrent
Print #1, "GMC|"; [A1].CellValue; "|"; [SALES].CurrentVersion.Name
"#,
    );
    assert_eq!(
        out,
        "NV1|SALES.Best|Best|False|SALES.Best
ORIG|SALES.Original|True
DUP|SALES.Best
NONAME|SALES.Version 1|SALES.Version 1
W|SALES.Worst| 11 
WD|bad|True
MC| 10 |SALES.Best
ERR 159 
DEL3|SALES.Best
DELCUR| 10 
DELCUR2|SALES.Best
G|Grp
GA| 1 
GA2| 1 
ERR 3041 
GA3| 1 
GNONAME|VersionGroup 1
GDUP|Grp
REM| 0 
GDEL|Grp
GMC| 10 |SALES.Original"
    );
}
