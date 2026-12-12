//! `l456`: inspect and convert Lotus 1-2-3 files.
//!
//! ```text
//!   l456 info  FILE            format, sheets, cell counts, unread records
//!   l456 cells FILE            every cell: address, kind, content
//!   l456 csv   FILE [SHEET]    one sheet as CSV (SHEET = letter or name, default A)
//!   l456 view  FILE [SHEET]    one sheet laid out as 1-2-3 shows it: column
//!                              widths, number formats, alignment
//!   l456 run   FILE [MACRO]    run a keystroke macro (default \0), answering
//!                              its prompts on the terminal, then show the sheet
//!   l456 scripts FILE          the LotusScript modules in a .123 file
//!   l456 script FILE SUB       run a sub of the file's global script
//!   l456 recalc FILE           recalculate every formula; list any result that
//!                              differs from the value 1-2-3 saved
//!   l456 convert FILE OUT      save as OUT (.wk4, .wk3 or .wk1, from its
//!                              extension) with freshly calculated values
//!   l456 pdf FILE OUT [RANGE]  print RANGE (default: sheet A's used area)
//!                              to the PDF file OUT
//! ```

use lotus_file::formula::format_number;
use lotus_file::{Address, Cell, LotusFile};
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "usage:
  l456 info  FILE
  l456 cells FILE
  l456 csv   FILE [SHEET]
  l456 view  FILE [SHEET]
  l456 run   FILE [MACRO]
  l456 scripts FILE [MODULE]
  l456 script FILE SUB|!BUTTON|:EVENT
  l456 recalc FILE
  l456 convert FILE OUT.wk4|OUT.wk3|OUT.wk1
  l456 pdf FILE OUT.pdf [RANGE]";

