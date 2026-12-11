//! Showing values the way 1-2-3 does: number formats and column widths.
//!
//! Format rules come from 1-2-3 9.8's help ("Overview: Number formats",
//! the currency table, the date and time examples) and its format list
//! (udfen.dll). International dates and times follow the system's
//! settings ([`crate::intl`]).

use crate::date::{self, DAY_NAMES, MONTH_NAMES};
use crate::Value;
use lotus_file::{ExtendedFormat, FormatKind, NumberFormat};

/// The text 1-2-3 shows for `value` in format `fmt`, ignoring the column
/// width. Labels are shown as they are.
pub fn display(value: &Value, fmt: NumberFormat) -> String {
    match value {
        Value::Number(n) => number(*n, fmt).unwrap_or_else(|| "***".into()),
        Value::Text(s) => s.clone(),
        Value::Blank => String::new(),
        Value::Err | Value::Unsupported(_) => "ERR".into(),
        Value::Na => "NA".into(),
    }
}

/// Like [`display`], fitted to a column `width` characters wide. 1-2-3
/// keeps one character free at the right of a number, reduces the
/// decimals of a General number to fit, and fills the cell with
/// asterisks when a number still does not fit. Text is not cut here (it
/// spills into empty neighbours in 1-2-3).
pub fn display_in(value: &Value, fmt: NumberFormat, width: usize) -> String {
    let Value::Number(n) = value else {
        return display(value, fmt);
    };
    let room = width.saturating_sub(1);
    let general = matches!(general_kind(fmt), Some(true));
    let text = if general {
        general_fit(*n, room).map(local)
    } else {
        number(*n, fmt)
    };
    match text {
        Some(t) if t.chars().count() <= room => t,
        _ => "*".repeat(room),
    }
}

/// Some(true) when the format shows numbers in General style.
fn general_kind(fmt: NumberFormat) -> Option<bool> {
    if let Some(x) = fmt.extended_format() {
        return Some(matches!(
            x.id,
            ExtendedFormat::GENERAL | ExtendedFormat::LABEL | ExtendedFormat::FORMULA
        ));
    }
    Some(matches!(
        fmt.kind(),
        FormatKind::General
            | FormatKind::Label
            | FormatKind::Automatic
            | FormatKind::Default
            | FormatKind::Text
            | FormatKind::Unknown
    ))
}

/// None = the number cannot be shown in this format (1-2-3 shows ***).
fn number(n: f64, fmt: NumberFormat) -> Option<String> {
    let d = fmt.decimals() as usize;
    if let Some(x) = fmt.extended_format() {
        return extended(n, x, d);
    }
    Some(match fmt.kind() {
        FormatKind::Fixed(d) => local(fixed(n, d as usize)),
        FormatKind::Scientific(d) => local(scientific(n, d as usize)),
        FormatKind::Currency(d) => currency(n, d as usize, "$", ""),
        FormatKind::Percent(d) => local(percent(n, d as usize)),
        FormatKind::Comma(d) => comma(n, d as usize),
        FormatKind::PlusMinus => plus_minus(n),
        FormatKind::DayMonthYear => date_text(n, DateStyle::DayMonYear)?,
        FormatKind::DayMonth => date_text(n, DateStyle::DayMon)?,
        FormatKind::MonthYear => date_text(n, DateStyle::MonYear)?,
        FormatKind::LongIntlDate => date_text(n, DateStyle::Mdy)?,
        FormatKind::ShortIntlDate => date_text(n, DateStyle::Md)?,
        FormatKind::TimeHms => time_text(
            n,
            Clock::H12 {
                seconds: true,
                pad: true,
            },
        ),
        FormatKind::TimeHm => time_text(
            n,
            Clock::H12 {
                seconds: false,
                pad: true,
            },
        ),
        FormatKind::LongIntlTime => crate::intl::current().time24(day_secs(n), true),
        FormatKind::ShortIntlTime => crate::intl::current().time24(day_secs(n), false),
        FormatKind::Hidden => String::new(),
        FormatKind::General
        | FormatKind::Label
        | FormatKind::Automatic
        | FormatKind::Text
        | FormatKind::Default
        | FormatKind::Unknown => local(general(n)),
    })
}

