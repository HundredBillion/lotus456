//! Mathematical @functions added after Release 2: inverse and hyperbolic
//! trigonometry, gamma and beta, combinatorics, rounding to multiples,
//! power series, error functions, number bases.

use super::{away, nr, num1, Call};
use crate::Value;
use std::f64::consts::PI;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        // Ranges as in the help: @ACOT 0..pi, @ACSC -pi/2..pi/2, @ASEC 0..pi.
        "ACOT" => num1(c, |x| PI / 2.0 - x.atan()),
        "ACOTH" => num1(c, |x| {
            if x.abs() <= 1.0 {
                f64::NAN
            } else {
                0.5 * ((x + 1.0) / (x - 1.0)).ln()
            }
        }),
        "ACSC" => num1(c, |x| {
            if x.abs() < 1.0 {
                f64::NAN
            } else {
                (1.0 / x).asin()
            }
        }),
        "ACSCH" => num1(c, |x| {
            if x == 0.0 {
                f64::NAN
            } else {
                (1.0 / x).asinh()
            }
        }),
        "ASEC" => num1(c, |x| {
            if x.abs() < 1.0 {
                f64::NAN
            } else {
                (1.0 / x).acos()
            }
        }),
        "ASECH" => num1(c, |x| {
            if x <= 0.0 || x > 1.0 {
                f64::NAN
            } else {
                (1.0 / x).acosh()
            }
        }),
        "COTH" => num1(c, |x| if x == 0.0 { f64::NAN } else { 1.0 / x.tanh() }),
        "CSCH" => num1(c, |x| if x == 0.0 { f64::NAN } else { 1.0 / x.sinh() }),
        "SECH" => num1(c, |x| 1.0 / x.cosh()),
        // e raised to -(x^2)
        "EXP2" => num1(c, |x| (-(x * x)).exp()),
        // 1-2-3's own approximations (see `nr`): @GAMMA(5) is 23.9999999962.
        "GAMMA" => num1(c, |x| nr::gamma(x).unwrap_or(f64::NAN)),
        "GAMMALN" => num1(c, |x| {
            if nr::gamma_defined(x) {
                nr::gammln(x)
            } else {
                f64::NAN
            }
        }),
        "FACTLN" => num1(c, |x| nr::factln(x).unwrap_or(f64::NAN)),
        // exp of the gammlns, or the gammas where that fails.
        "BETA" => {
            let (z, w) = (tri!(c.num(0)), tri!(c.num(1)));
            if ![z, w, z + w].iter().all(|&x| nr::gamma_defined(x)) {
                return Value::Err;
            }
            let b = (nr::gammln(z) + nr::gammln(w) - nr::gammln(z + w)).exp();
            if b.is_finite() {
                return Value::Number(b);
            }
            match (nr::gamma(z), nr::gamma(w), nr::gamma(z + w)) {
                (Some(a), Some(b), Some(c)) => Value::number(a * b / c),
                _ => Value::Err,
            }
        }
        "COMBIN" | "PERMUT" => {
            let (n, r) = (tri!(c.num(0)).trunc(), tri!(c.num(1)).trunc());
            if n < 0.0 || r < 0.0 || r > n {
                return Value::Err;
            }
            // Rounded from exp of factlns, as 1-2-3 does.
            let v = if name == "PERMUT" {
                nr::factln(n)
                    .zip(nr::factln(n - r))
                    .map(|(a, b)| ((a - b).exp() + 0.5).trunc())
            } else {
                nr::bico(n, r)
            };
            v.map_or(Value::Err, Value::number)
        }
        // @MODULO: x - y*@ROUNDDOWN(x/y), the sign of y (help).
        "MODULO" => {
            let (x, y) = (tri!(c.num(0)), tri!(c.num(1)));
            if y == 0.0 {
                Value::Err
            } else {
                Value::number(x - y * (x / y).floor())
            }
        }
        // @ROUNDM(x;multiple;[direction]): 1 up, 0 nearest, -1 down (away
        // from / toward zero, since x and multiple share a sign).
        "ROUNDM" => {
            let (x, m, dir) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num_or(2, 0.0)));
            if m == 0.0 || (x != 0.0 && x.signum() != m.signum()) {
                return Value::Err;
            }
            let q = x / m;
            // Remove binary noise such as 25.37/0.05 = 507.39999999999998.
            let q = (q * 1e9).round() / 1e9;
            let k = match dir {
                d if d > 0.0 => q.abs().ceil() * q.signum(),
                d if d < 0.0 => q.trunc(),
                _ => away(q),
            };
            Value::number(k * m)
        }
        // @SERIESSUM(x;n;m;coefficients): sum of a_i * x^(n + i*m).
        "SERIESSUM" => {
            let (x, n, m) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            let coeffs = tri!(c.range_numbers(3, false));
            let mut total = 0.0;
            for (i, a) in coeffs.iter().enumerate() {
                total += a * x.powf(n + i as f64 * m);
            }
            Value::number(total)
        }
        "FISHER" => num1(c, |x| {
            if x <= -1.0 || x >= 1.0 {
                f64::NAN
            } else {
                0.5 * ((1.0 + x) / (1.0 - x)).ln()
            }
        }),
        "FISHERINV" => num1(c, f64::tanh),
        "STANDARDIZE" => {
            let (x, m, s) = (tri!(c.num(0)), tri!(c.num(1)), tri!(c.num(2)));
            if s <= 0.0 {
                Value::Err
            } else {
                Value::number((x - m) / s)
            }
        }
        // @ERF(lower;[upper]): erf(lower) without upper, else erf(upper) - erf(lower).
        // Through 1-2-3's erfc (see `nr`): erf = 1 - erfc.
        "ERF" => {
            let lo = tri!(c.num(0));
            let v = if c.n() > 1 {
                let hi = tri!(c.num(1));
                nr::erfc(lo).zip(nr::erfc(hi)).map(|(a, b)| a - b)
            } else {
                nr::erfc(lo).map(|e| 1.0 - e)
            };
            v.map_or(Value::Err, Value::number)
        }
        "ERFC" => num1(c, |x| nr::erfc(x).unwrap_or(f64::NAN)),
        // Derivative of erf: e^(-x^2) * 2/sqrt(pi), in that order as 1-2-3.
        "ERFD" => num1(c, |x| (-(x * x)).exp() * std::f64::consts::FRAC_2_SQRT_PI),
        "SUMPOSITIVE" | "SUMNEGATIVE" => {
            let v = tri!(c.values(false));
            let pos = name == "SUMPOSITIVE";
            Value::number(
                v.iter()
                    .filter(|&&x| if pos { x > 0.0 } else { x < 0.0 })
                    .sum(),
            )
        }
        "BESSELI" | "BESSELJ" | "BESSELK" | "BESSELY" => {
            let (x, n) = (tri!(c.num(0)), tri!(c.num(1)).trunc());
            if n < 0.0 {
                return Value::Err;
            }
            let n = n as i32;
            Value::number(match name {
                "BESSELJ" => bessel_j(n, x),
                "BESSELY" if x > 0.0 => bessel_y(n, x),
                "BESSELI" => bessel_i(n, x),
                "BESSELK" if x > 0.0 => bessel_k(n, x),
                _ => f64::NAN,
            })
        }
        _ => super::NOT_MINE,
    }
}

