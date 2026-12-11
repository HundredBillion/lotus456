//! 1-2-3 date and time serial numbers.
//!
//! Day 1 is 1 January 1900. 1-2-3 treats 1900 as a leap year, so day 60 is
//! the non-existent 29 February 1900 and every later serial is one higher
//! than a true day count from 31 December 1899. The fraction is the time.

/// Days from 1970-01-01 to a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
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

/// 1899-12-30 as days since 1970-01-01: serial 61 = 1 March 1900.
const EPOCH_AFTER_LEAP: i64 = -25569;
/// 1899-12-31: serial 1 = 1 January 1900.
const EPOCH_BEFORE_LEAP: i64 = -25568;

/// Serial for a date, or None if the date is invalid. `year` is the full
/// year (1900-2099).
pub fn serial(year: i64, month: i64, day: i64) -> Option<f64> {
    if !(1..=12).contains(&month) || day < 1 || !(1900..=9999).contains(&year) {
        return None;
    }
    if (year, month, day) == (1900, 2, 29) {
        return Some(60.0);
    }
    let days = days_from_civil(year, month, day);
    // reject e.g. 31 April
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    let n = if (year, month) < (1900, 3) {
        days - EPOCH_BEFORE_LEAP
    } else {
        days - EPOCH_AFTER_LEAP
    };
    Some(n as f64)
}

/// (year, month, day) for a serial (fraction ignored).
pub fn ymd(serial: f64) -> Option<(i64, i64, i64)> {
    let n = serial.floor() as i64;
    if n < 1 {
        return None;
    }
    Some(match n {
        60 => (1900, 2, 29),
        1..=59 => civil_from_days(n + EPOCH_BEFORE_LEAP),
        _ => civil_from_days(n + EPOCH_AFTER_LEAP),
    })
}

/// Day of week, 0 = Monday (1-2-3's @WEEKDAY).
pub fn weekday(serial: f64) -> Option<i64> {
    let n = serial.floor() as i64;
    if n < 1 {
        return None;
    }
    // Serial 61 (1 March 1900) was a Thursday (3). 1-2-3 counts straight
    // through its phantom 29 February, so serial 1 comes out a Sunday
    // (confirmed by @DATEINFO(1;1) = "Sun" in expense.12m).
    Some((n + 3 - 61).rem_euclid(7))
}

pub fn is_leap(y: i64) -> bool {
    // 1-2-3 treats 1900 as a leap year.
    y == 1900 || (y % 4 == 0 && (y % 100 != 0 || y % 400 == 0))
}

pub fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub const DAY_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
pub const MONTH_NAMES: [&str; 12] = [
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_match_1_2_3() {
        assert_eq!(serial(1900, 1, 1), Some(1.0));
        assert_eq!(serial(1900, 2, 28), Some(59.0));
        assert_eq!(serial(1900, 2, 29), Some(60.0));
        assert_eq!(serial(1900, 3, 1), Some(61.0));
        assert_eq!(serial(2000, 1, 1), Some(36526.0));
        assert_eq!(serial(1999, 4, 31), None);
        assert_eq!(ymd(36526.75), Some((2000, 1, 1)));
        assert_eq!(ymd(60.0), Some((1900, 2, 29)));
        assert_eq!(ymd(1.0), Some((1900, 1, 1)));
        assert_eq!(weekday(36526.0), Some(5)); // Saturday
        assert_eq!(weekday(1.0), Some(6)); // 1-2-3's Sunday
    }
}
