//! `roundtrip IN.123 OUT.123 [EDIT...]`: read a file, make some edits and
//! save it as .123, for checking in 1-2-3 that saving keeps the rest of
//! the file. Edits: `set A:B2 42` (a number), `label A:B2 text`,
//! `formula A:B2 @SUM(1;2)`,
//! `rows SHEET AT N` (insert rows), `sheet AT` (insert a sheet),
//! `delsheet AT`, `name NAME A:H10`, `chart TYPE A:A1..A:E5 TITLE` (make
//! a chart), `change TYPE RANGE TITLE` (remake the first chart), `delchart K`.
use lotus_file::{Address, Block, Cell, ChartSpec, ChartType, LabelPrefix};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let file = lotus_file::read(&std::fs::read(&a[0]).unwrap()).unwrap();
    let mut wb = file.workbook;
    let mut e = a[2..].iter();
    while let Some(cmd) = e.next() {
        let mut arg = || e.next().expect("an argument").clone();
        match cmd.as_str() {
            "set" => {
                let at: Address = arg().parse().unwrap();
                wb.set(at, Cell::Number(arg().parse().unwrap()));
            }
            "formula" => {
                let at: Address = arg().parse().unwrap();
                let text = arg();
                wb.set(at, lotus_calc::entry::parse_entry(&text, at).unwrap().cell);
            }
            "label" => {
                let at: Address = arg().parse().unwrap();
                let text = arg();
                wb.set(
                    at,
                    Cell::Label {
                        prefix: LabelPrefix::Left,
                        text,
                    },
                );
            }
            "rows" => {
                let s: u8 = arg().parse().unwrap();
                let at: u16 = arg().parse().unwrap();
                let n: u16 = arg().parse().unwrap();
                wb.insert_rows((s, s), at, n).unwrap();
            }
            "name" => {
                let name = arg();
                let at: Address = arg().parse().unwrap();
                wb.set_name(&name, lotus_file::Block::cell(at));
            }
            "chart" | "change" => {
                let kind = match arg().as_str() {
                    "line" => ChartType::Line,
                    "area" => ChartType::Area,
                    "pie" => ChartType::Pie,
                    "xy" => ChartType::Xy,
                    "mixed" => ChartType::Mixed,
                    "hlco" => ChartType::Hlco,
                    _ => ChartType::Bar,
                };
                let range = arg();
                let (a, b) = range.split_once("..").unwrap_or((&range, &range));
                let block = Block::new(a.parse().unwrap(), b.parse().unwrap());
                let title = arg();
                let mut spec = ChartSpec::of_block(&wb, block, kind);
                spec.title[0] = (!title.is_empty()).then_some(title);
                if cmd == "chart" {
                    wb.add_chart(spec);
                } else {
                    // Change the first chart, keeping its place.
                    let c = wb.charts()[0].clone();
                    spec.frame = c.frame.unwrap_or(spec.frame);
                    spec.sheet = c.sheet;
                    wb.change_chart(&c, spec);
                }
            }
            "delchart" => {
                let k: usize = arg().parse().unwrap();
                let c = wb.charts()[k].clone();
                wb.delete_chart(&c);
            }
            "sheet" => wb.insert_sheets(arg().parse().unwrap(), 1).unwrap(),
            "delsheet" => wb.delete_sheets(arg().parse().unwrap(), 1),
            other => panic!("unknown edit {other}"),
        }
    }
    println!("keeps the original: {}", lotus_file::keeps_original(&wb));
    // As the app does: save each formula's value with it.
    lotus_calc::commands::store_values(&mut wb);
    let bytes = lotus_file::write(&wb, lotus_file::SaveFormat::Lotus123).unwrap();
    std::fs::write(&a[1], bytes).unwrap();
}
