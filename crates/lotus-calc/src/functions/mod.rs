//! 1-2-3 @functions.
//!
//! Behaviour follows the 1-2-3 Release 9 @function reference. Points where
//! 1-2-3 differs from other spreadsheets:
//! - Offsets are 0-based: @CHOOSE, @INDEX, @MID, @FIND, @REPLACE, lookups.
//! - @COUNT and @AVG include labels (as 0); the @PURE functions skip them.
//! - @INT and @TRUNC truncate toward zero; @ROUND rounds halves away from 0.
//! - @YEAR gives years since 1900 (2000 -> 100).

use crate::date;
use crate::eval::{compare, Arg, Engine, Range};
use crate::Value;
use lotus_file::formula::Expr;
use lotus_file::Address;

/// Shorthand for an early return of an error value.
macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return e,
        }
    };
}

/// What a submodule's `eval` returns for a name it does not handle.
const NOT_MINE: Value = Value::Unsupported(String::new());

fn mine(v: Value) -> Option<Value> {
    match v {
        Value::Unsupported(s) if s.is_empty() => None,
        v => Some(v),
    }
}

// Declared after `tri!` so the submodules can use it.
mod bonds;
mod convert;
mod database;
mod dates;
mod distrib;
mod finance;
mod info;
mod math;
mod nr;
mod session;
mod spelled;
mod stats;
mod text;
mod versions;

pub(crate) use dates::time_value;

pub(crate) struct Call<'e, 'a> {
    pub(crate) eng: &'e Engine<'a>,
    pub(crate) args: &'e [Expr],
    pub(crate) home: Address,
}

impl Call<'_, '_> {
    pub(crate) fn n(&self) -> usize {
        self.args.len()
    }
    pub(crate) fn value(&self, i: usize) -> Value {
        match self.args.get(i) {
            Some(e) => self.eng.eval(e, self.home),
            None => Value::Err,
        }
    }
    pub(crate) fn arg(&self, i: usize) -> Arg {
        match self.args.get(i) {
            Some(e) => self.eng.arg(e, self.home),
            None => Arg::Value(Value::Err),
        }
    }
    pub(crate) fn num(&self, i: usize) -> Result<f64, Value> {
        self.value(i).as_number()
    }
    pub(crate) fn num_or(&self, i: usize, default: f64) -> Result<f64, Value> {
        if i < self.n() {
            self.num(i)
        } else {
            Ok(default)
        }
    }
    pub(crate) fn int(&self, i: usize) -> Result<i64, Value> {
        Ok(self.num(i)?.trunc() as i64)
    }
    pub(crate) fn text(&self, i: usize) -> Result<String, Value> {
        self.value(i).as_text()
    }
    pub(crate) fn range(&self, i: usize) -> Result<Range, Value> {
        match self.arg(i) {
            Arg::Ref(r) => Ok(r),
            Arg::Value(v) if v.is_error() => Err(v),
            Arg::Value(_) => Err(Value::Err),
        }
    }

