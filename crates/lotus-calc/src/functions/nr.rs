//! The numerical routines behind 1-2-3 9.8's statistical @functions.
//!
//! They are those of Numerical Recipes in C, first edition (1988): the
//! six-term `gammln` (its coefficients 76.18009173 ... -5.36382e-06 and
//! 2.50662827465 are at file offset 0x227278 of main123w.dll), `gser`,
//! `gcf`, `betai` and `betacf` with ITMAX 100 and EPS 3e-7, `factln`,
//! `bico` and `erfc` through the incomplete gamma function. Each step is
//! written in the order 1-2-3's code does it (`bt * (cf / a)`, not
//! `bt * cf / a`), so the results agree with 1-2-3 to the last bit, error
//! of the approximation included: @GAMMA(5) is 23.9999999962168 there.
//! `None` is a failure that 1-2-3 reports as ERR.

use crate::eval::fuzzy_cmp;
use std::cmp::Ordering;
use std::f64::consts::PI;

/// 1-2-3's own comparisons, which are fuzzy (see [`fuzzy_cmp`]).
fn lt(a: f64, b: f64) -> bool {
    fuzzy_cmp(a, b) == Some(Ordering::Less)
}
fn gt(a: f64, b: f64) -> bool {
    fuzzy_cmp(a, b) == Some(Ordering::Greater)
}
fn eq(a: f64, b: f64) -> bool {
    fuzzy_cmp(a, b) == Some(Ordering::Equal)
}

const ITMAX: usize = 100;
const EPS: f64 = 3e-7;

/// ln Γ(x), good to about 2e-10 for x > 1 (also used as is for 0 < x <
/// 1). Below 0, 1-2-3 reflects: with z = 1 - x, ln(πz) - (ln Γ(z + 1) +
/// ln sin(πz)), which is NaN (ERR) where sin(πz) < 0; ERR at 0.
pub(crate) fn gammln(xx: f64) -> f64 {
    if xx < 0.0 {
        let z = 1.0 - xx;
        return (PI * z).ln() - (series(z + 1.0) + (PI * z).sin().ln());
    }
    if xx == 0.0 {
        return f64::NAN;
    }
    series(xx)
}

fn series(xx: f64) -> f64 {
    const COF: [f64; 6] = [
        76.18009173,
        -86.50532033,
        24.01409822,
        -1.231739516,
        0.120858003e-2,
        -0.536382e-5,
    ];
    let mut x = xx - 1.0;
    let mut tmp = x + 5.5;
    tmp -= (x + 0.5) * tmp.ln();
    let mut ser = 1.0;
    for c in COF {
        x += 1.0;
        ser += c / x;
    }
    -tmp + (2.50662827465 * ser).ln()
}

/// P(a, x) by its series (x < a + 1).
fn gser(a: f64, x: f64) -> Option<f64> {
    let gln = gammln(a);
    if x <= 0.0 {
        return (x == 0.0).then_some(0.0);
    }
    let mut ap = a;
    let mut del = 1.0 / a;
    let mut sum = del;
    for _ in 0..ITMAX {
        ap += 1.0;
        del *= x / ap;
        sum += del;
        if del.abs() < sum.abs() * EPS {
            return Some(sum * (-x + a * x.ln() - gln).exp());
        }
    }
    None
}

/// Q(a, x) by its continued fraction (x >= a + 1).
fn gcf(a: f64, x: f64) -> Option<f64> {
    let gln = gammln(a);
    let (mut gold, mut fac, mut b1, mut b0, mut a0, mut a1) = (0.0, 1.0, 1.0, 0.0, 1.0, x);
    for n in 1..=ITMAX {
        let an = n as f64;
        let ana = an - a;
        a0 = (a1 + a0 * ana) * fac;
        b0 = (b1 + b0 * ana) * fac;
        let anf = an * fac;
        a1 = x * a0 + anf * a1;
        b1 = x * b0 + anf * b1;
        if a1 != 0.0 {
            fac = 1.0 / a1;
            let g = b1 * fac;
            if ((g - gold) / g).abs() < EPS {
                return Some((-x + a * x.ln() - gln).exp() * g);
            }
            gold = g;
        }
    }
    None
}

/// The regularised incomplete gamma P(a, x).
pub(crate) fn gammp(a: f64, x: f64) -> Option<f64> {
    if lt(x, a + 1.0) {
        gser(a, x)
    } else {
        Some(1.0 - gcf(a, x)?)
    }
}

/// Q(a, x) = 1 - P(a, x).
pub(crate) fn gammq(a: f64, x: f64) -> Option<f64> {
    if lt(x, a + 1.0) {
        Some(1.0 - gser(a, x)?)
    } else {
        gcf(a, x)
    }
}

/// erfc(x) = Q(1/2, x²), and 2 - that for negative x.
pub(crate) fn erfc(x: f64) -> Option<f64> {
    let q = gammq(0.5, x.abs() * x.abs())?;
    Some(if x < 0.0 { 2.0 - q } else { q })
}

