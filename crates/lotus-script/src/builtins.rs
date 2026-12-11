//! LotusScript's built-in functions and constants.
//!
//! The list is that of the LotusScript Language Reference 4.0
//! (lsln40en.hlp). A function whose name ends in `$` returns a String
//! (and fails on Null); without it, a Variant (Null in, Null out). The
//! constants are those of lsconst.lss, which 1-2-3 scripts `%Include`;
//! they are always there, and a script's own definitions come first.

use crate::convert::*;
use crate::error::*;
use crate::interp::Interp;
use crate::value::{Ty, Value};

type R<T> = Result<T, RunError>;

const FUNCTIONS: &[&str] = &[
    "ABS",
    "ACOS",
    "ASIN",
    "ATN",
    "ATN2",
    "ASC",
    "BIN",
    "CCUR",
    "CDAT",
    "CDBL",
    "CHR",
    "CINT",
    "CLNG",
    "CSNG",
    "CSTR",
    "CVAR",
    "CVDATE",
    "COMMAND",
    "CURDIR",
    "CURDRIVE",
    "DATATYPE",
    "VARTYPE",
    "DATE",
    "DATENUMBER",
    "DATESERIAL",
    "DATEVALUE",
    "DAY",
    "DIR",
    "ENVIRON",
    "EOF",
    "ERL",
    "ERR",
    "ERROR",
    "EXP",
    "FILEATTR",
    "FILEDATETIME",
    "FILELEN",
    "FIX",
    "FORMAT",
    "FRACTION",
    "FREEFILE",
    "GETFILEATTR",
    "HEX",
    "HOUR",
    "INPUTBOX",
    "INSTR",
    "INT",
    "ISARRAY",
    "ISDATE",
    "ISDEFINED",
    "ISELEMENT",
    "ISEMPTY",
    "ISLIST",
    "ISNULL",
    "ISNUMERIC",
    "ISOBJECT",
    "ISSCALAR",
    "ISUNKNOWN",
    "LBOUND",
    "LCASE",
    "LEFT",
    "LEN",
    "LISTTAG",
    "LOC",
    "LOF",
    "LOG",
    "LTRIM",
    "MID",
    "MINUTE",
    "MONTH",
    "MSGBOX",
    "MESSAGEBOX",
    "NOW",
    "OCT",
    "RIGHT",
    "RND",
    "ROUND",
    "RTRIM",
    "SECOND",
    "SEEK",
    "SGN",
    "SHELL",
    "SIN",
    "SPACE",
    "SPC",
    "SQR",
    "STR",
    "STRCOMPARE",
    "STRCOMP",
    "STRCONV",
    "STRING",
    "TAB",
    "TAN",
    "TIME",
    "TIMENUMBER",
    "TIMESERIAL",
    "TIMER",
    "TIMEVALUE",
    "TODAY",
    "TRIM",
    "TYPENAME",
    "UBOUND",
    "UCASE",
    "UCHR",
    "UNI",
    "USTRING",
    "VAL",
    "WEEKDAY",
    "YEAR",
    "INPUT",
    "ACTIVATEAPP",
    "SENDKEYS",
    "CREATEOBJECT",
    "GETOBJECT",
];

pub fn is_builtin(key: &str) -> bool {
    FUNCTIONS.contains(&key)
}

fn arg(a: &[Value], k: usize) -> R<&Value> {
    a.get(k).ok_or_else(|| RunError::code(E_ARG_COUNT))
}

fn opt(a: &[Value], k: usize) -> Option<&Value> {
    a.get(k).filter(|v| !matches!(v, Value::Empty))
}

fn int_arg(a: &[Value], k: usize) -> R<i64> {
    to_i64(arg(a, k)?)
}

fn text_arg(a: &[Value], k: usize) -> R<String> {
    to_text(arg(a, k)?)
}

fn num(x: f64) -> R<Value> {
    if x.is_nan() {
        return Err(RunError::code(E_ILLEGAL_CALL));
    }
    if x.is_infinite() {
        return Err(RunError::code(E_OVERFLOW));
    }
    Ok(Value::Double(x))
}

/// Keep the type of a number for Abs, Int, Fix, Sgn-like functions.
fn same_type(v: &Value, x: f64) -> R<Value> {
    Ok(match v {
        Value::Int(_) | Value::Bool(_) | Value::Empty => {
            Value::Int(i16::try_from(x as i64).map_err(|_| RunError::code(E_OVERFLOW))?)
        }
        Value::Long(_) => {
            Value::Long(i32::try_from(x as i64).map_err(|_| RunError::code(E_OVERFLOW))?)
        }
        Value::Single(_) => Value::Single(x as f32),
        Value::Currency(_) => Value::Currency((x * 10000.0).round() as i64),
        Value::Date(_) => Value::Date(x),
        _ => Value::Double(x),
    })
}

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// Null for a Variant function given Null; an error for a `$` one.
fn null_in(a: &[Value], dollar: bool) -> Option<R<Value>> {
    if matches!(a.first(), Some(Value::Null)) {
        return Some(if dollar {
            Err(RunError::code(E_INVALID_NULL))
        } else {
            Ok(Value::Null)
        });
    }
    None
}

