//! Text, number-base and reference @functions added after Release 2.

use super::Call;
use crate::Value;
use lotus_file::address::letters;
use lotus_file::Address;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        // @SETSTRING(text;length;[alignment]): pad to length; 0 left,
        // 1 centred (an odd space goes left), 2 right.
        "SETSTRING" => {
            let (t, len) = (tri!(c.text(0)), tri!(c.int(1)));
            let align = tri!(c.num_or(2, 0.0)) as i64;
            if !(1..=512).contains(&len) {
                return Value::Err;
            }
            let have = t.chars().count();
            let extra = (len as usize).saturating_sub(have);
            let (left, right) = match align {
                0 => (0, extra),
                1 => (extra - extra / 2, extra / 2),
                2 => (extra, 0),
                _ => return Value::Err,
            };
            Value::Text(format!("{}{t}{}", " ".repeat(left), " ".repeat(right)))
        }
        // @REFCONVERT: 1..256 -> A..IV and back.
        "REFCONVERT" => match c.value(0) {
            Value::Number(n) if (1.0..=256.0).contains(&n.trunc()) => {
                Value::Text(letters((n.trunc() - 1.0) as u8))
            }
            Value::Text(t) => match format!("{t}1").parse::<Address>() {
                Ok(a) if !t.contains(':') => Value::Number(a.col as f64 + 1.0),
                _ => Value::Err,
            },
            e if e.is_error() => e,
            _ => Value::Err,
        },
        // @COORD(sheet;column;row;absolute): the address as text; absolute
        // 1-8 picks which parts get a $ (help table, 1 = $A:$A$1, 8 = A:A1).
        "COORD" => {
            let (s, col, row, abs) = (
                tri!(c.int(0)),
                tri!(c.int(1)),
                tri!(c.int(2)),
                tri!(c.int(3)),
            );
            if !(1..=256).contains(&s)
                || !(1..=256).contains(&col)
                || !(1..=65536).contains(&row)
                || !(1..=8).contains(&abs)
            {
                return Value::Err;
            }
            let k = abs - 1;
            let d = |bit: i64| if k & bit == 0 { "$" } else { "" };
            Value::Text(format!(
                "{}{}:{}{}{}{}",
                d(4),
                letters((s - 1) as u8),
                d(1),
                letters((col - 1) as u8),
                d(2),
                row
            ))
        }
        "RANGENAME" => {
            let at = tri!(c.range(0)).start;
            let inside = |n: &lotus_file::NamedRange| {
                (n.start.sheet..=n.end.sheet).contains(&at.sheet)
                    && (n.start.col..=n.end.col).contains(&at.col)
                    && (n.start.row..=n.end.row).contains(&at.row)
            };
            match c.eng.wb.names.iter().find(|n| inside(n)) {
                Some(n) => Value::Text(n.name.clone()),
                None => Value::Err,
            }
        }
        // @ISRANGE: 1 for a range address or a defined name typed as a
        // reference; text and formulas are 0 (help examples).
        "ISRANGE" => Value::bool(match c.args.first() {
            Some(lotus_file::formula::Expr::Cell(_) | lotus_file::formula::Expr::Range(..)) => true,
            Some(lotus_file::formula::Expr::Name { name, .. }) => c.eng.wb.name(name).is_some(),
            _ => false,
        }),
        // Number bases. Two's complement in 10 binary, 10 hex or 10 octal
        // digits (the Excel-compatible functions) or 8 hex (@HEX, @DECIMAL).
        "BIN2DEC" | "OCT2DEC" | "HEX2DEC" => {
            let base = base_of(&name[..3]);
            match from_base(&tri!(digits_arg(c, 0)), base, 10) {
                Some(n) => Value::Number(n as f64),
                None => Value::Err,
            }
        }
        "DECIMAL" => match from_base(&tri!(c.text(0)), 16, 8) {
            Some(n) => Value::Number(n as f64),
            None => Value::Err,
        },
        "HEX" => {
            let n = tri!(c.num(0)).trunc() as i64;
            if !(-(1i64 << 31)..(1i64 << 31)).contains(&n) {
                return Value::Err;
            }
            Value::Text(format!("{:X}", n as i32 as u32))
        }
        "DEC2BIN" | "DEC2OCT" | "DEC2HEX" => {
            let n = tri!(number_arg(c, 0));
            to_base_value(c, n, base_of(&name[4..]), 1)
        }
        "BIN2OCT" | "BIN2HEX" | "OCT2BIN" | "OCT2HEX" | "HEX2BIN" | "HEX2OCT" => {
            let from = base_of(&name[..3]);
            let to = base_of(&name[4..]);
            let Some(n) = from_base(&tri!(digits_arg(c, 0)), from, 10) else {
                return Value::Err;
            };
            to_base_value(c, n, to, 1)
        }
        "RADIX" => radix(c),
        // @DEC2FRAC(1.3125;16) = 1.05: the numerator written as decimals,
        // as many digits as the base has. @FRAC2DEC is the inverse.
        "DEC2FRAC" | "FRAC2DEC" => {
            let (x, base) = (tri!(c.num(0)), tri!(c.num(1)).trunc());
            if x < 0.0 || base < 1.0 {
                return Value::Err;
            }
            let width = 10f64.powi(format!("{}", base as i64).len() as i32);
            let whole = x.trunc();
            if name == "DEC2FRAC" {
                let num = ((x - whole) * base).round();
                Value::number(whole + num / width)
            } else {
                let num = ((x - whole) * width).round();
                Value::number(whole + num / base)
            }
        }
        // Byte functions: LMBCS bytes. In the English version every
        // character up to U+00FF is one byte; others (double-byte
        // characters) are two.
        "LENGTHB" => Value::Number(tri!(c.text(0)).chars().map(byte_len).sum::<usize>() as f64),
        "LEFTB" | "RIGHTB" => {
            let (t, n) = (tri!(c.text(0)), tri!(c.int(1)));
            if n < 0 {
                return Value::Err;
            }
            let chars: Vec<char> = t.chars().collect();
            let total: usize = chars.iter().map(|&ch| byte_len(ch)).sum();
            let n = n as usize;
            if name == "LEFTB" {
                Value::Text(take_bytes(&chars, 0, n))
            } else {
                Value::Text(take_bytes(&chars, total.saturating_sub(n), n))
            }
        }
        "MIDB" => {
            let (t, start, n) = (tri!(c.text(0)), tri!(c.int(1)), tri!(c.int(2)));
            if start < 0 || n < 0 {
                return Value::Err;
            }
            let chars: Vec<char> = t.chars().collect();
            Value::Text(take_bytes(&chars, start as usize, n as usize))
        }
        "FINDB" => {
            let (needle, hay, start) = (tri!(c.text(0)), tri!(c.text(1)), tri!(c.int(2)));
            let chars: Vec<char> = hay.chars().collect();
            let offsets: Vec<usize> = chars
                .iter()
                .scan(0, |acc, &ch| {
                    let at = *acc;
                    *acc += byte_len(ch);
                    Some(at)
                })
                .collect();
            let total: usize = chars.iter().map(|&ch| byte_len(ch)).sum();
            if start < 0 || start as usize > total {
                return Value::Err;
            }
            let n: Vec<char> = needle.chars().collect();
            for (i, &off) in offsets.iter().enumerate() {
                if off >= start as usize && chars[i..].starts_with(&n) {
                    return Value::Number(off as f64);
                }
            }
            Value::Err
        }
        "REPLACEB" => {
            let (t, start, n, new) = (
                tri!(c.text(0)),
                tri!(c.int(1)),
                tri!(c.int(2)),
                tri!(c.text(3)),
            );
            if start < 0 || n < 0 {
                return Value::Err;
            }
            let chars: Vec<char> = t.chars().collect();
            let total: usize = chars.iter().map(|&ch| byte_len(ch)).sum();
            let (s, n) = (start as usize, n as usize);
            let head = take_bytes(&chars, 0, s);
            let tail = take_bytes(&chars, s + n, total.saturating_sub(s + n));
            Value::Text(format!("{head}{new}{tail}"))
        }
        _ => super::NOT_MINE,
    }
}

