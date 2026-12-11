//! @CONVERT(number;from-unit;to-unit).
//!
//! The units and prefixes are the help's. The factors are 1-2-3 9.8's
//! own, measured by having it convert one of every unit to and from its
//! group's base unit under Wine (`tools/wine/calc-probe.sh`): several
//! differ from the exact values (a pound is 453.5923097... g, a gallon
//! 3.78623545651745 litres), and Lotus 456 gives the same answers to the
//! last bit, including 0.9999999999999999 for a second in seconds.

use super::Call;
use crate::Value;

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Mass,
    Distance,
    Time,
    Pressure,
    Force,
    Energy,
    Power,
    Magnetism,
    Temperature,
    Liquid,
}

/// Unit name, group, how many of the unit make one of the group's base,
/// and whether the metric prefixes may be put in front (the help's `*`).
/// Temperatures are converted by formula; their factor is unused.
const UNITS: &[(&str, Group, f64, bool)] = {
    use Group::*;
    &[
        ("g", Mass, 1.0, true),
        ("sg", Mass, 6.85220500053478e-05, false),
        ("lbm", Mass, 0.00220462291469134, false),
        ("u", Mass, 6.02217e+23, true),
        ("ozm", Mass, 0.0352739718003627, false),
        ("m", Distance, 1.0, true),
        ("mi", Distance, 0.000621371192237334, false),
        ("Nmi", Distance, 0.000539956803455724, false),
        ("in", Distance, 39.3700787401575, false),
        ("ft", Distance, 3.28083989501312, false),
        ("yd", Distance, 1.09361329797891, false),
        ("ang", Distance, 10000000000.0, true),
        ("Pica", Distance, 2834.64566929116, false),
        ("yr", Time, 1.0, false),
        ("day", Time, 365.25, false),
        ("hr", Time, 8766.0, false),
        ("mn", Time, 525960.0, false),
        ("sec", Time, 31557600.0, true),
        ("Pa", Pressure, 1.0, true),
        ("atm", Pressure, 9.86923299998193e-06, true),
        ("mmHg", Pressure, 0.00750061707998627, true),
        ("N", Force, 1.0, true),
        ("dyn", Force, 100000.0, true),
        ("lbf", Force, 0.224808923655339, false),
        ("J", Energy, 1.0, true),
        ("e", Energy, 9999995.19343231, true),
        ("c", Energy, 0.239006249473467, true),
        ("cal", Energy, 0.238846190642017, true),
        ("eV", Energy, 6.241457e+18, true),
        ("HPh", Energy, 3.72506430801e-07, false),
        ("Wh", Energy, 0.000277777916238711, true),
        ("flb", Energy, 23.7304222192651, false),
        ("BTU", Energy, 0.000947815067349015, false),
        ("HP", Power, 0.0013410200603190823, false),
        ("W", Power, 1.0, true),
        ("T", Magnetism, 1.0, true),
        ("ga", Magnetism, 10000.0, true),
        ("C", Temperature, 1.0, false),
        ("F", Temperature, 1.0, false),
        ("K", Temperature, 1.0, true),
        ("gal", Liquid, 1.0, false),
        ("qt", Liquid, 4.0, false),
        ("pt", Liquid, 8.0, false),
        ("cup", Liquid, 16.0, false),
        ("oz", Liquid, 128.0, false),
        ("tbs", Liquid, 256.0, false),
        ("tsp", Liquid, 768.0, false),
        ("l", Liquid, 3.78623545651745, true),
    ]
};

const PREFIXES: &[(char, f64)] = &[
    ('E', 1e18),
    ('P', 1e15),
    ('T', 1e12),
    ('G', 1e9),
    ('M', 1e6),
    ('k', 1e3),
    ('h', 1e2),
    ('e', 1e1),
    ('d', 1e-1),
    ('c', 1e-2),
    ('m', 1e-3),
    ('u', 1e-6),
    ('n', 1e-9),
    ('p', 1e-12),
    ('f', 1e-15),
    ('a', 1e-18),
];

struct Unit {
    name: &'static str,
    group: Group,
    factor: f64,
    prefix: f64,
}

