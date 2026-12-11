//! Securities @functions: coupon dates, accrued interest, prices and
//! yields of bonds, discounted securities and Treasury bills.
//!
//! These are the standard securities-industry definitions (the same as
//! the spreadsheet "analysis" functions of the time). The argument
//! orders are 1-2-3's own (for example @ACCRUED takes the settlement date
//! first), and every example in the help is reproduced. Day-count bases:
//! 0 = 30/360 (default), 1 = actual/actual, 2 = actual/360,
//! 3 = actual/365, 4 = European 30/360. Dates may be date numbers or
//! text such as "6/19/97".

use super::dates::{date_arg, date_number, days_between, leap_days_between};
use super::Call;
use crate::date;
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

/// Dates `months` months apart, keeping the day (clamped to the month's
/// length); `eom` keeps month-end dates at month end.
fn add_months(d: f64, months: i64, eom: bool) -> Option<f64> {
    let (y, m, day) = date::ymd(d)?;
    let t = y * 12 + (m - 1) + months;
    let (ny, nm) = (t.div_euclid(12), t.rem_euclid(12) + 1);
    let last = date::days_in_month(ny, nm);
    date::serial(ny, nm, if eom { last } else { day.min(last) })
}

fn is_month_end(d: f64) -> bool {
    date::ymd(d).is_some_and(|(y, m, day)| day == date::days_in_month(y, m))
}

/// The coupon dates on or before and after `settle`, stepping back from
/// maturity, and the number of coupons from settle to maturity.
fn coupons(settle: f64, maturity: f64, freq: f64) -> Option<(f64, f64, i64)> {
    let step = (12.0 / freq) as i64;
    let eom = is_month_end(maturity);
    let mut n = 0;
    let mut next = maturity;
    loop {
        let prev = add_months(maturity, -step * (n + 1), eom)?;
        n += 1;
        if prev <= settle {
            return Some((prev, next, n));
        }
        next = prev;
        if n > 4000 {
            return None;
        }
    }
}

/// Days in a year for a basis (actual/actual uses the settlement year).
fn year_days(basis: i64, d: f64) -> f64 {
    match basis {
        1 => {
            let y = date::ymd(d).map_or(1999, |t| t.0);
            if date::is_leap(y) {
                366.0
            } else {
                365.0
            }
        }
        3 => 365.0,
        _ => 360.0,
    }
}

/// Days in the coupon period for a basis.
fn period_days(basis: i64, pcd: f64, ncd: f64, freq: f64) -> f64 {
    match basis {
        1 => ncd - pcd,
        3 => 365.0 / freq,
        _ => 360.0 / freq,
    }
}

#[derive(Clone, Copy)]
struct Bond {
    settle: f64,
    maturity: f64,
    rate: f64,
    redemption: f64,
    freq: f64,
    basis: i64,
}

impl Bond {
    /// (days from the previous coupon to settlement, days in the period,
    /// days from settlement to the next coupon, coupons remaining).
    fn schedule(&self) -> Option<(f64, f64, f64, i64)> {
        let (pcd, ncd, n) = coupons(self.settle, self.maturity, self.freq)?;
        let a = days_between(pcd, self.settle, self.basis)?;
        // 30/360: the period is A + DSC, each counted (so 358 days, not
        // 360, from 28 Feb 1998 by way of 31 Jan to 28 Feb 1999), as
        // 1-2-3 9.8 prices it under Wine.
        let (e, dsc) = match self.basis {
            0 | 4 => {
                let dsc = days_between(self.settle, ncd, self.basis)?;
                (a + dsc, dsc)
            }
            _ => (
                period_days(self.basis, pcd, ncd, self.freq),
                ncd - self.settle,
            ),
        };
        Some((a, e, dsc, n))
    }

    fn price(&self, y: f64) -> Option<f64> {
        // 1-2-3 9.8 prices actual/360 and actual/365 as actual/actual.
        let b = Bond {
            basis: if (1..=3).contains(&self.basis) {
                1
            } else {
                self.basis
            },
            ..*self
        };
        let (a, e, dsc, n) = b.schedule()?;
        let cpn = 100.0 * self.rate / self.freq;
        let g = 1.0 + y / self.freq;
        if n == 1 {
            return Some((self.redemption + cpn) / (1.0 + dsc / e * y / self.freq) - cpn * a / e);
        }
        let mut p = self.redemption / g.powf(n as f64 - 1.0 + dsc / e);
        for k in 1..=n {
            p += cpn / g.powf(k as f64 - 1.0 + dsc / e);
        }
        Some(p - cpn * a / e)
    }

