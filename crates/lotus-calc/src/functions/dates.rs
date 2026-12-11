//! Date @functions added after Release 2: day-count bases, working days,
//! month arithmetic, @DATEDIF, @TIMEVALUE, @DATESTRING.
//!
//! 1-2-3's day-count bases (help, @DAYS): 0 = 30/360 (the default),
//! 1 = actual/actual, 2 = actual/360, 3 = actual/365, 4 = European 30/360.

use super::Call;
use crate::date;
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "DAYS" => {
            let (a, b) = (tri!(date_number(c, 0)), tri!(date_number(c, 1)));
            let basis = tri!(c.num_or(2, 0.0)) as i64;
            // Actual/360 and actual/365 count each whole year as 360 or 365
            // days and the rest in actual days (1-2-3 9.8 under Wine:
            // 1 March 1995 to 1 March 1996 is 360 and 365 days).
            let (lo, hi, sign) = if a <= b { (a, b, 1.0) } else { (b, a, -1.0) };
            let d = match basis {
                2 | 3 => (|| {
                    let (y1, m1, d1) = date::ymd(lo)?;
                    let mut years = 0;
                    while date::serial(y1 + years + 1, m1, d1).is_some_and(|n| n <= hi) {
                        years += 1;
                    }
                    let from = date::serial(y1 + years, m1, d1)?;
                    let per_year = if basis == 2 { 360.0 } else { 365.0 };
                    Some(years as f64 * per_year + (hi - from))
                })()
                .map(|d| sign * d),
                _ => days_between(a, b, basis),
            };
            match d {
                Some(d) => Value::Number(d),
                None => Value::Err,
            }
        }
        // @YEARFRAC(date1;date2;[basis]): days over the basis' year length.
        "YEARFRAC" => {
            let (a, b) = (tri!(date_arg(c, 0)), tri!(date_arg(c, 1)));
            let basis = tri!(c.num_or(2, 0.0)) as i64;
            let (a, b) = if a <= b { (a, b) } else { (b, a) };
            let Some(days) = days_between(a, b, basis) else {
                return Value::Err;
            };
            // 1-2-3 9.8 divides actual days by 365 for basis 1 too
            // (1 January 1996 to 1 January 1997 is 1.0027).
            let year = match basis {
                0 | 2 | 4 => 360.0,
                1 | 3 => 365.0,
                _ => return Value::Err,
            };
            Value::number(days / year)
        }
        // @DATEDIF(start;end;format), format y m d md ym yd.
        "DATEDIF" => {
            let (a, b) = (tri!(c.num(0)).floor(), tri!(c.num(1)).floor());
            let fmt = tri!(c.text(2)).to_ascii_lowercase();
            if b < a {
                return Value::Err;
            }
            let (Some((y1, m1, d1)), Some((y2, m2, d2))) = (date::ymd(a), date::ymd(b)) else {
                return Value::Err;
            };
            let mut months = (y2 - y1) * 12 + (m2 - m1);
            if d2 < d1 {
                months -= 1;
            }
            Value::Number(match fmt.as_str() {
                "y" => (months / 12) as f64,
                "m" => months as f64,
                "d" => b - a,
                "ym" => (months % 12) as f64,
                "md" => {
                    if d2 >= d1 {
                        (d2 - d1) as f64
                    } else {
                        // Days from d1 in the month before end-date.
                        let (py, pm) = if m2 == 1 { (y2 - 1, 12) } else { (y2, m2 - 1) };
                        (date::days_in_month(py, pm) - d1 + d2).max(0) as f64
                    }
                }
                "yd" => {
                    // Days ignoring years: move start into end's year (or the one before).
                    let mut y = y2;
                    if (m1, d1) > (m2, d2) {
                        y -= 1;
                    }
                    let start = date::serial(y, m1, d1.min(date::days_in_month(y, m1)));
                    match start {
                        Some(s) => b - s,
                        None => return Value::Err,
                    }
                }
                _ => return Value::Err,
            })
        }
        // @NEXTMONTH(start;months;[day-of-month];[basis]): 0 same day (or
        // the month's last), 1 first day, 2 last day.
        "NEXTMONTH" => {
            let start = tri!(c.num(0));
            let months = tri!(c.int(1));
            let dom = tri!(c.num_or(2, 0.0)) as i64;
            let Some((y, m, d)) = date::ymd(start) else {
                return Value::Err;
            };
            let total = y * 12 + (m - 1) + months;
            let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
            let last = date::days_in_month(ny, nm);
            let day = match dom {
                0 => d.min(last),
                1 => 1,
                2 => last,
                _ => return Value::Err,
            };
            date::serial(ny, nm, day)
                .map(Value::Number)
                .unwrap_or(Value::Err)
        }
        "NETWORKDAYS" => {
            let (a, b) = (tri!(c.num(0)).floor(), tri!(c.num(1)).floor());
            let (holidays, weekend) = tri!(workday_rules(c, 2));
            let (lo, hi, sign) = if a <= b { (a, b, 1.0) } else { (b, a, -1.0) };
            let mut n = 0.0;
            let mut d = lo;
            while d <= hi {
                if is_workday(d, &holidays, &weekend) {
                    n += 1.0;
                }
                d += 1.0;
            }
            Value::Number(sign * n)
        }
        "WORKDAY" => {
            let start = tri!(c.num(0)).floor();
            let days = tri!(c.int(1));
            let (holidays, weekend) = tri!(workday_rules(c, 2));
            if weekend.iter().all(|&w| w) {
                return Value::Err;
            }
            let step = if days >= 0 { 1.0 } else { -1.0 };
            let (mut d, mut left) = (start, days.abs());
            while left > 0 {
                d += step;
                if is_workday(d, &holidays, &weekend) {
                    left -= 1;
                }
            }
            Value::Number(d)
        }
        "TIMEVALUE" => match time_value(&tri!(c.text(0))) {
            Some(t) => Value::Number(t),
            None => Value::Err,
        },
        // The long international date (crate::intl): 01/14/99 in the US.
        "DATESTRING" => {
            let d = tri!(c.num(0));
            match date::ymd(d) {
                Some((y, m, day)) => Value::Text(crate::intl::current().date(y, m, day)),
                None => Value::Err,
            }
        }
        _ => super::NOT_MINE,
    }
}