/// The continued fraction of the incomplete beta function.
fn betacf(a: f64, b: f64, x: f64) -> Option<f64> {
    let (mut bm, mut az, mut am) = (1.0, 1.0, 1.0);
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut bz = 1.0 - (x / qap) * qab;
    for m in 1..=ITMAX {
        let em = m as f64;
        let tem = em + em;
        let d = em * (b - em) * (x / ((qam + tem) * (a + tem)));
        let ap = d * am + az;
        let bp = d * bm + bz;
        let d = -(a + em) * (qab + em) * (x / ((qap + tem) * (a + tem)));
        let app = d * az + ap;
        let bpp = d * bz + bp;
        let aold = az;
        am = ap / bpp;
        bm = bp / bpp;
        az = app / bpp;
        bz = 1.0;
        if (az - aold).abs() < EPS * az.abs() {
            return Some(az);
        }
    }
    None
}

/// The regularised incomplete beta I_x(a, b); x outside 0..1 is ERR.
/// An x within 2^-52 of 1 counts as 1, as 1-2-3 compares.
pub(crate) fn betai(a: f64, b: f64, x: f64) -> Option<f64> {
    if x < 0.0 || x.is_nan() || gt(x, 1.0) {
        return None;
    }
    let bt = if x == 0.0 || eq(x, 1.0) {
        0.0
    } else {
        (gammln(a + b) - gammln(a) - gammln(b) + x.ln() * a + (1.0 - x).ln() * b).exp()
    };
    if lt(x, (a + 1.0) / (a + b + 2.0)) {
        Some(bt * (betacf(a, b, x)? / a))
    } else {
        Some(1.0 - bt * (betacf(b, a, 1.0 - x)? / b))
    }
}

/// n!: exact to 32!, then exp(gammln(n + 1)); ERR below 0 or above 1754.
pub(crate) fn fact(n: f64) -> Option<f64> {
    let n = n.trunc();
    if !(0.0..=1754.0).contains(&n) {
        return None;
    }
    Some(if n < 33.0 {
        (2..=n as u64).map(|k| k as f64).product()
    } else {
        gammln(n + 1.0).exp()
    })
}

/// ln n!: ln of the exact product below 33, else gammln(n + 1).
pub(crate) fn factln(n: f64) -> Option<f64> {
    if n < 0.0 {
        None
    } else if n < 33.0 {
        Some(fact(n)?.ln())
    } else {
        Some(gammln(n.trunc() + 1.0))
    }
}

/// The binomial coefficient, rounded from exp of factlns as 1-2-3 does
/// (so not exact for large n).
pub(crate) fn bico(n: f64, k: f64) -> Option<f64> {
    let (n, k) = (n.trunc(), k.trunc());
    let f = factln(n)? - factln(k)? - factln(n - k)?;
    Some((f.exp() + 0.5).trunc())
}

/// Γ(x): exp(gammln(x)), with the reflection formula below 0; ERR at 0
/// and the negative integers.
pub(crate) fn gamma(x: f64) -> Option<f64> {
    if !gamma_defined(x) {
        return None;
    }
    Some(if x < 0.0 {
        PI / (PI * x).sin() / gammln(1.0 - x).exp()
    } else {
        gammln(x).exp()
    })
}

/// Whether 1-2-3 takes x as an argument of Γ: not 0 or a negative integer.
pub(crate) fn gamma_defined(x: f64) -> bool {
    !(x == 0.0 || (x < 0.0 && x.trunc() == x))
}

/// The x > 0 where the decreasing `f` is within 1e-10 of `p`, found as
/// 1-2-3's @CHIDIST, @TDIST and @FDIST do: double from 1 until f(x) <= p
/// (at most 100 times), then halve the bracket (at most 100 times).
pub(crate) fn invert(f: impl Fn(f64) -> Option<f64>, p: f64) -> Option<f64> {
    let mut hi = 1.0;
    let mut bracketed = false;
    for _ in 0..ITMAX {
        if !gt(f(hi)?, p) {
            bracketed = true;
            break;
        }
        hi += hi;
    }
    if !bracketed {
        return None;
    }
    let mut lo = if !eq(hi, 1.0) { hi / 2.0 } else { 0.0 };
    let mut mid = (hi - lo) / 2.0 + lo;
    for _ in 0..ITMAX {
        let q = f(mid)?;
        if lt((q - p).abs(), 1e-10) {
            return Some(mid);
        }
        let other = if gt(q, p) {
            lo = mid;
            hi
        } else {
            hi = mid;
            lo
        };
        mid += (other - mid) / 2.0;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values 1-2-3 9.8 gave under Wine, to the last bit.
    #[test]
    fn as_1_2_3_computes_them() {
        assert_eq!(gammln(5.0).exp(), 23.9999999962168);
        assert_eq!(gammln(0.5), 0.5723649429133815);
        assert_eq!(gammln(-5.5), -4.5178321738206355);
        assert!(gammln(-0.5).is_nan());
        assert_eq!(gammp(2.0, 3.0), Some(0.8008517265129731));
        assert_eq!(gammq(3.0, 12.592 / 2.0), Some(0.049992458194836116));
        assert_eq!(betai(2.0, 3.0, 0.4), Some(0.5248000000173677));
        assert_eq!(betai(5.0, 0.5, 0.668271), Some(0.05001167282297167));
        let chi = |x: f64| gammq(3.0, x / 2.0);
        assert_eq!(
            invert(|h| chi(h + h), 0.05).map(|m| m + m),
            Some(12.591587245464325)
        );
    }
}
