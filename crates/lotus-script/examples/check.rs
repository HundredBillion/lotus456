//! Parse script files and report syntax errors: `check FILE.lss...`.
fn main() {
    let mut bad = 0;
    for p in std::env::args().skip(1) {
        let b = std::fs::read(&p).unwrap();
        let src: String =
            String::from_utf8(b.clone()).unwrap_or_else(|_| b.iter().map(|&c| c as char).collect());
        if let Err(e) = lotus_script::compile(&src) {
            bad += 1;
            println!("{p}: {e}");
        }
    }
    println!("{bad} with errors");
}