    /// All values the arguments stand for, cell by cell for references.
    /// `labels`: whether label cells take part (as 0) or are skipped.
    pub(crate) fn values(&self, labels: bool) -> Result<Vec<f64>, Value> {
        let mut out = Vec::new();
        for i in 0..self.n() {
            match self.arg(i) {
                Arg::Value(v) => out.push(v.as_number()?),
                Arg::Ref(r) => {
                    for (_, v) in self.eng.cells_in(r) {
                        match v {
                            Value::Number(n) => out.push(n),
                            Value::Text(_) if labels => out.push(0.0),
                            Value::Text(_) | Value::Blank => {}
                            other => return Err(other),
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

impl Call<'_, '_> {
    /// Arguments from `from` on as a list of numbers, in 1-2-3's range
    /// order (sheet by sheet, column by column, top to bottom). Blank
    /// cells are skipped; labels count as 0 when `labels`, else are skipped.
    pub(crate) fn list_from(&self, from: usize, labels: bool) -> Result<Vec<f64>, Value> {
        let mut out = Vec::new();
        for i in from..self.n() {
            match self.arg(i) {
                Arg::Value(v) => out.push(v.as_number()?),
                Arg::Ref(r) => {
                    for v in self.eng.cells_in_column_order(r) {
                        match v {
                            Value::Number(n) => out.push(n),
                            Value::Text(_) if labels => out.push(0.0),
                            Value::Text(_) | Value::Blank => {}
                            other => return Err(other),
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// The numbers in argument `i` only (see [`Call::list_from`]).
    pub(crate) fn range_numbers(&self, i: usize, labels: bool) -> Result<Vec<f64>, Value> {
        let mut c = self.list_from(i, labels)?;
        let rest = self.list_from(i + 1, labels)?.len();
        c.truncate(c.len() - rest);
        Ok(c)
    }

    /// Every position of range argument `i`, blanks included, in 1-2-3's
    /// range order.
    pub(crate) fn grid(&self, i: usize) -> Result<Vec<Value>, Value> {
        let r = self.range(i)?;
        Ok(column_order(r).map(|at| self.eng.value(at)).collect())
    }

    /// Pairs of numbers from two ranges of the same size, position by
    /// position; positions where either is not a number are skipped.
    pub(crate) fn pairs(&self, i: usize, j: usize) -> Result<Vec<(f64, f64)>, Value> {
        let (a, b) = (self.grid(i)?, self.grid(j)?);
        if a.len() != b.len() {
            return Err(Value::Err);
        }
        let mut out = Vec::new();
        for (x, y) in a.into_iter().zip(b) {
            if x.is_error() {
                return Err(x);
            }
            if y.is_error() {
                return Err(y);
            }
            if let (Value::Number(x), Value::Number(y)) = (x, y) {
                out.push((x, y));
            }
        }
        Ok(out)
    }
}

/// Every address of a range in 1-2-3's order for pairing ranges ("top to
/// bottom, left to right, first sheet through last").
pub(crate) fn column_order(r: Range) -> impl Iterator<Item = Address> {
    (r.start.sheet..=r.end.sheet).flat_map(move |s| {
        (r.start.col..=r.end.col).flat_map(move |col| {
            (r.start.row..=r.end.row).map(move |row| Address::new(s, col, row))
        })
    })
}

pub(crate) fn call(eng: &Engine, name: &str, args: &[Expr], home: Address) -> Value {
    let c = Call { eng, args, home };
    // 1-2-3 will not take a formula with the wrong number of arguments;
    // one built some other way gives ERR rather than being calculated.
    // @NPV, @MIRR and @YEAR take one more argument as NPV2, MIRR2, YEAR2.
    let takes = |n: &str| {
        lotus_file::functions::by_name(n).map(|f| match f.arity() {
            lotus_file::functions::Arity::Fixed(n) => args.len() == n as usize,
            lotus_file::functions::Arity::Variable { min } => args.len() >= min as usize,
        })
    };
    if takes(name) == Some(false) && takes(&format!("{name}2")) != Some(true) {
        return Value::Err;
    }
    let mut upper = name.to_ascii_uppercase();
    // NPV2, MIRR2 and YEAR2 are the forms of @NPV, @MIRR and @YEAR with
    // the extra optional argument; 1-2-3 shows them under the plain name.
    if let Some(base) = ["NPV2", "MIRR2", "YEAR2"].iter().find(|n| **n == upper) {
        upper = base[..base.len() - 1].to_string();
    }
    match upper.as_str() {
        // ---- constants and errors
        "PI" => Value::Number(std::f64::consts::PI),
        "TRUE" => Value::Number(1.0),
        "FALSE" => Value::Number(0.0),
        "ERR" => Value::Err,
        "NA" => Value::Na,

        // ---- math
        "ABS" => num1(&c, f64::abs),
        "INT" => num1(&c, f64::trunc),
        "SQRT" => num1(&c, f64::sqrt),
        "LOG" => num1(&c, f64::log10),
        "LN" => num1(&c, f64::ln),
        "EXP" => num1(&c, f64::exp),
        "SIN" => num1(&c, f64::sin),
        "COS" => num1(&c, f64::cos),
        "TAN" => num1(&c, f64::tan),
        "ASIN" => num1(&c, f64::asin),
        "ACOS" => num1(&c, f64::acos),
        "ATAN" => num1(&c, f64::atan),
        "SINH" => num1(&c, f64::sinh),
        "COSH" => num1(&c, f64::cosh),
        "TANH" => num1(&c, f64::tanh),
        "ASINH" => num1(&c, f64::asinh),
        "ACOSH" => num1(&c, f64::acosh),
        "ATANH" => num1(&c, f64::atanh),
        "SEC" => num1(&c, |x| 1.0 / x.cos()),
        "CSC" => num1(&c, |x| 1.0 / x.sin()),
        "COT" => num1(&c, |x| 1.0 / x.tan()),
        "DEGTORAD" => num1(&c, f64::to_radians),
        "RADTODEG" => num1(&c, f64::to_degrees),
        "SQRTPI" => num1(&c, |x| (x * std::f64::consts::PI).sqrt()),
        "SIGN" => num1(&c, |x| {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        }),
        "EVEN" => num1(&c, |x| away(x / 2.0) * 2.0),
        "ODD" => num1(&c, |x| {
            let r = away(x);
            if r % 2.0 == 0.0 {
                r + x.signum().max(if x == 0.0 { 1.0 } else { -1.0 })
            } else {
                r
            }
        }),
        // Exact to 32!, then 1-2-3's approximation, cut to a whole number.
        "FACT" => num1(&c, |x| nr::fact(x).map_or(f64::NAN, f64::trunc)),
        // @ATAN2(x, y): angle of the point (x, y).
        "ATAN2" => {
            let (x, y) = (tri!(c.num(0)), tri!(c.num(1)));
            if x == 0.0 && y == 0.0 {
                Value::Err
            } else {
                Value::number(y.atan2(x))
            }
        }
        "MOD" => {
            let (x, y) = (tri!(c.num(0)), tri!(c.num(1)));
            if y == 0.0 {
                Value::Err
            } else {
                Value::number(x % y)
            }
        }
        "QUOTIENT" => {
            let (x, y) = (tri!(c.num(0)), tri!(c.num(1)));
            if y == 0.0 {
                Value::Err
            } else {
                Value::number((x / y).trunc())
            }
        }
        "ROUND" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.int(1)));
            Value::number(round_with(x, n, away))
        }
        "ROUNDUP" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.num_or(1, 0.0)) as i64);
            Value::number(round_with(
                x,
                n,
                |v| if v < 0.0 { v.floor() } else { v.ceil() },
            ))
        }
        "ROUNDDOWN" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.num_or(1, 0.0)) as i64);
            Value::number(round_with(x, n, f64::trunc))
        }
        "TRUNC" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.num_or(1, 0.0)) as i64);
            Value::number(round_with(x, n, f64::trunc))
        }

        // ---- aggregates
        "SUM" => agg(&c, true, |v| v.iter().sum()),
        "PRODUCT" => agg(&c, false, |v| v.iter().product()),
        "SUMSQ" => agg(&c, true, |v| v.iter().map(|x| x * x).sum()),
        "COUNT" => count(&c, true),
        "PURECOUNT" => count(&c, false),
        "AVG" => agg_nonempty(&c, true, mean),
        "PUREAVG" => agg_nonempty(&c, false, mean),
        "MIN" => agg_nonempty(&c, true, |v| {
            v.iter().copied().fold(f64::INFINITY, f64::min)
        }),
        "PUREMIN" => agg_nonempty(&c, false, |v| {
            v.iter().copied().fold(f64::INFINITY, f64::min)
        }),
        "MAX" => agg_nonempty(&c, true, |v| {
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        }),
        "PUREMAX" => agg_nonempty(&c, false, |v| {
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        }),
        "VAR" => agg_nonempty(&c, true, |v| variance(v, false)),
        "PUREVAR" => agg_nonempty(&c, false, |v| variance(v, false)),
        "VARS" => agg_nonempty(&c, true, |v| variance(v, true)),
        "PUREVARS" => agg_nonempty(&c, false, |v| variance(v, true)),
        "STD" => agg_nonempty(&c, true, |v| variance(v, false).sqrt()),
        "PURESTD" => agg_nonempty(&c, false, |v| variance(v, false).sqrt()),
        "STDS" => agg_nonempty(&c, true, |v| variance(v, true).sqrt()),
        "PURESTDS" => agg_nonempty(&c, false, |v| variance(v, true).sqrt()),
        "MEDIAN" | "PUREMEDIAN" => agg_nonempty(&c, upper == "MEDIAN", median),
        "GEOMEAN" => agg_nonempty(&c, false, |v| {
            (v.iter().map(|x| x.ln()).sum::<f64>() / v.len() as f64).exp()
        }),
        "HARMEAN" => agg_nonempty(&c, false, |v| {
            v.len() as f64 / v.iter().map(|x| 1.0 / x).sum::<f64>()
        }),
        "AVEDEV" => agg_nonempty(&c, false, |v| {
            let m = mean(v);
            v.iter().map(|x| (x - m).abs()).sum::<f64>() / v.len() as f64
        }),
        "DEVSQ" => agg_nonempty(&c, false, |v| {
            let m = mean(v);
            v.iter().map(|x| (x - m).powi(2)).sum()
        }),
        "SUMPRODUCT" => sumproduct(&c),

        // ---- logic and information
        "IF" => {
            let cond = tri!(c.num(0));
            c.value(if cond != 0.0 { 1 } else { 2 })
        }
        "CHOOSE" => {
            let i = tri!(c.int(0));
            if i < 0 || i as usize + 1 >= c.n() {
                Value::Err
            } else {
                c.value(i as usize + 1)
            }
        }
        "ISERR" => Value::bool(matches!(c.value(0), Value::Err)),
        "ISNA" => Value::bool(matches!(c.value(0), Value::Na)),
        "ISNUMBER" => Value::bool(matches!(c.value(0), Value::Number(_) | Value::Blank)),
        "ISSTRING" => Value::bool(matches!(c.value(0), Value::Text(_))),
        "ISEMPTY" => match c.arg(0) {
            Arg::Ref(r) => Value::bool(matches!(c.eng.value(r.start), Value::Blank)),
            Arg::Value(_) => Value::Number(0.0),
        },
        "COLS" => range_size(&c, Range::cols),
        "ROWS" => range_size(&c, Range::rows),
        "SHEETS" => range_size(&c, Range::sheets),

        // ---- text
        "LENGTH" => Value::Number(tri!(c.text(0)).chars().count() as f64),
        "UPPER" => Value::Text(tri!(c.text(0)).to_uppercase()),
        "LOWER" => Value::Text(tri!(c.text(0)).to_lowercase()),
        "PROPER" => Value::Text(proper(&tri!(c.text(0)))),
        "TRIM" => Value::Text(
            tri!(c.text(0))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        ),
        "CLEAN" => Value::Text(
            tri!(c.text(0))
                .chars()
                .filter(|ch| !ch.is_control())
                .collect(),
        ),
        "LEFT" => {
            let (s, n) = (tri!(c.text(0)), tri!(c.int(1)));
            if n < 0 {
                Value::Err
            } else {
                Value::Text(s.chars().take(n as usize).collect())
            }
        }
        "RIGHT" => {
            let (s, n) = (tri!(c.text(0)), tri!(c.int(1)));
            if n < 0 {
                Value::Err
            } else {
                let len = s.chars().count();
                Value::Text(s.chars().skip(len.saturating_sub(n as usize)).collect())
            }
        }
        "MID" => {
            let (s, start, n) = (tri!(c.text(0)), tri!(c.int(1)), tri!(c.int(2)));
            if start < 0 || n < 0 {
                Value::Err
            } else {
                Value::Text(s.chars().skip(start as usize).take(n as usize).collect())
            }
        }
        "FIND" => {
            let (needle, hay, start) = (tri!(c.text(0)), tri!(c.text(1)), tri!(c.int(2)));
            let chars: Vec<char> = hay.chars().collect();
            if start < 0 || start as usize > chars.len() {
                return Value::Err;
            }
            let rest: String = chars[start as usize..].iter().collect();
            match rest.find(&needle) {
                Some(byte) => Value::Number((start as usize + rest[..byte].chars().count()) as f64),
                None => Value::Err,
            }
        }
        "REPLACE" => {
            let (s, start, n, new) = (
                tri!(c.text(0)),
                tri!(c.int(1)),
                tri!(c.int(2)),
                tri!(c.text(3)),
            );
            if start < 0 || n < 0 {
                return Value::Err;
            }
            let chars: Vec<char> = s.chars().collect();
            let a = (start as usize).min(chars.len());
            let b = (a + n as usize).min(chars.len());
            let mut out: String = chars[..a].iter().collect();
            out.push_str(&new);
            out.extend(&chars[b..]);
            Value::Text(out)
        }
        "REPEAT" => {
            let (s, n) = (tri!(c.text(0)), tri!(c.int(1)));
            if n < 0 {
                Value::Err
            } else {
                Value::Text(s.repeat(n as usize))
            }
        }
        "EXACT" => Value::bool(tri!(c.text(0)) == tri!(c.text(1))),
        "STRING" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.int(1)));
            match string_of(x, n) {
                Some(t) => Value::Text(crate::intl::current().number_to_local(&t)),
                None => Value::Err,
            }
        }
        // The system's separators; thousands separators too (`1.234,5`
        // with a decimal comma).
        "VALUE" => match crate::entry::plain_number(&tri!(c.text(0))) {
            Ok(n) => Value::number(n),
            Err(_) => Value::Err,
        },
        // LMBCS codes, as 1-2-3 9.8 gives them: a character stored as one
        // byte is that byte (é 130, cp850), others the group byte and the
        // rest read as one number (α 0x2D6, 日 0x1465E5).
        "CHAR" => {
            let n = tri!(c.int(0));
            let bytes: Vec<u8> = match n {
                // A lone control byte (1-2-3 keeps it as one; it would read
                // as an LMBCS group byte).
                1..=0x1F => return Value::Text(char::from(n as u8).to_string()),
                0x20..=0xFF => vec![n as u8],
                0x100..=0xFFFF => vec![(n >> 8) as u8, n as u8],
                0x1_0000..=0xFF_FFFF => vec![(n >> 16) as u8, (n >> 8) as u8, n as u8],
                _ => return Value::Err,
            };
            let text = lotus_file::text::decode_text(&bytes);
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) if ch != char::REPLACEMENT_CHARACTER && ch != '\0' => {
                    Value::Text(ch.to_string())
                }
                _ => Value::Err,
            }
        }
        "CODE" => match tri!(c.text(0)).chars().next() {
            Some(ch) if (ch as u32) < 0x20 => Value::Number(ch as u32 as f64),
            Some(ch) => Value::Number(
                lotus_file::text::encode_lmbcs(&ch.to_string())
                    .iter()
                    .fold(0u32, |n, &b| n << 8 | u32::from(b)) as f64,
            ),
            None => Value::Err,
        },
        // @S / @N: the first cell of a range as a string / a number.
        "S" => match c.arg(0) {
            Arg::Ref(r) => match c.eng.value(r.start) {
                Value::Text(t) => Value::Text(t),
                e if e.is_error() => e,
                _ => Value::Text(String::new()),
            },
            Arg::Value(_) => Value::Err,
        },
        "N" => match c.arg(0) {
            Arg::Ref(r) => match c.eng.value(r.start) {
                Value::Number(n) => Value::Number(n),
                e if e.is_error() => e,
                _ => Value::Number(0.0),
            },
            Arg::Value(_) => Value::Err,
        },

        // ---- dates and times
        "DATE" => {
            let (y, m, d) = (tri!(c.int(0)), tri!(c.int(1)), tri!(c.int(2)));
            // Release 2-5 take years since 1900 (0-199); full years also work.
            let y = if y < 1000 { y + 1900 } else { y };
            date::serial(y, m, d)
                .map(Value::Number)
                .unwrap_or(Value::Err)
        }
        "DAY" => date_part(&c, |(_, _, d)| d as f64),
        "MONTH" => date_part(&c, |(_, m, _)| m as f64),
        // @YEAR(date;[type]): years since 1900, or four digits with type 1.
        "YEAR" => {
            let four = tri!(c.num_or(1, 0.0)) == 1.0;
            date_part(
                &c,
                move |(y, _, _)| if four { y as f64 } else { (y - 1900) as f64 },
            )
        }
        "WEEKDAY" => match date::weekday(tri!(c.num(0))) {
            Some(w) => Value::Number(w as f64),
            None => Value::Err,
        },
        "TIME" => {
            let (h, m, s) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let t = (h * 3600.0 + m * 60.0 + s) / 86400.0;
            if (0.0..1.0).contains(&t) {
                Value::Number(t)
            } else {
                Value::Err
            }
        }
        "HOUR" => time_part(&c, |s| (s / 3600.0).floor()),
        "MINUTE" => time_part(&c, |s| ((s % 3600.0) / 60.0).floor()),
        "SECOND" => time_part(&c, |s| (s % 60.0).floor()),
        "D360" | "DAYS360" => {
            let (a, b) = (tri!(c.num(0)), tri!(c.num(1)));
            match (date::ymd(a), date::ymd(b)) {
                (Some((y1, m1, d1)), Some((y2, m2, d2))) => {
                    let d1 = d1.min(30);
                    let d2 = if d2 == 31 && d1 >= 30 { 30 } else { d2 };
                    Value::Number(((y2 - y1) * 360 + (m2 - m1) * 30 + (d2 - d1)) as f64)
                }
                _ => Value::Err,
            }
        }

        // @DATEINFO(date; attribute), attributes as listed in 1-2-3's help.
        "DATEINFO" => {
            let (d, attr) = (tri!(c.num(0)), tri!(c.int(1)));
            let (Some((y, m, day)), Some(wd)) = (date::ymd(d), date::weekday(d)) else {
                return Value::Err;
            };
            let jan1 = date::serial(y, 1, 1).unwrap_or(1.0) as i64;
            let doy = d.floor() as i64 - jan1 + 1;
            let year_len = if date::is_leap(y) { 366 } else { 365 };
            match attr {
                1 => Value::Text(date::DAY_NAMES[wd as usize][..3].to_string()),
                2 => Value::Text(date::DAY_NAMES[wd as usize].to_string()),
                3 => Value::Number(wd as f64),
                5 => Value::Text(date::MONTH_NAMES[m as usize - 1][..3].to_string()),
                6 => Value::Text(date::MONTH_NAMES[m as usize - 1].to_string()),
                7 => Value::Number(date::days_in_month(y, m) as f64),
                8 => Value::Number((date::days_in_month(y, m) - day) as f64),
                10 => Value::Number(((m - 1) / 3 + 1) as f64),
                11 => Value::bool(date::is_leap(y)),
                12 => Value::Number(doy as f64),
                13 => Value::Number((year_len - doy) as f64),
                // 4 (week of year) and 9 (last day of month): the help does
                // not say which week numbering or what form; not guessed.
                4 | 9 => Value::Unsupported("DATEINFO".into()),
                _ => Value::Err,
            }
        }

        // @SUBTOTAL(list) adds like @SUM; @GRANDTOTAL(list) adds only the
        // cells in list whose formulas contain @SUBTOTAL (1-2-3 help).
        "SUBTOTAL" => agg(&c, true, |v| v.iter().sum()),
        "GRANDTOTAL" => {
            let mut total = 0.0;
            for i in 0..c.n() {
                let r = tri!(c.range(i));
                for (at, v) in c.eng.cells_in(r) {
                    let is_subtotal = match c.eng.wb.get(at) {
                        Some(lotus_file::Cell::Formula { expr: Ok(e), .. }) => {
                            mentions(e, "SUBTOTAL")
                        }
                        _ => false,
                    };
                    if is_subtotal {
                        total += tri!(v.as_number());
                    }
                }
            }
            Value::number(total)
        }

        // @@(location): the contents of the cell whose address or name is
        // the text in location.
        "@" => {
            let target = match c.arg(0) {
                Arg::Ref(r) if r.is_single() => c.eng.value(r.start),
                Arg::Ref(_) => return Value::Err,
                Arg::Value(v) => v,
            };
            let Value::Text(t) = target else {
                return if target.is_error() {
                    target
                } else {
                    Value::Err
                };
            };
            match lotus_file::parse::parse(t.trim(), c.home) {
                Ok(e @ (Expr::Cell(_) | Expr::Name { .. })) => match c.eng.arg(&e, c.home) {
                    Arg::Ref(r) if r.is_single() => c.eng.value(r.start),
                    _ => Value::Err,
                },
                _ => Value::Err,
            }
        }
        // @CELLPOINTER(attribute): @CELL for the cell the pointer is on.
        "CELLPOINTER" => {
            let attr = tri!(c.text(0)).to_ascii_lowercase();
            match c.eng.pointer() {
                Some(at) => cell_info(&c, &attr, at),
                None => Value::Unsupported("CELLPOINTER".into()),
            }
        }
        "CELL" => {
            let attr = tri!(c.text(0)).to_ascii_lowercase();
            let r = tri!(c.range(1));
            cell_info(&c, &attr, r.start)
        }
        "DATEVALUE" => match c.value(0) {
            Value::Number(n) => Value::Number(n),
            Value::Text(t) => date_value(&t).map(Value::Number).unwrap_or(Value::Err),
            other if other.is_error() => other,
            _ => Value::Err,
        },

        // ---- lookup
        "VLOOKUP" => lookup(&c, true),
        "HLOOKUP" => lookup(&c, false),
        "INDEX" => {
            let r = tri!(c.range(0));
            let (col, row) = (tri!(c.int(1)), tri!(c.int(2)));
            let sheet = tri!(c.num_or(3, 0.0)) as i64;
            if col < 0
                || row < 0
                || sheet < 0
                || col as u32 >= r.cols()
                || row as u32 >= r.rows()
                || sheet as u32 >= r.sheets()
            {
                return Value::Err;
            }
            c.eng.value(Address::new(
                r.start.sheet + sheet as u8,
                r.start.col + col as u8,
                r.start.row + row as u16,
            ))
        }

        // ---- financial (1-2-3 argument order)
        "PMT" => fin3(&c, |p, i, n| {
            if i == 0.0 {
                p / n
            } else {
                p * i / (1.0 - (1.0 + i).powf(-n))
            }
        }),
        "PV" => fin3(&c, |pmt, i, n| {
            if i == 0.0 {
                pmt * n
            } else {
                pmt * (1.0 - (1.0 + i).powf(-n)) / i
            }
        }),
        "FV" => fin3(&c, |pmt, i, n| {
            if i == 0.0 {
                pmt * n
            } else {
                pmt * ((1.0 + i).powf(n) - 1.0) / i
            }
        }),
        "RATE" => fin3(&c, |fv, pv, n| (fv / pv).powf(1.0 / n) - 1.0),
        "TERM" => fin3(&c, |pmt, i, fv| (1.0 + fv * i / pmt).ln() / (1.0 + i).ln()),
        "CTERM" => fin3(&c, |i, fv, pv| (fv / pv).ln() / (1.0 + i).ln()),
        "SLN" => fin3(&c, |cost, salvage, life| (cost - salvage) / life),
        "SYD" => {
            let (cost, salvage, life, period) = (
                tri!(c.num(0)),
                tri!(c.num(1)),
                tri!(c.num(2)),
                tri!(c.num(3)),
            );
            if period < 1.0 || period > life || life <= 0.0 {
                return Value::Err;
            }
            Value::number((cost - salvage) * (life - period + 1.0) / (life * (life + 1.0) / 2.0))
        }
        "DDB" => {
            let (cost, salvage, life, period) = (
                tri!(c.num(0)),
                tri!(c.num(1)),
                tri!(c.num(2)),
                tri!(c.num(3)),
            );
            if period < 1.0 || period > life || life <= 0.0 {
                return Value::Err;
            }
            let mut book = cost;
            let mut dep = 0.0;
            for _ in 0..period as i64 {
                dep = (book * 2.0 / life).min((book - salvage).max(0.0));
                book -= dep;
            }
            Value::number(dep)
        }
        // @NPV(interest;range;[type]): every cell of the range is one
        // period, blanks included (as 0). Type 1 = flows at the start of
        // each period. A range of more than one row and column is ERR.
        "NPV" => {
            let i = tri!(c.num(0));
            let r = tri!(c.range(1));
            if r.rows() > 1 && r.cols() > 1 {
                return Value::Err;
            }
            let mut total = 0.0;
            for (k, at) in (1..).zip(positions(r)) {
                total += tri!(c.eng.value(at).as_number()) / (1.0 + i).powi(k);
            }
            if c.n() > 2 && tri!(c.num(2)) != 0.0 {
                total *= 1.0 + i;
            }
            Value::number(total)
        }
        "IRR" => irr(&c),
        "CONVERT" => convert::convert(&c),
        // Excel's SUBTOTAL as 1-2-3 translates it: the first argument picks
        // the @function the rest go to (1-2-3 help, "SUBTOTAL").
        "SUBTOTALX" => {
            const BY: [&str; 11] = [
                "PUREAVG",
                "PURECOUNT",
                "COUNT",
                "PUREMAX",
                "PUREMIN",
                "PRODUCT",
                "PURESTDS",
                "PURESTD",
                "SUM",
                "PUREVARS",
                "PUREVAR",
            ];
            let k = tri!(c.num(0)).trunc();
            match BY.get((k as usize).wrapping_sub(1)) {
                Some(f) if k >= 1.0 => call(eng, f, &args[1..], home),
                _ => Value::Err,
            }
        }

        other => math::call(&c, other)
            .or_else(|| stats::call(&c, other))
            .or_else(|| finance::call(&c, other))
            .or_else(|| distrib::call(&c, other))
            .or_else(|| database::call(&c, other))
            .or_else(|| bonds::call(&c, other))
            .or_else(|| session::call(&c, other))
            .or_else(|| spelled::call(&c, other))
            .or_else(|| info::call(&c, other))
            .or_else(|| dates::call(&c, other))
            .or_else(|| text::call(&c, other))
            .or_else(|| versions::call(&c, other))
            .unwrap_or(Value::Unsupported(upper)),
    }
}

