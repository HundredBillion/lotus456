//! Financial @functions added after Release 2: annuities with type and
//! future/present value, loan interest and principal portions,
//! depreciation, modified and irregular-interval returns.
//!
//! Sign conventions follow 1-2-3, not Excel: a positive principal gives a
//! positive payment, positive payments a positive future value. `type` 0 =
//! ordinary annuity (payments at the end of each period, the default),
//! 1 = annuity due. The `2` forms (@PMT2, @PV2, @FV2, @TERM2) are the
//! annuity-due versions (help).

use super::{column_order, Call};
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

/// (1 + r)^n - 1 over r, the annuity factor (n when r = 0).
fn annuity(r: f64, n: f64) -> f64 {
    if r == 0.0 {
        n
    } else {
        ((1.0 + r).powf(n) - 1.0) / r
    }
}

/// 1-2-3 9.8's @IRATE search (main123w.dll 0x3c0d354): step out from the
/// guess by 1e-4 each way (the step ten times larger after 25, 50 and 100
/// tries, the lower end not below -1) until f changes sign, then halve
/// the bracket until it is within 1e-10 of the midpoint (relative). ERR
/// after 100 tries of either.
fn irate_search(f: impl Fn(f64) -> f64, guess: f64) -> Option<f64> {
    use crate::eval::fuzzy_cmp;
    use std::cmp::Ordering::{Greater, Less};
    let sign = |x: f64| -> Option<i8> {
        match fuzzy_cmp(x, 0.0)? {
            Less => Some(-1),
            Greater => Some(1),
            _ => Some(0),
        }
    };
    let s0 = sign(f(guess))?;
    let mut d = 1e-4;
    let (mut hi, mut lo) = (guess + d, guess - d);
    let mut tries = 0;
    loop {
        if tries >= 100 {
            return None;
        }
        tries += 1;
        if sign(f(hi))? != s0 {
            lo = hi - d;
            break;
        }
        if fuzzy_cmp(lo, -1.0) == Some(Greater) && sign(f(lo))? != s0 {
            hi = lo + d;
            break;
        }
        if matches!(tries, 25 | 50 | 100) {
            d *= 10.0;
        }
        hi += d;
        lo -= d;
    }
    for _ in 0..100 {
        let mid = lo + (hi - lo) / 2.0;
        let sm = sign(f(mid))?;
        if fuzzy_cmp(((hi - lo) / mid).abs(), 1e-10) == Some(Less) {
            return Some(mid);
        }
        if sm == sign(f(hi))? {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    None
}

/// Payment on `principal` over `n` periods at rate `r`, leaving `fv`.
pub(crate) fn payment(principal: f64, r: f64, n: f64, due: bool, fv: f64) -> f64 {
    let g = (1.0 + r).powf(n);
    let timing = if due { 1.0 + r } else { 1.0 };
    (principal * g + fv) / (timing * annuity(r, n))
}

fn eval(c: &Call, name: &str) -> Value {
    let due_arg = |i: usize| -> Result<bool, Value> { Ok(c.num_or(i, 0.0)? != 0.0) };
    match name {
        "FVAL" | "FV2" => {
            let (p, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let due = name == "FV2" || tri!(due_arg(3));
            let pv = tri!(c.num_or(4, 0.0));
            let timing = if due { 1.0 + r } else { 1.0 };
            Value::number(p * timing * annuity(r, n) + pv * (1.0 + r).powf(n))
        }
        "PVAL" | "PV2" => {
            let (p, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let due = name == "PV2" || tri!(due_arg(3));
            let fv = tri!(c.num_or(4, 0.0));
            let timing = if due { 1.0 + r } else { 1.0 };
            let disc = (1.0 + r).powf(-n);
            Value::number(p * timing * annuity(r, n) * disc + fv * disc)
        }
        "PAYMT" | "PMT2" => {
            let (p, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let due = name == "PMT2" || tri!(due_arg(3));
            let fv = tri!(c.num_or(4, 0.0));
            if n == 0.0 {
                return Value::Err;
            }
            Value::number(payment(p, r, n, due, fv))
        }
        // Canadian mortgages: the annual rate compounds semiannually,
        // payments are monthly (as loan.12m spells out).
        "PMTC" => {
            let (p, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let monthly = (1.0 + r / 2.0).powf(1.0 / 6.0) - 1.0;
            Value::number(payment(p, monthly, n, false, 0.0))
        }
        // @NPER(payments;interest;future-value;[type];[present-value])
        "NPER" | "TERM2" => {
            let (p, r, fv) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let due = name == "TERM2" || tri!(due_arg(3));
            let pv = tri!(c.num_or(4, 0.0));
            if p == 0.0 || r <= -1.0 {
                return Value::Err;
            }
            if r == 0.0 {
                return Value::number((fv - pv) / p);
            }
            let a = p * if due { 1.0 + r } else { 1.0 } / r;
            Value::number(((fv + a) / (pv + a)).ln() / (1.0 + r).ln())
        }
        // @IRATE(term;payment;present-value;[type];[future-value];[guess]):
        // the rate at which present-value, less the payments, grows to
        // future-value. Newton's method, 30 steps to 1e-7 (help).
        "IRATE" => {
            let (n, p, pv) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let due = tri!(due_arg(3));
            let fv = tri!(c.num_or(4, 0.0));
            let guess = tri!(c.num_or(5, 0.1));
            if n <= 0.0 {
                return Value::Err;
            }
            // 1-2-3 solves @FVAL(p;r;n;type;-pv) = fv by signs only.
            let f = |r: f64| {
                let timing = if due { 1.0 + r } else { 1.0 };
                p * timing * annuity(r, n) + -pv * (1.0 + r).powf(n) - fv
            };
            match irate_search(f, guess) {
                Some(r) => Value::number(r),
                None => Value::Err,
            }
        }
        // @IPAYMT / @PPAYMT(principal;interest;term;start;[end];[type];[fv]):
        // the interest or principal in payments start..end (from 1).
        "IPAYMT" | "PPAYMT" | "PMTI" => {
            let (p, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let start = tri!(c.num(3)).trunc();
            let (end, due, fv) = if name == "PMTI" {
                (start, false, 0.0)
            } else {
                (
                    tri!(c.num_or(4, start)).trunc(),
                    tri!(due_arg(5)),
                    tri!(c.num_or(6, 0.0)),
                )
            };
            let n = if name == "PMTI" { n.trunc() } else { n };
            if n == 0.0 || start < 1.0 || start > n || end < start {
                return Value::Err;
            }
            let pmt = payment(p, r, n, due, fv);
            let (mut balance, mut interest, mut principal) = (p, 0.0, 0.0);
            for k in 1..=end as i64 {
                // Interest accrued since the last payment (none before the
                // first payment of an annuity due).
                let i_k = if due && k == 1 { 0.0 } else { balance * r };
                let p_k = pmt - i_k;
                if k as f64 >= start {
                    interest += i_k;
                    principal += p_k;
                }
                balance -= p_k;
            }
            Value::number(if name == "PPAYMT" {
                principal
            } else {
                interest
            })
        }
        // @SPI: interest when every payment repays the same principal;
        // period counts from 0.
        "SPI" => {
            let (p, r) = (tri!(c.num(0)), tri!(c.num(1)));
            let (n, k) = (tri!(c.num(2)).trunc(), tri!(c.num(3)).trunc());
            if n < 1.0 || k < 0.0 || k > n {
                return Value::Err;
            }
            Value::number((p - p / n * k) * r)
        }
        // @FVAMOUNT / @PVAMOUNT(amount;interest;term;[frequency]).
        "FVAMOUNT" | "PVAMOUNT" => {
            let (a, r, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let f = tri!(c.num_or(3, 1.0)).trunc();
            if f < 1.0 {
                return Value::Err;
            }
            let g = (1.0 + r / f).powf(n * f);
            Value::number(if name == "FVAMOUNT" { a * g } else { a / g })
        }
        // Fixed-declining balance at rate 1 - (salvage/cost)^(1/life),
        // unrounded (the help's 806.51 needs the exact rate).
        "DB" => {
            let (cost, salvage, life, period) = (
                tri!(c.num(0)),
                tri!(c.num(1)),
                tri!(c.num(2)),
                tri!(c.num(3)).trunc(),
            );
            if cost == 0.0 {
                return Value::Number(0.0);
            }
            if cost < 0.0 || salvage < 0.0 || life <= 0.0 || period < 1.0 || period > life {
                return Value::Err;
            }
            let rate = 1.0 - (salvage / cost).powf(1.0 / life);
            Value::number(cost * (1.0 - rate).powf(period - 1.0) * rate)
        }
        "VDB" => vdb(c),
        // @MIRR(range;finance-rate;reinvest-rate;[type]). With type 0 (cash
        // flows at the ends of periods) each flow is one period later than
        // with type 1; both reproduce the help's 7.96% / 7.70%.
        "MIRR" => {
            let flows = tri!(numbers_in_order(c, 0));
            let (fr, rr) = (tri!(c.num(1)), tri!(c.num(2)));
            let end_of_period = tri!(c.num_or(3, 0.0)) == 0.0;
            let n = flows.len() as f64;
            let off = if end_of_period { 1.0 } else { 0.0 };
            let pv: f64 = flows
                .iter()
                .enumerate()
                .filter(|(_, f)| **f < 0.0)
                .map(|(k, f)| f / (1.0 + fr).powf(k as f64 + off))
                .sum();
            let fv: f64 = flows
                .iter()
                .enumerate()
                .filter(|(_, f)| **f > 0.0)
                .map(|(k, f)| f * (1.0 + rr).powf(n - 1.0 - k as f64))
                .sum();
            if pv == 0.0 || fv == 0.0 {
                return Value::Err;
            }
            let root = if end_of_period { n } else { n - 1.0 };
            Value::number((fv / -pv).powf(1.0 / root) - 1.0)
        }
        // @XNPV(rate;cashflows;dates): flows discounted by (date - first
        // date) / 365 years; the first is not discounted.
        "XNPV" | "XIRR" => {
            let (flows, dates) = (tri!(numbers_in_order(c, 1)), tri!(numbers_in_order(c, 2)));
            if flows.len() != dates.len() || flows.is_empty() {
                return Value::Err;
            }
            let d0 = dates[0];
            let npv = |r: f64| -> f64 {
                flows
                    .iter()
                    .zip(&dates)
                    .map(|(f, d)| f / (1.0 + r).powf((d - d0) / 365.0))
                    .sum()
            };
            if name == "XNPV" {
                let r = tri!(c.num(0));
                if r <= -1.0 {
                    return Value::Err;
                }
                return Value::number(npv(r));
            }
            let mut r = tri!(c.num(0));
            for _ in 0..100 {
                let h = 1e-7;
                let d = (npv(r + h) - npv(r - h)) / (2.0 * h);
                if d == 0.0 || !d.is_finite() {
                    return Value::Err;
                }
                let next = r - npv(r) / d;
                if (next - r).abs() < 1e-12 {
                    return Value::number(next);
                }
                r = next;
            }
            Value::Err
        }
        _ => super::NOT_MINE,
    }
}

/// Every cell of range argument `i` in 1-2-3's range order, blanks and
/// labels as 0 (help, @MIRR and @XNPV).
fn numbers_in_order(c: &Call, i: usize) -> Result<Vec<f64>, Value> {
    let r = c.range(i)?;
    column_order(r)
        .map(|at| c.eng.value(at).as_number())
        .collect()
}

/// @VDB(cost;salvage;life;start;end;[factor];[switch]). 1-2-3 measures
/// periods from the fractional part of start (or of end, if start has
/// none): an asset placed in service 0.875 of a year before the fiscal
/// year end has periods 0-0.875, 0.875-1.875, ... Each period's
/// depreciation is factor/life of the book value, pro rata for partial
/// periods, switching to straight line over the remaining life once that
/// is larger (unless switch is 1). Reproduces the help's ten-year table.
fn vdb(c: &Call) -> Value {
    let (cost, salvage, life) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
    let (start, end) = (tri!(c.num(3)), tri!(c.num(4)));
    let factor = tri!(c.num_or(5, 2.0));
    let no_switch = tri!(c.num_or(6, 0.0)) != 0.0;
    if life <= 0.0 || start < 0.0 || end < start || start > life || factor <= 0.0 {
        return Value::Err;
    }
    let end = end.min(life);
    let frac = if start.fract() != 0.0 {
        start.fract()
    } else if end.fract() != 0.0 {
        end.fract()
    } else {
        1.0
    };
    let rate = factor / life;
    let (mut book, mut t, mut total) = (cost, 0.0, 0.0);
    let mut straight = false;
    let mut first = true;
    while t < life - 1e-12 && t < end - 1e-12 {
        let len = if first { frac } else { 1.0f64.min(life - t) };
        first = false;
        let next = t + len;
        let remaining = book - salvage;
        let db = (book * rate * len).min(remaining.max(0.0));
        let sl = remaining / (life - t) * len;
        let dep = if straight || (!no_switch && sl > db) {
            straight = true;
            sl
        } else {
            db
        };
        // The part of this period inside start..end.
        let overlap = (end.min(next) - start.max(t)).max(0.0);
        total += dep * overlap / len;
        book -= dep;
        t = next;
    }
    Value::number(total)
}
