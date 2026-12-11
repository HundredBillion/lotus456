//! LotusScript's operators on values.
//!
//! Numeric operands are converted to the widest of their types in the
//! order Integer, Long, Single, Double, Currency ("About data type
//! conversion"; checked in 1-2-3 9.8: Double * Currency is a Currency).
//! Booleans and Empty count as Integers, strings used as numbers as
//! Doubles. `/` and `^` give Doubles; `\` and `Mod` round their operands
//! to whole numbers, halves to even. Integer and Long results that do not
//! fit are error 6, Overflow. Null in an operation gives Null.

use std::cmp::Ordering;

use crate::ast::BinOp;
use crate::convert::{round_even, to_currency, to_f64, to_text};
use crate::error::*;
use crate::value::Value;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Rank {
    Int,
    Long,
    Single,
    Double,
    Currency,
}

fn rank(v: &Value) -> Result<Rank, RunError> {
    Ok(match v {
        Value::Empty | Value::Bool(_) | Value::Int(_) => Rank::Int,
        Value::Long(_) => Rank::Long,
        Value::Single(_) => Rank::Single,
        Value::Double(_) | Value::Date(_) | Value::Str(_) => Rank::Double,
        Value::Currency(_) => Rank::Currency,
        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
    })
}

fn int_result(n: i64, r: Rank) -> Result<Value, RunError> {
    match r {
        Rank::Int => i16::try_from(n)
            .map(Value::Int)
            .map_err(|_| RunError::code(E_OVERFLOW)),
        _ => i32::try_from(n)
            .map(Value::Long)
            .map_err(|_| RunError::code(E_OVERFLOW)),
    }
}

fn float_result(x: f64, r: Rank) -> Result<Value, RunError> {
    match r {
        Rank::Single => {
            if x.is_finite() && x.abs() > f32::MAX as f64 {
                Err(RunError::code(E_OVERFLOW))
            } else {
                Ok(Value::Single(x as f32))
            }
        }
        _ => {
            if x.is_infinite() {
                Err(RunError::code(E_OVERFLOW))
            } else {
                Ok(Value::Double(x))
            }
        }
    }
}

fn is_date(v: &Value) -> bool {
    matches!(v, Value::Date(_))
}

fn is_str(v: &Value) -> bool {
    matches!(v, Value::Str(_))
}

/// A comparison of a Variant's number with a string that is not a number:
/// the number is the smaller (1-2-3 9.8, probe o4: Variant 2.5 < "ERR").
/// Only when the number is the Variant: a Variant "abc" against a typed 5
/// is a type mismatch (probe p4), as is a typed Double against a String.
/// None when the rule does not apply. `a_var`/`b_var`: whether each
/// operand is a Variant.
pub fn variant_number_vs_text(
    op: BinOp,
    a: &Value,
    b: &Value,
    a_var: bool,
    b_var: bool,
) -> Option<Value> {
    // A Variant's number against a string that is not a number: the
    // number is the smaller (1-2-3 9.8, probe o4: Variant 2.5 < "ERR"; a
    // typed Double against a String is a type mismatch).
    if matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge
    ) {
        let numeric = |v: &Value| {
            matches!(
                v,
                Value::Int(_)
                    | Value::Long(_)
                    | Value::Single(_)
                    | Value::Double(_)
                    | Value::Currency(_)
                    | Value::Date(_)
                    | Value::Bool(_)
            )
        };
        let not_number = |v: &Value| matches!(v, Value::Str(_)) && to_f64(v).is_err();
        let o = if a_var && numeric(a) && not_number(b) {
            Some(Ordering::Less)
        } else if b_var && not_number(a) && numeric(b) {
            Some(Ordering::Greater)
        } else {
            None
        };
        if let Some(o) = o {
            return Some(Value::Bool(match op {
                BinOp::Eq => o == Ordering::Equal,
                BinOp::Ne => o != Ordering::Equal,
                BinOp::Lt => o == Ordering::Less,
                BinOp::Gt => o == Ordering::Greater,
                BinOp::Le => o != Ordering::Greater,
                _ => o != Ordering::Less,
            }));
        }
    }
    None
}

pub fn binary(op: BinOp, a: &Value, b: &Value, nocase: bool) -> Result<Value, RunError> {
    binary_promoting(op, a, b, nocase, false)
}