/// @CELL attributes that depend only on cell contents and position. Style
/// attributes (bold, fontface, color...) need formatting records that are
/// not read yet.
fn cell_info(c: &Call, attr: &str, at: Address) -> Value {
    use lotus_file::address::letters;
    use lotus_file::Cell;
    let cell = c.eng.wb.get(at);
    let value = c.eng.value(at);
    let kind = |v: &Value| match v {
        Value::Blank => "b",
        Value::Number(_) => "v",
        Value::Text(_) => "l",
        Value::Err => "e",
        Value::Na => "n",
        Value::Unsupported(_) => "v",
    };
    match attr {
        "contents" => value,
        "address" => Value::Text(format!("${}${}", letters(at.col), at.row as u32 + 1)),
        "coord" => Value::Text(format!(
            "${}:${}${}",
            letters(at.sheet),
            letters(at.col),
            at.row as u32 + 1
        )),
        "col" => Value::Number(at.col as f64 + 1.0),
        "row" => Value::Number(at.row as f64 + 1.0),
        "sheet" => Value::Number(at.sheet as f64 + 1.0),
        "sheetname" => Value::Text(
            c.eng
                .wb
                .sheets
                .get(at.sheet as usize)
                .map(|s| s.display_name(at.sheet))
                .unwrap_or_else(|| letters(at.sheet)),
        ),
        "datatype" => Value::Text(kind(&value).into()),
        "type" => Value::Text(
            match cell {
                None => "b",
                Some(Cell::Label { .. }) => "l",
                _ => "v",
            }
            .into(),
        ),
        "formulatype" => Value::Text(match cell {
            None => "b".into(),
            Some(Cell::Label { .. }) => "l".into(),
            Some(Cell::Formula { .. }) => format!("f{}", kind(&value)),
            _ => "v".into(),
        }),
        "format" => Value::Text(format_code(c.eng.wb.format_at(at))),
        "width" => {
            let s = c.eng.wb.sheets.get(at.sheet as usize);
            let w = s
                .and_then(|s| s.col_widths.get(&at.col).copied().or(s.default_col_width))
                .unwrap_or(9);
            Value::Number(f64::from(w))
        }
        "protect" => Value::bool(c.eng.wb.format_at(at).is_protected()),
        "filename" => match c.eng.file_name() {
            Some(n) => Value::Text(n.to_string()),
            None => Value::Unsupported("CELL(\"filename\")".into()),
        },
        "bold" | "italic" | "underline" | "fontface" | "fontsize" | "halign" => {
            let style = c.eng.wb.style_at(at).copied().unwrap_or_default();
            match attr {
                "bold" => Value::bool(style.bold()),
                "italic" => Value::bool(style.italic()),
                "underline" => Value::bool(style.underline()),
                "fontface" => Value::Text(
                    style
                        .font
                        .and_then(|f| c.eng.wb.fonts.get(&f).cloned())
                        .unwrap_or_else(|| "Arial".into()),
                ),
                "fontsize" => Value::Number(f64::from(style.size_points().unwrap_or(10))),
                _ => {
                    use lotus_file::HAlign::*;
                    // @CELL("halign"): 0 general, 1 left, 2 center, 3 right, 4 evenly spaced.
                    Value::Number(match style.halign {
                        Left => 1.0,
                        Center => 2.0,
                        Right => 3.0,
                        Justify => 4.0,
                        General | Other(_) => 0.0,
                    })
                }
            }
        }
        "prefix" => Value::Text(match cell {
            Some(Cell::Label { prefix, .. }) => {
                prefix.as_char().map(String::from).unwrap_or_default()
            }
            _ => String::new(),
        }),
        _ => Value::Unsupported(format!("CELL(\"{attr}\")")),
    }
}

