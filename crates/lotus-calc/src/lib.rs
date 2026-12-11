//! Calculation engine for 1-2-3 workbooks read by `lotus-file`.
//!
//! ```no_run
//! let bytes = std::fs::read("budget.123").unwrap();
//! let file = lotus_file::read(&bytes).unwrap();
//! let engine = lotus_calc::Engine::new(&file.workbook);
//! let v = engine.value(lotus_file::Address::new(0, 1, 4)); // A:B5
//! ```
//!
//! Values follow 1-2-3's rules: labels and blank cells count as 0 in
//! arithmetic, comparisons give 1 or 0, and ERR / NA propagate.

pub mod commands;
mod date;
pub mod display;
pub mod entry;
mod eval;
mod functions;
pub mod intl;

pub use display::{display, display_in};
pub use eval::{Engine, Mode, Session};

/// The result of evaluating a cell or formula.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Number(f64),
    Text(String),
    /// An empty cell.
    Blank,
    /// ERR
    Err,
    /// NA
    Na,
    /// A function this engine does not calculate yet (name without `@`).
    Unsupported(String),
}

impl Value {
    /// 1-2-3's numeric reading: labels and blanks are 0.
    pub fn as_number(&self) -> Result<f64, Value> {
        match self {
            Value::Number(n) => Ok(*n),
            Value::Text(_) | Value::Blank => Ok(0.0),
            other => Err(other.clone()),
        }
    }

    /// String reading: numbers are not converted (1-2-3 gives ERR when a
    /// number is used where a string is required).
    pub fn as_text(&self) -> Result<String, Value> {
        match self {
            Value::Text(s) => Ok(s.clone()),
            Value::Blank => Ok(String::new()),
            Value::Number(_) => Err(Value::Err),
            other => Err(other.clone()),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Value::Err | Value::Na | Value::Unsupported(_))
    }

    fn number(n: f64) -> Value {
        if n.is_finite() {
            Value::Number(n)
        } else {
            Value::Err
        }
    }

    fn bool(b: bool) -> Value {
        Value::Number(if b { 1.0 } else { 0.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lotus_file::formula::Expr;
    use lotus_file::{Address, Workbook};

    fn call(name: &str, args: Vec<Expr>) -> Value {
        let wb = Workbook::default();
        let e = Expr::Function {
            name: name.into(),
            args,
        };
        Engine::new(&wb).calculate(&e, Address::new(0, 0, 0))
    }

    fn n(v: f64) -> Expr {
        Expr::Number(v)
    }

    #[test]
    fn examples_from_the_1_2_3_help() {
        // @DATEINFO(23063;7) = 28, the number of days in February 1963.
        assert_eq!(
            call("DATEINFO", vec![n(23063.0), n(7.0)]),
            Value::Number(28.0)
        );
        assert_eq!(
            call("DATEINFO", vec![n(23063.0), n(6.0)]),
            Value::Text("February".into())
        );
        // @DATEINFO(@DATE(92;10;5),10) = 4
        let d = call("DATE", vec![n(92.0), n(10.0), n(5.0)]);
        let Value::Number(d) = d else { panic!() };
        assert_eq!(call("DATEINFO", vec![n(d), n(10.0)]), Value::Number(4.0));
        assert_eq!(call("ROUND", vec![n(2.5), n(0.0)]), Value::Number(3.0));
        assert_eq!(call("ROUND", vec![n(-2.5), n(0.0)]), Value::Number(-3.0));
        assert_eq!(
            call("MID", vec![Expr::Text("Lotus".into()), n(1.0), n(3.0)]),
            Value::Text("otu".into())
        );
        assert_eq!(
            call("CHOOSE", vec![n(1.0), n(10.0), n(20.0)]),
            Value::Number(20.0)
        );
        let t = |s: &str| Expr::Text(s.into());
        assert_eq!(
            call("DATEVALUE", vec![t("21-Feb-91")]),
            Value::Number(33290.0)
        );
        assert_eq!(
            call("DATEVALUE", vec![t("25-Sep-56")]),
            Value::Number(20723.0)
        );
        assert_eq!(
            call("DATEVALUE", vec![t("12/31/05")]),
            Value::Number(38717.0)
        );
    }
}