fn main() -> ExitCode {
    lotus_calc::intl::set(lotus_calc::intl::system());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, path) = match (args.first(), args.get(1)) {
        (Some(c), Some(p)) => (c.as_str(), p.as_str()),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("l456: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut file = match lotus_file::read(&bytes) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("l456: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let out = &mut io::stdout().lock();
    let result = match cmd {
        "info" => info(&file, out),
        "cells" => cells(&file, out),
        "recalc" => recalc(&file, path, out),
        "convert" => match args.get(2) {
            Some(dest) => convert(&mut file, dest),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        "pdf" => match args.get(2) {
            Some(dest) => pdf(&file, dest, args.get(3).map(String::as_str)),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        "run" => run_macro(&mut file, path, args.get(2).map(String::as_str), out),
        "scripts" => list_scripts(&file, args.get(2).map(String::as_str), out),
        "script" => match args.get(2) {
            Some(sub) => run_script(&mut file, path, sub, out),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        "csv" | "view" => match pick_sheet(&file, args.get(2).map(String::as_str)) {
            Some(i) if cmd == "csv" => csv(&file, i, out),
            Some(i) => view(&file, i, path, out),
            None => {
                eprintln!("l456: no such sheet");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("l456: {e}");
            ExitCode::FAILURE
        }
    }
}

fn pdf(f: &LotusFile, dest: &str, range: Option<&str>) -> io::Result<()> {
    let wb = &f.workbook;
    let setup = lotus_print::PageSetup {
        range: match range {
            Some(r) => Some(
                lotus_print::parse_range(wb, 0, r)
                    .ok_or_else(|| io::Error::other(format!("not a range: {r}")))?,
            ),
            None => None,
        },
        ..Default::default()
    };
    let pages = lotus_print::paginate(wb, 0, &setup, &lotus_print::today());
    if pages.is_empty() {
        return Err(io::Error::other("nothing to print"));
    }
    std::fs::write(dest, lotus_print::pdf::write(&pages))?;
    eprintln!("{dest}: {} page(s)", pages.len());
    Ok(())
}

fn info(f: &LotusFile, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "format: {:?}", f.format)?;
    for (i, s) in f.workbook.sheets.iter().enumerate() {
        let formulas = s
            .cells
            .values()
            .filter(|c| matches!(c, Cell::Formula { .. }))
            .count();
        let bad = s
            .cells
            .values()
            .filter(|c| matches!(c, Cell::Formula { expr: Err(_), .. }))
            .count();
        writeln!(
            out,
            "sheet {}: {} cells, {} formulas, {} undecoded",
            s.display_name(i as u8),
            s.cells.len(),
            formulas,
            bad
        )?;
    }
    if !f.workbook.names.is_empty() {
        writeln!(out, "named ranges: {}", f.workbook.names.len())?;
    }
    if !f.workbook.styles.is_empty() {
        let fonts: Vec<&str> = f.workbook.fonts.values().map(String::as_str).collect();
        writeln!(
            out,
            "styles: {}, typefaces: {}",
            f.workbook.styles.len(),
            fonts.join(", ")
        )?;
    }
    let range = |b: lotus_file::Block| format!("{}..{}", b.start, b.end);
    for c in f.workbook.charts() {
        let series: Vec<String> = c
            .series
            .iter()
            .map(|s| format!("{} {:?}", range(s.data), s.kind))
            .collect();
        writeln!(
            out,
            "chart {}: {:?}, X {}, series [{}], title {:?}, frame {:?}",
            c.name,
            c.kind,
            c.x.map_or("-".into(), range),
            series.join(", "),
            c.title,
            c.frame
        )?;
    }
    for w in &f.warnings {
        writeln!(out, "warning: {w}")?;
    }
    if !f.skipped.is_empty() {
        let list: Vec<String> = f
            .skipped
            .iter()
            .map(|(op, n)| format!("{op:#06x}x{n}"))
            .collect();
        writeln!(out, "records not read yet: {}", list.join(" "))?;
    }
    Ok(())
}

fn cells(f: &LotusFile, out: &mut impl Write) -> io::Result<()> {
    for (si, s) in f.workbook.sheets.iter().enumerate() {
        for (&(row, col), cell) in &s.cells {
            let at = Address::new(si as u8, col, row);
            let (kind, text) = match cell {
                Cell::Number(v) => ("number", format_number(*v)),
                Cell::Label { prefix, text } => (
                    "label",
                    format!(
                        "{}{}",
                        prefix.as_char().map(String::from).unwrap_or_default(),
                        text
                    ),
                ),
                Cell::Formula {
                    expr: Ok(e),
                    cached,
                    cached_text,
                    ..
                } => (
                    "formula",
                    match (cached, cached_text) {
                        (Some(v), _) => format!("+{}  = {}", e.to_lotus(at), format_number(*v)),
                        (_, Some(t)) => format!("+{}  = {t:?}", e.to_lotus(at)),
                        _ => format!("+{}", e.to_lotus(at)),
                    },
                ),
                Cell::Formula {
                    expr: Err(err),
                    raw,
                    ..
                } => ("formula?", format!("{err}; bytes {raw:02x?}")),
                Cell::Error => ("error", "ERR".into()),
                Cell::NotAvailable => ("na", "NA".into()),
            };
            writeln!(out, "{at}\t{kind}\t{text}")?;
        }
    }
    Ok(())
}

fn recalc(f: &LotusFile, path: &str, out: &mut impl Write) -> io::Result<()> {
    use lotus_calc::{Engine, Value};
    let engine = Engine::new(&f.workbook).with_file_name(path);
    let (mut total, mut same, mut unsupported) = (0, 0, 0);
    for (si, s) in f.workbook.sheets.iter().enumerate() {
        for (&(row, col), cell) in &s.cells {
            let Cell::Formula {
                expr: Ok(e),
                cached,
                cached_text,
                ..
            } = cell
            else {
                continue;
            };
            let at = Address::new(si as u8, col, row);
            total += 1;
            let v = engine.value(at);
            let matches = match (&v, cached, cached_text) {
                (Value::Number(n), Some(m), _) => {
                    (n - m).abs() <= 1e-9 * n.abs().max(m.abs()).max(1.0)
                }
                (Value::Text(t), _, Some(u)) => t == u,
                (Value::Unsupported(_), _, _) => {
                    unsupported += 1;
                    continue;
                }
                _ => false,
            };
            if matches {
                same += 1;
            } else {
                let saved = match (cached, cached_text) {
                    (Some(m), _) => format_number(*m),
                    (_, Some(t)) => format!("{t:?}"),
                    _ => "(nothing)".into(),
                };
                writeln!(
                    out,
                    "{at}\t+{}\tcalculated {v:?}, saved {saved}",
                    e.to_lotus(at)
                )?;
            }
        }
    }
    writeln!(
        out,
        "{total} formulas: {same} match the saved value, {} differ, {unsupported} use functions not calculated yet",
        total - same - unsupported
    )
}

fn pick_sheet(f: &LotusFile, which: Option<&str>) -> Option<usize> {
    let sheets = &f.workbook.sheets;
    let Some(w) = which else {
        return (!sheets.is_empty()).then_some(0);
    };
    (0..sheets.len()).find(|&i| {
        sheets[i]
            .name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case(w))
            || lotus_file::address::letters(i as u8).eq_ignore_ascii_case(w)
    })
}

fn csv(f: &LotusFile, sheet: usize, out: &mut impl Write) -> io::Result<()> {
    let s = &f.workbook.sheets[sheet];
    let Some(max_row) = s.cells.keys().map(|k| k.0).max() else {
        return Ok(());
    };
    let max_col = s.cells.keys().map(|k| k.1).max().unwrap_or(0);
    for row in 0..=max_row {
        let fields: Vec<String> = (0..=max_col)
            .map(|col| match s.cells.get(&(row, col)) {
                None => String::new(),
                Some(Cell::Number(v)) => format_number(*v),
                Some(Cell::Label { text, .. }) => quote(text),
                Some(Cell::Formula {
                    cached: Some(v), ..
                }) => format_number(*v),
                Some(Cell::Formula {
                    cached_text: Some(t),
                    ..
                }) => quote(t),
                Some(Cell::Formula { .. }) => String::new(),
                Some(Cell::Error) => "ERR".into(),
                Some(Cell::NotAvailable) => "NA".into(),
            })
            .collect();
        writeln!(out, "{}", fields.join(","))?;
    }
    Ok(())
}

fn quote(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Lay out one sheet as 1-2-3 would show it, using the values 1-2-3 saved
/// (formulas without one are calculated).
fn view(f: &LotusFile, sheet: usize, path: &str, out: &mut impl Write) -> io::Result<()> {
    use lotus_calc::{display, display_in, Engine, Mode, Value};
    use lotus_file::{ExtendedFormat, FormatKind, HAlign, LabelPrefix};
    let wb = &f.workbook;
    let s = &wb.sheets[sheet];
    let engine = Engine::with_mode(wb, Mode::UseSavedValues).with_file_name(path);
    let Some(max_row) = s.cells.keys().map(|k| k.0).max() else {
        return Ok(());
    };
    let max_col = s.cells.keys().map(|k| k.1).max().unwrap_or(0);
    // .123 widths are in twips for proportional fonts; about 100 twips
    // per character of 10-point text approximates them in monospace.
    let width = |c: u8| -> usize {
        if let Some(&t) = s.col_widths_twips.get(&c) {
            return ((t + 50) / 100) as usize;
        }
        let chars = s.col_widths.get(&c).copied().or(s.default_col_width);
        match (chars, f.format) {
            (Some(w), _) => w as usize,
            (None, lotus_file::FileFormat::Lotus123 { .. }) => 11,
            (None, _) => 9,
        }
    };
    // 1-2-3 9 decides whether a number fits by its printed width in a
    // proportional font. Widen a column wherever 1-2-3 would have fitted a
    // value that the monospace width cuts to asterisks.
    let mut widths: std::collections::BTreeMap<u8, usize> = Default::default();
    for c in 0..=max_col {
        let mut w = width(c);
        let twips = match (s.col_widths_twips.get(&c), f.format) {
            (Some(&t), _) => Some(t),
            (None, lotus_file::FileFormat::Lotus123 { .. }) => Some(1080),
            _ => None,
        };
        if let Some(twips) = twips {
            for (&(row, col), _) in s.cells.iter().filter(|(k, _)| k.1 == c) {
                let at = Address::new(sheet as u8, col, row);
                if let v @ Value::Number(_) = engine.value(at) {
                    let text = display(&v, wb.format_at(at));
                    if !text.starts_with('*') && arial_twips(&text) + 60 <= twips {
                        w = w.max(text.chars().count() + 1);
                    }
                }
            }
        }
        widths.insert(c, w);
    }
    let width = |c: u8| widths[&c];
    let cols: Vec<u8> = (0..=max_col).filter(|&c| width(c) > 0).collect();
    let gutter = (max_row as usize + 1).to_string().len().max(2);

    let mut header = " ".repeat(gutter + 1);
    for &c in &cols {
        let name = lotus_file::address::letters(c);
        header.push_str(&format!("{:^w$}", name, w = width(c)));
    }
    writeln!(out, "{}", header.trim_end())?;

    for row in 0..=max_row {
        let mut line = format!("{:>gutter$} ", row + 1);
        // Text that spills from a label into the empty cells to its right.
        let mut spill = String::new();
        for &c in &cols {
            let w = width(c);
            let at = Address::new(sheet as u8, c, row);
            let fmt = wb.format_at(at);
            let halign = wb.style_at(at).map(|st| st.halign).unwrap_or_default();
            let cell = s.cells.get(&(row, c));
            if cell.is_none() && !spill.is_empty() {
                let take: String = spill.chars().take(w).collect();
                spill = spill.chars().skip(w).collect();
                line.push_str(&format!("{take:<w$}"));
                continue;
            }
            spill.clear();
            let Some(cell) = cell else {
                line.push_str(&" ".repeat(w));
                continue;
            };
            let shows_formula = fmt.kind() == FormatKind::Text && fmt.extended == 0
                || fmt.extended == ExtendedFormat::FORMULA;
            let (text, numeric, prefix) = match cell {
                Cell::Label { prefix, text } => (text.clone(), false, *prefix),
                Cell::Formula { expr: Ok(e), .. } if shows_formula => {
                    (format!("+{}", e.to_lotus(at)), false, LabelPrefix::Left)
                }
                _ => match engine.value(at) {
                    Value::Text(t) => (t, false, LabelPrefix::Left),
                    v @ Value::Number(_) => {
                        if fmt.kind() == FormatKind::Hidden && fmt.extended == 0 {
                            (String::new(), true, LabelPrefix::None)
                        } else {
                            (display_in(&v, fmt, w), true, LabelPrefix::None)
                        }
                    }
                    v => (display(&v, fmt), true, LabelPrefix::None),
                },
            };
            let len = text.chars().count();
            if !numeric && prefix == LabelPrefix::Repeat && len > 0 {
                let rep: String = text.chars().cycle().take(w).collect();
                line.push_str(&rep);
                continue;
            }
            let align = match (halign, numeric, prefix) {
                (HAlign::Left, ..) => '<',
                (HAlign::Right, ..) => '>',
                (HAlign::Center, ..) => '^',
                (_, true, _) => '>',
                (_, false, LabelPrefix::Right) => '>',
                (_, false, LabelPrefix::Center) => '^',
                _ => '<',
            };
            if numeric {
                // One character is kept free right of a number.
                let room = w.saturating_sub(1);
                let cell = match align {
                    '<' => format!("{text:<room$}"),
                    '^' => format!("{text:^room$}"),
                    _ => format!("{text:>room$}"),
                };
                line.push_str(&cell);
                line.push(' ');
            } else if len > w {
                let head: String = text.chars().take(w).collect();
                spill = text.chars().skip(w).collect();
                line.push_str(&head);
            } else {
                line.push_str(&match align {
                    '>' => format!("{text:>w$}"),
                    '^' => format!("{text:^w$}"),
                    _ => format!("{text:<w$}"),
                });
            }
        }
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}

/// Approximate width of `text` in 10-point Arial, in twips (Arial's
/// advance widths in 1/1000 em: digits 556, punctuation 278, ...).
fn arial_twips(text: &str) -> u32 {
    text.chars()
        .map(|c| match c {
            '.' | ',' | ':' | ';' | '/' | ' ' | '\'' | '!' | 'i' | 'l' | 'I' | 'j' => 278,
            '-' | '(' | ')' | 'f' | 't' | 'r' => 333,
            '%' | 'M' | 'W' | 'm' | 'w' | '@' => 889,
            'A'..='Z' => 667,
            _ => 556,
        })
        .sum::<u32>()
        * 200
        / 1000
}

/// Answers a macro's prompts from the terminal.
/// Answers a macro's prompts on the terminal. Files the macro names are
/// relative to the folder of the file being run.
struct Terminal {
    dir: std::path::PathBuf,
}

impl Terminal {
    fn path(&self, name: &str) -> std::path::PathBuf {
        lotus_macro::macro_path(&self.dir, name)
    }
}

fn read_line() -> Option<String> {
    let mut s = String::new();
    match io::stdin().read_line(&mut s) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(s.trim_end_matches(['\r', '\n']).to_string()),
    }
}

impl lotus_macro::Host for Terminal {
    fn prompt(&mut self, prompt: &str, default: &str) -> Option<String> {
        eprint!("{prompt} [{default}] ");
        read_line()
    }
    fn key(&mut self) -> Option<String> {
        eprint!("(press a key, then ENTER) ");
        read_line().map(|l| {
            l.chars()
                .next()
                .map(String::from)
                .unwrap_or_else(|| "~".into())
        })
    }
    fn pause(&mut self) -> String {
        eprint!("(macro paused: type an entry, then ENTER) ");
        read_line().unwrap_or_default()
    }
    fn menu(&mut self, items: &[lotus_macro::MenuItem]) -> Option<usize> {
        for (i, it) in items.iter().enumerate() {
            eprintln!("  {}. {}  {}", i + 1, it.name, it.description);
        }
        eprint!("choose 1-{} (ENTER = cancel) ", items.len());
        read_line()?.trim().parse::<usize>().ok()?.checked_sub(1)
    }
    fn beep(&mut self, _tone: i64) {
        eprint!("\x07");
    }
    fn read_file(&mut self, name: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.path(name)).map_err(|e| format!("{name}: {e}"))
    }
    fn write_file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        eprintln!("[saving {}]", self.path(name).display());
        lotus_file::save_bytes(&self.path(name), bytes).map_err(|e| format!("{name}: {e}"))
    }
    fn file_exists(&mut self, name: &str) -> bool {
        self.path(name).exists()
    }
    fn write_with_backup(&mut self, from: &str, bytes: &[u8], to: &str) -> Result<(), String> {
        lotus_file::save_bytes_with_backup(&self.path(from), bytes, &self.path(to))
            .map_err(|e| format!("{from}: {e}"))
    }
    fn rename_file(&mut self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(self.path(from), self.path(to)).map_err(|e| format!("{from}: {e}"))
    }
    fn indicate(&mut self, text: &str) {
        if !text.is_empty() {
            eprintln!("[{text}]");
        }
    }
    fn alert(&mut self, message: &str) -> bool {
        eprintln!("{message}");
        true
    }
}

fn convert(f: &mut LotusFile, dest: &str) -> io::Result<()> {
    let format = lotus_file::SaveFormat::for_path(dest).ok_or_else(|| {
        io::Error::other(format!(
            "{dest}: give the file a .wk4, .wk3 or .wk1 extension"
        ))
    })?;
    lotus_calc::commands::store_values_for_file(&mut f.workbook, Some(dest));
    let bytes = lotus_file::write(&f.workbook, format).map_err(io::Error::other)?;
    std::fs::write(dest, bytes)
}

/// The script modules in a .123 file, and whether each one reads.
/// The file's script modules, one line each; with `show`, the source of
/// those whose description contains it, with line numbers.
fn list_scripts(f: &LotusFile, show: Option<&str>, out: &mut impl Write) -> io::Result<()> {
    if f.workbook.scripts.is_empty() {
        return writeln!(out, "no scripts");
    }
    for m in &f.workbook.scripts {
        let owner = match &m.owner {
            lotus_file::scripts::ScriptOwner::Globals => "globals".to_string(),
            lotus_file::scripts::ScriptOwner::Document => "document".to_string(),
            lotus_file::scripts::ScriptOwner::Object(n) => {
                match f.workbook.drawn.iter().find(|b| b.index == *n) {
                    Some(b) => format!(
                        "{} {} on sheet {} ({:?})",
                        match b.kind {
                            lotus_file::scripts::DrawnKind::Button => "button",
                            lotus_file::scripts::DrawnKind::Picture => "picture",
                            lotus_file::scripts::DrawnKind::Other(_) => "drawing",
                        },
                        b.name,
                        lotus_file::address::letters(b.sheet),
                        b.text
                    ),
                    None => format!("object {n}"),
                }
            }
            lotus_file::scripts::ScriptOwner::Range(r) => format!("range {r}"),
            lotus_file::scripts::ScriptOwner::Dialog { dialog, control } => match control {
                Some(c) => format!("dialog {dialog}, {c}"),
                None => format!("dialog {dialog}"),
            },
        };
        let status = match lotus_script::compile(&m.source) {
            Ok(module) => {
                let mut names: Vec<String> =
                    module.procs.iter().map(|p| p.name.text.clone()).collect();
                names.sort();
                names.join(" ")
            }
            Err(e) => format!("does not read: {e}"),
        };
        let events = if m.events.is_empty() {
            String::new()
        } else {
            format!(" [{}]", m.events.join(", "))
        };
        if let Some(want) = show {
            if owner.to_lowercase().contains(&want.to_lowercase()) {
                writeln!(out, "==== {owner}{events}")?;
                for (k, l) in m.source.lines().enumerate() {
                    writeln!(out, "{:5}  {l}", k + 1)?;
                }
            }
            continue;
        }
        writeln!(
            out,
            "{owner}{events}: {} lines; {status}",
            m.source.lines().count()
        )?;
    }
    Ok(())
}

/// LotusScript's screen on the terminal: Print and message boxes are
/// printed; files are under the workbook's folder.
struct TerminalUi {
    dir: std::path::PathBuf,
}

impl lotus_macro::script::ScriptUi for TerminalUi {
    fn print(&mut self, line: &str) {
        println!("{line}");
    }
    /// A script's file dialog: names typed on one line, space apart,
    /// taken in the workbook's folder unless given in full.
    fn choose_files(
        &mut self,
        ask: &lotus_macro::script::FileQuestion,
    ) -> Option<Vec<std::path::PathBuf>> {
        let what = if ask.save { "save as" } else { "open" };
        let pats: Vec<&str> = ask.filters.iter().map(|(_, p)| p.as_str()).collect();
        print!("{} [{what}; {}]> ", ask.title, pats.join(" "));
        let _ = io::stdout().flush();
        let mut l = String::new();
        io::stdin().read_line(&mut l).ok()?;
        let names: Vec<std::path::PathBuf> = l
            .split_whitespace()
            .take(if ask.multiple { usize::MAX } else { 1 })
            .map(|n| {
                let p = std::path::Path::new(n);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    self.dir.join(p)
                }
            })
            .collect();
        (!names.is_empty()).then_some(names)
    }
    fn msg_box(&mut self, message: &str, _buttons: i32, title: &str) -> i32 {
        println!("[{title}] {message}");
        1
    }
    fn map_path(&mut self, path: &str) -> Option<std::path::PathBuf> {
        let name = path.rsplit(['\\', '/']).next()?;
        Some(self.dir.join(name))
    }
    /// A dialog box as text: its controls numbered in tab order. Type a
    /// number to press, tick or pick that control (a text box asks for
    /// its text, a list for an item number); Enter alone presses the
    /// default button, `q` closes it (as Esc).
    fn dialog_action(
        &mut self,
        d: &lotus_macro::dialogs::DialogState,
    ) -> lotus_macro::dialogs::DialogAction {
        use lotus_file::scripts::ControlClass;
        use lotus_macro::dialogs::DialogAction;
        for line in lotus_macro::dialogs::describe(d) {
            println!("{line}");
        }
        let read = |prompt: &str| -> Option<String> {
            print!("{prompt}");
            let _ = io::stdout().flush();
            let mut l = String::new();
            match io::stdin().read_line(&mut l) {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(l.trim_end_matches(['\r', '\n']).to_string()),
            }
        };
        let order = d.tab_order();
        loop {
            let Some(l) = read("dialog> ") else {
                return DialogAction::Close;
            };
            let l = l.trim();
            if l.is_empty() {
                if let Some(c) = d
                    .controls
                    .iter()
                    .position(|k| k.class == ControlClass::CommandButton && k.default)
                {
                    return DialogAction::Click(c);
                }
                continue;
            }
            if l.eq_ignore_ascii_case("q") || l.eq_ignore_ascii_case("esc") {
                return DialogAction::Close;
            }
            let Some(&c) = l
                .parse::<usize>()
                .ok()
                .and_then(|n| order.get(n.wrapping_sub(1)))
            else {
                println!("a control's number, Enter for the default button, or q");
                continue;
            };
            return match d.controls[c].class {
                ControlClass::TextBox => match read("text: ") {
                    Some(t) => DialogAction::Text(c, t),
                    None => DialogAction::Close,
                },
                ControlClass::ListBox | ControlClass::ComboBox => {
                    for (i, it) in d.controls[c].items.iter().enumerate() {
                        println!("  {i}: {it}");
                    }
                    match read("item: ").and_then(|t| t.trim().parse::<i32>().ok()) {
                        Some(i) => DialogAction::Pick(c, i),
                        None => continue,
                    }
                }
                _ => DialogAction::Click(c),
            };
        }
    }
}

/// Run a sub of the file's global script, then show the sheet.
fn run_script(f: &mut LotusFile, path: &str, sub: &str, out: &mut impl Write) -> io::Result<()> {
    use lotus_file::scripts::ScriptOwner;
    // "!Name" clicks the button called Name.
    let button = match sub.strip_prefix('!') {
        Some(name) => match f
            .workbook
            .drawn
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case(name))
        {
            Some(k) => Some(k),
            None => return writeln!(out, "no button {name}"),
        },
        None => None,
    };
    let source = match f
        .workbook
        .scripts
        .iter()
        .find(|m| m.owner == ScriptOwner::Globals)
    {
        Some(g) => g.source.clone(),
        None if button.is_some() => String::new(),
        None => return writeln!(out, "this file has no global script"),
    };
    let p = std::path::Path::new(path);
    let ws = std::rc::Rc::new(std::cell::RefCell::new(lotus_macro::script::Workspace {
        wb: std::mem::take(&mut f.workbook),
        file_name: Some(p.to_string_lossy().into_owned()),
        ..Default::default()
    }));
    let ui = TerminalUi {
        dir: p.parent().map(|d| d.to_path_buf()).unwrap_or_default(),
    };
    // ":Opened" raises an event of the document.
    let r = match (button, sub.strip_prefix(':')) {
        (Some(k), _) => lotus_macro::script::click_button(k, ws.clone(), Box::new(ui)),
        (None, Some(event)) => lotus_macro::script::document_event(event, ws.clone(), Box::new(ui)),
        (None, None) => lotus_macro::script::run_sub(&source, sub, ws.clone(), Box::new(ui)),
    };
    let ws = std::rc::Rc::try_unwrap(ws)
        .map(|c| c.into_inner())
        .unwrap_or_default();
    f.workbook = ws.wb;
    // Menus the script added to 1-2-3's menu bar.
    for id in ws.menus.added() {
        let m = &ws.menus.menus[id];
        writeln!(out, "menu {}", lotus_macro::menus::plain(&m.text))?;
        for e in &m.entries {
            match e {
                lotus_macro::menus::Entry::Item { text, sub, .. } => {
                    writeln!(out, "  {:<28} runs {sub}", lotus_macro::menus::plain(text))?
                }
                lotus_macro::menus::Entry::Separator => writeln!(out, "  ----")?,
                lotus_macro::menus::Entry::Menu(k) => writeln!(
                    out,
                    "  {} >",
                    lotus_macro::menus::plain(&ws.menus.menus[*k].text)
                )?,
            }
        }
    }
    match r {
        Ok(()) => {
            writeln!(out, "script ended")?;
            view(f, ws.pointer.sheet as usize, path, out)
        }
        Err(e) => writeln!(out, "script stopped: {e}"),
    }
}