    /// @YIELD as 1-2-3 9.8 finds it (main123w.dll 0x3c0ca2f): with one
    /// coupon left a closed form; otherwise Newton's method on the price,
    /// from a first guess built on the years to maturity, stopping (with
    /// the last y, before its step) once a step is under 1e-10, ERR after
    /// 99 steps. The schedule is priced as in [`Bond::price`]; the first
    /// guess uses the basis as given, which is why bases 1 and 2 give
    /// results a few units apart in the last digits.
    fn yield_for(&self, price: f64) -> Option<f64> {
        let priced = Bond {
            basis: if (1..=3).contains(&self.basis) {
                1
            } else {
                self.basis
            },
            ..*self
        };
        let (a, e, _, n) = priced.schedule()?;
        let (freq, rate, red) = (self.freq, self.rate, self.redemption);
        if n <= 1 {
            let (r14, r1c, r24) = (rate / freq, price / 100.0, a / e);
            let num = (red / 100.0 + r14) - (r1c + r24 * r14);
            return Some(num / (r24 * r14 + r1c) * (freq * e / (e - a)));
        }
        let years = self.years_to_maturity()?;
        let r14 = price - 100.0;
        let mut y = (rate * years * 100.0 - r14) / (years * 100.0 + years * r14 / 2.0 + r14 / 4.0);
        let r1c = (e - a) / e;
        let nf = n as f64;
        let cp = rate / freq * 100.0;
        for _ in 1..100 {
            let g = y / freq + 1.0;
            let mut p = red / g.powf(r1c + (nf - 1.0));
            let mut sum = 0.0;
            for k in 0..n {
                sum += cp / g.powf(k as f64 + r1c);
            }
            p = p + sum - cp * a / e;
            let mut der = 0.0;
            for k in 1..=n {
                let k = k as f64;
                der += -cp * ((k - 1.0) + r1c) / (freq * g.powf(k + r1c));
            }
            der -= red * ((nf - 1.0) + r1c) / (freq * g.powf(nf + r1c));
            let step = (price - p) / der;
            if !step.is_finite() {
                return None;
            }
            if step.abs() < 1e-10 {
                return Some(y);
            }
            y += step;
        }
        None
    }

    /// Whole years from settlement to maturity, plus the days from the
    /// last anniversary of the settlement date over the basis' year (360;
    /// 365 for basis 3; 365 or 366 by the maturity year for basis 1).
    fn years_to_maturity(&self) -> Option<f64> {
        let (sy, sm, sd) = date::ymd(self.settle)?;
        let (my, mm, md) = date::ymd(self.maturity)?;
        let after = mm > sm || (mm == sm && md >= sd);
        let whole = (my - sy - if after { 0 } else { 1 }) as f64;
        if mm == sm && md == sd {
            return Some(whole);
        }
        let ay = if after { my } else { my - 1 };
        let anniversary = date::serial(ay, sm, sd.min(date::days_in_month(ay, sm)))?;
        let days = days_between(anniversary, self.maturity, self.basis)?;
        let year = match self.basis {
            1 if date::is_leap(my) => 366.0,
            1 | 3 => 365.0,
            _ => 360.0,
        };
        Some(whole + days / year)
    }

    /// Macaulay duration in years.
    fn duration(&self, y: f64) -> Option<f64> {
        // The first period's fraction is (E - A) / E with E the basis'
        // period length (360 or 365 / frequency for bases 2 and 3), as
        // 1-2-3 9.8 gives under Wine.
        let (pcd, ncd, n) = coupons(self.settle, self.maturity, self.freq)?;
        let a = days_between(pcd, self.settle, self.basis)?;
        let e = period_days(self.basis, pcd, ncd, self.freq);
        let dsc = e - a;
        let cpn = 100.0 * self.rate / self.freq;
        let g = 1.0 + y / self.freq;
        let (mut weighted, mut total) = (0.0, 0.0);
        for k in 1..=n {
            let t = k as f64 - 1.0 + dsc / e;
            let cf = if k == n { cpn + 100.0 } else { cpn };
            let pv = cf / g.powf(t);
            weighted += t * pv;
            total += pv;
        }
        Some(weighted / total / self.freq)
    }
}

