//! Run a probe as tools/wine/script-probe.sh would in 1-2-3, and print
//! what it wrote: `probe PROBE.lss` (with PROBE.decl if there is one).
use lotus_script::{Interp, Recorder};

fn main() {
    let path = std::env::args().nth(1).expect("PROBE.lss");
    let body = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    let decl = std::fs::read_to_string(path.trim_end_matches(".lss").to_string() + ".decl")
        .unwrap_or_default();
    let src = format!(
        "{decl}\nSub Probe\nOpen \"C:\\probe\\out.txt\" For Output As #1\nOn Error GoTo ProbeError\n{}\nClose #1\nExit Sub\nProbeError:\nPrint #1, \"ERR\"; Err; Error$\nResume Next\nEnd Sub\n",
        body.trim_end()
    );
    let dir = std::env::temp_dir().join(format!("lotus-script-probe-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("probe")).unwrap();
    let mut it = Interp::new(Box::new(Recorder {
        root: Some(dir.clone()),
        clock: Some(46356.25),
        ..Default::default()
    }));
    let m = lotus_script::compile(&src).unwrap_or_else(|e| panic!("compile: {e}"));
    it.load(m).unwrap_or_else(|e| panic!("load: {e}"));
    if let Err(e) = it.call("Probe", vec![]) {
        println!("run error: {e}");
    }
    print!(
        "{}",
        String::from_utf8_lossy(&std::fs::read(dir.join("probe/out.txt")).unwrap_or_default())
            .replace("\r\n", "\n")
    );
    let _ = std::fs::remove_dir_all(dir);
}