/// A date argument: a date number, or text in a date format (@YEARFRAC
/// accepts both).
/// A date argument that must be a date number: the functions whose help
/// says so (@DAYS, @PRICE, @YIELD, ...) give ERR for text in 1-2-3 9.8.
pub(super) fn date_number(c: &Call, i: usize) -> Result<f64, Value> {
    match c.value(i) {
        Value::Number(n) => Ok(n.floor()),
        Value::Blank => Ok(0.0),
        Value::Text(_) => Err(Value::Err),
        other => Err(other),
    }
}

pub(super) fn date_arg(c: &Call, i: usize) -> Result<f64, Value> {
    match c.value(i) {
        Value::Number(n) => Ok(n.floor()),
        Value::Text(t) => super::date_value(&t).ok_or(Value::Err),
        Value::Blank => Ok(0.0),
        other => Err(other),
    }
}

/// Days from `a` to `b` on a day-count basis (negative if b < a).
pub(crate) fn days_between(a: f64, b: f64, basis: i64) -> Option<f64> {
    match basis {
        // Actual/365 counts every day: 1-2-3 9.8 gives @RECEIVED's help
        // example 12,949.05 (1,659 days), not the help's 12,946.54.
        1..=3 => Some(b.floor() - a.floor()),
        0 | 4 => {
            let (y1, m1, mut d1) = date::ymd(a)?;
            let (y2, m2, mut d2) = date::ymd(b)?;
            if basis == 0 {
                // US (NASD): the 31st counts as the 30th; an end on the 31st
                // stays only when the start is before the 30th. A start on
                // the last day of February counts as the 30th (1-2-3 9.8:
                // 29 February to 31 March 1996 is 30 days).
                let feb_end = |y: i64, m: i64, d: i64| m == 2 && d == date::days_in_month(y, 2);
                if feb_end(y2, m2, d2) && feb_end(y1, m1, d1) {
                    d2 = 30;
                }
                if d1 == 31 || feb_end(y1, m1, d1) {
                    d1 = 30;
                }
                if d2 == 31 && d1 >= 30 {
                    d2 = 30;
                }
            } else {
                d1 = d1.min(30);
                d2 = d2.min(30);
            }
            Some(((y2 - y1) * 360 + (m2 - m1) * 30 + (d2 - d1)) as f64)
        }
        _ => None,
    }
}

