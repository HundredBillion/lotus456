//! Build a file for checking Lotus 456's writer against 1-2-3 itself:
//! `wine_probe IN OUT.wk4 RESULT` reads IN, adds an autoexecute macro (\0,
//! in cell IV1 of the first sheet) that saves the workbook as RESULT (a
//! Windows path, e.g. C:\probe\out.123) and exits 1-2-3, then writes OUT.
//! Open OUT in 1-2-3 (`123w.exe OUT`) and compare RESULT with IN.

use lotus_file::{Address, Block, Cell, LabelPrefix};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [input, out, result] = &a[..] else {
        eprintln!("usage: wine_probe IN OUT.wk4|OUT.wk3|OUT.wk1 RESULT");
        std::process::exit(2);
    };
    let mut wb = lotus_file::read(&std::fs::read(input).unwrap())
        .unwrap()
        .workbook;
    let at = Address::new(0, 255, 0);
    let mac = format!("{{FILE-SAVE \"{result}\";\"1-2-3\";;\"replace\"}}{{FILE-EXIT \"yes\"}}");
    wb.set(
        at,
        Cell::Label {
            prefix: LabelPrefix::Left,
            text: mac,
        },
    );
    wb.set_name("\\0", Block::cell(at));
    lotus_calc::commands::store_values(&mut wb);
    let fmt = lotus_file::SaveFormat::for_path(out).expect("OUT must end in .wk4, .wk3 or .wk1");
    std::fs::write(out, lotus_file::write(&wb, fmt).unwrap()).unwrap();
}
