//! @functions that depend on the clock or random numbers, aliases, and
//! the Thai and Japanese character functions.

use super::Call;
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

/// A logical Thai character: a base character and the vowel and tone
/// marks written above or below it (U+0E31, U+0E34-0E3A, U+0E47-0E4E).
fn thai_chars(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ch in s.chars() {
        let mark = matches!(ch as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E);
        match out.last_mut() {
            Some(last) if mark => last.push(ch),
            _ => out.push(ch.to_string()),
        }
    }
    out
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "NOW" => Value::Number(c.eng.now()),
        "TODAY" => Value::Number(c.eng.now().floor()),
        "RAND" => Value::Number(c.eng.random()),
        // An integer from first-num through second-num.
        "RANDBETWEEN" => {
            let (a, b) = (tri!(c.num(0)).ceil(), tri!(c.num(1)).floor());
            if b < a {
                return Value::Err;
            }
            Value::Number(a + (c.eng.random() * (b - a + 1.0)).floor())
        }
        "TLENGTH" => Value::Number(thai_chars(&tri!(c.text(0))).len() as f64),
        "TLEFT" | "TRIGHT" => {
            let (t, n) = (thai_chars(&tri!(c.text(0))), tri!(c.int(1)));
            if n < 0 {
                return Value::Err;
            }
            let n = (n as usize).min(t.len());
            let part = if name == "TLEFT" {
                &t[..n]
            } else {
                &t[t.len() - n..]
            };
            Value::Text(part.concat())
        }
        "TMID" => {
            let (t, s, n) = (thai_chars(&tri!(c.text(0))), tri!(c.int(1)), tri!(c.int(2)));
            if s < 0 || n < 0 {
                return Value::Err;
            }
            Value::Text(
                t.iter()
                    .skip(s as usize)
                    .take(n as usize)
                    .cloned()
                    .collect(),
            )
        }
        "TFIND" => {
            let (needle, hay, start) = (
                thai_chars(&tri!(c.text(0))),
                thai_chars(&tri!(c.text(1))),
                tri!(c.int(2)),
            );
            if start < 0 || start as usize > hay.len() || needle.is_empty() {
                return Value::Err;
            }
            (start as usize..hay.len())
                .find(|&i| hay[i..].starts_with(&needle))
                .map(|i| Value::Number(i as f64))
                .unwrap_or(Value::Err)
        }
        "TREPLACE" => {
            let t = thai_chars(&tri!(c.text(0)));
            let (s, n, new) = (tri!(c.int(1)), tri!(c.int(2)), tri!(c.text(3)));
            if s < 0 || n < 0 {
                return Value::Err;
            }
            let a = (s as usize).min(t.len());
            let b = (a + n as usize).min(t.len());
            Value::Text(format!("{}{new}{}", t[..a].concat(), t[b..].concat()))
        }
        // Arabic digits to Thai digits (U+0E50-0E59) and back.
        "TDIGIT" | "EDIGIT" => {
            let t = tri!(c.text(0));
            Value::Text(
                t.chars()
                    .map(|ch| match (name, ch) {
                        ("TDIGIT", '0'..='9') => {
                            char::from_u32(0x0E50 + (ch as u32 - '0' as u32)).unwrap()
                        }
                        ("EDIGIT", '\u{0E50}'..='\u{0E59}') => {
                            char::from_u32('0' as u32 + (ch as u32 - 0x0E50)).unwrap()
                        }
                        _ => ch,
                    })
                    .collect(),
            )
        }
        // ASCII to full-width forms and back (space = U+3000). Katakana
        // is left alone, as the help says for @FULLP.
        "FULLP" | "HALFP" => {
            let Value::Text(t) = c.value(0) else {
                return Value::Err;
            };
            Value::Text(
                t.chars()
                    .map(|ch| match (name, ch as u32) {
                        ("FULLP", 0x20) => '\u{3000}',
                        ("FULLP", 0x21..=0x7E) => char::from_u32(ch as u32 + 0xFEE0).unwrap(),
                        ("HALFP", 0x3000) => ' ',
                        ("HALFP", 0xFF01..=0xFF5E) => char::from_u32(ch as u32 - 0xFEE0).unwrap(),
                        _ => ch,
                    })
                    .collect(),
            )
        }
        _ => super::NOT_MINE,
    }
}
