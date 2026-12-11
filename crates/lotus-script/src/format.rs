//! The Format function: named formats ("Currency", "Long Date"...) and
//! patterns for numbers (`#,##0.00`, `0%`, `0.00E+00`, sections split by
//! `;` for positive, negative, zero and Null), dates (`mm/dd/yyyy`,
//! `dddd, mmmm d`, `hh:nn:ss AM/PM`) and text (`@`, `&`, `<`, `>`).
//! The US settings 1-2-3 9.8 has under Wine: `,` thousands, `.`
//! decimals, `$` currency, `m/d/yyyy` short dates.

use crate::builtins::date_of;
use crate::convert::*;
use crate::error::*;
use crate::value::Value;

const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn format(v: &Value, f: &str) -> Result<String, RunError> {
    if matches!(v, Value::Empty) {
        return Ok(String::new());
    }
    if matches!(v, Value::Null) {
        // Only a fourth section formats Null.
        let parts = split_sections(f);
        return Ok(parts.get(3).map(|s| literal_only(s)).unwrap_or_default());
    }
    let named = f.to_ascii_lowercase();
    match named.as_str() {
        "" => {
            return match v {
                Value::Str(s) => Ok(s.to_string()),
                other => to_text(other),
            }
        }
        "general number" => return to_text(&Value::Double(to_f64(v)?)),
        "currency" => return number(to_f64(v)?, "$#,##0.00;($#,##0.00)"),
        "fixed" => return number(to_f64(v)?, "0.00"),
        "standard" => return number(to_f64(v)?, "#,##0.00"),
        "percent" => return number(to_f64(v)?, "0.00%"),
        "scientific" => return number(to_f64(v)?, "0.00E+00"),
        "yes/no" => return Ok(if to_f64(v)? != 0.0 { "Yes" } else { "No" }.into()),
        "true/false" => return Ok(if to_f64(v)? != 0.0 { "True" } else { "False" }.into()),
        "on/off" => return Ok(if to_f64(v)? != 0.0 { "On" } else { "Off" }.into()),
        "general date" => return Ok(date_text(date_of(v)?)),
        "long date" => return date(date_of(v)?, "dddd, mmmm d, yyyy"),
        "medium date" => return date(date_of(v)?, "dd-mmm-yy"),
        "short date" => return date(date_of(v)?, "m/d/yyyy"),
        "long time" => return date(date_of(v)?, "h:nn:ss AM/PM"),
        "medium time" => return date(date_of(v)?, "hh:nn AM/PM"),
        "short time" => return date(date_of(v)?, "hh:nn"),
        _ => {}
    }
    if is_date_pattern(f) {
        return date(date_of(v)?, f);
    }
    if f.contains('@')
        || f.contains('&')
        || f.starts_with('<')
        || f.starts_with('>')
        || f.starts_with('!')
    {
        return Ok(text(&to_text(v)?, f));
    }
    match v {
        Value::Str(s) => match parse_number(s) {
            Some(x) => number(x, f),
            None => Ok(s.to_string()),
        },
        other => number(to_f64(other)?, f),
    }
}

fn split_sections(f: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = f.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                out.last_mut().unwrap().push(c);
            }
            '\\' => {
                out.last_mut().unwrap().push(c);
                if let Some(n) = chars.next() {
                    out.last_mut().unwrap().push(n);
                }
            }
            ';' if !quoted => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}

fn literal_only(s: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    let _ = quoted;
    out
}

fn is_date_pattern(f: &str) -> bool {
    let mut quoted = false;
    let mut chars = f.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
            continue;
        }
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if !quoted
            && matches!(
                c.to_ascii_lowercase(),
                'd' | 'm' | 'y' | 'h' | 'n' | 's' | 'w' | 'q'
            )
        {
            return true;
        }
    }
    false
}