/// The upper bound of the array `v`'s dimension `dim` (1-based).
fn bound(v: &Value, dim: i64, upper: bool) -> R<Value> {
    match v {
        Value::Array(a) => {
            let a = a.borrow();
            if a.dims.is_empty() {
                return Err(RunError::code(E_UNINIT_ARRAY));
            }
            let (l, u) = *a
                .dims
                .get((dim - 1) as usize)
                .ok_or_else(|| RunError::code(E_SUBSCRIPT))?;
            Ok(Value::Int(if upper { u } else { l } as i16))
        }
        _ => Err(RunError::code(E_TYPE_MISMATCH)),
    }
}

pub fn type_name(v: &Value) -> String {
    match v {
        Value::Empty => "EMPTY".into(),
        Value::Null => "NULL".into(),
        Value::Bool(_) => "BOOLEAN".into(),
        Value::Int(_) => "INTEGER".into(),
        Value::Long(_) => "LONG".into(),
        Value::Single(_) => "SINGLE".into(),
        Value::Double(_) => "DOUBLE".into(),
        Value::Currency(_) => "CURRENCY".into(),
        Value::Date(_) => "DATE".into(),
        Value::Str(_) => "STRING".into(),
        Value::Array(a) => format!("{}( )", ty_name(&a.borrow().elem)),
        Value::List(l) => format!("{} LIST", ty_name(&l.borrow().elem)),
        Value::Object(o) => o.borrow().class.name.to_ascii_uppercase(),
        Value::Product(p) => p.0.class_name().to_ascii_uppercase(),
        Value::Record(r) => r.borrow().type_name.to_ascii_uppercase(),
        Value::Nothing => "OBJECT".into(),
    }
}

fn ty_name(t: &Ty) -> String {
    match t {
        Ty::Variant => "VARIANT".into(),
        Ty::Int => "INTEGER".into(),
        Ty::Long => "LONG".into(),
        Ty::Single => "SINGLE".into(),
        Ty::Double => "DOUBLE".into(),
        Ty::Currency => "CURRENCY".into(),
        Ty::Str(_) => "STRING".into(),
        Ty::Bool => "BOOLEAN".into(),
        Ty::Object(n) | Ty::Record(n) => n.to_ascii_uppercase(),
    }
}

fn date_parts(v: &Value) -> R<(i64, i64, i64, f64)> {
    let d = date_of(v)?;
    let (y, m, dd) = ymd(d.floor() as i64);
    Ok((y, m, dd, d - d.floor()))
}

/// A value as a date number: dates, numbers, and text that reads as a
/// date or a number.
pub fn date_of(v: &Value) -> R<f64> {
    match v {
        Value::Str(s) => parse_date(s)
            .or_else(|| parse_number(s))
            .ok_or_else(|| RunError::code(E_TYPE_MISMATCH)),
        other => to_f64(other),
    }
}

/// Text as a date and time, in the US forms 1-2-3 under Wine reads:
/// `11/30/2026`, `11/30/26`, `2026-11-30`, `Nov 30, 2026`, `30 November
/// 2026`, with an optional time `6:00:00 AM` / `18:00`.
pub fn parse_date(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (date_part, time_part) = split_time(s);
    let mut total = 0.0;
    let mut any = false;
    if !date_part.is_empty() {
        total += parse_day(date_part)? as f64;
        any = true;
    }
    if let Some(t) = time_part {
        total += parse_time(t)?;
        any = true;
    }
    any.then_some(total)
}

fn split_time(s: &str) -> (&str, Option<&str>) {
    // The time starts at the first word with a colon (or AM/PM after a number).
    let words: Vec<(usize, &str)> = s
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - s.as_ptr() as usize, w))
        .collect();
    for (k, (at, w)) in words.iter().enumerate() {
        if w.contains(':')
            || (k > 0
                && matches!(w.to_ascii_uppercase().as_str(), "AM" | "PM")
                && !words[k - 1].1.contains(':'))
        {
            let start = if w.contains(':') { *at } else { words[k - 1].0 };
            return (s[..start].trim(), Some(s[start..].trim()));
        }
    }
    (s, None)
}

const MONTHS: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];

fn month_of(w: &str) -> Option<i64> {
    let u = w.trim_end_matches('.').to_ascii_uppercase();
    if u.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| m.starts_with(&u))
        .map(|k| k as i64 + 1)
}

