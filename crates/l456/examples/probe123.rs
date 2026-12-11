//! `probe123 IN OUT.123 [no-styletable] [no-layers] [no-styles] [no-formats] [no-widths]`:
//! save IN as .123 with parts left out, to find what 1-2-3 objects to.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut wb = lotus_file::read(&std::fs::read(&a[0]).unwrap())
        .unwrap()
        .workbook;
    for flag in &a[2..] {
        match flag.as_str() {
            "no-styletable" => wb.style_records.clear(),
            "no-layers" => wb.layers.clear(),
            "no-styles" => wb
                .sheets
                .iter_mut()
                .for_each(|s| s.styles = Default::default()),
            "no-formats" => wb
                .sheets
                .iter_mut()
                .for_each(|s| s.formats = Default::default()),
            "no-widths" => wb.sheets.iter_mut().for_each(|s| {
                s.col_widths.clear();
                s.col_widths_twips.clear()
            }),
            f => panic!("{f}"),
        }
    }
    lotus_calc::commands::store_values(&mut wb);
    std::fs::write(
        &a[1],
        lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap(),
    )
    .unwrap();
}