/// A number in a pattern: sections for positive; negative; zero. A
/// letter outside quotes (other than an exponent `E+`) is error 5, as in
/// 1-2-3 9.8.
pub fn number(x: f64, f: &str) -> Result<String, RunError> {
    let c: Vec<char> = f.chars().collect();
    let mut quoted = false;
    let mut k = 0;
    while k < c.len() {
        match c[k] {
            '"' => quoted = !quoted,
            '\\' => k += 1,
            'E' | 'e' if !quoted && matches!(c.get(k + 1), Some('+' | '-')) => k += 1,
            ch if !quoted && ch.is_alphabetic() => return Err(RunError::code(E_ILLEGAL_CALL)),
            _ => {}
        }
        k += 1;
    }
    let secs = split_sections(f);
    let (pat, x, neg_section) = if x < 0.0 && secs.len() >= 2 && !secs[1].is_empty() {
        (secs[1].clone(), -x, true)
    } else if x == 0.0 && secs.len() >= 3 && !secs[2].is_empty() {
        (secs[2].clone(), x, false)
    } else {
        (secs[0].clone(), x, false)
    };
    let s = number_section(x.abs(), &pat);
    Ok(
        if x < 0.0 && !neg_section && !s.chars().all(|c| !c.is_ascii_digit() || c == '0') {
            format!("-{s}")
        } else if x < 0.0 && !neg_section {
            // -0.00 shows as -0.00 too.
            format!("-{s}")
        } else {
            s
        },
    )
}