fn eval(c: &Call, name: &str) -> Value {
    // These take date numbers only (help); 1-2-3 9.8 gives ERR for text.
    let numbers_only = matches!(
        name,
        "PRICE" | "YIELD" | "DURATION" | "MDURATION" | "ACCRUED" | "ACCRUED2" | "PRICE2" | "YIELD2"
    );
    let date = |i: usize| {
        if numbers_only {
            date_number(c, i)
        } else {
            date_arg(c, i)
        }
    };
    let basis_at = |i: usize| -> Result<i64, Value> {
        let b = c.num_or(i, 0.0)? as i64;
        if (0..=4).contains(&b) {
            Ok(b)
        } else {
            Err(Value::Err)
        }
    };
    let freq_at = |i: usize| -> Result<f64, Value> {
        let f = c.num_or(i, 2.0)?;
        if [1.0, 2.0, 4.0, 12.0].contains(&f) {
            Ok(f)
        } else {
            Err(Value::Err)
        }
    };
    match name {
        "COUPPCD" | "COUPNCD" | "COUPNUM" | "COUPDAYBS" | "COUPDAYS" | "COUPDAYSNC" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let freq = tri!(freq_at(2));
            let basis = tri!(basis_at(3));
            if m <= s {
                return Value::Err;
            }
            let Some((pcd, ncd, n)) = coupons(s, m, freq) else {
                return Value::Err;
            };
            let e = period_days(basis, pcd, ncd, freq);
            let a = days_between(pcd, s, basis).unwrap_or(0.0);
            Value::Number(match name {
                "COUPPCD" => pcd,
                "COUPNCD" => ncd,
                "COUPNUM" => n as f64,
                "COUPDAYBS" => a,
                "COUPDAYS" => e,
                // Counted, not E - A: 28 from 31 Jan to 28 Feb (1-2-3 9.8).
                _ => match basis {
                    0 | 4 => days_between(s, ncd, basis).unwrap_or(e - a),
                    _ => ncd - s,
                },
            })
        }
        // @ACCRUED(settlement;issue;first-interest;coupon;[par];[frequency];[basis]):
        // interest since the last coupon date (or the issue date, before
        // the first coupon).
        "ACCRUED" => {
            let (s, issue, first) = (tri!(date(0)), tri!(date(1)), tri!(date(2)));
            let rate = tri!(c.num(3));
            let par = tri!(c.num_or(4, 100.0));
            let freq = tri!(freq_at(5));
            let basis = tri!(basis_at(6));
            if s <= issue || first <= issue {
                return Value::Err;
            }
            let step = (12.0 / freq) as i64;
            let (start, end) = if s <= first {
                (issue, first)
            } else {
                let mut p = first;
                let mut k = 1;
                loop {
                    let Some(next) = add_months(first, step * k, is_month_end(first)) else {
                        return Value::Err;
                    };
                    if next > s {
                        break (p, next);
                    }
                    p = next;
                    k += 1;
                }
            };
            let Some(days) = days_between(start, s, basis) else {
                return Value::Err;
            };
            let accrued = match basis {
                1 => par * rate / freq * days / (end - start),
                _ => par * rate * days / year_days(basis, s),
            };
            Value::number(accrued)
        }
        // @ACCRUED2: Japanese government bond convention: actual days from
        // the last coupon date, leaving out 29 February, over 365, cut to
        // whole yen (the help's 4,339 = 9,000 x 176/365).
        "ACCRUED2" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let rate = tri!(c.num(2));
            let par = tri!(c.num_or(3, 100.0));
            let freq = tri!(freq_at(4));
            if m <= s {
                return Value::Err;
            }
            let Some((pcd, _, _)) = coupons(s, m, freq) else {
                return Value::Err;
            };
            let start = if c.n() > 5 {
                pcd.max(tri!(date(5)))
            } else {
                pcd
            };
            let days = s - start - leap_days_between(start, s);
            Value::number((par * rate * days / 365.0).trunc())
        }
        "PRICE" | "YIELD" | "DURATION" | "MDURATION" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let rate = tri!(c.num(2));
            let x = tri!(c.num(3));
            // @DURATION/@MDURATION have no redemption argument.
            let (redemption, freq, basis) = if name.ends_with("DURATION") {
                (100.0, tri!(freq_at(4)), tri!(basis_at(5)))
            } else {
                (
                    tri!(c.num_or(4, 100.0)),
                    tri!(freq_at(5)),
                    tri!(basis_at(6)),
                )
            };
            if m <= s || rate < 0.0 || x < 0.0 {
                return Value::Err;
            }
            let b = Bond {
                settle: s,
                maturity: m,
                rate,
                redemption,
                freq,
                basis,
            };
            let r = match name {
                "PRICE" => b.price(x),
                "YIELD" => b.yield_for(x),
                "DURATION" => b.duration(x),
                _ => b.duration(x).map(|d| d / (1.0 + x / freq)),
            };
            r.map(Value::number).unwrap_or(Value::Err)
        }
        // @YIELD2: Japanese simple yield, (coupon x 100 + (redemption -
        // price) / years) / price, with years counted as days / 365 leaving
        // out 29 February (1-2-3 9.8 under Wine); with a basis 1-2-3 calls
        // @YIELD (semiannual), as @PRICE2 calls @PRICE.
        "YIELD2" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let (rate, p) = (tri!(c.num(2)), tri!(c.num(3)));
            let redemption = tri!(c.num_or(4, 100.0));
            if m <= s || c.n() > 6 {
                return Value::Err;
            }
            if c.n() > 5 {
                let b = Bond {
                    settle: s,
                    maturity: m,
                    rate,
                    redemption,
                    freq: 2.0,
                    basis: tri!(basis_at(5)),
                };
                return b.yield_for(p).map(Value::number).unwrap_or(Value::Err);
            }
            let t = (m - s - leap_days_between(s, m)) / 365.0;
            Value::number((100.0 * rate + (redemption - p) / t) / p)
        }
        // @PRICE2: Japanese simple yield over the remaining years
        // (days / 365); with a basis 1-2-3 calls @PRICE / @YIELD (help).
        "PRICE2" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let (rate, y) = (tri!(c.num(2)), tri!(c.num(3)));
            let r = tri!(c.num_or(4, 100.0));
            if m <= s {
                return Value::Err;
            }
            if c.n() > 6 {
                return Value::Err;
            }
            if c.n() > 5 {
                let b = Bond {
                    settle: s,
                    maturity: m,
                    rate,
                    redemption: r,
                    freq: 2.0,
                    basis: tri!(basis_at(5)),
                };
                return b.price(y).map(Value::number).unwrap_or(Value::Err);
            }
            // Japanese convention: 29 February is not counted.
            let t = (m - s - leap_days_between(s, m)) / 365.0;
            Value::number((r + 100.0 * rate * t) / (1.0 + y * t))
        }
        "DISC" | "INTRATE" | "YIELDDISC" | "PRICEDISC" | "RECEIVED" => {
            let (s, m) = (tri!(date(0)), tri!(date(1)));
            let (x, y) = (tri!(c.num(2)), tri!(c.num(3)));
            let basis = tri!(basis_at(4));
            let Some(dsm) = days_between(s, m, basis).filter(|&d| d > 0.0) else {
                return Value::Err;
            };
            let b = year_days(basis, s);
            Value::number(match name {
                // (settle; maturity; price; redemption)
                "DISC" => (y - x) / y * b / dsm,
                // (settle; maturity; investment; redemption)
                "INTRATE" => (y - x) / x * b / dsm,
                // (settle; maturity; price; redemption)
                "YIELDDISC" => (y - x) / x * b / dsm,
                // (settle; maturity; discount; redemption)
                "PRICEDISC" => y - x * y * dsm / b,
                // (settle; maturity; investment; discount)
                _ => x / (1.0 - y * dsm / b),
            })
        }
        // @PRICEMAT / @YIELDMAT(settle;maturity;issue;rate;yield|price;[basis]).
        "PRICEMAT" | "YIELDMAT" => {
            let (s, m, issue) = (tri!(date(0)), tri!(date(1)), tri!(date(2)));
            let (rate, x) = (tri!(c.num(3)), tri!(c.num(4)));
            let basis = tri!(basis_at(5));
            let (Some(dsm), Some(dim), Some(a)) = (
                days_between(s, m, basis),
                days_between(issue, m, basis),
                days_between(issue, s, basis),
            ) else {
                return Value::Err;
            };
            let b = year_days(basis, s);
            Value::number(if name == "PRICEMAT" {
                (100.0 + dim / b * rate * 100.0) / (1.0 + dsm / b * x) - a / b * rate * 100.0
            } else {
                ((1.0 + dim / b * rate) / (x / 100.0 + a / b * rate) - 1.0) * b / dsm
            })
        }
        // Treasury bills: actual days, 360-day discount basis.
        "TBILLPRICE" | "TBILLYIELD" | "TBILLEQ" => {
            let (s, m, x) = (tri!(date(0)), tri!(date(1)), tri!(c.num(2)));
            let dsm = m - s;
            if dsm <= 0.0 || dsm > 366.0 {
                return Value::Err;
            }
            Value::number(match name {
                "TBILLPRICE" => 100.0 * (1.0 - x * dsm / 360.0),
                "TBILLYIELD" => (100.0 - x) / x * 360.0 / dsm,
                _ => 365.0 * x / (360.0 - x * dsm),
            })
        }
        _ => super::NOT_MINE,
    }
}