fn extended(n: f64, x: ExtendedFormat, d: usize) -> Option<String> {
    use Clock::{H12, H24};
    use DateStyle::*;
    let h12 = |seconds, pad| time_text(n, H12 { seconds, pad });
    let h24 = |seconds, pad| time_text(n, H24 { seconds, pad });
    let intl_time = |seconds| crate::intl::current().time(day_secs(n), seconds);
    Some(match x.id {
        ExtendedFormat::GENERAL | ExtendedFormat::LABEL | ExtendedFormat::FORMULA => {
            local(general(n))
        }
        ExtendedFormat::FIXED => local(fixed(n, d)),
        ExtendedFormat::COMMA => comma(n, d),
        ExtendedFormat::SCIENTIFIC => local(scientific(n, d)),
        ExtendedFormat::PERCENT => local(percent(n, d)),
        _ if x.currency.is_some() && !x.is_user_currency() => {
            let (pre, suf) = x.currency.unwrap();
            currency(n, d, pre, suf)
        }
        // International Number 1-5: General's digits, whatever the
        // decimals, a negative in parentheses with its sign: (-1234.5).
        6..=10 if n < 0.0 => format!("({})", local(general(n))),
        6..=10 => local(general(n)),
        // Other Currency 1-5: the user's own currencies, which until set
        // up are 1-2-3's first five ISO codes.
        56..=60 => {
            let code = ["ARS", "AUD", "ATS", "BEF", "BRL"][usize::from(x.id - 56)];
            currency(n, d, &format!("{code} "), "")
        }
        // ISO Other Currency 1-5 have no symbol until set up: 1-2-3 shows
        // nothing, or () for a negative number.
        106..=110 if n < 0.0 => "()".into(),
        106..=110 => String::new(),
        111 | 130..=134 => date_text(n, Mdy)?,
        112 => date_text(n, Md)?,
        113 => date_text(n, DayMonYear)?,
        114 => date_text(n, DayMon)?,
        115 => date_text(n, MonYear)?,
        116 => date_text(n, MonthYear)?,
        117 => date_text(n, MonthDayYear)?,
        118 => date_text(n, Weekday)?,
        119 => date_text(n, WeekdayMonthDayYear)?,
        120 => date_text(n, ShortWeekdayMonDayYear)?,
        121 => date_text(n, Ymd4Slash)?,
        122 => date_text(n, Ymd2Slash)?,
        123 => date_text(n, Ym2Slash)?,
        124 => date_text(n, Ymd2Dot)?,
        125 => date_text(n, MdDot)?,
        126 => format!("{} {}", date_text(n, Mdy)?, intl_time(true)),
        127 => format!("{} {}", date_text(n, Md)?, intl_time(false)),
        128 => date_text(n, Iso)?,
        129 => format!("{}-{}", date_text(n, Iso)?, h24(true, true)),
        135 | 146..=150 => intl_time(true),
        136 => intl_time(false),
        141 | 145 => h24(true, true),
        143 => h24(false, true),
        137 => h12(true, true),
        138 => h12(true, false),
        139 => h12(false, true),
        140 => h12(false, false),
        142 => h24(true, false),
        144 => h24(false, false),
        _ => local(general(n)),
    })
}

/// A number's text with the system's decimal and thousands separators.
fn local(s: String) -> String {
    crate::intl::current().number_to_local(&s)
}