/// @CELL("format"): 1-2-3's format codes (help; cellen.dll's code list).
fn format_code(f: lotus_file::NumberFormat) -> String {
    use lotus_file::{ExtendedFormat, FormatKind::*};
    let d = f.decimals();
    if let Some(x) = f.extended_format() {
        return match x.id {
            ExtendedFormat::GENERAL => "G".into(),
            ExtendedFormat::FIXED => format!("F{d}"),
            ExtendedFormat::COMMA | 6..=10 => format!(",{d}"),
            ExtendedFormat::SCIENTIFIC => format!("S{d}"),
            ExtendedFormat::PERCENT => format!("P{d}"),
            11..=110 => format!("C{d}"),
            111 | 121..=124 | 126 | 128..=134 => "D4".into(),
            112 | 125 | 127 => "D5".into(),
            113 | 117..=120 => "D1".into(),
            114 => "D2".into(),
            115 | 116 => "D3".into(),
            137 | 138 => "D6".into(),
            139 | 140 => "D7".into(),
            136 | 143 | 144 => "D9".into(),
            135..=150 => "D8".into(),
            ExtendedFormat::LABEL => "L".into(),
            ExtendedFormat::FORMULA => "T".into(),
            _ => "G".into(),
        };
    }
    match f.kind() {
        Fixed(d) => format!("F{d}"),
        Scientific(d) => format!("S{d}"),
        Currency(d) => format!("C{d}"),
        Percent(d) => format!("P{d}"),
        Comma(d) => format!(",{d}"),
        PlusMinus => "B".into(),
        DayMonthYear => "D1".into(),
        DayMonth => "D2".into(),
        MonthYear => "D3".into(),
        LongIntlDate => "D4".into(),
        ShortIntlDate => "D5".into(),
        TimeHms => "D6".into(),
        TimeHm => "D7".into(),
        LongIntlTime => "D8".into(),
        ShortIntlTime => "D9".into(),
        Text => "T".into(),
        Hidden => "H".into(),
        Label => "L".into(),
        Automatic => "A".into(),
        General | Default | Unknown => "G".into(),
    }
}

