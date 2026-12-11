//! Number encodings used by 1-2-3 files.

/// Decode a little-endian 80-bit x87 extended-precision float, the
/// 10-byte number format of .wk3/.wk4 cells and formula constants.
pub fn f80_to_f64(b: [u8; 10]) -> f64 {
    let mantissa = u64::from_le_bytes(b[0..8].try_into().unwrap());
    let se = u16::from_le_bytes([b[8], b[9]]);
    let negative = se & 0x8000 != 0;
    let exp = (se & 0x7FFF) as i32;
    let sign = if negative { -1.0 } else { 1.0 };

    if exp == 0 && mantissa == 0 {
        return 0.0 * sign;
    }
    if exp == 0x7FFF {
        // The integer bit is set for infinities and NaNs, so mask it off.
        return if mantissa << 1 == 0 {
            sign * f64::INFINITY
        } else {
            f64::NAN
        };
    }
    // value = (mantissa / 2^63) * 2^(exp - 16383); the mantissa carries an
    // explicit integer bit, so mantissa / 2^63 is in [0, 2).
    let e = if exp == 0 { 1 - 16383 } else { exp - 16383 };
    sign * scale2((mantissa as f64) / 2f64.powi(63), e)
}

/// x * 2^e without the intermediate power over- or underflowing.
fn scale2(mut x: f64, mut e: i32) -> f64 {
    while e > 1000 {
        x *= 2f64.powi(1000);
        e -= 1000;
        if x.is_infinite() {
            return x;
        }
    }
    while e < -1000 {
        x *= 2f64.powi(-1000);
        e += 1000;
        if x == 0.0 {
            return x;
        }
    }
    x * 2f64.powi(e)
}

/// Decode the 32-bit packed "small number" used by .123 number cells:
/// bits 6.. are the integer, bits 0-3 a power of ten, bit 4 says divide
/// (else multiply), bit 5 is the sign.
pub fn snum32_to_f64(v: u32) -> f64 {
    let mut value = (v >> 6) as f64;
    let power = (v & 0x0F) as i32;
    if power != 0 {
        if v & 0x10 != 0 {
            value /= 10f64.powi(power);
        } else {
            value *= 10f64.powi(power);
        }
    }
    if v & 0x20 != 0 {
        -value
    } else {
        value
    }
}

/// Decode the 16-bit packed number of .wk3/.wk4 SMALLNUM cells: with bit 0
/// clear it is a 15-bit integer; with bit 0 set, bits 1-3 pick a scale factor
/// and bits 4-15 are a signed multiplier.
pub fn snum16_to_f64(v: i16) -> f64 {
    const FACTORS: [f64; 8] = [
        5000.0, 500.0, 0.05, 0.005, 0.0005, 0.00005, 0.0625, 0.015625,
    ];
    if v & 1 != 0 {
        FACTORS[((v >> 1) & 7) as usize] * f64::from(v >> 4)
    } else {
        f64::from(v >> 1)
    }
}

/// Encode as a little-endian 80-bit x87 extended float (exact: every f64
/// fits).
pub fn f64_to_f80(x: f64) -> [u8; 10] {
    let bits = x.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1 << 52) - 1);
    let mut out = [0u8; 10];
    let (mant, e) = if exp == 0x7FF {
        // Infinity or NaN.
        (1u64 << 63 | frac << 11, 0x7FFF)
    } else if exp == 0 {
        if frac == 0 {
            (0, 0)
        } else {
            // Subnormal: normalise.
            let shift = frac.leading_zeros() as i32;
            (frac << shift, (1 - 1023 + 16383 - (shift - 11)) as u16)
        }
    } else {
        (1u64 << 63 | frac << 11, (exp - 1023 + 16383) as u16)
    };
    out[..8].copy_from_slice(&mant.to_le_bytes());
    out[8..].copy_from_slice(&(e | sign).to_le_bytes());
    out
}

/// The packed 32-bit form of `v`: a whole number up to 26 bits, or a
/// decimal that is exactly such a number divided by a power of ten (1-2-3
/// writes 0.09 as 9 / 10^2).
pub fn f64_to_snum32(v: f64) -> Option<u32> {
    if !v.is_finite() || v == 0.0 {
        return None;
    }
    let sign = if v < 0.0 { 0x20 } else { 0 };
    let a = v.abs();
    for k in 0..=15u32 {
        let m = a * 10f64.powi(k as i32);
        if m >= (1u32 << 26) as f64 {
            return None;
        }
        if m.fract() == 0.0 {
            let packed = (m as u32) << 6 | sign | if k > 0 { 0x10 | k } else { 0 };
            return (snum32_to_f64(packed) == v).then_some(packed);
        }
    }
    None
}

/// The packed 16-bit form of `v`, if it is a whole number that fits in
/// 15 bits.
pub fn f64_to_snum16(v: f64) -> Option<i16> {
    if v.fract() != 0.0 || !(-16384.0..=16383.0).contains(&v) || (v == 0.0 && v.is_sign_negative())
    {
        return None;
    }
    Some((v as i16) << 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f80(x: f64) -> [u8; 10] {
        // Encode a normal f64 as x87 extended, for round-trip tests.
        let bits = x.to_bits();
        let sign = (bits >> 63) as u16;
        let exp = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & ((1 << 52) - 1);
        let mut out = [0u8; 10];
        if x == 0.0 {
            out[9] = (sign << 7) as u8;
            return out;
        }
        let mant = (1u64 << 63) | (frac << 11);
        let e = (exp - 1023 + 16383) as u16 | (sign << 15);
        out[..8].copy_from_slice(&mant.to_le_bytes());
        out[8..].copy_from_slice(&e.to_le_bytes());
        out
    }

    #[test]
    fn f80_encoder_round_trips() {
        for x in [
            1.0, -1.0, 0.5, 1234.5678, 1e300, -2.5e-300, 5e-324, 0.0, -0.0,
        ] {
            assert_eq!(f80_to_f64(f64_to_f80(x)).to_bits(), x.to_bits(), "{x}");
            if x.is_normal() {
                assert_eq!(f64_to_f80(x), f80(x), "{x}");
            }
        }
    }

    #[test]
    fn f80_round_trips() {
        for x in [1.0, -1.0, 0.5, 1234.5678, 1e300, -2.5e-300, 4040587.0] {
            assert_eq!(f80_to_f64(f80(x)), x);
        }
        assert_eq!(f80_to_f64([0; 10]), 0.0);
    }

    #[test]
    fn snum32_decodes() {
        assert_eq!(snum32_to_f64(5 << 6), 5.0);
        assert_eq!(snum32_to_f64((125 << 6) | 0x10 | 2), 1.25);
        assert_eq!(snum32_to_f64((7 << 6) | 3), 7000.0);
        assert_eq!(snum32_to_f64((5 << 6) | 0x20), -5.0);
    }

    #[test]
    fn snum16_decodes() {
        assert_eq!(snum16_to_f64(42 << 1), 42.0);
        assert_eq!(snum16_to_f64(-(3 << 1)), -3.0);
        // factor index 2 (0.05) times 3
        assert_eq!(snum16_to_f64((3 << 4) | (2 << 1) | 1), 0.15000000000000002);
    }
}