fn year_of(n: i64, digits: usize) -> i64 {
    if digits <= 2 {
        // Two-digit years: 30-99 are 1930-1999, 00-29 2000-2029.
        if n < 30 {
            2000 + n
        } else {
            1900 + n
        }
    } else {
        n
    }
}

fn parse_day(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s
        .split(['/', '-', ',', ' ', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    let nums: Vec<Option<i64>> = parts.iter().map(|p| p.parse::<i64>().ok()).collect();
    let (y, m, d) = match parts.len() {
        3 => {
            if let Some(mo) = month_of(parts[0]) {
                (year_of(nums[2]?, parts[2].len()), mo, nums[1]?)
            } else if let Some(mo) = month_of(parts[1]) {
                (year_of(nums[2]?, parts[2].len()), mo, nums[0]?)
            } else if parts[0].len() == 4 {
                (nums[0]?, nums[1]?, nums[2]?)
            } else {
                (year_of(nums[2]?, parts[2].len()), nums[0]?, nums[1]?)
            }
        }
        // A month and a year ("Nov 2026"); a month and day without a year
        // is too ambiguous to take.
        2 => (year_of(nums[1]?, parts[1].len()), month_of(parts[0])?, 1),
        _ => return None,
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let n = date_number(y, m, d);
    // Reject 31 April and the like.
    if ymd(n) != (y, m, d) {
        return None;
    }
    Some(n)
}

fn parse_time(s: &str) -> Option<f64> {
    let u = s.to_ascii_uppercase();
    let (body, pm) = if let Some(b) = u.strip_suffix("PM") {
        (b.trim(), Some(true))
    } else if let Some(b) = u.strip_suffix("AM") {
        (b.trim(), Some(false))
    } else {
        (u.trim(), None)
    };
    let p: Vec<&str> = body.split(':').collect();
    if p.is_empty() || p.len() > 3 {
        return None;
    }
    let mut h: f64 = p[0].trim().parse().ok()?;
    let mi: f64 = p.get(1).map_or(Some(0.0), |x| x.trim().parse().ok())?;
    let se: f64 = p.get(2).map_or(Some(0.0), |x| x.trim().parse().ok())?;
    match pm {
        Some(true) if h < 12.0 => h += 12.0,
        Some(false) if h == 12.0 => h = 0.0,
        _ => {}
    }
    if h >= 24.0 || mi >= 60.0 || se >= 60.0 {
        return None;
    }
    Some((h * 3600.0 + mi * 60.0 + se) / 86400.0)
}

/// Call the built-in function `key` (upper case), or None if there is
/// none by that name.
pub fn call(
    it: &mut Interp<'_>,
    key: &str,
    suffix: Option<char>,
    a: Vec<Value>,
    _statement: bool,
) -> R<Option<Value>> {
    let dollar = suffix == Some('$');
    let v = match key {
        "ABS" => {
            if let Some(n) = null_in(&a, false) {
                return n.map(Some);
            }
            let x = to_f64(arg(&a, 0)?)?;
            same_type(&a[0], x.abs())?
        }
        "SGN" => {
            if let Some(n) = null_in(&a, false) {
                return n.map(Some);
            }
            Value::Int(to_f64(arg(&a, 0)?)?.signum() as i16 * (to_f64(&a[0])? != 0.0) as i16)
        }
        "INT" | "FIX" => {
            if let Some(n) = null_in(&a, false) {
                return n.map(Some);
            }
            let x = to_f64(arg(&a, 0)?)?;
            let r = if key == "INT" { x.floor() } else { x.trunc() };
            match &a[0] {
                Value::Str(_) => Value::Double(r),
                v => same_type(v, r)?,
            }
        }
        "FRACTION" => {
            let x = to_f64(arg(&a, 0)?)?;
            same_type(&a[0], x - x.trunc())?
        }
        "SQR" => {
            let x = to_f64(arg(&a, 0)?)?;
            if x < 0.0 {
                return Err(RunError::code(E_ILLEGAL_CALL));
            }
            num(x.sqrt())?
        }
        "EXP" => num(to_f64(arg(&a, 0)?)?.exp())?,
        "LOG" => {
            let x = to_f64(arg(&a, 0)?)?;
            if x <= 0.0 {
                return Err(RunError::code(E_ILLEGAL_CALL));
            }
            num(x.ln())?
        }
        "SIN" => num(to_f64(arg(&a, 0)?)?.sin())?,
        "COS" => num(to_f64(arg(&a, 0)?)?.cos())?,
        "TAN" => num(to_f64(arg(&a, 0)?)?.tan())?,
        "ATN" => num(to_f64(arg(&a, 0)?)?.atan())?,
        "ATN2" => num(to_f64(arg(&a, 0)?)?.atan2(to_f64(arg(&a, 1)?)?))?,
        "ACOS" => num(to_f64(arg(&a, 0)?)?.acos())?,
        "ASIN" => num(to_f64(arg(&a, 0)?)?.asin())?,
        "RND" => {
            let x = opt(&a, 0).map(to_f64).transpose()?.unwrap_or(1.0);
            Value::Single(rnd(it, x))
        }
        "ROUND" => {
            let x = to_f64(arg(&a, 0)?)?;
            let places = opt(&a, 1).map(to_i64).transpose()?.unwrap_or(0);
            let p = 10f64.powi(places as i32);
            Value::Double(round_even_scaled(x, p))
        }
        "CINT" => Value::Int(to_int(arg(&a, 0)?)?),
        "CLNG" => Value::Long(to_long(arg(&a, 0)?)?),
        "CSNG" => coerce(arg(&a, 0)?.clone(), &Ty::Single)?,
        "CDBL" => Value::Double(to_f64(arg(&a, 0)?)?),
        "CCUR" => Value::Currency(to_currency(arg(&a, 0)?)?),
        "CSTR" => Value::str(to_text(arg(&a, 0)?)?),
        "CVAR" => arg(&a, 0)?.clone(),
        "CDAT" | "CVDATE" | "DATEVALUE" => {
            let v = arg(&a, 0)?;
            let d = date_of(v)?;
            Value::Date(if key == "DATEVALUE" { d.floor() } else { d })
        }
        "TIMEVALUE" => {
            let d = date_of(arg(&a, 0)?)?;
            Value::Date(d - d.floor())
        }
        "VAL" => {
            let s = text_arg(&a, 0)?;
            Value::Double(val(&s))
        }
        "STR" => {
            if let Some(n) = null_in(&a, dollar) {
                return n.map(Some);
            }
            let v = arg(&a, 0)?;
            let t = to_text(v)?;
            let t = if t.starts_with('-') {
                t
            } else {
                format!(" {t}")
            };
            Value::str(t)
        }
        "HEX" | "OCT" | "BIN" => {
            if let Some(n) = null_in(&a, dollar) {
                return n.map(Some);
            }
            let v = arg(&a, 0)?;
            let n = match v {
                Value::Int(n) => *n as i32 as i64,
                other => to_i64(other)?,
            };
            if n > u32::MAX as i64 || n < i32::MIN as i64 {
                return Err(RunError::code(E_OVERFLOW));
            }
            let u = n as i32 as u32;
            Value::str(match key {
                "HEX" => format!("{u:X}"),
                "OCT" => format!("{u:o}"),
                _ => format!("{u:b}"),
            })
        }
        "CHR" | "UCHR" => {
            let n = int_arg(&a, 0)?;
            let c = char::from_u32(n as u32)
                .filter(|_| (0..=0x10FFFF).contains(&n))
                .ok_or_else(|| RunError::code(E_ILLEGAL_CALL))?;
            let c = if key == "CHR" && (0x80..0xA0).contains(&n) {
                cp1252(n as u8)
            } else {
                c
            };
            Value::str(c.to_string())
        }
        "ASC" | "UNI" => {
            let s = text_arg(&a, 0)?;
            let c = s
                .chars()
                .next()
                .ok_or_else(|| RunError::code(E_ILLEGAL_CALL))?;
            let n = if key == "ASC" {
                to_cp1252(c).map_or(c as u32, |b| b as u32)
            } else {
                c as u32
            };
            Value::Long(n as i32)
        }
        "LEN" => {
            let v = arg(&a, 0)?;
            match v {
                Value::Null => Value::Null,
                Value::Int(_) => Value::Long(2),
                Value::Long(_) | Value::Single(_) => Value::Long(4),
                Value::Double(_) | Value::Currency(_) | Value::Date(_) => Value::Long(8),
                Value::Record(r) => Value::Long(r.borrow().fields.len() as i32),
                other => Value::Long(to_text(other)?.chars().count() as i32),
            }
        }
        "LEFT" | "RIGHT" => {
            if let Some(n) = null_in(&a, dollar) {
                return n.map(Some);
            }
            let s = chars(&text_arg(&a, 0)?);
            let n = int_arg(&a, 1)?;
            if n < 0 {
                return Err(RunError::code(E_ILLEGAL_CALL));
            }
            let n = (n as usize).min(s.len());
            let r: String = if key == "LEFT" {
                s[..n].iter().collect()
            } else {
                s[s.len() - n..].iter().collect()
            };
            Value::str(r)
        }
        "MID" => {
            if let Some(n) = null_in(&a, dollar) {
                return n.map(Some);
            }
            let s = chars(&text_arg(&a, 0)?);
            let start = int_arg(&a, 1)?;
            if start < 1 {
                return Err(RunError::code(E_ILLEGAL_CALL));
            }
            let from = ((start - 1) as usize).min(s.len());
            let len = match opt(&a, 2) {
                Some(l) => to_i64(l)?.max(0) as usize,
                None => s.len(),
            };
            let to = (from + len).min(s.len());
            Value::str(s[from..to].iter().collect::<String>())
        }
        "LCASE" | "UCASE" | "TRIM" | "LTRIM" | "RTRIM" => {
            if let Some(n) = null_in(&a, dollar) {
                return n.map(Some);
            }
            let s = text_arg(&a, 0)?;
            Value::str(match key {
                "LCASE" => s.to_lowercase(),
                "UCASE" => s.to_uppercase(),
                "TRIM" => s.trim_matches(' ').to_string(),
                "LTRIM" => s.trim_start_matches(' ').to_string(),
                _ => s.trim_end_matches(' ').to_string(),
            })
        }
        "SPACE" | "SPC" => Value::str(" ".repeat(int_arg(&a, 0)?.max(0) as usize)),
        "STRING" | "USTRING" => {
            let n = int_arg(&a, 0)?.max(0) as usize;
            let c = match arg(&a, 1)? {
                Value::Str(s) => s
                    .chars()
                    .next()
                    .ok_or_else(|| RunError::code(E_ILLEGAL_CALL))?,
                other => {
                    let code = to_i64(other)?;
                    if key == "STRING" && (0x80..0xA0).contains(&code) {
                        cp1252(code as u8)
                    } else {
                        char::from_u32(code as u32).ok_or_else(|| RunError::code(E_ILLEGAL_CALL))?
                    }
                }
            };
            Value::str(c.to_string().repeat(n))
        }
        "INSTR" => {
            // InStr([start,] s1, s2 [, compare])
            let (start, s1, s2, cmp) = if a.len() >= 3
                || matches!(
                    a.first(),
                    Some(Value::Int(_) | Value::Long(_) | Value::Double(_))
                ) && a.len() >= 3
            {
                (
                    int_arg(&a, 0)?,
                    arg(&a, 1)?.clone(),
                    arg(&a, 2)?.clone(),
                    opt(&a, 3).cloned(),
                )
            } else {
                (1, arg(&a, 0)?.clone(), arg(&a, 1)?.clone(), None)
            };
            if matches!(s1, Value::Null) || matches!(s2, Value::Null) {
                return Ok(Some(Value::Null));
            }
            if start < 1 {
                return Err(RunError::code(E_ILLEGAL_CALL));
            }
            let nocase = match cmp {
                Some(c) => matches!(to_i64(&c)?, 1 | 5),
                None => it.options.last().is_some_and(|o| o.nocase),
            };
            let h = chars(&to_text(&s1)?);
            let n = chars(&to_text(&s2)?);
            let fold = |c: &char| {
                if nocase {
                    c.to_lowercase().next().unwrap_or(*c)
                } else {
                    *c
                }
            };
            let h: Vec<char> = h.iter().map(fold).collect();
            let n: Vec<char> = n.iter().map(fold).collect();
            let from = (start - 1) as usize;
            if from > h.len() {
                return Ok(Some(Value::Long(0)));
            }
            if n.is_empty() {
                return Ok(Some(Value::Long(start as i32)));
            }
            let pos = (from..h.len()).find(|&k| h[k..].starts_with(&n));
            Value::Long(pos.map_or(0, |p| p as i32 + 1))
        }
        "STRCOMPARE" | "STRCOMP" => {
            let x = arg(&a, 0)?;
            let y = arg(&a, 1)?;
            if matches!(x, Value::Null) || matches!(y, Value::Null) {
                return Ok(Some(Value::Null));
            }
            let nocase = match opt(&a, 2) {
                Some(c) => matches!(to_i64(c)?, 1 | 5),
                None => it.options.last().is_some_and(|o| o.nocase),
            };
            let o = crate::ops::compare_text(&to_text(x)?, &to_text(y)?, nocase);
            Value::Int(o as i16)
        }
        "STRCONV" => {
            let s = text_arg(&a, 0)?;
            let how = int_arg(&a, 1)?;
            Value::str(match how & 3 {
                1 => s.to_uppercase(),
                2 => s.to_lowercase(),
                3 => proper(&s),
                _ => s,
            })
        }
        "ISNULL" => Value::Bool(matches!(arg(&a, 0)?, Value::Null)),
        "ISEMPTY" => Value::Bool(matches!(arg(&a, 0)?, Value::Empty)),
        "ISARRAY" => Value::Bool(matches!(arg(&a, 0)?, Value::Array(_))),
        "ISLIST" => Value::Bool(matches!(arg(&a, 0)?, Value::List(_))),
        "ISOBJECT" => Value::Bool(matches!(
            arg(&a, 0)?,
            Value::Object(_) | Value::Product(_) | Value::Nothing
        )),
        "ISSCALAR" => Value::Bool(!matches!(
            arg(&a, 0)?,
            Value::Array(_)
                | Value::List(_)
                | Value::Object(_)
                | Value::Product(_)
                | Value::Nothing
                | Value::Record(_)
                | Value::Null
                | Value::Empty
        )),
        "ISUNKNOWN" => Value::Bool(false),
        "ISNUMERIC" => Value::Bool(match arg(&a, 0)? {
            Value::Str(s) => parse_number(s).is_some(),
            Value::Empty => true,
            v => v.is_numeric_type() && !matches!(v, Value::Date(_)),
        }),
        "ISDATE" => Value::Bool(match arg(&a, 0)? {
            Value::Date(_) => true,
            Value::Str(s) => parse_date(s).is_some(),
            _ => false,
        }),
        "ISELEMENT" => {
            let l = arg(&a, 0)?;
            let tag = text_arg(&a, 1)?;
            match l {
                Value::List(l) => Value::Bool(l.borrow().position(&tag).is_some()),
                _ => return Err(RunError::code(192)),
            }
        }
        "ISDEFINED" => {
            let name = text_arg(&a, 0)?;
            Value::Bool(matches!(
                name.to_ascii_uppercase().as_str(),
                "WIN32" | "WIN95" | "WINNT" | "WIN40" | "OLE"
            ))
        }
        "DATATYPE" | "VARTYPE" => Value::Int(arg(&a, 0)?.data_type() as i16),
        "TYPENAME" => Value::str(type_name(arg(&a, 0)?)),
        "LBOUND" | "UBOUND" => {
            let dim = opt(&a, 1).map(to_i64).transpose()?.unwrap_or(1);
            bound(arg(&a, 0)?, dim, key == "UBOUND")?
        }
        "NOW" => Value::Date(it.host.now()),
        "DATE" | "TODAY" => Value::Date(it.host.now().floor()),
        "TIME" => {
            let n = it.host.now();
            Value::Date(n - n.floor())
        }
        "TIMER" => Value::Single(it.host.timer() as f32),
        "DATENUMBER" | "DATESERIAL" => {
            let n = date_number(int_arg(&a, 0)?, int_arg(&a, 1)?, int_arg(&a, 2)?);
            Value::Date(n as f64)
        }
        "TIMENUMBER" | "TIMESERIAL" => {
            let s = int_arg(&a, 0)? * 3600 + int_arg(&a, 1)? * 60 + int_arg(&a, 2)?;
            Value::Date(s as f64 / 86400.0)
        }
        "YEAR" | "MONTH" | "DAY" => {
            if let Some(n) = null_in(&a, false) {
                return n.map(Some);
            }
            let (y, m, d, _) = date_parts(arg(&a, 0)?)?;
            Value::Int(match key {
                "YEAR" => y,
                "MONTH" => m,
                _ => d,
            } as i16)
        }
        "WEEKDAY" => {
            let d = date_of(arg(&a, 0)?)?.floor() as i64;
            // Sunday is 1; date 1 (31 December 1899) was a Sunday.
            Value::Int(((d - 1).rem_euclid(7) + 1) as i16)
        }
        "HOUR" | "MINUTE" | "SECOND" => {
            if let Some(n) = null_in(&a, false) {
                return n.map(Some);
            }
            let (_, _, _, frac) = date_parts(arg(&a, 0)?)?;
            let secs = (frac * 86400.0).round() as i64;
            Value::Int(match key {
                "HOUR" => secs / 3600,
                "MINUTE" => secs / 60 % 60,
                _ => secs % 60,
            } as i16)
        }
        "FORMAT" => {
            let v = arg(&a, 0)?.clone();
            let f = match opt(&a, 1) {
                Some(f) => to_text(f)?,
                None => String::new(),
            };
            Value::str(crate::format::format(&v, &f)?)
        }
        "ERR" => Value::Int(it.err_code() as i16),
        "ERL" => Value::Int(it.err_line() as i16),
        "ERROR" => match a.first() {
            Some(n) => Value::str(message(to_i64(n)? as i32)),
            None => Value::str(it.err_message()),
        },
        "FREEFILE" => Value::Int(it.files.free() as i16),
        "EOF" => Value::Bool(it.files.eof(int_arg(&a, 0)? as i32)?),
        "LOF" => Value::Long(it.files.lof(int_arg(&a, 0)? as i32)? as i32),
        "LOC" => Value::Long(it.files.loc(int_arg(&a, 0)? as i32)? as i32),
        "SEEK" => Value::Long(it.files.loc(int_arg(&a, 0)? as i32)? as i32 + 1),
        "FILEATTR" => {
            let n = int_arg(&a, 0)? as i32;
            let mode = it
                .files
                .mode_of(n)
                .ok_or_else(|| RunError::code(E_BAD_FILE))?;
            Value::Int(match mode {
                crate::ast::OpenMode::Input => 1,
                crate::ast::OpenMode::Output => 2,
                crate::ast::OpenMode::Random => 4,
                crate::ast::OpenMode::Append => 8,
                crate::ast::OpenMode::Binary => 32,
            })
        }
        "FILELEN" | "FILEDATETIME" | "GETFILEATTR" => {
            let p = text_arg(&a, 0)?;
            let local = it
                .host
                .map_path(&p)
                .ok_or_else(|| RunError::code(E_PATH_ACCESS))?;
            let m = std::fs::metadata(&local).map_err(|_| RunError::code(E_FILE_NOT_FOUND))?;
            match key {
                "FILELEN" => Value::Long(m.len() as i32),
                "GETFILEATTR" => Value::Int(if m.is_dir() {
                    16
                } else if m.permissions().readonly() {
                    1
                } else {
                    0
                }),
                _ => {
                    let secs = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0.0, |d| d.as_secs_f64());
                    Value::Date(25569.0 + secs / 86400.0)
                }
            }
        }
        "DIR" => Value::str(
            it.host
                .dir(a.first().map(to_text).transpose()?.as_deref())?,
        ),
        "CURDIR" => Value::str(it.host.cur_dir()),
        "CURDRIVE" => Value::str(it.host.cur_dir().chars().take(2).collect::<String>()),
        "ENVIRON" => {
            let v = arg(&a, 0)?;
            Value::str(match v {
                Value::Str(s) => std::env::var(&**s).unwrap_or_default(),
                other => {
                    let n = to_i64(other)?;
                    std::env::vars()
                        .nth((n - 1).max(0) as usize)
                        .map(|(k, v)| format!("{k}={v}"))
                        .unwrap_or_default()
                }
            })
        }
        "COMMAND" => Value::str(""),
        "MSGBOX" | "MESSAGEBOX" => {
            let msg = text_arg(&a, 0)?;
            let buttons = opt(&a, 1).map(to_i64).transpose()?.unwrap_or(0);
            let title = opt(&a, 2).map(to_text).transpose()?.unwrap_or_default();
            Value::Int(it.host.msg_box(&msg, buttons as i32, &title) as i16)
        }
        "INPUTBOX" => {
            let prompt = text_arg(&a, 0)?;
            let title = opt(&a, 1).map(to_text).transpose()?.unwrap_or_default();
            let default = opt(&a, 2).map(to_text).transpose()?.unwrap_or_default();
            Value::str(
                it.host
                    .input_box(&prompt, &title, &default)
                    .unwrap_or_default(),
            )
        }
        "INPUT" => {
            // Input$(n, #file): n characters.
            let n = int_arg(&a, 0)? as usize;
            let f = int_arg(&a, 1)? as i32;
            let mut s = String::new();
            for _ in 0..n {
                match crate::files::read_char(it, f)? {
                    Some(c) => s.push(c),
                    None => return Err(RunError::code(E_PAST_END)),
                }
            }
            Value::str(s)
        }
        "TAB" => Value::str(" ".repeat(int_arg(&a, 0)?.max(1) as usize - 1)),
        "SHELL" => Value::Double(it.host.shell(&text_arg(&a, 0)?)? as f64),
        "ACTIVATEAPP" | "SENDKEYS" => Value::Empty,
        "CREATEOBJECT" | "GETOBJECT" => {
            return Err(RunError::new(
                E_ILLEGAL_CALL,
                "OLE objects are not available",
            ))
        }
        "LISTTAG" => return Err(RunError::code(169)),
        _ => return Ok(None),
    };
    // `$` functions return Strings.
    if dollar && !matches!(v, Value::Str(_)) && matches!(key, "LEFT" | "RIGHT" | "MID" | "TRIM") {
        return Ok(Some(Value::str(to_text(&v)?)));
    }
    Ok(Some(v))
}

fn round_even_scaled(x: f64, p: f64) -> f64 {
    let y = x * p;
    // Decide halves on the decimal text, so 1.25 (stored a hair below)
    // still counts as a half.
    let r = round_even(format!("{:.10}", y).parse::<f64>().unwrap_or(y));
    r / p
}

fn rnd(it: &mut Interp<'_>, x: f64) -> f32 {
    // A 24-bit linear congruential generator, as BASICs have.
    if x < 0.0 {
        it.rng = (x.to_bits() as u32 ^ (x.to_bits() >> 32) as u32) & 0xFFFFFF;
    }
    if x != 0.0 {
        it.rng = (it.rng.wrapping_mul(0x43FD43FD).wrapping_add(0xC39EC3)) & 0xFFFFFF;
    }
    it.rng as f32 / 16777216.0
}

/// Val: the number at the start of the text (spaces ignored), 0 if none.
fn val(s: &str) -> f64 {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = t.to_ascii_lowercase();
    for (p, radix) in [("&h", 16), ("&o", 8), ("&b", 2)] {
        if let Some(d) = lower.strip_prefix(p) {
            let digits: String = d.chars().take_while(|c| c.is_digit(radix)).collect();
            return i64::from_str_radix(&digits, radix).map_or(0.0, |n| n as f64);
        }
    }
    let b = t.as_bytes();
    let mut end = 0;
    let mut seen_dot = false;
    let mut seen_e = false;
    let mut k = 0;
    if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
        k += 1;
    }
    while k < b.len() {
        let c = b[k];
        if c.is_ascii_digit() {
            k += 1;
            end = k;
        } else if c == b'.' && !seen_dot && !seen_e {
            seen_dot = true;
            k += 1;
        } else if (c == b'e' || c == b'E' || c == b'd' || c == b'D') && !seen_e && end > 0 {
            seen_e = true;
            k += 1;
            if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
                k += 1;
            }
        } else {
            break;
        }
    }
    t[..end].replace(['d', 'D'], "E").parse().unwrap_or(0.0)
}