fn number_section(x: f64, pat: &str) -> String {
    // Split the pattern into its literal text and its digit placeholders.
    let percent = pat.contains('%');
    let x = if percent { x * 100.0 } else { x };
    let mut x = x;
    let p: Vec<char> = pat.chars().collect();
    // Scientific.
    let e_at = p.iter().position(|&c| c == 'E' || c == 'e');
    let (mant_pat, exp_pat): (Vec<char>, Option<Vec<char>>) = match e_at {
        Some(k) if k + 1 < p.len() && matches!(p[k + 1], '+' | '-') => {
            (p[..k].to_vec(), Some(p[k..].to_vec()))
        }
        _ => (p.clone(), None),
    };
    let digit_chars = |s: &[char]| s.iter().filter(|c| matches!(c, '0' | '#')).count();
    let dot = mant_pat.iter().position(|&c| c == '.');
    let (int_pat, frac_pat) = match dot {
        Some(k) => (mant_pat[..k].to_vec(), mant_pat[k + 1..].to_vec()),
        None => (mant_pat.clone(), Vec::new()),
    };
    let thousands = int_pat.contains(&',');
    let frac_digits = digit_chars(&frac_pat);
    let mut exp_text = String::new();
    if let Some(ep) = &exp_pat {
        let int_digits = digit_chars(&int_pat).max(1);
        let mut e = 0i32;
        if x != 0.0 {
            e = x.log10().floor() as i32 - (int_digits as i32 - 1);
            x /= 10f64.powi(e);
            // Rounding may carry into another digit.
            let r = (x * 10f64.powi(frac_digits as i32)).round() / 10f64.powi(frac_digits as i32);
            if r >= 10f64.powi(int_digits as i32) {
                x /= 10.0;
                e += 1;
            }
        }
        let sign = if e < 0 {
            "-"
        } else if ep.get(1) == Some(&'+') {
            "+"
        } else {
            ""
        };
        let width = ep.iter().skip(2).filter(|c| **c == '0').count().max(1);
        exp_text = format!("{}{sign}{:0width$}", ep[0], e.abs());
    }
    // Halves round away from zero, on the decimal value (Format(2.5, "0")
    // is 3 and Format(0.125, "0.00") 0.13 in 1-2-3 9.8).
    let p10 = 10f64.powi(frac_digits as i32);
    let r = (format!("{:.12}", x * p10).parse::<f64>().unwrap_or(x * p10)).round() / p10;
    let scaled = format!("{:.*}", frac_digits, r);
    let (int_s, frac_s) = match scaled.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (scaled.clone(), String::new()),
    };
    // Integer digits, with the pattern's minimum of zeros.
    let min_int = int_pat.iter().filter(|&&c| c == '0').count();
    let mut int_digits = int_s.trim_start_matches('0').to_string();
    if int_digits.len() < min_int {
        int_digits = "0".repeat(min_int - int_digits.len()) + &int_digits;
    }
    if thousands {
        let b = int_digits.as_bytes();
        let mut g = String::new();
        for (k, ch) in b.iter().enumerate() {
            if k > 0 && (b.len() - k) % 3 == 0 {
                g.push(',');
            }
            g.push(*ch as char);
        }
        int_digits = g;
    }
    // Fraction digits: trailing '#' positions drop trailing zeros.
    let min_frac = frac_pat.iter().filter(|&&c| c == '0').count();
    let mut frac_digits_s = frac_s;
    while frac_digits_s.len() > min_frac && frac_digits_s.ends_with('0') {
        frac_digits_s.pop();
    }
    // Put the digits back into the pattern's literals.
    let mut out = String::new();
    let mut put_int = false;
    let mut chars = int_pat.iter().peekable();
    let mut quoted = false;
    while let Some(&c) = chars.next() {
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            out.push(c);
            continue;
        }
        match c {
            '0' | '#' | ',' => {
                if !put_int {
                    out.push_str(&int_digits);
                    put_int = true;
                }
            }
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    if !put_int {
        out.push_str(&int_digits);
    }
    if dot.is_some()
        && (!frac_digits_s.is_empty()
            || min_frac > 0
            || frac_pat.iter().all(|c| !matches!(c, '0' | '#')))
    {
        out.push('.');
    }
    let mut put_frac = false;
    let mut chars = frac_pat.iter();
    let mut quoted = false;
    while let Some(&c) = chars.next() {
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            out.push(c);
            continue;
        }
        match c {
            '0' | '#' => {
                if !put_frac {
                    out.push_str(&frac_digits_s);
                    put_frac = true;
                }
            }
            '\\' => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    out.push_str(&exp_text);
    if let Some(ep) = &exp_pat {
        // Literal text after the exponent digits.
        let tail: String = ep
            .iter()
            .skip(2)
            .filter(|c| !matches!(c, '0' | '#'))
            .collect();
        out.push_str(&tail);
    }
    out
}

/// A date in a pattern of d, dd, ddd, dddd, m, mm, mmm, mmmm, yy, yyyy,
/// h, hh, n, nn, s, ss, AM/PM, am/pm, A/P, w, q, y (day of year).
pub fn date(d: f64, f: &str) -> Result<String, RunError> {
    let day = d.floor() as i64;
    let (y, mo, dd) = ymd(day);
    let secs = ((d - d.floor()) * 86400.0).round() as i64;
    let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    let has_ampm =
        f.to_ascii_lowercase().contains("am/pm") || f.to_ascii_lowercase().contains("a/p");
    let hour = if has_ampm {
        match h % 12 {
            0 => 12,
            x => x,
        }
    } else {
        h
    };
    let c: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut k = 0;
    // After an h, m means minutes.
    let mut after_hour = false;
    while k < c.len() {
        let ch = c[k];
        let run = c[k..]
            .iter()
            .take_while(|&&x| x.eq_ignore_ascii_case(&ch))
            .count();
        let lower = ch.to_ascii_lowercase();
        match lower {
            '"' => {
                k += 1;
                while k < c.len() && c[k] != '"' {
                    out.push(c[k]);
                    k += 1;
                }
                k += 1;
                continue;
            }
            '\\' => {
                if k + 1 < c.len() {
                    out.push(c[k + 1]);
                }
                k += 2;
                continue;
            }
            'd' => {
                out.push_str(&match run {
                    1 => dd.to_string(),
                    2 => format!("{dd:02}"),
                    3 => DAY_NAMES[(day - 1).rem_euclid(7) as usize][..3].to_string(),
                    4 => DAY_NAMES[(day - 1).rem_euclid(7) as usize].to_string(),
                    5 => format!("{mo}/{dd}/{y}"),
                    _ => format!(
                        "{}, {} {}, {}",
                        DAY_NAMES[(day - 1).rem_euclid(7) as usize],
                        MONTH_NAMES[mo as usize - 1],
                        dd,
                        y
                    ),
                });
                after_hour = false;
            }
            'm' if after_hour && run <= 2 => {
                out.push_str(&if run == 1 {
                    mi.to_string()
                } else {
                    format!("{mi:02}")
                });
                after_hour = false;
            }
            'm' => {
                out.push_str(&match run {
                    1 => mo.to_string(),
                    2 => format!("{mo:02}"),
                    3 => MONTH_NAMES[mo as usize - 1][..3].to_string(),
                    _ => MONTH_NAMES[mo as usize - 1].to_string(),
                });
            }
            'y' => {
                out.push_str(&match run {
                    1 => (day - date_number(y, 1, 1) + 1).to_string(),
                    2 => format!("{:02}", y % 100),
                    _ => y.to_string(),
                });
            }
            'h' => {
                out.push_str(&if run == 1 {
                    hour.to_string()
                } else {
                    format!("{hour:02}")
                });
                after_hour = true;
            }
            'n' => {
                out.push_str(&if run == 1 {
                    mi.to_string()
                } else {
                    format!("{mi:02}")
                });
                after_hour = false;
            }
            's' => {
                out.push_str(&if run == 1 {
                    s.to_string()
                } else {
                    format!("{s:02}")
                });
                after_hour = false;
            }
            'w' if run >= 2 => {
                // Week of the year: the week with 1 January is week 1,
                // weeks start on Sunday.
                let jan1 = date_number(y, 1, 1);
                let wd = (jan1 - 1).rem_euclid(7);
                out.push_str(&((day - jan1 + wd) / 7 + 1).to_string());
            }
            'w' => {
                out.push_str(&((day - 1).rem_euclid(7) + 1).to_string());
            }
            'q' => out.push_str(&((mo - 1) / 3 + 1).to_string()),
            'a' if c[k..]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase()
                .starts_with("am/pm") =>
            {
                let upper = ch == 'A';
                let t = if h < 12 { "AM" } else { "PM" };
                out.push_str(&if upper {
                    t.to_string()
                } else {
                    t.to_lowercase()
                });
                k += 5;
                continue;
            }
            'a' if c[k..]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase()
                .starts_with("a/p") =>
            {
                let t = if h < 12 { "A" } else { "P" };
                out.push_str(&if ch == 'A' {
                    t.to_string()
                } else {
                    t.to_lowercase()
                });
                k += 3;
                continue;
            }
            _ => {
                out.push(ch);
                k += 1;
                continue;
            }
        }
        k += run;
    }
    Ok(out)
}

/// Text in a pattern: `@` a character or a space, `&` a character or
/// nothing, filled from the right; `<` lower case, `>` upper case.
fn text(s: &str, f: &str) -> String {
    if let Some(rest) = f.strip_prefix('!') {
        // Placeholders filled from the left.
        let chars: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut k = 0;
        for c in rest.chars() {
            match c {
                '@' | '&' => {
                    match chars.get(k) {
                        Some(x) => out.push(*x),
                        None if c == '@' => out.push(' '),
                        None => {}
                    }
                    k += 1;
                }
                _ => out.push(c),
            }
        }
        return out;
    }
    let (s, f) = if let Some(rest) = f.strip_prefix('<') {
        (s.to_lowercase(), rest)
    } else if let Some(rest) = f.strip_prefix('>') {
        (s.to_uppercase(), rest)
    } else {
        (s.to_string(), f)
    };
    let slots = f.chars().filter(|&c| c == '@' || c == '&').count();
    if slots == 0 {
        return s;
    }
    // Filled from the right: extra characters go first, missing ones
    // leave the first placeholders (`@` a space, `&` nothing).
    let chars: Vec<char> = s.chars().collect();
    let extra = chars.len().saturating_sub(slots);
    let missing = slots.saturating_sub(chars.len());
    let mut out: String = chars[..extra].iter().collect();
    let mut next = extra;
    let mut slot = 0;
    for c in f.chars() {
        match c {
            '@' | '&' => {
                if slot < missing {
                    if c == '@' {
                        out.push(' ');
                    }
                } else {
                    out.push(chars[next]);
                    next += 1;
                }
                slot += 1;
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As 1-2-3 9.8's LotusScript formats them (tests/data/probes.txt).
    #[test]
    fn as_lotusscript() {
        assert_eq!(number(1234.5, "#,##0.00").unwrap(), "1,234.50");
        assert_eq!(number(0.5, "0%").unwrap(), "50%");
        assert_eq!(number(-3.0, "0.0;(0.0)").unwrap(), "(3.0)");
        assert_eq!(format(&Value::Double(1234.5), "").unwrap(), "1234.5");
        assert_eq!(
            format(&Value::Date(46356.0), "Long Date").unwrap(),
            "Monday, November 30, 2026"
        );
    }
}