/// @DATEVALUE text in one of the forms 1-2-3 accepts in General cells:
/// 31-Dec-96, Dec-96, 31-Dec, 12/31/96, 12/31; numeric dates are read in
/// the system's order, with `/` or its separator (crate::intl: 14.01.99
/// is 14 January in Germany, 1/14/99 there is not a date). Two-digit
/// years fall in 1-2-3's 80/20 window around this year
/// ([`crate::intl::Intl::full_year`]), which matches all three examples in
/// 1-2-3's help ("21-Feb-91" = 33290, "25-Sep-56" = 20723, "12/31/05" =
/// 38717). Forms
/// without a year need the current year and are not handled.
pub(crate) fn date_value(t: &str) -> Option<f64> {
    let intl = crate::intl::current();
    let year = |s: &str| -> Option<i64> {
        let y: i64 = s.trim().parse().ok()?;
        Some(match y {
            0..=99 => intl.full_year(y, this_year()),
            _ => y,
        })
    };
    let month = |s: &str| -> Option<i64> {
        let s = s.trim().to_ascii_lowercase();
        date::MONTH_NAMES
            .iter()
            .position(|m| m[..3].eq_ignore_ascii_case(&s))
            .map(|i| i as i64 + 1)
    };
    let intl = crate::intl::current();
    let sep = intl.date_sep;
    let numeric = !t.chars().any(|c| c.is_alphabetic());
    let (y, m, d) = if numeric && (t.contains('/') || t.contains(sep)) {
        let parts: Vec<&str> = t.trim().split(['/', sep]).collect();
        let n = |s: &str| s.trim().parse::<i64>().ok();
        match parts.as_slice() {
            &[a, b, c] => {
                let (y, m, d) = intl.ymd_of([a, b, c]);
                (year(y)?, n(m)?, n(d)?)
            }
            _ => return None,
        }
    } else {
        let parts: Vec<&str> = t.trim().split(['-', '/']).collect();
        match parts.as_slice() {
            [d, m, y] => (year(y)?, month(m)?, d.trim().parse().ok()?),
            [m, y] if month(m).is_some() => (year(y)?, month(m)?, 1),
            _ => return None,
        }
    };
    date::serial(y, m, d)
}

