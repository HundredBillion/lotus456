//! What 1-2-3 stores when text is typed into a cell.
//!
//! Rules from 1-2-3's help ("About text entries", "About numeric
//! entries"): a label-prefix character (' " ^ \ |) starts a label; an
//! entry that reads as a number, date, time or formula is a value; any
//! other entry (such as "10 Main Street") is a left-aligned label.
//! Numbers typed as 37%, 27,322 or $200, and dates and times, also get a
//! matching number format, as 1-2-3's automatic formatting gives them.

use crate::functions::{date_value, time_value};
use lotus_file::formula::Expr;
use lotus_file::{Address, Cell, ExtendedFormat, LabelPrefix, NumberFormat};

/// The result of typing an entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub cell: Cell,
    /// A format 1-2-3 applies automatically for how the number was typed.
    pub format: Option<NumberFormat>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    /// 1-2-3's "Invalid expression": the entry starts like a formula but
    /// is not one.
    #[error("invalid formula: {0}")]
    InvalidFormula(String),
}

fn label(prefix: LabelPrefix, text: &str) -> Entry {
    Entry {
        cell: Cell::Label {
            prefix,
            text: text.to_string(),
        },
        format: None,
    }
}

/// Classify `text` as typed into cell `home`.
/// A cell's entry as 1-2-3 shows it in the edit line: labels with their
/// prefix, numbers plainly, formulas as typed (`@SUM(A1..A3)`, `+A1*2`).
pub fn typed_contents(wb: &lotus_file::Workbook, at: Address) -> String {
    match wb.get(at) {
        None => String::new(),
        Some(Cell::Number(n)) => {
            crate::intl::current().number_to_local(&lotus_file::formula::format_number(*n))
        }
        Some(Cell::Label { prefix, text }) => {
            format!("{}{text}", prefix.as_char().unwrap_or('\''))
        }
        Some(Cell::Formula { expr: Ok(e), .. }) => {
            let t = crate::intl::current().formula_to_local(&e.to_lotus(at));
            // A formula that starts like a label needs the + 1-2-3 shows.
            match t.chars().next() {
                Some(c) if c.is_ascii_alphabetic() || c == '$' || c == '"' => format!("+{t}"),
                _ => t,
            }
        }
        Some(Cell::Formula { .. }) => String::new(),
        Some(Cell::Error) => "@ERR".into(),
        Some(Cell::NotAvailable) => "@NA".into(),
    }
}

pub fn parse_entry(text: &str, home: Address) -> Result<Entry, EntryError> {
    let (prefix, rest) = LabelPrefix::split(text);
    if prefix != LabelPrefix::None {
        return Ok(label(prefix, rest));
    }
    if text.is_empty() {
        return Ok(label(LabelPrefix::Left, ""));
    }
    // A leading space starts a label, as typing a space first does in
    // 1-2-3 (checked in 1-2-3 9.8: " 1" entered by a script is a label).
    if text.starts_with(' ') {
        return Ok(label(LabelPrefix::Left, text));
    }
    if let Some((n, format)) = typed_number(text) {
        return Ok(Entry {
            cell: Cell::Number(n),
            format,
        });
    }
    let first = text.chars().next().unwrap();
    let looks_like_formula =
        matches!(first, '+' | '-' | '=' | '@' | '(' | '#' | '.' | '$') || first.is_ascii_digit();
    if !looks_like_formula {
        return Ok(label(LabelPrefix::Left, text));
    }
    // Formulas typed with the system's separators (crate::intl).
    let parsed = match crate::intl::current().formula_from_local(text) {
        Some(t) => lotus_file::parse::parse(&t, home).map_err(|_| ()),
        None => Err(()),
    };
    match parsed {
        // A bare number written oddly (e.g. +5) is still just a number.
        Ok(Expr::Number(n)) => Ok(Entry {
            cell: Cell::Number(n),
            format: None,
        }),
        Ok(e) => Ok(Entry {
            cell: Cell::Formula {
                expr: Ok(e),
                cached: None,
                cached_text: None,
                raw: Vec::new(),
            },
            format: None,
        }),
        // "10 Main Street": starts with a digit but is no formula.
        Err(_) if first.is_ascii_digit() => Ok(label(LabelPrefix::Left, text)),
        Err(_) => Err(EntryError::InvalidFormula(text.to_string())),
    }
}