fn proper(s: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = !c.is_alphanumeric();
    }
    out
}

/// Windows-1252's characters 0x80-0x9F.
const CP1252: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

fn cp1252(b: u8) -> char {
    char::from_u32(CP1252[(b - 0x80) as usize] as u32).unwrap_or('?')
}

fn to_cp1252(c: char) -> Option<u8> {
    let u = c as u32;
    if u < 0x80 || (0xA0..0x100).contains(&u) {
        return Some(u as u8);
    }
    CP1252
        .iter()
        .position(|&x| x as u32 == u)
        .map(|k| 0x80 + k as u8)
}

/// The constants of lsconst.lss.
pub fn constant(key: &str) -> Option<Value> {
    let n: i32 = match key {
        "V_EMPTY" => 0,
        "V_NULL" => 1,
        "V_INTEGER" => 2,
        "V_LONG" => 3,
        "V_SINGLE" => 4,
        "V_DOUBLE" => 5,
        "V_CURRENCY" => 6,
        "V_DATE" => 7,
        "V_STRING" => 8,
        "V_DISPATCH" => 9,
        "V_ERROR" => 10,
        "V_BOOLEAN" => 11,
        "V_VARIANT" => 12,
        "V_IUNKNOWN" => 13,
        "V_UNISTR" => 14,
        "V_CLIENTHDL" => 32,
        "V_TYPEINST" => 33,
        "V_LSOBJ" => 34,
        "V_PRODOBJ" => 35,
        "V_BYREF" => 0x4000,
        "V_ARRAY" => 0x2000,
        "V_LIST" => 0x0800,
        "V_DYNAMIC" => 0x0200,
        "MB_OK" => 0,
        "MB_OKCANCEL" => 1,
        "MB_ABORTRETRYIGNORE" => 2,
        "MB_YESNOCANCEL" => 3,
        "MB_YESNO" => 4,
        "MB_RETRYCANCEL" => 5,
        "MB_ICONSTOP" => 16,
        "MB_ICONQUESTION" => 32,
        "MB_ICONEXCLAMATION" => 48,
        "MB_ICONINFORMATION" => 64,
        "MB_APPLMODAL" => 0,
        "MB_DEFBUTTON1" => 0,
        "MB_DEFBUTTON2" => 256,
        "MB_DEFBUTTON3" => 512,
        "MB_SYSTEMMODAL" => 4096,
        "IDOK" => 1,
        "IDCANCEL" => 2,
        "IDABORT" => 3,
        "IDRETRY" => 4,
        "IDIGNORE" => 5,
        "IDYES" => 6,
        "IDNO" => 7,
        "ATTR_NORMAL" => 0,
        "ATTR_READONLY" => 1,
        "ATTR_HIDDEN" => 2,
        "ATTR_SYSTEM" => 4,
        "ATTR_VOLUME" => 8,
        "ATTR_DIRECTORY" => 16,
        "ATTR_ARCHIVE" => 32,
        "ATTR_MODE" => 1,
        "ATTR_HANDLE" => 2,
        "ATTR_INPUT" => 1,
        "ATTR_OUTPUT" => 2,
        "ATTR_RANDOM" => 4,
        "ATTR_APPEND" => 8,
        "ATTR_BINARY" => 32,
        "SHELL_NORMAL_FOCUS" => 1,
        "SHELL_MIN_FOCUS" => 2,
        "SHELL_MAX_FOCUS" => 3,
        "SHELL_NORMAL_NO_FOCUS" => 4,
        "SHELL_MIN_NO_FOCUS" => 6,
        "IME_NOT_INSTALLED" => 0,
        "SC_UPPERCASE" => 1,
        "SC_LOWERCASE" => 2,
        "SC_PROPERCASE" => 3,
        "SC_WIDE" => 4,
        "SC_NARROW" => 8,
        "SC_KATAKANA" => 16,
        "SC_HIRAGANA" => 32,
        _ => return None,
    };
    Some(Value::Int(n as i16))
}