/// A unit name, exactly as written (names are case-sensitive), or a
/// prefix and a unit that takes one.
fn unit(s: &str) -> Option<Unit> {
    let find = |n: &str| UNITS.iter().find(|u| u.0 == n);
    if let Some(&(name, group, factor, _)) = find(s) {
        return Some(Unit {
            name,
            group,
            factor,
            prefix: 1.0,
        });
    }
    let mut chars = s.chars();
    let p = chars.next()?;
    let &(_, prefix) = PREFIXES.iter().find(|x| x.0 == p)?;
    match find(chars.as_str())? {
        &(name, group, factor, true) => Some(Unit {
            name,
            group,
            factor,
            prefix,
        }),
        _ => None,
    }
}

pub(super) fn convert(c: &Call) -> Value {
    let n = tri!(c.num(0));
    let (Some(from), Some(to)) = (unit(&tri!(c.text(1))), unit(&tri!(c.text(2)))) else {
        return Value::Err;
    };
    if from.group != to.group {
        return Value::Err;
    }
    if from.group == Group::Temperature {
        let kelvin = match from.name {
            "C" => n + 273.15,
            "F" => (n - 32.0) / 1.8 + 273.15,
            _ => n * from.prefix,
        };
        return Value::number(match to.name {
            "C" => kelvin - 273.15,
            "F" => (kelvin - 273.15) * 1.8 + 32.0,
            _ => kelvin / to.prefix,
        });
    }
    // In this order, as 1-2-3 does it: other orders differ in the last bit.
    let base = n / from.factor * from.prefix;
    Value::number(base / to.prefix * to.factor)
}

#[cfg(test)]
mod tests {
    use crate::{Engine, Value};
    use lotus_file::{Address, Workbook};

    fn conv(f: &str) -> Value {
        let wb = Workbook::default();
        Engine::new(&wb)
            .evaluate(&format!("@CONVERT({f})"), Address::new(0, 0, 0))
            .unwrap()
    }

    /// Results 1-2-3 9.8 gave under Wine, to the last bit.
    #[test]
    fn as_1_2_3_converts() {
        let n = Value::Number;
        assert_eq!(conv("10;\"C\";\"F\""), n(50.0));
        assert_eq!(conv("1;\"sec\";\"msec\""), n(1000.0));
        assert_eq!(conv("1;\"lbm\";\"g\""), n(453.59230974881064));
        assert_eq!(conv("1;\"Nmi\";\"m\""), n(1851.9999999999984));
        assert_eq!(conv("1;\"sec\";\"sec\""), n(0.9999999999999999));
        assert_eq!(conv("1;\"uu\";\"uu\""), n(0.9999999999999999));
        assert_eq!(conv("1;\"ee\";\"ee\""), n(1.0));
        assert_eq!(conv("1;\"Em\";\"m\""), n(1e18));
        assert_eq!(conv("3;\"mi\";\"ft\""), n(15839.99999999998));
        assert_eq!(conv("2.5;\"ft\";\"in\""), n(30.00000000000005));
        assert_eq!(conv("1;\"l\";\"tsp\""), n(202.84000000000012));
        assert_eq!(conv("1;\"kg\";\"lbm\""), n(2.20462291469134));
        assert_eq!(conv("100;\"F\";\"C\""), n(37.77777777777777));
        assert_eq!(conv("100;\"K\";\"F\""), n(-279.66999999999996));
        assert_eq!(conv("1;\"kK\";\"C\""), n(726.85));
        assert_eq!(conv("\"a\";\"m\";\"m\""), n(0.0));
    }

    #[test]
    fn unknown_or_mismatched_units_are_err() {
        for f in [
            "1;\"kmi\";\"m\"",
            "1;\"KG\";\"KG\"",
            "1;\"G\";\"G\"",
            "1;\"Pam\";\"Pam\"",
            "1;\"\";\"m\"",
            "1;\"g\";\"m\"",
            "1;\"mC\";\"F\"",
        ] {
            assert_eq!(conv(f), Value::Err, "{f}");
        }
    }
}