/// erf to about 1e-15 (series for small |x|, continued fraction for large).
pub(crate) fn erf(x: f64) -> f64 {
    if x.abs() < 2.5 {
        // Maclaurin series: 2/sqrt(pi) * sum (-1)^n x^(2n+1) / (n! (2n+1))
        let mut term = x;
        let mut sum = x;
        let x2 = x * x;
        for n in 1..200 {
            term *= -x2 / n as f64;
            let add = term / (2 * n + 1) as f64;
            sum += add;
            if add.abs() < 1e-17 * sum.abs() {
                break;
            }
        }
        2.0 / PI.sqrt() * sum
    } else {
        x.signum() * (1.0 - erfc_large(x.abs()))
    }
}

/// erfc(x) for x >= 2.5 by Lentz's continued fraction.
fn erfc_large(x: f64) -> f64 {
    // erfc(x) = exp(-x^2)/sqrt(pi) * 1/(x + 1/2/(x + 1/(x + 3/2/(x + ...))))
    let mut f = x;
    let tiny = 1e-300;
    let (mut c, mut d) = (x, 0.0);
    for n in 1..500 {
        let a = n as f64 / 2.0;
        d = x + a * d;
        d = if d.abs() < tiny { tiny } else { d };
        c = x + a / c;
        c = if c.abs() < tiny { tiny } else { c };
        d = 1.0 / d;
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() < 1e-16 {
            break;
        }
    }
    (-(x * x)).exp() / PI.sqrt() / f
}