/// Round half away from zero to `d` decimals, as 1-2-3 does (@ROUND(2.5;0)
/// = 3), and write the digits.
fn round_digits(v: f64, d: usize) -> String {
    let scale = 10f64.powi(d as i32);
    let m = (v.abs() * scale).round();
    if m >= 9.0e15 || !m.is_finite() {
        return format!("{:.*}", d, v.abs());
    }
    let digits = format!("{:0>width$}", m as u64, width = d + 1);
    if d == 0 {
        digits
    } else {
        let (i, f) = digits.split_at(digits.len() - d);
        format!("{i}.{f}")
    }
}

fn is_zero(s: &str) -> bool {
    s.chars().all(|c| matches!(c, '0' | '.' | ','))
}

fn fixed(n: f64, d: usize) -> String {
    let s = round_digits(n, d);
    if n < 0.0 && !is_zero(&s) {
        format!("-{s}")
    } else {
        s
    }
}

fn group(s: &str) -> String {
    let (int, frac) = s.split_once('.').map_or((s, None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// Comma format: thousands separators, parentheses for negatives.
fn comma(n: f64, d: usize) -> String {
    currency(n, d, "", "")
}

fn currency(n: f64, d: usize, pre: &str, suf: &str) -> String {
    let s = group(&round_digits(n, d));
    let zero = is_zero(&s);
    let s = local(s);
    if n < 0.0 && !zero {
        format!("({pre}{s}{suf})")
    } else {
        format!("{pre}{s}{suf}")
    }
}

fn percent(n: f64, d: usize) -> String {
    format!("{}%", fixed(n * 100.0, d))
}

/// 1.23E+003: mantissa with `d` decimals, signed three-digit exponent.
pub(crate) fn scientific(n: f64, d: usize) -> String {
    if n == 0.0 {
        return format!("{}E+000", round_digits(0.0, d));
    }
    let mut e = n.abs().log10().floor() as i32;
    let mut m = n.abs() / 10f64.powi(e);
    // Rounding the mantissa can carry it to 10.
    if round_digits(m, d).starts_with("10") {
        e += 1;
        m /= 10.0;
    }
    let sign = if n < 0.0 { "-" } else { "" };
    let esign = if e < 0 { '-' } else { '+' };
    format!("{sign}{}E{esign}{:03}", round_digits(m, d), e.abs())
}

/// +/- format: one + per unit for positive numbers, - for negative, a
/// dot for zero (1-2-3's text bar chart).
fn plus_minus(n: f64) -> String {
    let k = n.abs().trunc().min(240.0) as usize;
    match n {
        n if n > 0.0 && k > 0 => "+".repeat(k),
        n if n < 0.0 && k > 0 => "-".repeat(k),
        _ => ".".into(),
    }
}

/// General: no thousands separators, no trailing zeros, up to 15
/// significant digits (which also hides binary noise such as
/// 4257.969999999999).
fn general(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let e = n.abs().log10().floor() as i32;
    if !(-10..15).contains(&e) {
        let s = scientific(n, 14);
        return trim_mantissa(&s);
    }
    let d = (14 - e).clamp(0, 15) as usize;
    let s = trim_zeros(round_digits(n, d));
    if n < 0.0 && s != "0" {
        format!("-{s}")
    } else {
        s
    }
}

fn trim_zeros(s: String) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn trim_mantissa(s: &str) -> String {
    match s.split_once('E') {
        Some((m, e)) => format!("{}E{e}", trim_zeros(m.to_string())),
        None => s.to_string(),
    }
}

/// General fitted to `room` characters: fewer decimals first, then
/// scientific notation.
fn general_fit(n: f64, room: usize) -> Option<String> {
    let full = general(n);
    if full.chars().count() <= room {
        return Some(full);
    }
    let int_len = round_digits(n.trunc(), 0).len() + usize::from(n < 0.0);
    if int_len <= room && n.abs() < 1e15 {
        // Keep as many decimals as fit after "int.".
        let d = room.saturating_sub(int_len + 1);
        let s = trim_zeros(round_digits(n, d));
        let s = if n < 0.0 && s != "0" {
            format!("-{s}")
        } else {
            s
        };
        if s.chars().count() <= room {
            return Some(s);
        }
    }
    for d in (0..=14).rev() {
        let s = trim_mantissa(&scientific(n, d));
        if s.chars().count() <= room {
            return Some(s);
        }
    }
    None
}

#[derive(Clone, Copy)]
enum DateStyle {
    /// 31-Dec-96
    DayMonYear,
    /// 31-Dec
    DayMon,
    /// Dec-96
    MonYear,
    /// December-96
    MonthYear,
    /// 12/31/96
    Mdy,
    /// 12/31
    Md,
    /// December 31, 1996
    MonthDayYear,
    /// Tuesday
    Weekday,
    /// Tuesday, December 31, 1996
    WeekdayMonthDayYear,
    /// Tue, Dec 31, 1996
    ShortWeekdayMonDayYear,
    /// 1996/12/31
    Ymd4Slash,
    /// 96/12/31
    Ymd2Slash,
    /// 96/12
    Ym2Slash,
    /// 96.12.31
    Ymd2Dot,
    /// 12.31
    MdDot,
    /// 1996-12-31
    Iso,
}

/// The last day 1-2-3 can show: 31 December 9999.
const LAST_DATE: f64 = 2_958_465.0;

fn date_text(n: f64, style: DateStyle) -> Option<String> {
    use DateStyle::*;
    if !(1.0..LAST_DATE + 1.0).contains(&n) {
        return None;
    }
    let (y, m, d) = date::ymd(n)?;
    let mon = &MONTH_NAMES[(m - 1) as usize];
    let mon3 = &mon[..3];
    let yy = y % 100;
    let wd = DAY_NAMES[date::weekday(n)? as usize];
    Some(match style {
        DayMonYear => format!("{d:02}-{mon3}-{yy:02}"),
        DayMon => format!("{d:02}-{mon3}"),
        MonYear => format!("{mon3}-{yy:02}"),
        MonthYear => format!("{mon}-{yy:02}"),
        Mdy => crate::intl::current().date(y, m, d),
        Md => crate::intl::current().short_date(m, d),
        MonthDayYear => format!("{mon} {d}, {y}"),
        Weekday => wd.to_string(),
        WeekdayMonthDayYear => format!("{wd}, {mon} {d}, {y}"),
        ShortWeekdayMonDayYear => format!("{}, {mon3} {d}, {y}", &wd[..3]),
        Ymd4Slash => format!("{y}/{m:02}/{d:02}"),
        Ymd2Slash => format!("{yy:02}/{m:02}/{d:02}"),
        Ym2Slash => format!("{yy:02}/{m:02}"),
        Ymd2Dot => format!("{yy:02}.{m:02}.{d:02}"),
        MdDot => format!("{m:02}.{d:02}"),
        Iso => format!("{y}-{m:02}-{d:02}"),
    })
}

#[derive(Clone, Copy)]
enum Clock {
    /// 11:59:59 PM; `pad` = two-digit hour (01:59 PM rather than 1:59 PM)
    H12 { seconds: bool, pad: bool },
    /// 23:59:59
    H24 { seconds: bool, pad: bool },
}

/// The seconds after midnight in the fraction of `n`.
fn day_secs(n: f64) -> i64 {
    ((n - n.floor()) * 86_400.0).round() as i64 % 86_400
}

/// The time of day in the fraction of `n` (a whole number is midnight).
fn time_text(n: f64, clock: Clock) -> String {
    let secs = day_secs(n);
    let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let tail = |seconds: bool| {
        if seconds {
            format!(":{mi:02}:{s:02}")
        } else {
            format!(":{mi:02}")
        }
    };
    match clock {
        Clock::H12 { seconds, pad } => {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            let ampm = if h < 12 { "AM" } else { "PM" };
            if pad {
                format!("{h12:02}{} {ampm}", tail(seconds))
            } else {
                format!("{h12}{} {ampm}", tail(seconds))
            }
        }
        Clock::H24 { seconds, pad } => {
            if pad {
                format!("{h:02}{}", tail(seconds))
            } else {
                format!("{h}{}", tail(seconds))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(c: u8) -> NumberFormat {
        NumberFormat::from_code(c)
    }

    fn ext(code: u8, id: u16) -> NumberFormat {
        NumberFormat {
            code,
            flags: 0,
            extended: id,
        }
    }

    fn show(n: f64, f: NumberFormat) -> String {
        display(&Value::Number(n), f)
    }

    /// probes/locale/intlfmt-us.out: 1-2-3 9.8 applied each format by
    /// name (0 decimals, as it gives them) to 1234567.891, -1234.5 and 0.
    #[test]
    fn international_numbers_and_users_currencies() {
        let row = |id| {
            [1234567.891, -1234.5, 0.0]
                .map(|n| show(n, ext(0x80, id)))
                .join("|")
        };
        assert_eq!(row(6), "1234567.891|(-1234.5)|0"); // International Number 1
        assert_eq!(row(56), "ARS 1,234,568|(ARS 1,235)|ARS 0"); // Other Currency 1
        assert_eq!(row(60), "BRL 1,234,568|(BRL 1,235)|BRL 0");
        assert_eq!(row(106), "|()|"); // ISO Other Currency 1
    }

    #[test]
    fn help_number_format_table() {
        // "Overview: Number formats": 1234.567 in each format.
        let n = 1234.567;
        assert_eq!(show(n, code(0xF1)), "1234.567"); // General
        assert_eq!(show(n, code(0x82)), "1234.57"); // Fixed 2
        assert_eq!(show(n, code(0xC2)), "1,234.57"); // Comma 2
        assert_eq!(show(n, code(0x92)), "1.23E+003"); // Scientific 2
        assert_eq!(show(n, code(0xB2)), "123456.70%"); // Percent 2
    }

    #[test]
    fn help_currency_table() {
        // "Table of currency symbols": 1234.56 as regular and ISO currencies.
        let n = 1234.56;
        let id = |name: &str| {
            (1..=152)
                .find(|&i| ExtendedFormat::by_id(i).unwrap().name == name)
                .unwrap()
        };
        for (name, want) in [
            ("US Dollar", "$1,234.56"),
            ("Australian Dollar", "A$1,234.56"),
            ("Belgian Franc", "1,234.56 BF"),
            ("British Pound", "£1,234.56"),
            ("Euro", "€1,234.56"),
            ("Japanese Yen", "¥1,234.56"),
            ("German Mark", "1,234.56 DM"),
            ("ISO US Dollar", "USD 1,234.56"),
            ("ISO Euro", "EUR 1,234.56"),
            ("Other Country", "OTH 1,234.56"),
        ] {
            assert_eq!(show(n, ext(0x82, id(name))), want, "{name}");
        }
        assert_eq!(id("US Dollar"), ExtendedFormat::US_DOLLAR);
        assert_eq!(show(-5.0, ext(0x82, ExtendedFormat::US_DOLLAR)), "($5.00)");
        assert_eq!(show(-1234.5, code(0xC2)), "(1,234.50)");
    }

    #[test]
    fn help_date_and_time_examples() {
        // @DATE(92;2;21) = 33655, "21-Feb-92" as day-month-year.
        assert_eq!(show(33655.0, code(0xF2)), "21-Feb-92");
        // @DATE(2099;4;1) = 72776, "04/01/99" as month/day/year.
        assert_eq!(show(72776.0, code(0xF9)), "04/01/99");
        // The format list's examples for 31 December 1996 (a Tuesday).
        let d = 35430.0 + 0.958321759; // 22:59:59
        for (id, want) in [
            (111, "12/31/96"),
            (112, "12/31"),
            (113, "31-Dec-96"),
            (116, "December-96"),
            (117, "December 31, 1996"),
            (118, "Tuesday"),
            (119, "Tuesday, December 31, 1996"),
            (120, "Tue, Dec 31, 1996"),
            (121, "1996/12/31"),
            (124, "96.12.31"),
            // The list shows 22:59:59, but 1-2-3 follows the system's
            // clock, 12-hour in the US (probes/locale/us.out).
            (126, "12/31/96 10:59:59 PM"),
            (128, "1996-12-31"),
            (141, "22:59:59"),
            (137, "10:59:59 PM"),
            (140, "10:59 PM"),
        ] {
            assert_eq!(show(d, ext(0x80, id)), want, "id {id}");
        }
        assert_eq!(show(-1.0, code(0xF2)), "***");
        assert_eq!(show(0.5, code(0xF7)), "12:00:00 PM");
    }

    /// The international formats under other regional settings, as 1-2-3
    /// showed them (probes/locale: de-2digit.out, ymd.out, dmy12.out).
    #[test]
    fn international_formats_follow_the_system() {
        use crate::intl::{scoped, DateOrder, Intl};
        let a = 36174.75; // 14 January 1999, 18:00
        let c = 36161.0625; // 1 January 1999, 01:30
        let de = Intl {
            order: DateOrder::Dmy,
            date_sep: '.',
            twelve_hour: false,
            ..Intl::default()
        };
        scoped(de, || {
            assert_eq!(show(a, code(0xF9)), "14.01.99");
            assert_eq!(show(a, code(0xFA)), "14.01");
            assert_eq!(show(a, code(0xFB)), "18:00:00");
            assert_eq!(show(a, ext(0x80, 126)), "14.01.99 18:00:00");
            assert_eq!(show(a, ext(0x80, 127)), "14.01 18:00");
            assert_eq!(show(c, ext(0x80, 133)), "01.01.99");
            assert_eq!(show(c, ext(0x80, 136)), "01:30");
        });
        let ymd = Intl {
            order: DateOrder::Ymd,
            date_sep: '-',
            time_sep: '.',
            twelve_hour: false,
            ..Intl::default()
        };
        scoped(ymd, || {
            assert_eq!(show(a, code(0xF9)), "99-01-14");
            assert_eq!(show(a, code(0xFA)), "01-14");
            assert_eq!(show(c, code(0xFB)), "01.30.00");
            assert_eq!(show(c, code(0xFC)), "01.30");
            assert_eq!(show(a, ext(0x80, 150)), "18.00.00");
        });
        let nl = Intl {
            order: DateOrder::Dmy,
            century: true,
            am: "vm".into(),
            pm: "nm".into(),
            ..Intl::default()
        };
        scoped(nl, || {
            assert_eq!(show(a, code(0xF9)), "14/01/1999");
            assert_eq!(show(a, code(0xFB)), "18:00:00");
            assert_eq!(show(a, ext(0x80, 126)), "14/01/1999 06:00:00 nm");
            assert_eq!(show(c, ext(0x80, 127)), "01/01 01:30 vm");
            assert_eq!(show(a, ext(0x80, 146)), "06:00:00 nm");
        });
    }

    #[test]
    fn general_and_widths() {
        assert_eq!(show(4257.969999999999, code(0xF1)), "4257.97");
        assert_eq!(show(-0.5, code(0xF1)), "-0.5");
        assert_eq!(show(1e20, code(0xF1)), "1E+020");
        let v = Value::Number(1234.5678);
        assert_eq!(display_in(&v, code(0xF1), 9), "1234.568");
        assert_eq!(display_in(&v, code(0xF1), 5), "1235");
        assert_eq!(display_in(&v, code(0xC2), 6), "*****");
        assert_eq!(show(3.0, code(0xF0)), "+++");
        assert_eq!(show(2.5, code(0x80)), "3"); // half away from zero
        assert_eq!(show(-0.001, code(0x82)), "0.00");
    }
}
