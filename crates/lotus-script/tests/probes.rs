//! Scripts run in LotusScript in 1-2-3 9.8 itself (tools/wine/script-probe.sh)
//! and what they wrote there (tests/data/probes.txt): Lotus 456 must write
//! the same.

use lotus_script::{Interp, Recorder};

/// The probe as script-probe.sh wraps it.
fn wrap(decl: &str, body: &str) -> String {
    format!(
        "{decl}\nSub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{body}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err; Error$\nResume Next\nEnd Sub\n"
    )
}

fn run(name: &str, decl: &str, body: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("lotus-script-probe-{}-{name}", std::process::id()));
    std::fs::create_dir_all(dir.join("probe")).unwrap();
    let host = Recorder {
        root: Some(dir.clone()),
        // 30 November 2026, as when the probes ran.
        clock: Some(46356.25),
        ..Default::default()
    };
    let mut it = Interp::new(Box::new(host));
    let module = match lotus_script::compile(&wrap(decl, body)) {
        Ok(m) => m,
        Err(e) => return format!("compile error: {e}"),
    };
    if let Err(e) = it.load(module) {
        return format!("load error: {e}");
    }
    if let Err(e) = it.call("Probe", vec![]) {
        return format!("run error: {e}");
    }
    let out = std::fs::read(dir.join("probe/out.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out)
        .replace("\r\n", "\n")
        .trim_end_matches('\n')
        .to_string()
}

/// Lines skipped: Erl counts from the top of the whole module, and the
/// Script Editor puts section lines of its own above the probe.
const SKIP: &[&str] = &["H1 11 "];

#[test]
fn probes_match_1_2_3() {
    let data = include_str!("data/probes.txt");
    let mut failures = Vec::new();
    let mut count = 0;
    for chunk in data.split("#### ").skip(1) {
        let (name, rest) = chunk.split_once('\n').unwrap();
        // Probes of 1-2-3's objects (o...) run in lotus-macro's tests.
        if name.starts_with('o') {
            continue;
        }
        let (body, expected) = rest.split_once("==== 1-2-3\n").unwrap();
        let expected = expected.trim_end_matches('\n');
        let (decl, body) = body.split_once("==== probe\n").unwrap_or(("", body));
        let got = run(name, decl, body.trim_end_matches('\n'));
        let exp_lines: Vec<&str> = expected.lines().collect();
        let got_lines: Vec<&str> = got.lines().collect();
        for k in 0..exp_lines.len().max(got_lines.len()) {
            let e = exp_lines.get(k).copied().unwrap_or("<none>");
            let g = got_lines.get(k).copied().unwrap_or("<none>");
            count += 1;
            if e != g && !SKIP.iter().any(|s| e.starts_with(s)) {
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
