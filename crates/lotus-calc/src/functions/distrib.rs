//! Probability distributions, statistical tests and @REGRESSION.
//!
//! The arguments and their `type` codes follow 1-2-3's help. The gamma,
//! beta and binomial functions, and the search that inverts @CHIDIST,
//! @TDIST and @FDIST, are 1-2-3's own (see [`super::nr`]), so results
//! agree with 1-2-3 9.8 to the last bit or so, not only to the help's
//! digits.

use super::math::erf;
use super::nr::{betai, bico, factln, gammp, gammq, invert};
use super::{mean, variance, Call};
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        // @BINOMIAL(trials;successes;p;[type]): 0 exactly, 1 at most, 2 at least.
        "BINOMIAL" => {
            let (n, k, p) = (
                tri!(c.num(0)).trunc(),
                tri!(c.num(1)).trunc(),
                tri!(c.num(2)),
            );
            let ty = tri!(c.num_or(3, 0.0)) as i64;
            if n < 0.0 || k < 0.0 || k > n || !(0.0..=1.0).contains(&p) || !(0..=2).contains(&ty) {
                return Value::Err;
            }
            match binomial(n, k, p, ty) {
                Some(v) => Value::number(v),
                None => Value::Err,
            }
        }
        // The largest k with P(X <= k) <= alpha... as 1-2-3 words it; its
        // example (100; 0.85; 0.01) = 76 is the smallest k with
        // P(X <= k) >= alpha, which is what is computed.
        "CRITBINOMIAL" => {
            let (n, p, alpha) = (tri!(c.num(0)).trunc(), tri!(c.num(1)), tri!(c.num(2)));
            if n < 0.0 || !(0.0..=1.0).contains(&p) || !(0.0..=1.0).contains(&alpha) {
                return Value::Err;
            }
            // As 1-2-3 does it: @BINOMIAL(n;k;p;1) for k = 0, 1, ...
            let mut k = 0.0;
            loop {
                let Some(cum) = binomial(n, k, p, 1) else {
                    return Value::Err;
                };
                if cum >= alpha || k >= n {
                    return Value::Number(k);
                }
                k += 1.0;
            }
        }
        // @CHIDIST(x;df;[type]): 0 = upper-tail probability of x, 1 = the
        // x for upper-tail probability x.
        "CHIDIST" => {
            let (x, df) = (tri!(c.num(0)), tri!(c.num(1)).trunc());
            let inverse = tri!(c.num_or(2, 0.0)) != 0.0;
            if df < 1.0 {
                return Value::Err;
            }
            let a = df / 2.0;
            if inverse {
                // Solved for x / 2, the gamma function's own variable.
                inverse_of(|h| gammq(a, h), x, x, 2.0)
            } else if x < 0.0 {
                Value::Err
            } else {
                opt(gammq(a, x / 2.0))
            }
        }
        "FDIST" => {
            let (x, d1, d2) = (
                tri!(c.num(0)),
                tri!(c.num(1)).trunc(),
                tri!(c.num(2)).trunc(),
            );
            let inverse = tri!(c.num_or(3, 0.0)) != 0.0;
            if d1 < 1.0 || d2 < 1.0 {
                return Value::Err;
            }
            let upper = |f: f64| f_upper(f, d1, d2);
            if inverse {
                inverse_of(upper, x, x, 1.0)
            } else if x < 0.0 {
                Value::Err
            } else {
                opt(upper(x))
            }
        }
        // @TDIST(x;df;[type];[tails]): tails 2 (default) or 1.
        "TDIST" => {
            let (x, df) = (tri!(c.num(0)), tri!(c.num(1)).trunc());
            let inverse = tri!(c.num_or(2, 0.0)) != 0.0;
            let tails = tri!(c.num_or(3, 2.0));
            if df < 1.0 || (tails != 1.0 && tails != 2.0) {
                return Value::Err;
            }
            if inverse {
                // One tail: 1-2-3 doubles the probability after checking it,
                // so @TDIST(0.5;df;1;1) searches for 1 (and ends near 0).
                inverse_of(|t| t_two_tailed(t, df), x, x * (3.0 - tails), 1.0)
            } else {
                opt(t_two_tailed(x, df).map(|p| if tails == 1.0 { p / 2.0 } else { p }))
            }
        }
        // @NORMAL(x;[mean];[std];[type]): 0 cdf, 1 inverse, 2 density. A
        // negative x is taken as its absolute value (help).
        "NORMAL" => {
            let x = tri!(c.num(0));
            let (m, s) = (tri!(c.num_or(1, 0.0)), tri!(c.num_or(2, 1.0)));
            let ty = tri!(c.num_or(3, 0.0)) as i64;
            if s <= 0.0 {
                return Value::Err;
            }
            match ty {
                // The help says a negative x is made positive; 1-2-3 9.8
                // does not (@NORMAL(-1) = 0.1587).
                0 => Value::number(lotus_normal((x - m) / s)),
                1 => match lotus_normal_inv(x) {
                    Some(z) => Value::number(m + s * z),
                    None => Value::Err,
                },
                2 => {
                    let z = (x - m) / s;
                    Value::number((-z * z / 2.0).exp() / (s * (2.0 * std::f64::consts::PI).sqrt()))
                }
                _ => Value::Err,
            }
        }
        "NORMSINV" => match lotus_normal_inv(tri!(c.num(0))) {
            Some(z) => Value::number(z),
            None => Value::Err,
        },
        "LOGNORMDIST" => {
            let (x, m, s) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            if x <= 0.0 || s <= 0.0 {
                return Value::Err;
            }
            Value::number(lotus_normal((x.ln() - m) / s))
        }
        "LOGINV" => {
            let (p, m, s) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            match lotus_normal_inv(p) {
                Some(z) if s > 0.0 => Value::number((m + s * z).exp()),
                _ => Value::Err,
            }
        }
        // @CONFIDENCE(alpha;std;size): z(1 - alpha/2) * std / sqrt(size).
        "CONFIDENCE" => {
            let (a, s, n) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)).trunc());
            match lotus_normal_inv(1.0 - a / 2.0) {
                Some(z) if s > 0.0 && n >= 1.0 => Value::number(z * s / n.sqrt()),
                _ => Value::Err,
            }
        }
        // @EXPONDIST(x;lambda;type): 0 density, 1 cdf.
        "EXPONDIST" => {
            let (x, l) = (tri!(c.num(0)), tri!(c.num(1)));
            let ty = tri!(c.num(2)) as i64;
            if x < 0.0 || l <= 0.0 {
                return Value::Err;
            }
            Value::number(match ty {
                0 => l * (-l * x).exp(),
                1 => 1.0 - (-l * x).exp(),
                _ => return Value::Err,
            })
        }
        // @WEIBULL(x;alpha;beta;type): 0 density, 1 cdf; negative x gives 0.
        "WEIBULL" => {
            let (x, a, b) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let ty = tri!(c.num(3)) as i64;
            if a <= 0.0 || b <= 0.0 {
                return Value::Err;
            }
            if x < 0.0 {
                return Value::Number(0.0);
            }
            let t = (x / b).powf(a);
            Value::number(match ty {
                0 => a / b.powf(a) * x.powf(a - 1.0) * (-t).exp(),
                1 => 1.0 - (-t).exp(),
                _ => return Value::Err,
            })
        }
        // @GAMMAI(a;x;[complement]): P(a,x), or Q = 1 - P.
        "GAMMAI" => {
            let (a, x) = (tri!(c.num(0)), tri!(c.num(1)));
            let comp = tri!(c.num_or(2, 0.0)) != 0.0;
            if a <= 0.0 || x < 0.0 {
                return Value::Err;
            }
            opt(if comp { gammq(a, x) } else { gammp(a, x) })
        }
        "BETAI" => {
            let (a, b, x) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            if !(0.0..=1.0).contains(&x) || a <= 0.0 || b <= 0.0 {
                return Value::Err;
            }
            opt(betai(a, b, x))
        }
        "HYPGEOMDIST" => {
            let (k, n, kk, nn) = (
                tri!(c.num(0)).trunc(),
                tri!(c.num(1)).trunc(),
                tri!(c.num(2)).trunc(),
                tri!(c.num(3)).trunc(),
            );
            if k < 0.0 || k > n || k > kk || n > nn || kk > nn || n - k > nn - kk {
                return Value::Err;
            }
            match (bico(kk, k), bico(nn - kk, n - k), bico(nn, n)) {
                (Some(a), Some(b), Some(d)) => Value::number(a * b / d),
                _ => Value::Err,
            }
        }
        // @NEGBINOMDIST(failures;successes;p): C(f+s-1, s-1) p^s (1-p)^f.
        "NEGBINOMDIST" => {
            let (f, s, p) = (
                tri!(c.num(0)).trunc(),
                tri!(c.num(1)).trunc(),
                tri!(c.num(2)),
            );
            if f < 0.0 || s < 1.0 || !(0.0..=1.0).contains(&p) {
                return Value::Err;
            }
            match bico(f + s - 1.0, s - 1.0) {
                Some(b) => Value::number(b * p.powf(s) * (1.0 - p).powf(f)),
                None => Value::Err,
            }
        }
        // @POISSON(x;mean;[cumulative]).
        "POISSON" => {
            // The help says mean is cut to a whole number; 1-2-3 9.8
            // uses it as given (@POISSON(3;2.5) = 0.2138).
            // The mean must be above 0.
            let (x, m) = (tri!(c.num(0)), tri!(c.num(1)));
            let cumulative = tri!(c.num_or(2, 0.0)) != 0.0;
            if x < 0.0 || m <= 0.0 {
                return Value::Err;
            }
            if cumulative {
                opt(gammq((x + 1.0).trunc(), m))
            } else {
                let x = x.trunc();
                match factln(x) {
                    Some(f) => Value::number((-m).exp() * m.powf(x) / f.exp()),
                    None => Value::Err,
                }
            }
        }
        // @ZTEST(range1;mean1;std1;[tails];[range2];[mean2];[std2]).
        "ZTEST" => {
            let a = tri!(c.range_numbers(0, false));
            let (m1, s1) = (tri!(c.num(1)), tri!(c.num(2)));
            let tails = tri!(c.num_or(3, 2.0));
            if a.is_empty() || s1 <= 0.0 {
                return Value::Err;
            }
            let z = if c.n() > 4 {
                let b = tri!(c.range_numbers(4, false));
                let (m2, s2) = (tri!(c.num_or(5, 0.0)), tri!(c.num_or(6, 1.0)));
                if b.is_empty() || s2 <= 0.0 {
                    return Value::Err;
                }
                (mean(&a) - mean(&b) - (m1 - m2))
                    / (s1 * s1 / a.len() as f64 + s2 * s2 / b.len() as f64).sqrt()
            } else {
                (mean(&a) - m1) / (s1 / (a.len() as f64).sqrt())
            };
            let one = 1.0 - norm_cdf(z.abs());
            Value::number(if tails == 1.0 { one } else { 2.0 * one })
        }
        // @TTEST(range1;range2;[type];[tails]): 0 equal variances, 1
        // unequal (Welch), 2 paired.
        "TTEST" => {
            let ty = tri!(c.num_or(2, 0.0)) as i64;
            let tails = tri!(c.num_or(3, 2.0));
            let (t, df) = match ty {
                2 => {
                    let p = tri!(c.pairs(0, 1));
                    let d: Vec<f64> = p.iter().map(|(x, y)| x - y).collect();
                    let n = d.len() as f64;
                    if n < 2.0 {
                        return Value::Err;
                    }
                    (mean(&d) / (variance(&d, true) / n).sqrt(), n - 1.0)
                }
                0 | 1 => {
                    let a = tri!(c.range_numbers(0, false));
                    let b = tri!(c.range_numbers(1, false));
                    let (n1, n2) = (a.len() as f64, b.len() as f64);
                    if n1 < 2.0 || n2 < 2.0 {
                        return Value::Err;
                    }
                    let (v1, v2) = (variance(&a, true), variance(&b, true));
                    let diff = mean(&a) - mean(&b);
                    if ty == 0 {
                        let pooled = ((n1 - 1.0) * v1 + (n2 - 1.0) * v2) / (n1 + n2 - 2.0);
                        (
                            diff / (pooled * (1.0 / n1 + 1.0 / n2)).sqrt(),
                            n1 + n2 - 2.0,
                        )
                    } else {
                        let (q1, q2) = (v1 / n1, v2 / n2);
                        let df = (q1 + q2).powi(2) / (q1 * q1 / (n1 - 1.0) + q2 * q2 / (n2 - 1.0));
                        (diff / (q1 + q2).sqrt(), df)
                    }
                }
                _ => return Value::Err,
            };
            opt(t_two_tailed(t, df).map(|p| if tails == 1.0 { p / 2.0 } else { p }))
        }
        // @FTEST: the two-tailed probability that the variances differ.
        "FTEST" => {
            let a = tri!(c.range_numbers(0, false));
            let b = tri!(c.range_numbers(1, false));
            if a.len() < 2 || b.len() < 2 {
                return Value::Err;
            }
            let (v1, v2) = (variance(&a, true), variance(&b, true));
            if v1 == 0.0 || v2 == 0.0 {
                return Value::Err;
            }
            let (d1, d2) = ((a.len() - 1) as f64, (b.len() - 1) as f64);
            let p = tri!(opt(f_upper(v1 / v2, d1, d2)).as_number());
            Value::number(2.0 * p.min(1.0 - p))
        }
        // @CHITEST(range1;[range2]): one range = test for independence of a
        // contingency table; two = goodness of fit (observed, expected).
        "CHITEST" => {
            let r = tri!(c.range(0));
            let (rows, cols) = (r.rows() as usize, r.cols() as usize);
            let obs = tri!(super::column_order(r)
                .map(|at| c.eng.value(at).as_number())
                .collect::<Result<Vec<_>, _>>());
            let (chi, df) = if c.n() > 1 {
                let exp = tri!(c.grid(1));
                if exp.len() != obs.len() {
                    return Value::Err;
                }
                let mut chi = 0.0;
                for (o, e) in obs.iter().zip(&exp) {
                    let e = tri!(e.as_number());
                    if e == 0.0 {
                        return Value::Err;
                    }
                    chi += (o - e).powi(2) / e;
                }
                let df = if rows > 1 && cols > 1 {
                    (rows - 1) * (cols - 1)
                } else {
                    obs.len() - 1
                };
                (chi, df as f64)
            } else {
                if rows < 2 || cols < 2 {
                    return Value::Err;
                }
                // column_order: index = col * rows + row
                let total: f64 = obs.iter().sum();
                let row_sum = |i: usize| (0..cols).map(|j| obs[j * rows + i]).sum::<f64>();
                let col_sum = |j: usize| (0..rows).map(|i| obs[j * rows + i]).sum::<f64>();
                let mut chi = 0.0;
                for i in 0..rows {
                    for j in 0..cols {
                        let e = row_sum(i) * col_sum(j) / total;
                        chi += (obs[j * rows + i] - e).powi(2) / e;
                    }
                }
                (chi, ((rows - 1) * (cols - 1)) as f64)
            };
            if df < 1.0 {
                return Value::Err;
            }
            opt(gammq(df / 2.0, chi / 2.0))
        }
        // @PROB(x-range;prob-range;lower;[upper]).
        "PROB" => {
            let p = tri!(c.pairs(0, 1));
            let lo = tri!(c.num(2));
            let hi = tri!(c.num_or(3, lo));
            let total: f64 = p.iter().map(|q| q.1).sum();
            if (total - 1.0).abs() > 1e-9 || p.iter().any(|q| !(0.0..=1.0).contains(&q.1)) {
                return Value::Err;
            }
            Value::number(
                p.iter()
                    .filter(|(x, _)| *x >= lo && *x <= hi)
                    .map(|q| q.1)
                    .sum(),
            )
        }
        "REGRESSION" => regression(c),
        _ => super::NOT_MINE,
    }
}