fn run_macro(
    f: &mut LotusFile,
    path: &str,
    name: Option<&str>,
    out: &mut impl Write,
) -> io::Result<()> {
    let wb = &mut f.workbook;
    let name = name.unwrap_or("\\0");
    let start = match wb.name(name) {
        Some(n) => n.start,
        None => match name.parse::<Address>() {
            Ok(a) => a,
            Err(_) => {
                // List what looks like a macro: names whose first cell is a label.
                writeln!(out, "no macro {name}; names whose first cell is text:")?;
                for n in &wb.names {
                    if let Some(Cell::Label { text, .. }) = wb.get(n.start) {
                        writeln!(out, "  {:<16} {}  {text}", n.name, n.start)?;
                    }
                }
                return Ok(());
            }
        },
    };
    let p = std::path::Path::new(path);
    let mut host = Terminal {
        dir: p.parent().map(|d| d.to_path_buf()).unwrap_or_default(),
    };
    let pointer = Address::new(start.sheet, 0, 0);
    let mut runner = lotus_macro::Runner::new(wb, &mut host, pointer);
    runner.file_name = p.file_name().map(|n| n.to_string_lossy().into_owned());
    let result = runner.run(start);
    match result {
        Ok(o) => {
            writeln!(
                out,
                "macro ended; cell pointer at {} ({} steps)",
                o.pointer, o.steps
            )?;
            view(f, o.pointer.sheet as usize, path, out)
        }
        Err(e) => {
            writeln!(out, "macro stopped: {e}")?;
            Ok(())
        }
    }
}