/// Numbers in the forms 1-2-3 recognises when typed, with the format
/// they imply: 1234.5, -3, 1E5, 37%, 27,322, $200, dates, times.
fn typed_number(typed: &str) -> Option<(f64, Option<NumberFormat>)> {
    let fmt = |code: u8| Some(NumberFormat::from_code(code));
    let intl = crate::intl::current();
    // Numbers in the system's separators, read as US ones; dates and times
    // below keep the text as typed.
    let us = intl.number_from_local(typed.trim());
    let t = us.as_str();
    if let Ok(n) = t.parse::<f64>() {
        if t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
            return Some((n, None));
        }
    }
    if let Some(p) = t.strip_suffix('%') {
        let n: f64 = p.trim().parse().ok()?;
        let d = p.split_once('.').map_or(0, |(_, f)| f.len()).min(15) as u8;
        return Some((n / 100.0, fmt(0xB0 | d)));
    }
    if let Some(p) = t.strip_prefix('$') {
        let plain = p.replace(',', "");
        let n: f64 = plain.parse().ok()?;
        let d = plain.split_once('.').map_or(0, |(_, f)| f.len()).min(15) as u8;
        let us = NumberFormat {
            code: 0x80 | d,
            flags: 0,
            extended: ExtendedFormat::US_DOLLAR,
        };
        return Some((n, Some(us)));
    }
    if is_grouped(t) {
        let plain = t.replace(',', "");
        let n: f64 = plain.parse().ok()?;
        let d = plain.split_once('.').map_or(0, |(_, f)| f.len()).min(15) as u8;
        return Some((n, fmt(0xC0 | d)));
    }
    let t = typed.trim();
    let alpha = t.chars().any(|c| c.is_alphabetic());
    if t.contains('/')
        || t.contains('-') && alpha
        || !alpha && t.matches(intl.date_sep).count() == 2
    {
        if let Some(d) = date_value(t) {
            let code = if alpha { 0xF2 } else { 0xF9 };
            return Some((d, fmt(code)));
        }
    }
    if t.contains(':') || t.contains(intl.time_sep) {
        if let Some(v) = time_value(t) {
            let upper = t.to_uppercase();
            let ampm = upper.ends_with("AM") || upper.ends_with("PM");
            // The system's own AM and PM words: Time International.
            let own = !ampm && alpha;
            let secs = t.matches([':', intl.time_sep]).count() == 2;
            if own {
                let id = if secs { 135 } else { 136 };
                let f = NumberFormat {
                    code: 0x7B,
                    flags: 0,
                    extended: id,
                };
                return Some((v, Some(f)));
            }
            let code = match (ampm, secs) {
                (true, true) => 0xF7,
                (true, false) => 0xF8,
                (false, true) => 0xFB,
                (false, false) => 0xFC,
            };
            return Some((v, fmt(code)));
        }
    }
    None
}

/// Text read as a number as @VALUE does: plain or with thousands
/// separators, in the system's separators (crate::intl).
pub(crate) fn plain_number(text: &str) -> Result<f64, ()> {
    let us = crate::intl::current().number_from_local(text.trim());
    let t = if is_grouped(&us) {
        us.replace(',', "")
    } else {
        us
    };
    t.parse::<f64>().map_err(|_| ())
}

/// 27,322 or -1,234,567.89: digit groups of three after the first.
fn is_grouped(t: &str) -> bool {
    let t = t.strip_prefix('-').unwrap_or(t);
    let int = t.split_once('.').map_or(t, |(i, f)| {
        if f.chars().all(|c| c.is_ascii_digit()) {
            i
        } else {
            ""
        }
    });
    let groups: Vec<&str> = int.split(',').collect();
    groups.len() > 1
        && (1..=3).contains(&groups[0].len())
        && groups.iter().all(|g| g.chars().all(|c| c.is_ascii_digit()))
        && groups[1..].iter().all(|g| g.len() == 3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lotus_file::FormatKind;

    fn entry(t: &str) -> Entry {
        parse_entry(t, Address::new(0, 0, 0)).unwrap()
    }

    #[test]
    fn labels_numbers_and_formulas() {
        assert_eq!(
            entry("10 Main Street").cell,
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "10 Main Street".into()
            }
        );
        assert_eq!(
            entry("\"123").cell,
            Cell::Label {
                prefix: LabelPrefix::Right,
                text: "123".into()
            }
        );
        assert_eq!(
            entry("Sales").cell,
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "Sales".into()
            }
        );
        assert_eq!(entry("3700").cell, Cell::Number(3700.0));
        assert!(matches!(entry("+A1*2").cell, Cell::Formula { .. }));
        assert!(matches!(entry("@SUM(A1..A3)").cell, Cell::Formula { .. }));
        assert!(parse_entry("+A1*", Address::new(0, 0, 0)).is_err());
    }

    #[test]
    fn automatic_formats() {
        let e = entry("37%");
        assert_eq!(e.cell, Cell::Number(0.37));
        assert_eq!(e.format.unwrap().kind(), FormatKind::Percent(0));
        let e = entry("27,322");
        assert_eq!(e.cell, Cell::Number(27322.0));
        assert_eq!(e.format.unwrap().kind(), FormatKind::Comma(0));
        let e = entry("$200");
        assert_eq!(
            e.format.unwrap().extended_format().unwrap().name,
            "US Dollar"
        );
        let e = entry("04/09/48");
        assert_eq!(e.format.unwrap().kind(), FormatKind::LongIntlDate);
        let e = entry("11:10 PM");
        assert_eq!(e.format.unwrap().kind(), FormatKind::TimeHm);
    }

    /// Typed dates and times under other regional settings, as 1-2-3 read
    /// them (probes/locale/entry-dmy12.out).
    #[test]
    fn typed_dates_follow_the_system() {
        use crate::intl::{scoped, DateOrder, Intl};
        let nl = Intl {
            order: DateOrder::Dmy,
            century: true,
            am: "vm".into(),
            pm: "nm".into(),
            ..Intl::default()
        };
        scoped(nl, || {
            let e = entry("14/01/99");
            assert_eq!(e.cell, Cell::Number(36174.0));
            assert_eq!(e.format.unwrap().kind(), FormatKind::LongIntlDate);
            // Not a date: the formula 3/4.
            assert!(matches!(entry("3/4").cell, Cell::Formula { .. }));
            assert_eq!(entry("14-Jan-99").cell, Cell::Number(36174.0));
            let e = entry("6:00 nm");
            assert_eq!(e.cell, Cell::Number(0.75));
            assert_eq!(e.format.unwrap().extended, 136);
        });
        let de = Intl {
            order: DateOrder::Dmy,
            date_sep: '.',
            ..Intl::default()
        };
        scoped(de, || {
            assert_eq!(entry("14.01.99").cell, Cell::Number(36174.0));
            assert_eq!(entry("14.5").cell, Cell::Number(14.5));
        });
    }
}