/// The standard normal distribution as 1-2-3 9.8 calculates it for
/// @NORMAL and @LOGNORMDIST: Abramowitz & Stegun 26.2.17 (within 7.5e-8,
/// as the help says), with sqrt(2 pi) taken as 2.50662827465. Matches
/// 1-2-3's results under Wine to the last bit or one unit of it.
pub(crate) fn lotus_normal(x: f64) -> f64 {
    const B: [f64; 5] = [
        0.319381530,
        -0.356563782,
        1.781477937,
        -1.821255978,
        1.330274429,
    ];
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.2316419 * a);
    let s = t * (B[0] + t * (B[1] + t * (B[2] + t * (B[3] + t * B[4]))));
    let q = (-(a * a / 2.0)).exp() / 2.50662827465 * s;
    if x >= 0.0 {
        1.0 - q
    } else {
        q
    }
}

/// @NORMAL's inverse as 1-2-3 9.8 finds it (main123w.dll 0x3c13268): p
/// up to 0.5 is folded to 1 - p (and the answer negated), then [0, 10] is halved until
/// [`lotus_normal`] is within 1e-10 of p (at most 100 times); failing
/// that, Abramowitz & Stegun 26.2.23 on p as it stands. For p = 0.5 the
/// search fails (lotus_normal(0) is just above 0.5) and the formula gives
/// 1.0100667546808495e-7, as 1-2-3 does. ERR unless 0 < p < 1.
pub(crate) fn lotus_normal_inv(p: f64) -> Option<f64> {
    use crate::eval::fuzzy_cmp;
    use std::cmp::Ordering::{Greater, Less};
    if p <= 0.0 || p.is_nan() || fuzzy_cmp(p, 1.0) != Some(Less) {
        return None;
    }
    let lower = fuzzy_cmp(p, 0.5) != Some(Greater);
    let p = if lower { 1.0 - p } else { p };
    let (mut lo, mut hi) = (0.0, 10.0);
    let mut found = None;
    for _ in 0..100 {
        let mid = (hi - lo) / 2.0 + lo;
        let d = lotus_normal(mid) - p;
        if fuzzy_cmp(d.abs(), 1e-10) == Some(Less) {
            found = Some(mid);
            break;
        }
        if d > 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let x = found.unwrap_or_else(|| {
        let t = (1.0 / (p * p)).ln().sqrt();
        let t2 = t * t;
        let num = 2.515517 + 0.802853 * t + 0.010328 * t2;
        let den = 1.432788 * t + 0.189269 * t2 + 0.001308 * t2 * t + 1.0;
        t - num / den
    });
    Some(if lower { -x } else { x })
}

pub(crate) fn norm_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

/// A result that 1-2-3 gives as ERR when it could not be computed.
fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Err, Value::number)
}

