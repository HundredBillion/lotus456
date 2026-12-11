//! `cellstyle FILE CELL...`: print the style, raw style record and layer
//! values at each cell.
fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let wb = lotus_file::read(&std::fs::read(&a[0]).unwrap())
        .unwrap()
        .workbook;
    for (k, l) in &wb.layers {
        let n: usize = l.values.values().map(|r| r.runs().count()).sum();
        println!(
            "layer {k:x} depth {} header {:x?} runs {n}",
            l.depth(),
            l.header.as_ref().map(|h| h.0)
        );
        for (s, r) in &l.values {
            for (c, f, t, v) in r.runs().take(12) {
                println!("   s{s} c{c} r{f}-{t}: {}", hex(v));
            }
        }
    }
    for c in &a[1..] {
        let at: lotus_file::Address = c.parse().unwrap();
        let sid = wb.sheets[at.sheet as usize]
            .styles
            .get(at.row, at.col)
            .copied();
        println!("{c}: style id {sid:x?} {:?}", wb.style_at(at));
        if let Some(id) = sid {
            for r in &wb.style_records {
                if r[0..2] == [0xD2, 0x0F] && u16::from_le_bytes([r[2], r[3]]) == id {
                    println!("   rec {}", hex(&r[8..]));
                }
            }
        }
        for (k, l) in &wb.layers {
            if let Some(v) = l.values.get(&at.sheet).and_then(|r| {
                if l.depth() == 3 {
                    r.get(at.row, at.col)
                } else {
                    r.get(at.row, 0)
                }
            }) {
                println!("   layer {k:x}: {}", hex(v));
            }
        }
    }
}