/// @STRING(x;n) as 1-2-3 9.8 writes it (calc-probe): n from 0 to 116
/// decimals, or for -1 to -18 scientific notation with -n-1 decimals (at
/// most 15): @STRING(1.5;-2) = 1.5E+000. Digits after the fifteenth
/// significant one are zeros (@STRING(1/3;18) = 0.333333333333333000).
fn string_of(x: f64, n: i64) -> Option<String> {
    match n {
        0..=116 => {
            let r = round_with(x, n, away);
            let digits = fifteen_digits(r);
            Some(match digits {
                None => format!("{:.*}", n as usize, 0.0),
                Some((d, e)) => {
                    let sign = if r < 0.0 { "-" } else { "" };
                    let digit = |k: i64| -> char {
                        // Digit for the place 10^k.
                        let i = e - k;
                        if (0..15).contains(&i) {
                            d.as_bytes()[i as usize] as char
                        } else {
                            '0'
                        }
                    };
                    let int: String = (0..=e.max(0)).rev().map(digit).collect();
                    let frac: String = (1..=n).map(|k| digit(-k)).collect();
                    if n == 0 {
                        format!("{sign}{int}")
                    } else {
                        format!("{sign}{int}.{frac}")
                    }
                }
            })
        }
        -18..=-1 => {
            let d = (-n - 1).min(15) as usize;
            let r = fifteen_digits(x).map_or(0.0, |(d, e)| {
                let m: f64 = format!("{}.{}e{e}", &d[..1], &d[1..])
                    .parse()
                    .unwrap_or(0.0);
                if x < 0.0 {
                    -m
                } else {
                    m
                }
            });
            let s = crate::display::scientific(r, d.min(14));
            Some(if d == 15 { s.replacen('E', "0E", 1) } else { s })
        }
        _ => None,
    }
}