/// @BINOMIAL as 1-2-3 computes it: type 0 bico(n,k) p^k (1-p)^(n-k), 2
/// P(X >= k) = I_p(k, n-k+1), 1 P(X <= k) = type 0 + 1 - type 2.
fn binomial(n: f64, k: f64, p: f64, ty: i64) -> Option<f64> {
    let pmf = || Some(bico(n, k)? * p.powf(k) * (1.0 - p).powf(n - k));
    let at_least = || {
        if k == 0.0 {
            Some(1.0)
        } else {
            betai(k, n - k + 1.0, p)
        }
    };
    match ty {
        0 => pmf(),
        2 => at_least(),
        _ => Some(pmf()? + (1.0 - at_least()?)),
    }
}

/// P(|T| > t) for Student's t with df degrees of freedom.
fn t_two_tailed(t: f64, df: f64) -> Option<f64> {
    betai(df / 2.0, 0.5, df / (df + t * t))
}

/// P(F > f) for the F distribution.
fn f_upper(f: f64, d1: f64, d2: f64) -> Option<f64> {
    if f <= 0.0 {
        return Some(1.0);
    }
    betai(d2 / 2.0, d1 / 2.0, d2 / (d2 + d1 * f))
}

/// The x where the decreasing `f` is `target`, times `scale`. As in
/// 1-2-3, the probability argument `p` is checked first: ERR for p <= 0
/// or p > 1, and 0 for p = 1.
fn inverse_of(f: impl Fn(f64) -> Option<f64>, p: f64, target: f64, scale: f64) -> Value {
    if p <= 0.0 || p > 1.0 {
        Value::Err
    } else if p == 1.0 {
        Value::Number(0.0)
    } else {
        opt(invert(f, target).map(|x| x * scale))
    }
}