fn byte_len(ch: char) -> usize {
    if (ch as u32) <= 0xFF {
        1
    } else {
        2
    }
}

/// `n` bytes starting at byte `start`. A double-byte character cut in half
/// becomes a space (help, @LEFTB).
fn take_bytes(chars: &[char], start: usize, n: usize) -> String {
    let mut out = String::new();
    let mut pos = 0;
    for &ch in chars {
        let w = byte_len(ch);
        let end = pos + w;
        if pos >= start && end <= start + n {
            out.push(ch);
        } else if pos < start + n && end > start && w == 2 {
            out.push(' ');
        }
        pos = end;
    }
    out
}

fn base_of(prefix: &str) -> u32 {
    match prefix {
        "BIN" => 2,
        "OCT" => 8,
        _ => 16,
    }
}

/// A number given as a value or as text, e.g. @BIN2DEC(1010) or ("1010").
fn digits_arg(c: &Call, i: usize) -> Result<String, Value> {
    match c.value(i) {
        Value::Text(t) => Ok(t.trim().to_string()),
        Value::Number(n) => Ok(format!("{}", n.trunc() as i64)),
        other => Err(if other.is_error() { other } else { Value::Err }),
    }
}

fn number_arg(c: &Call, i: usize) -> Result<i64, Value> {
    match c.value(i) {
        Value::Number(n) => Ok(n.trunc() as i64),
        Value::Text(t) => t
            .trim()
            .parse::<f64>()
            .map(|n| n.trunc() as i64)
            .map_err(|_| Value::Err),
        other => Err(if other.is_error() { other } else { Value::Err }),
    }
}