/// As [`binary`]; with `promote` (an operand is a Variant), a whole-number
/// result that does not fit becomes a Long (from Integer) or a Double
/// (from Long) instead of an Overflow error, as LotusScript does for
/// Variants (checked in 1-2-3 9.8: Variant 30000 + 30000 is Long 60000).
pub fn binary_promoting(
    op: BinOp,
    a: &Value,
    b: &Value,
    nocase: bool,
    promote: bool,
) -> Result<Value, RunError> {
    match binary_inner(op, a, b, nocase) {
        Err(e)
            if promote
                && e.code == E_OVERFLOW
                && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) =>
        {
            let wide = |v: &Value| -> Value {
                match v {
                    Value::Int(n) => Value::Long(*n as i32),
                    Value::Long(n) => Value::Double(*n as f64),
                    Value::Bool(b) => Value::Long(if *b { -1 } else { 0 }),
                    Value::Empty => Value::Long(0),
                    other => other.clone(),
                }
            };
            match binary_inner(op, &wide(a), &wide(b), nocase) {
                Err(e) if e.code == E_OVERFLOW => {
                    let to_d = |v: &Value| to_f64(v).map(Value::Double);
                    binary_inner(op, &to_d(a)?, &to_d(b)?, nocase)
                }
                r => r,
            }
        }
        r => r,
    }
}

fn binary_inner(op: BinOp, a: &Value, b: &Value, nocase: bool) -> Result<Value, RunError> {
    use BinOp::*;
    if matches!(op, Concat) {
        return concat(a, b);
    }
    if matches!(op, Is | IsA) {
        return Err(RunError::code(E_TYPE_MISMATCH));
    }
    if matches!(op, Eq | Ne | Lt | Gt | Le | Ge) {
        if matches!(a, Value::Null) || matches!(b, Value::Null) {
            return Ok(Value::Null);
        }
        let o = compare(a, b, nocase)?;
        let r = match op {
            Eq => o == Ordering::Equal,
            Ne => o != Ordering::Equal,
            Lt => o == Ordering::Less,
            Gt => o == Ordering::Greater,
            Le => o != Ordering::Greater,
            _ => o != Ordering::Less,
        };
        return Ok(Value::Bool(r));
    }
    if matches!(op, Like) {
        if matches!(a, Value::Null) || matches!(b, Value::Null) {
            return Ok(Value::Null);
        }
        let s = to_text(a)?;
        let p = to_text(b)?;
        return Ok(Value::Bool(like(&s, &p, nocase)?));
    }
    if matches!(op, And | Or | Xor | Eqv | Imp) {
        return logical(op, a, b);
    }
    // Arithmetic.
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        return Ok(Value::Null);
    }
    if matches!(op, Add) && is_str(a) && is_str(b) {
        return concat(a, b);
    }
    match op {
        Pow => {
            let x = to_f64(a)?;
            let y = to_f64(b)?;
            if x < 0.0 && y.fract() != 0.0 {
                return Err(RunError::code(E_INVALID_POWER));
            }
            if x == 0.0 && y < 0.0 {
                return Err(RunError::code(E_DIV_ZERO));
            }
            float_result(x.powf(y), Rank::Double)
        }
        Div => {
            let x = to_f64(a)?;
            let y = to_f64(b)?;
            if y == 0.0 {
                return Err(RunError::code(E_DIV_ZERO));
            }
            float_result(x / y, Rank::Double)
        }
        IntDiv | Mod => {
            let r = rank(a)?.max(rank(b)?);
            let x = whole(a)?;
            let y = whole(b)?;
            if y == 0 {
                return Err(RunError::code(E_DIV_ZERO));
            }
            let n = if matches!(op, IntDiv) { x / y } else { x % y };
            int_result(
                n,
                if r == Rank::Int {
                    Rank::Int
                } else {
                    Rank::Long
                },
            )
        }
        Add | Sub | Mul => {
            let r = rank(a)?.max(rank(b)?);
            // Dates: date + number and date - number are dates, date -
            // date a number.
            if matches!(op, Add | Sub) && (is_date(a) || is_date(b)) {
                let x = to_f64(a)?;
                let y = to_f64(b)?;
                let v = if matches!(op, Add) { x + y } else { x - y };
                if matches!(op, Sub) && is_date(a) && is_date(b) {
                    return Ok(Value::Double(v));
                }
                return Ok(Value::Date(v));
            }
            match r {
                Rank::Int | Rank::Long => {
                    let x = whole(a)?;
                    let y = whole(b)?;
                    let n = match op {
                        Add => x.checked_add(y),
                        Sub => x.checked_sub(y),
                        _ => x.checked_mul(y),
                    }
                    .ok_or_else(|| RunError::code(E_OVERFLOW))?;
                    int_result(n, r)
                }
                Rank::Single | Rank::Double => {
                    let x = to_f64(a)?;
                    let y = to_f64(b)?;
                    let v = match op {
                        Add => x + y,
                        Sub => x - y,
                        _ => x * y,
                    };
                    if r == Rank::Single {
                        // Single arithmetic is done in single precision.
                        let (x, y) = (x as f32, y as f32);
                        let v = match op {
                            Add => x + y,
                            Sub => x - y,
                            _ => x * y,
                        };
                        return float_result(v as f64, r);
                    }
                    float_result(v, r)
                }
                Rank::Currency => {
                    let v = match op {
                        Add => to_currency(a)?.checked_add(to_currency(b)?),
                        Sub => to_currency(a)?.checked_sub(to_currency(b)?),
                        _ => {
                            let p = to_currency(a)? as i128 * to_currency(b)? as i128;
                            let q = round_even(p as f64 / 10000.0);
                            if q.abs() > 9.223_372_036_854_776e18 {
                                None
                            } else {
                                Some(q as i64)
                            }
                        }
                    };
                    v.map(Value::Currency)
                        .ok_or_else(|| RunError::code(E_OVERFLOW))
                }
            }
        }
        _ => unreachable!(),
    }
}