/// @REGRESSION(x-range;y-range;attribute;[compute]): least squares.
/// Attributes: 1 constant, 2 standard error of the Y estimate, 3 R squared,
/// 4 observations, 5 degrees of freedom, 101-175 coefficient k, 201-275
/// its standard error. compute 0 forces the line through the origin.
fn regression(c: &Call) -> Value {
    let xr = tri!(c.range(0));
    let ys = tri!(c.range_numbers(1, false));
    let attr = tri!(c.int(2));
    let with_const = tri!(c.num_or(3, 1.0)) != 0.0;
    let k = xr.cols() as usize;
    let n = ys.len();
    if xr.rows() as usize != n || n == 0 || k > 75 {
        return Value::Err;
    }
    // Design matrix rows: [1?, x1..xk].
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let mut row = Vec::new();
        if with_const {
            row.push(1.0);
        }
        for j in 0..k {
            let at = lotus_file::Address::new(
                xr.start.sheet,
                xr.start.col + j as u8,
                xr.start.row + i as u16,
            );
            row.push(tri!(c.eng.value(at).as_number()));
        }
        rows.push(row);
    }
    let p = rows[0].len();
    // Normal equations X'X b = X'y, solved with Gauss-Jordan (keeping the
    // inverse for the standard errors).
    let mut a = vec![vec![0.0; 2 * p]; p];
    let mut xty = vec![0.0; p];
    for (row, y) in rows.iter().zip(&ys) {
        for i in 0..p {
            xty[i] += row[i] * y;
            for j in 0..p {
                a[i][j] += row[i] * row[j];
            }
        }
    }
    for (i, r) in a.iter_mut().enumerate() {
        r[p + i] = 1.0;
    }
    for col in 0..p {
        let piv = (col..p).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()));
        let Some(piv) = piv else { return Value::Err };
        if a[piv][col].abs() < 1e-12 {
            return Value::Err;
        }
        a.swap(col, piv);
        let d = a[col][col];
        for v in a[col].iter_mut() {
            *v /= d;
        }
        for i in 0..p {
            if i != col {
                let f = a[i][col];
                if f != 0.0 {
                    let pivot_row = a[col].clone();
                    for (v, pv) in a[i].iter_mut().zip(&pivot_row) {
                        *v -= f * pv;
                    }
                }
            }
        }
    }
    let inv: Vec<Vec<f64>> = a.iter().map(|r| r[p..].to_vec()).collect();
    let b: Vec<f64> = (0..p)
        .map(|i| (0..p).map(|j| inv[i][j] * xty[j]).sum())
        .collect();
    let fitted: Vec<f64> = rows
        .iter()
        .map(|r| r.iter().zip(&b).map(|(x, w)| x * w).sum())
        .collect();
    let sse: f64 = fitted.iter().zip(&ys).map(|(f, y)| (y - f).powi(2)).sum();
    let my = mean(&ys);
    let sst: f64 = if with_const {
        ys.iter().map(|y| (y - my).powi(2)).sum()
    } else {
        ys.iter().map(|y| y * y).sum()
    };
    let df = n as f64 - p as f64;
    let se_y = if df > 0.0 { (sse / df).sqrt() } else { 0.0 };
    let off = usize::from(with_const);
    match attr {
        1 => Value::number(if with_const { b[0] } else { 0.0 }),
        2 => Value::number(se_y),
        3 => Value::number(if sst == 0.0 { 1.0 } else { 1.0 - sse / sst }),
        4 => Value::Number(n as f64),
        5 => Value::Number(df),
        101..=175 if (attr - 101) < k as i64 => Value::number(b[off + (attr - 101) as usize]),
        201..=275 if (attr - 201) < k as i64 => {
            let i = off + (attr - 201) as usize;
            Value::number(se_y * inv[i][i].sqrt())
        }
        _ => Value::Err,
    }
}