/// x's first fifteen significant digits and the power of ten of the
/// first; None for zero.
fn fifteen_digits(x: f64) -> Option<(String, i64)> {
    if x == 0.0 || !x.is_finite() {
        return None;
    }
    let s = format!("{:.14e}", x.abs());
    let (m, e) = s.split_once('e')?;
    Some((m.replace('.', ""), e.parse().ok()?))
}

/// The current year, by the computer's clock.
fn this_year() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    date::ymd((25569.0 + secs / 86400.0).floor()).map_or(2026, |(y, _, _)| y)
}

fn mentions(e: &Expr, function: &str) -> bool {
    match e {
        Expr::Function { name, args } => {
            name.eq_ignore_ascii_case(function) || args.iter().any(|a| mentions(a, function))
        }
        Expr::Unary(_, a) | Expr::Paren(a) => mentions(a, function),
        Expr::Binary(_, a, b) => mentions(a, function) || mentions(b, function),
        _ => false,
    }
}

pub(crate) fn num1(c: &Call, f: impl Fn(f64) -> f64) -> Value {
    Value::number(f(tri!(c.num(0))))
}

fn fin3(c: &Call, f: impl Fn(f64, f64, f64) -> f64) -> Value {
    Value::number(f(tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2))))
}

/// Round half away from zero.
pub(crate) fn away(x: f64) -> f64 {
    x.round()
}

pub(crate) fn round_with(x: f64, n: i64, f: impl Fn(f64) -> f64) -> f64 {
    let n = n.clamp(-15, 15) as i32;
    let p = 10f64.powi(n);
    // Nudge to absorb binary representation error (e.g. 2.675 * 100).
    let scaled = x * p;
    let scaled = if (scaled - scaled.trunc()).abs() > 0.4999999 {
        scaled + scaled.signum() * 1e-9
    } else {
        scaled
    };
    f(scaled) / p
}

pub(crate) fn agg(c: &Call, labels: bool, f: impl Fn(&[f64]) -> f64) -> Value {
    Value::number(f(&tri!(c.values(labels))))
}

