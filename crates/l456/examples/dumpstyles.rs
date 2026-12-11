//! `dumpstyles FILES...`: print each file's raw style records and the
//! distinct 0x294 layer values, for decoding colours and borders.
fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
fn main() {
    for f in std::env::args().skip(1) {
        let Ok(r) = lotus_file::read(&std::fs::read(&f).unwrap()) else {
            continue;
        };
        let wb = r.workbook;
        println!("== {f}");
        for s in &wb.style_records {
            let sub = u16::from_le_bytes([s[0], s[1]]);
            if sub == 4060 || std::env::var_os("ALL").is_some() {
                println!("  {sub} {}", hex(&s[2..]));
            }
        }
        if let Some(l) = wb.layers.get(&0x294) {
            for (k, v) in &l.values {
                let mut seen = std::collections::BTreeSet::new();
                for (_, _, _, val) in v.runs() {
                    seen.insert(val.clone());
                }
                for val in seen {
                    println!("  294[{k}] {}", hex(&val));
                }
            }
        }
    }
}