/// Parse `digits` in `base`; `width` digits wide means two's complement
/// (a leading digit in the top half is negative).
fn from_base(digits: &str, base: u32, width: usize) -> Option<i64> {
    if digits.is_empty() || digits.len() > width {
        return None;
    }
    let v = i64::from_str_radix(digits, base).ok()?;
    let full = (base as i64).pow(width as u32);
    if digits.len() == width && v >= full / 2 {
        Some(v - full)
    } else {
        Some(v)
    }
}

/// `n` in `base` with the [places] argument at index `places_arg`; the
/// two's-complement width is 10 digits.
fn to_base_value(c: &Call, n: i64, base: u32, places_arg: usize) -> Value {
    let full = (base as i64).pow(10);
    if n < -full / 2 || n >= full / 2 {
        return Value::Err;
    }
    let v = if n < 0 { n + full } else { n };
    let s = match base {
        2 => format!("{v:b}"),
        8 => format!("{v:o}"),
        _ => format!("{v:X}"),
    };
    if c.n() > places_arg && n >= 0 {
        let places = tri!(c.int(places_arg));
        if places < s.len() as i64 || places > 10 {
            return Value::Err;
        }
        return Value::Text(format!("{s:0>w$}", w = places as usize));
    }
    Value::Text(s)
}