/// A value rounded to a whole number (halves to even), for `\`, `Mod`
/// and the integer operators.
fn whole(v: &Value) -> Result<i64, RunError> {
    Ok(match v {
        Value::Int(n) => *n as i64,
        Value::Long(n) => *n as i64,
        Value::Bool(b) => {
            if *b {
                -1
            } else {
                0
            }
        }
        Value::Empty => 0,
        _ => {
            let x = round_even(to_f64(v)?);
            if x.abs() > 2147483647.0 {
                return Err(RunError::code(E_OVERFLOW));
            }
            x as i64
        }
    })
}

fn logical(op: BinOp, a: &Value, b: &Value) -> Result<Value, RunError> {
    use BinOp::*;
    if let (Value::Bool(x), Value::Bool(y)) = (a, b) {
        let r = match op {
            And => *x && *y,
            Or => *x || *y,
            Xor => x != y,
            Eqv => x == y,
            _ => !*x || *y,
        };
        return Ok(Value::Bool(r));
    }
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        // Null And False is False, Null Or True is True; otherwise Null.
        let known = |v: &Value| match v {
            Value::Null => None,
            other => whole(other).ok(),
        };
        return Ok(match (op, known(a), known(b)) {
            (And, Some(0), _) | (And, _, Some(0)) => Value::Int(0),
            (Or, Some(-1), _) | (Or, _, Some(-1)) => Value::Int(-1),
            _ => Value::Null,
        });
    }
    let r = if matches!(rank(a)?, Rank::Int) && matches!(rank(b)?, Rank::Int) {
        Rank::Int
    } else {
        Rank::Long
    };
    let x = whole(a)?;
    let y = whole(b)?;
    let n = match op {
        And => x & y,
        Or => x | y,
        Xor => x ^ y,
        Eqv => !(x ^ y),
        _ => !x | y,
    };
    int_result(
        if r == Rank::Int {
            n as i16 as i64
        } else {
            n as i32 as i64
        },
        r,
    )
}

pub fn not(v: &Value) -> Result<Value, RunError> {
    match v {
        Value::Bool(b) => Ok(Value::Bool(!b)),
        Value::Null => Ok(Value::Null),
        Value::Int(n) => Ok(Value::Int(!n)),
        Value::Empty => Ok(Value::Int(-1)),
        other => {
            let n = whole(other)?;
            int_result(
                !n,
                if rank(other)? == Rank::Int {
                    Rank::Int
                } else {
                    Rank::Long
                },
            )
        }
    }
}

