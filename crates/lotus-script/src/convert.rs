//! Conversions between LotusScript values, and the text of numbers.
//!
//! The rules here were checked against LotusScript in 1-2-3 9.8 itself
//! (tools/wine/script-probe.sh; tests/data/probes.txt): numbers print and
//! convert to text with up to 15 significant digits (7 for Single), no
//! leading zero (`.5`), fixed notation below 1E+15 and down to at least
//! 1E-5; Currency, `\`, `Mod`, `CInt` and `CLng` round halves to even;
//! a string becomes a Double when used as a number.

use crate::error::{RunError, E_INVALID_NULL, E_OVERFLOW, E_TYPE_MISMATCH};
use crate::value::{Ty, Value};

/// A Double's text: up to `sig` significant digits, no leading zero,
/// exponent form (`1E+15`, `1.5E-07`) outside the fixed range.
pub fn number_text(x: f64, sig: usize) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".into()
        } else if x > 0.0 {
            "INF".into()
        } else {
            "-INF".into()
        };
    }
    let s = format!("{:.*e}", sig - 1, x.abs());
    let (mant, exp) = s.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if x < 0.0 { "-" } else { "" };
    if exp >= sig as i32 || exp < -(sig as i32) {
        let mut m = digits[..1].to_string();
        if digits.len() > 1 {
            m.push('.');
            m.push_str(&digits[1..]);
        }
        let es = if exp < 0 { '-' } else { '+' };
        return format!("{sign}{m}E{es}{:02}", exp.abs());
    }
    if exp < 0 {
        let zeros = "0".repeat((-exp - 1) as usize);
        return format!("{sign}.{zeros}{digits}");
    }
    let int_len = exp as usize + 1;
    if digits.len() <= int_len {
        format!("{sign}{digits}{}", "0".repeat(int_len - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..int_len], &digits[int_len..])
    }
}