// Bessel functions of integer order (Numerical Recipes style; accurate to
// well beyond the six digits 1-2-3's help quotes).

fn bessel_j0(x: f64) -> f64 {
    series_j(0, x)
}

/// J_n(x) by its power series for moderate x, asymptotic form for large x.
fn series_j(n: i32, x: f64) -> f64 {
    if x.abs() > 25.0 {
        let w = x.abs() - (n as f64 / 2.0 + 0.25) * PI;
        let v = (2.0 / (PI * x.abs())).sqrt() * w.cos();
        return if x < 0.0 && n % 2 == 1 { -v } else { v };
    }
    let half = x / 2.0;
    let mut term = half.powi(n) / (1..=n).map(f64::from).product::<f64>();
    let mut sum = term;
    for k in 1..300 {
        term *= -(half * half) / (k as f64 * (k + n) as f64);
        sum += term;
        if term.abs() < 1e-17 * sum.abs().max(1e-300) {
            break;
        }
    }
    sum
}

fn bessel_j(n: i32, x: f64) -> f64 {
    if n == 0 {
        bessel_j0(x)
    } else {
        series_j(n, x)
    }
}

fn bessel_i(n: i32, x: f64) -> f64 {
    let half = x / 2.0;
    let mut term = half.powi(n) / (1..=n).map(f64::from).product::<f64>();
    let mut sum = term;
    for k in 1..500 {
        term *= (half * half) / (k as f64 * (k + n) as f64);
        sum += term;
        if term.abs() < 1e-17 * sum.abs() {
            break;
        }
    }
    sum
}

const EULER: f64 = 0.577_215_664_901_532_9;

/// Y_n by the series for Y_0 and Y_1 and the upward recurrence.
fn bessel_y(n: i32, x: f64) -> f64 {
    let y0 = {
        if x > 25.0 {
            (2.0 / (PI * x)).sqrt() * (x - PI / 4.0).sin()
        } else {
            // Y0 = 2/pi (ln(x/2) + gamma) J0 - 2/pi * sum (-1)^k H_k (x/2)^(2k) / (k!)^2
            let half = x / 2.0;
            let (mut term, mut h, mut sum) = (1.0, 0.0, 0.0);
            for k in 1..300 {
                term *= -(half * half) / (k as f64 * k as f64);
                h += 1.0 / k as f64;
                sum += term * h;
                if (term * h).abs() < 1e-17 {
                    break;
                }
            }
            2.0 / PI * ((half.ln() + EULER) * bessel_j0(x) - sum)
        }
    };
    if n == 0 {
        return y0;
    }
    let y1 = if x > 25.0 {
        (2.0 / (PI * x)).sqrt() * (x - 3.0 * PI / 4.0).sin()
    } else {
        // Wronskian: J1 Y0 - J0 Y1 = 2/(pi x)
        (bessel_j(1, x) * y0 - 2.0 / (PI * x)) / bessel_j0(x)
    };
    let (mut a, mut b) = (y0, y1);
    for k in 1..n {
        let next = 2.0 * k as f64 / x * b - a;
        a = b;
        b = next;
    }
    b
}

/// K_n by K_0 and K_1 (series) and the upward recurrence.
fn bessel_k(n: i32, x: f64) -> f64 {
    let half = x / 2.0;
    let k0 = if x > 25.0 {
        (PI / (2.0 * x)).sqrt() * (-x).exp()
    } else {
        // K0 = -(ln(x/2) + gamma) I0 + sum H_k (x/2)^(2k) / (k!)^2
        let (mut term, mut h, mut sum) = (1.0, 0.0, 0.0);
        for k in 1..300 {
            term *= (half * half) / (k as f64 * k as f64);
            h += 1.0 / k as f64;
            sum += term * h;
            if term * h < 1e-17 * sum.abs() {
                break;
            }
        }
        -(half.ln() + EULER) * bessel_i(0, x) + sum
    };
    if n == 0 {
        return k0;
    }
    // Wronskian: I0 K1 + I1 K0 = 1/x
    let k1 = (1.0 / x - bessel_i(1, x) * k0) / bessel_i(0, x);
    let (mut a, mut b) = (k0, k1);
    for k in 1..n {
        let next = 2.0 * k as f64 / x * b + a;
        a = b;
        b = next;
    }
    b
}