/// @RADIX(value;from;to;[max-length];[fraction]). Bases 2-16 use the
/// digits 0-9 A-F; bases 17-100 write each digit as a space and two
/// decimal digits.
///
/// As 1-2-3 9.8 does it (checked under Wine): bases 2, 8 and 16 carry the
/// sign in the leftmost digit, as the help's notes say, so "FF" in base
/// 16 is -1, a positive result always starts with 0 ("0FF", "00") and a
/// negative one is the radix complement one digit wider than the number
/// (-1 is "11" in base 2, -8 is "770" in base 8). Other bases use a minus
/// sign (" -" before spaced digits). A result in base 10 is a number.
fn radix(c: &Call) -> Value {
    let (from, to) = (tri!(c.num(1)).trunc() as u32, tri!(c.num(2)).trunc() as u32);
    let max_len = tri!(c.num_or(3, 0.0)) as usize;
    let fraction = tri!(c.num_or(4, 0.0)) != 0.0;
    if !(2..=100).contains(&from) || !(2..=100).contains(&to) {
        return Value::Err;
    }
    let text = match c.value(0) {
        Value::Text(t) => t,
        Value::Number(n) => format!("{n}"),
        e => return e,
    };
    let Some(x) = parse_radix(text.trim(), from) else {
        return Value::Err;
    };
    let x = if fraction { x } else { x.trunc() };
    if to == 10 {
        return Value::number(x);
    }
    let out = write_radix(x, to, fraction);
    if max_len > 0 && out.chars().count() > max_len {
        return Value::Err;
    }
    Value::Text(out)
}

/// Bases whose leftmost digit carries the sign.
fn signed_base(base: u32) -> bool {
    matches!(base, 2 | 8 | 16)
}

fn parse_radix(t: &str, base: u32) -> Option<f64> {
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim_start()),
        None => (false, t),
    };
    let digits: Vec<u32> = if base <= 16 {
        let (int, frac) = t.split_once('.').unwrap_or((t, ""));
        let mut v = 0.0;
        for ch in int.chars() {
            v = v * base as f64 + ch.to_digit(base)? as f64;
        }
        let mut scale = 1.0 / base as f64;
        for ch in frac.chars() {
            v += ch.to_digit(base)? as f64 * scale;
            scale /= base as f64;
        }
        // A leading digit of half the base or more makes it negative.
        let lead = int.chars().next().and_then(|ch| ch.to_digit(base));
        if signed_base(base) && !neg && lead.is_some_and(|d| d >= base / 2) {
            v -= (base as f64).powi(int.chars().count() as i32);
        }
        return Some(if neg { -v } else { v });
    } else {
        t.split_whitespace()
            .map(|d| d.parse().ok().filter(|&d| d < base))
            .collect::<Option<_>>()?
    };
    let v = digits
        .iter()
        .fold(0.0, |acc, &d| acc * base as f64 + d as f64);
    Some(if neg { -v } else { v })
}

fn write_radix(x: f64, base: u32, fraction: bool) -> String {
    let neg = x < 0.0;
    if signed_base(base) {
        let width = digits_of(x.abs().trunc() as u128, base).len() as i32;
        let v = if neg {
            (base as f64).powi(width + 1) + x
        } else {
            x
        };
        let s = unsigned_radix(v, base, fraction);
        return if neg { s } else { format!("0{s}") };
    }
    let s = unsigned_radix(x.abs(), base, fraction);
    match (neg, base > 16) {
        (false, _) => s,
        (true, true) => format!(" -{s}"),
        (true, false) => format!("-{s}"),
    }
}

/// The digits of `n` in `base`, most significant first (at least one).
fn digits_of(mut n: u128, base: u32) -> Vec<u32> {
    let mut ds = Vec::new();
    loop {
        ds.push((n % base as u128) as u32);
        n /= base as u128;
        if n == 0 {
            break;
        }
    }
    ds.reverse();
    ds
}

fn unsigned_radix(x: f64, base: u32, fraction: bool) -> String {
    let digit = |d: u32| {
        if base <= 16 {
            char::from_digit(d, base)
                .unwrap()
                .to_ascii_uppercase()
                .to_string()
        } else {
            format!(" {d:02}")
        }
    };
    let mut s: String = digits_of(x.trunc() as u128, base)
        .into_iter()
        .map(digit)
        .collect();
    if fraction && x.fract() > 0.0 {
        s.push('.');
        let mut f = x.fract();
        for _ in 0..15 {
            f *= base as f64;
            s.push_str(&digit(f.trunc() as u32));
            f = f.fract();
            if f == 0.0 {
                break;
            }
        }
    }
    s
}