pub fn currency_text(c: i64) -> String {
    let neg = c < 0;
    let a = c.unsigned_abs();
    let int = a / 10000;
    let frac = a % 10000;
    let mut s = if int == 0 && frac != 0 {
        String::new()
    } else {
        int.to_string()
    };
    if frac != 0 {
        let f = format!("{frac:04}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    if neg {
        s.insert(0, '-');
    }
    s
}

/// The days and fraction of a date as the US short date and time
/// 1-2-3 9.8 shows under Wine: `11/30/2026`, `11/30/2026 6:00:00 AM`,
/// `6:00:00 AM` (no date part when the day is 0).
pub fn date_text(d: f64) -> String {
    let days = d.trunc();
    let frac = (d - days).abs();
    let date = if days != 0.0 || frac == 0.0 {
        let (y, m, dd) = ymd(days as i64);
        Some(format!("{m}/{dd}/{y}"))
    } else {
        None
    };
    let time = if frac != 0.0 {
        let secs = (frac * 86400.0).round() as i64;
        let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        let (h12, ap) = match h {
            0 => (12, "AM"),
            1..=11 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        Some(format!("{h12}:{mi:02}:{s:02} {ap}"))
    } else {
        None
    };
    match (date, time) {
        (Some(d), Some(t)) => format!("{d} {t}"),
        (Some(d), None) => d,
        (None, Some(t)) => t,
        (None, None) => String::new(),
    }
}

/// Year, month, day of a LotusScript date number (0 = 30 December 1899).
pub fn ymd(days: i64) -> (i64, i64, i64) {
    // Days from 1970-01-01, then the civil-from-days algorithm.
    let z = days - 25569 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The date number of a year, month and day (month and day may be out
/// of range and carry over, as in DateSerial).
pub fn date_number(y: i64, m: i64, d: i64) -> i64 {
    let y = y + (m - 1).div_euclid(12);
    let m = (m - 1).rem_euclid(12) + 1;
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_1970 = era * 146097 + doe - 719468;
    days_1970 + 25569 + d - 1
}

/// The text of a value as CStr and `&` give it.
pub fn to_text(v: &Value) -> Result<String, RunError> {
    Ok(match v {
        Value::Empty => String::new(),
        Value::Null => return Err(RunError::code(E_INVALID_NULL)),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Int(n) => n.to_string(),
        Value::Long(n) => n.to_string(),
        Value::Single(x) => number_text(*x as f64, 7),
        Value::Double(x) => number_text(*x, 15),
        Value::Currency(c) => currency_text(*c),
        Value::Date(d) => date_text(*d),
        Value::Str(s) => s.to_string(),
        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
    })
}

/// A number written as text, as LotusScript reads one: optional sign,
/// digits, decimal point, exponent, `&H`/`&O`/`&B`; spaces around.
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    for (p, radix) in [("&h", 16), ("&o", 8), ("&b", 2)] {
        if let Some(d) = lower.strip_prefix(p) {
            let n = u32::from_str_radix(d.trim_end_matches('&'), radix).ok()?;
            return Some(if d.len() <= 4 && radix == 16 {
                n as u16 as i16 as f64
            } else {
                n as i32 as f64
            });
        }
    }
    let t = t.replace(',', "");
    let ok = t
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e' | 'E' | 'd' | 'D'));
    if !ok {
        return None;
    }
    t.replace(['d', 'D'], "E").parse::<f64>().ok()
}

/// A value as a Double, for arithmetic: numbers, Booleans (-1/0), dates,
/// Empty (0), and strings that read as numbers.
pub fn to_f64(v: &Value) -> Result<f64, RunError> {
    Ok(match v {
        Value::Empty => 0.0,
        Value::Bool(b) => {
            if *b {
                -1.0
            } else {
                0.0
            }
        }
        Value::Int(n) => *n as f64,
        Value::Long(n) => *n as f64,
        Value::Single(x) => *x as f64,
        Value::Double(x) => *x,
        Value::Currency(c) => *c as f64 / 10000.0,
        Value::Date(d) => *d,
        Value::Str(s) => parse_number(s).ok_or_else(|| RunError::code(E_TYPE_MISMATCH))?,
        Value::Null => return Err(RunError::code(E_INVALID_NULL)),
        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
    })
}

/// Round half to even, as LotusScript rounds to whole numbers.
pub fn round_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
        r - x.signum()
    } else {
        r
    }
}

pub fn to_i64(v: &Value) -> Result<i64, RunError> {
    match v {
        Value::Int(n) => Ok(*n as i64),
        Value::Long(n) => Ok(*n as i64),
        Value::Bool(b) => Ok(if *b { -1 } else { 0 }),
        _ => {
            let x = round_even(to_f64(v)?);
            if x.abs() > 9.2e18 {
                return Err(RunError::code(E_OVERFLOW));
            }
            Ok(x as i64)
        }
    }
}

pub fn to_int(v: &Value) -> Result<i16, RunError> {
    let n = to_i64(v)?;
    i16::try_from(n).map_err(|_| RunError::code(E_OVERFLOW))
}

pub fn to_long(v: &Value) -> Result<i32, RunError> {
    let n = to_i64(v)?;
    i32::try_from(n).map_err(|_| RunError::code(E_OVERFLOW))
}

pub fn to_currency(v: &Value) -> Result<i64, RunError> {
    if let Value::Currency(c) = v {
        return Ok(*c);
    }
    let x = to_f64(v)? * 10000.0;
    if x.abs() > 9.223_372_036_854_776e18 {
        return Err(RunError::code(E_OVERFLOW));
    }
    Ok(round_even(x) as i64)
}

pub fn to_bool(v: &Value) -> Result<bool, RunError> {
    Ok(match v {
        Value::Bool(b) => *b,
        Value::Str(s) => {
            let t = s.trim();
            if t.eq_ignore_ascii_case("true") {
                true
            } else if t.eq_ignore_ascii_case("false") {
                false
            } else {
                to_f64(v)? != 0.0
            }
        }
        _ => to_f64(v)? != 0.0,
    })
}

/// Convert `v` for storing in a variable of type `ty`.
pub fn coerce(v: Value, ty: &Ty) -> Result<Value, RunError> {
    Ok(match ty {
        Ty::Variant => v,
        Ty::Int => Value::Int(to_int(&v)?),
        Ty::Long => Value::Long(to_long(&v)?),
        Ty::Single => {
            let x = to_f64(&v)?;
            if x.is_finite() && x.abs() > f32::MAX as f64 {
                return Err(RunError::code(E_OVERFLOW));
            }
            Value::Single(x as f32)
        }
        Ty::Double => Value::Double(to_f64(&v)?),
        Ty::Currency => Value::Currency(to_currency(&v)?),
        Ty::Bool => Value::Bool(to_bool(&v)?),
        Ty::Str(fixed) => {
            let s = to_text(&v)?;
            match fixed {
                None => Value::str(s),
                Some(n) => {
                    let mut s: String = s.chars().take(*n).collect();
                    let len = s.chars().count();
                    s.push_str(&" ".repeat(n - len));
                    Value::str(s)
                }
            }
        }
        Ty::Object(_) | Ty::Record(_) => v,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As 1-2-3 9.8's LotusScript prints them (tests/data/probes.txt).
    #[test]
    fn number_text_as_lotusscript() {
        assert_eq!(number_text(1e-5, 15), ".00001");
        assert_eq!(number_text(1e14, 15), "100000000000000");
        assert_eq!(number_text(1e15, 15), "1E+15");
        assert_eq!(number_text(123456789012345.0, 15), "123456789012345");
        assert_eq!(number_text(1234567890123456.0, 15), "1.23456789012346E+15");
        assert_eq!(number_text(1.0 / 3.0 * 1e20, 15), "3.33333333333333E+19");
        assert_eq!(number_text(-0.5, 15), "-.5");
        assert_eq!(number_text(1.0 / 3.0, 15), ".333333333333333");
        assert_eq!(currency_text(125000), "12.5");
    }

    #[test]
    fn dates() {
        assert_eq!(date_number(2026, 11, 30), 46356);
        assert_eq!(ymd(46356), (2026, 11, 30));
        assert_eq!(date_text(46356.25), "11/30/2026 6:00:00 AM");
        assert_eq!(ymd(1), (1899, 12, 31));
        assert_eq!(ymd(-1), (1899, 12, 29));
    }

    #[test]
    fn halves_round_to_even() {
        assert_eq!(round_even(2.5), 2.0);
        assert_eq!(round_even(3.5), 4.0);
        assert_eq!(round_even(-2.5), -2.0);
        assert_eq!(round_even(7.5), 8.0);
    }
}