/// Holidays (argument `i`) and weekend days (`i + 1`, text of digits 0-6,
/// 0 = Monday; default "56"; "7" = none).
fn workday_rules(c: &Call, i: usize) -> Result<(Vec<f64>, [bool; 7]), Value> {
    let holidays = if c.n() > i {
        match c.arg(i) {
            crate::eval::Arg::Ref(_) => c.range_numbers(i, false)?,
            crate::eval::Arg::Value(Value::Number(n)) => vec![n],
            _ => vec![],
        }
    } else {
        vec![]
    };
    let spec = if c.n() > i + 1 {
        match c.value(i + 1) {
            Value::Text(t) => t,
            Value::Number(n) => format!("{}", n as i64),
            other => return Err(other),
        }
    } else {
        "56".into()
    };
    let mut weekend = [false; 7];
    for ch in spec.chars() {
        match ch.to_digit(10) {
            Some(d @ 0..=6) => weekend[d as usize] = true,
            Some(7) => {}
            _ => return Err(Value::Err),
        }
    }
    Ok((holidays.iter().map(|h| h.floor()).collect(), weekend))
}

fn is_workday(d: f64, holidays: &[f64], weekend: &[bool; 7]) -> bool {
    let wd = date::weekday(d).unwrap_or(0) as usize;
    !weekend[wd] && !holidays.contains(&d)
}

/// Time text in one of 1-2-3's time formats: 23:59:59, 23:59,
/// 11:59:59 PM, 11:59 PM, or with the system's separator and AM and PM
/// words (crate::intl): 18.00, 06:00 nm.
pub(crate) fn time_value(t: &str) -> Option<f64> {
    let intl = crate::intl::current();
    let t = t.trim().to_uppercase();
    let words = [
        (intl.am.to_uppercase(), false),
        (intl.pm.to_uppercase(), true),
        ("AM".to_string(), false),
        ("PM".to_string(), true),
    ];
    let (clock, ampm) = words
        .iter()
        .filter(|(w, _)| !w.is_empty())
        .find_map(|(w, pm)| t.strip_suffix(w.as_str()).map(|s| (s.trim(), Some(*pm))))
        .unwrap_or((t.as_str(), None));
    let parts: Vec<&str> = clock.split([':', intl.time_sep]).collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let num = |s: &str| s.trim().parse::<f64>().ok();
    let mut h = num(parts[0])?;
    let m = num(parts[1])?;
    let s = parts.get(2).map_or(Some(0.0), |p| num(p))?;
    if let Some(pm) = ampm {
        if !(1.0..=12.0).contains(&h) {
            return None;
        }
        h %= 12.0;
        if pm {
            h += 12.0;
        }
    }
    if h >= 24.0 || m >= 60.0 || s >= 60.0 {
        return None;
    }
    Some((h * 3600.0 + m * 60.0 + s) / 86400.0)
}

/// How many 29 Februaries fall after `a` and on or before `b` (1-2-3's
/// phantom 29 February 1900 included, since date numbers count it).
pub(crate) fn leap_days_between(a: f64, b: f64) -> f64 {
    let (Some((y1, ..)), Some((y2, ..))) = (date::ymd(a), date::ymd(b)) else {
        return 0.0;
    };
    (y1..=y2)
        .filter(|&y| date::is_leap(y))
        .filter_map(|y| date::serial(y, 2, 29))
        .filter(|&d| d > a && d <= b)
        .count() as f64
}