pub(crate) fn agg_nonempty(c: &Call, labels: bool, f: impl Fn(&[f64]) -> f64) -> Value {
    let v = tri!(c.values(labels));
    if v.is_empty() {
        // 1-2-3 gives 0 for @MIN/@MAX of nothing, ERR for an average of nothing.
        return Value::Err;
    }
    Value::number(f(&v))
}

/// @COUNT counts non-blank cells (labels too unless `labels` is false);
/// a value argument counts once.
pub(crate) fn count(c: &Call, labels: bool) -> Value {
    let mut n = 0.0;
    for i in 0..c.n() {
        // "@COUNT(A2..A3;A5) = 1, if A2..A3 is blank and whether or not A5
        // is blank, because A5 is a single-cell address" (help).
        if labels && matches!(c.args[i], Expr::Cell(_)) {
            n += 1.0;
            continue;
        }
        match c.arg(i) {
            Arg::Value(_) => n += 1.0,
            Arg::Ref(r) => {
                for (_, v) in c.eng.cells_in(r) {
                    match v {
                        Value::Blank => {}
                        Value::Text(_) if !labels => {}
                        _ => n += 1.0,
                    }
                }
            }
        }
    }
    Value::Number(n)
}

pub(crate) fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

pub(crate) fn variance(v: &[f64], sample: bool) -> f64 {
    let m = mean(v);
    let ss: f64 = v.iter().map(|x| (x - m).powi(2)).sum();
    let n = v.len() as f64 - if sample { 1.0 } else { 0.0 };
    ss / n
}

pub(crate) fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

fn sumproduct(c: &Call) -> Value {
    let mut columns: Vec<Vec<f64>> = Vec::new();
    for i in 0..c.n() {
        let r = tri!(c.range(i));
        let mut col = Vec::new();
        for s in r.start.sheet..=r.end.sheet {
            for row in r.start.row..=r.end.row {
                for cc in r.start.col..=r.end.col {
                    col.push(tri!(c.eng.value(Address::new(s, cc, row)).as_number()));
                }
            }
        }
        columns.push(col);
    }
    let len = columns.first().map_or(0, Vec::len);
    if columns.iter().any(|c| c.len() != len) {
        return Value::Err;
    }
    Value::number(
        (0..len)
            .map(|k| columns.iter().map(|c| c[k]).product::<f64>())
            .sum(),
    )
}

fn range_size(c: &Call, f: fn(&Range) -> u32) -> Value {
    Value::Number(f(&tri!(c.range(0))) as f64)
}

fn proper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if start {
                out.extend(ch.to_uppercase());
            } else {
                out.extend(ch.to_lowercase());
            }
            start = false;
        } else {
            out.push(ch);
            start = true;
        }
    }
    out
}

fn date_part(c: &Call, f: impl Fn((i64, i64, i64)) -> f64) -> Value {
    match date::ymd(tri!(c.num(0))) {
        Some(ymd) => Value::Number(f(ymd)),
        None => Value::Err,
    }
}

fn time_part(c: &Call, f: impl Fn(f64) -> f64) -> Value {
    let t = tri!(c.num(0));
    if t < 0.0 {
        return Value::Err;
    }
    let secs = ((t - t.floor()) * 86400.0 + 1e-6).floor();
    Value::Number(f(secs))
}

/// @VLOOKUP(key, range, column-offset) / @HLOOKUP(key, range, row-offset).
/// A number finds the last entry <= key (the first column/row must be in
/// ascending order); a string must match exactly, ignoring case.
fn lookup(c: &Call, vertical: bool) -> Value {
    let key = c.value(0);
    if key.is_error() {
        return key;
    }
    let r = tri!(c.range(1));
    let off = tri!(c.int(2));
    let (span, len) = if vertical {
        (r.cols(), r.rows())
    } else {
        (r.rows(), r.cols())
    };
    if off < 0 || off as u32 >= span {
        return Value::Err;
    }
    let at = |k: u32, o: u32| {
        if vertical {
            Address::new(r.start.sheet, r.start.col + o as u8, r.start.row + k as u16)
        } else {
            Address::new(r.start.sheet, r.start.col + k as u8, r.start.row + o as u16)
        }
    };
    let mut found = None;
    for k in 0..len {
        let v = c.eng.value(at(k, 0));
        match (&key, &v) {
            (Value::Text(_), Value::Text(_)) => {
                if compare(&key, &v).is_ok_and(|o| o.is_eq()) {
                    found = Some(k);
                    break;
                }
            }
            (Value::Text(_), _) => {}
            (_, Value::Number(n)) => {
                // Fuzzy, as 1-2-3 compares: 0.1+0.2 finds 0.3.
                let k_num = tri!(key.as_number());
                if crate::eval::fuzzy_cmp(*n, k_num).is_some_and(|o| o.is_le()) {
                    found = Some(k);
                } else {
                    break;
                }
            }
            _ => {}
        }
    }
    match found {
        Some(k) => c.eng.value(at(k, off as u32)),
        None => Value::Err,
    }
}

/// Every address in a range, sheet by sheet, row by row.
pub(crate) fn positions(r: Range) -> impl Iterator<Item = Address> {
    (r.start.sheet..=r.end.sheet).flat_map(move |s| {
        (r.start.row..=r.end.row).flat_map(move |row| {
            (r.start.col..=r.end.col).map(move |col| Address::new(s, col, row))
        })
    })
}

/// @IRR(guess, range): Newton's method from the guess.
fn irr(c: &Call) -> Value {
    let guess = tri!(c.num(0));
    let r = tri!(c.range(1));
    let mut flows = Vec::new();
    for at in positions(r) {
        flows.push(tri!(c.eng.value(at).as_number()));
    }
    let mut rate = guess;
    for _ in 0..100 {
        let (mut f, mut df) = (0.0, 0.0);
        for (k, cf) in flows.iter().enumerate() {
            let d = (1.0 + rate).powi(k as i32);
            f += cf / d;
            df -= k as f64 * cf / (d * (1.0 + rate));
        }
        if df == 0.0 {
            return Value::Err;
        }
        let next = rate - f / df;
        if (next - rate).abs() < 1e-12 {
            return Value::number(next);
        }
        rate = next;
    }
    Value::Err
}