pub fn neg(v: &Value) -> Result<Value, RunError> {
    Ok(match v {
        Value::Null => Value::Null,
        Value::Empty => Value::Int(0),
        Value::Bool(b) => Value::Int(if *b { 1 } else { 0 }),
        Value::Int(n) => Value::Int(n.checked_neg().ok_or_else(|| RunError::code(E_OVERFLOW))?),
        Value::Long(n) => Value::Long(n.checked_neg().ok_or_else(|| RunError::code(E_OVERFLOW))?),
        Value::Single(x) => Value::Single(-x),
        Value::Double(x) => Value::Double(-x),
        Value::Currency(c) => Value::Currency(-c),
        Value::Date(d) => Value::Date(-d),
        Value::Str(_) => Value::Double(-to_f64(v)?),
        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
    })
}

fn concat(a: &Value, b: &Value) -> Result<Value, RunError> {
    if matches!(a, Value::Null) && matches!(b, Value::Null) {
        return Ok(Value::Null);
    }
    let text = |v: &Value| -> Result<String, RunError> {
        match v {
            Value::Null => Ok(String::new()),
            other => to_text(other),
        }
    };
    Ok(Value::str(text(a)? + &text(b)?))
}

/// Compare two values: numbers as numbers, strings as strings (case
/// sensitive unless `nocase`), a number and a string as numbers when the
/// string reads as one.
pub fn compare(a: &Value, b: &Value, nocase: bool) -> Result<Ordering, RunError> {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Ok(compare_text(x, y, nocase)),
        (Value::Str(_), Value::Empty) => compare(a, &Value::str(""), nocase),
        (Value::Empty, Value::Str(_)) => compare(&Value::str(""), b, nocase),
        _ => {
            let x = to_f64(a)?;
            let y = to_f64(b)?;
            Ok(x.partial_cmp(&y).unwrap_or(Ordering::Equal))
        }
    }
}

pub fn compare_text(x: &str, y: &str, nocase: bool) -> Ordering {
    if nocase {
        x.to_lowercase().cmp(&y.to_lowercase())
    } else {
        x.cmp(y)
    }
}

/// The Like operator: `*` any run, `?` one character, `#` one digit,
/// `[abc]`, `[a-z]`, `[!abc]` one character of (not of) a set.
pub fn like(s: &str, p: &str, nocase: bool) -> Result<bool, RunError> {
    let s: Vec<char> = s.chars().collect();
    let p: Vec<char> = p.chars().collect();
    fn eq(a: char, b: char, nocase: bool) -> bool {
        if nocase {
            a.to_lowercase().eq(b.to_lowercase())
        } else {
            a == b
        }
    }
    fn go(s: &[char], p: &[char], nocase: bool) -> Result<bool, RunError> {
        let Some(&c) = p.first() else {
            return Ok(s.is_empty());
        };
        match c {
            '*' => {
                for k in 0..=s.len() {
                    if go(&s[k..], &p[1..], nocase)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            '?' => Ok(!s.is_empty() && go(&s[1..], &p[1..], nocase)?),
            '#' => Ok(!s.is_empty() && s[0].is_ascii_digit() && go(&s[1..], &p[1..], nocase)?),
            '[' => {
                let end = p
                    .iter()
                    .position(|&x| x == ']')
                    .ok_or_else(|| RunError::code(172))?;
                let set = &p[1..end];
                let (negate, set) = match set.first() {
                    Some('!') => (true, &set[1..]),
                    _ => (false, set),
                };
                let Some(&ch) = s.first() else {
                    return Ok(false);
                };
                let mut hit = false;
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        if set[k] <= ch && ch <= set[k + 2] {
                            hit = true;
                        }
                        k += 3;
                    } else {
                        if eq(set[k], ch, nocase) {
                            hit = true;
                        }
                        k += 1;
                    }
                }
                Ok(hit != negate && go(&s[1..], &p[end + 1..], nocase)?)
            }
            _ => Ok(!s.is_empty() && eq(s[0], c, nocase) && go(&s[1..], &p[1..], nocase)?),
        }
    }
    go(&s, &p, nocase)
}
