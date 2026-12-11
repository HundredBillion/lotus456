//! Parse formulas typed in 1-2-3 syntax (`@SUM(A1..B4)*2`) into an
//! [`Expr`], the same tree the file reader produces.
//!
//! Operator precedence is 1-2-3's own (help: "order of precedence"), which
//! differs from Excel: `^` binds tighter than negation, so `-2^2` = -4.
//! From tightest: `^`; unary `-` `+`; `*` `/`; `+` `-`; comparisons;
//! `#NOT#`; `#AND#` `#OR#` `&`. Equal precedence goes left to right.
//! Arguments may be separated by `;` (1-2-3 9) or `,` (earlier releases).

use crate::address::{Address, CellRef};
use crate::formula::{BinaryOp, Expr, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} at character {at}")]
pub struct ParseError {
    pub message: String,
    /// Character offset in the formula text.
    pub at: usize,
}

/// Parse `text` as typed into cell `home`. A leading `+` or `=` (how
/// formulas are started in 1-2-3) is dropped. Sheet prefixes are letters
/// (`B:A1`); unprefixed references are on `home`'s sheet.
pub fn parse(text: &str, home: Address) -> Result<Expr, ParseError> {
    let chars: Vec<char> = text.chars().collect();
    let mut p = Parser {
        s: chars,
        i: 0,
        home,
    };
    p.skip_ws();
    if matches!(p.peek(), Some('+') | Some('=')) && p.s.len() > 1 {
        p.i += 1;
    }
    let e = p.expr(7)?;
    p.skip_ws();
    if p.i < p.s.len() {
        return Err(p.err("unexpected text"));
    }
    Ok(e)
}

struct Parser {
    s: Vec<char>,
    i: usize,
    home: Address,
}

impl Parser {
    fn err(&self, m: &str) -> ParseError {
        ParseError {
            message: m.into(),
            at: self.i,
        }
    }

    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    /// Consume `word` (case-insensitive) if it comes next.
    fn eat(&mut self, word: &str) -> bool {
        self.skip_ws();
        let n = word.chars().count();
        let ahead: String = self.s.iter().skip(self.i).take(n).collect();
        if ahead.eq_ignore_ascii_case(word) {
            self.i += n;
            true
        } else {
            false
        }
    }

    /// Binary operators at precedence `level` (1-2-3's numbering).
    fn binary_at(&mut self, level: u8) -> Option<BinaryOp> {
        self.skip_ws();
        use BinaryOp::*;
        let ops: &[(&str, BinaryOp)] = match level {
            1 => &[("^", Pow)],
            3 => &[("*", Mul), ("/", Div)],
            4 => &[("+", Add), ("-", Sub)],
            5 => &[
                ("<>", Ne),
                ("<=", Le),
                (">=", Ge),
                ("=", Eq),
                ("<", Lt),
                (">", Gt),
            ],
            7 => &[("#AND#", And), ("#OR#", Or), ("&", Concat)],
            _ => &[],
        };
        ops.iter().find(|(w, _)| self.eat(w)).map(|&(_, op)| op)
    }

    fn expr(&mut self, level: u8) -> Result<Expr, ParseError> {
        match level {
            6 => {
                if self.eat("#NOT#") {
                    let e = self.expr(6)?;
                    return Ok(Expr::Unary(UnaryOp::Not, Box::new(e)));
                }
                self.expr(5)
            }
            2 => {
                self.skip_ws();
                match self.peek() {
                    Some('-') => {
                        self.i += 1;
                        let e = self.expr(2)?;
                        Ok(Expr::Unary(UnaryOp::Neg, Box::new(e)))
                    }
                    Some('+') => {
                        self.i += 1;
                        let e = self.expr(2)?;
                        Ok(Expr::Unary(UnaryOp::Plus, Box::new(e)))
                    }
                    _ => self.expr(1),
                }
            }
            1 => {
                let mut e = self.primary()?;
                while let Some(op) = self.binary_at(1) {
                    // The exponent may carry its own sign: 2^-1.
                    let r = self.signed_primary()?;
                    e = Expr::Binary(op, Box::new(e), Box::new(r));
                }
                Ok(e)
            }
            0 => self.primary(),
            _ => {
                let next = if level == 3 { 2 } else { level - 1 };
                let mut e = self.expr(next)?;
                while let Some(op) = self.binary_at(level) {
                    let r = self.expr(next)?;
                    e = Expr::Binary(op, Box::new(e), Box::new(r));
                }
                Ok(e)
            }
        }
    }

    fn signed_primary(&mut self) -> Result<Expr, ParseError> {
        self.skip_ws();
        match self.peek() {
            Some('-') => {
                self.i += 1;
                Ok(Expr::Unary(UnaryOp::Neg, Box::new(self.signed_primary()?)))
            }
            Some('+') => {
                self.i += 1;
                Ok(Expr::Unary(UnaryOp::Plus, Box::new(self.signed_primary()?)))
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        self.skip_ws();
        let Some(c) = self.peek() else {
            return Err(self.err("formula ends early"));
        };
        match c {
            '(' => {
                self.i += 1;
                let e = self.expr(7)?;
                if !self.eat(")") {
                    return Err(self.err("missing )"));
                }
                Ok(Expr::Paren(Box::new(e)))
            }
            '"' => {
                self.i += 1;
                let mut s = String::new();
                loop {
                    match self.peek() {
                        None => return Err(self.err("missing closing quote")),
                        Some('"') if self.s.get(self.i + 1) == Some(&'"') => {
                            s.push('"');
                            self.i += 2;
                        }
                        Some('"') => {
                            self.i += 1;
                            break;
                        }
                        Some(ch) => {
                            s.push(ch);
                            self.i += 1;
                        }
                    }
                }
                Ok(Expr::Text(s))
            }
            '@' => self.function(),
            '0'..='9' | '.' => self.number(),
            '$' | 'A'..='Z' | 'a'..='z' | '_' => self.reference_or_name(),
            _ => Err(self.err("unexpected character")),
        }
    }

    fn number(&mut self) -> Result<Expr, ParseError> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            // Stop before a range operator: 1..2 is not a number.
            if self.peek() == Some('.') && self.s.get(self.i + 1) == Some(&'.') {
                break;
            }
            self.i += 1;
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.i;
            self.i += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.i += 1;
            }
            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
            } else {
                self.i = save;
            }
        }
        let text: String = self.s[start..self.i].iter().collect();
        let n = text.parse::<f64>().map_err(|_| ParseError {
            message: format!("bad number {text:?}"),
            at: start,
        })?;
        // 10% is the number 0.1 (1-2-3 stores no percent operator).
        if self.peek() == Some('%') {
            self.i += 1;
            return Ok(Expr::Number(n / 100.0));
        }
        Ok(Expr::Number(n))
    }

    fn word(&mut self) -> String {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect()
    }

    fn function(&mut self) -> Result<Expr, ParseError> {
        self.i += 1; // @
                     // @@ (indirect reference) is the function named "@".
        let name = if self.peek() == Some('@') {
            self.i += 1;
            "@".to_string()
        } else {
            self.word().to_ascii_uppercase()
        };
        if name.is_empty() {
            return Err(self.err("missing function name"));
        }
        let mut args = Vec::new();
        self.skip_ws();
        if self.peek() == Some('(') {
            self.i += 1;
            if !self.eat(")") {
                loop {
                    args.push(self.expr(7)?);
                    if self.eat(")") {
                        break;
                    }
                    if !(self.eat(";") || self.eat(",")) {
                        return Err(self.err("expected ; or )"));
                    }
                }
            }
        }
        Ok(Expr::Function { name, args })
    }

    /// A cell reference, a range, or a range name.
    fn reference_or_name(&mut self) -> Result<Expr, ParseError> {
        let start = self.i;
        if let Some(a) = self.cell_ref(self.home.sheet) {
            // A range: A1..B2 (the end may omit the sheet).
            let save = self.i;
            if self.eat("..")
                || (self.peek() == Some('.') && {
                    self.i += 1;
                    true
                })
            {
                if let Some(b) = self.cell_ref(a.addr.sheet) {
                    return Ok(Expr::Range(a, b));
                }
            }
            self.i = save;
            return Ok(Expr::Cell(a));
        }
        self.i = start;
        let absolute = self.peek() == Some('$');
        if absolute {
            self.i += 1;
        }
        let mut name = self.word();
        if name.is_empty() {
            return Err(self.err("unexpected character"));
        }
        // TABLE.field, a field of a database table in a criteria formula
        // (1-2-3 keeps it as one name). A second dot would make a range.
        let rest = &self.s[self.i..];
        if rest.first() == Some(&'.')
            && rest
                .get(1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        {
            self.i += 1;
            name.push('.');
            name.push_str(&self.word());
        }
        Ok(Expr::Name { name, absolute })
    }

    /// `[$][sheet:][$]col[$]row`, or None (position restored).
    fn cell_ref(&mut self, default_sheet: u8) -> Option<CellRef> {
        let start = self.i;
        let mut sheet = default_sheet;
        let mut sheet_relative = true;
        // Try a sheet prefix first.
        let dollar = self.peek() == Some('$');
        if dollar {
            self.i += 1;
        }
        let w = self.letters();
        if self.peek() == Some(':') && !w.is_empty() {
            self.i += 1;
            sheet = column_number(&w)?;
            sheet_relative = !dollar;
        } else {
            self.i = start;
        }
        let col_abs = self.peek() == Some('$');
        if col_abs {
            self.i += 1;
        }
        let col = self.letters();
        let row_abs = self.peek() == Some('$');
        if row_abs {
            self.i += 1;
        }
        let digits_start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let digits: String = self.s[digits_start..self.i].iter().collect();
        let ok = !col.is_empty()
            && !digits.is_empty()
            && !self
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let parsed = ok
            .then(|| {
                let c = column_number(&col)?;
                let r: u32 = digits.parse().ok()?;
                let r = u16::try_from(r.checked_sub(1)?).ok()?;
                Some((c, r))
            })
            .flatten();
        match parsed {
            Some((col, row)) => Some(CellRef {
                addr: Address::new(sheet, col, row),
                col_relative: !col_abs,
                row_relative: !row_abs,
                sheet_relative,
            }),
            None => {
                self.i = start;
                None
            }
        }
    }

    fn letters(&mut self) -> String {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect()
    }
}

/// A -> 0 ... IV -> 255.
fn column_number(s: &str) -> Option<u8> {
    let u = s.to_ascii_uppercase();
    let b = u.as_bytes();
    let v = match b {
        [a] => u32::from(a - b'A'),
        [a, c] => (u32::from(a - b'A') + 1) * 26 + u32::from(c - b'A'),
        _ => return None,
    };
    u8::try_from(v).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Address = Address {
        sheet: 0,
        col: 2,
        row: 4,
    };

    fn round_trip(s: &str) -> String {
        parse(s, HOME).unwrap().to_lotus(HOME)
    }

    #[test]
    fn prints_back_as_typed() {
        for s in [
            "@SUM(A1..B4)*2",
            "-2^2",
            "2^-1",
            "$A$1+B:C3",
            "@IF(A1>=3#AND#B1<>\"x\",1,0)",
            "(1+2)*3",
            "@PI",
            "\"a\"&\"b\"",
            "+SALES.Item=PRICE.Item_Name",
            "TOTAL*$RATE",
            "#NOT#A1=1",
            "1.5E+20",
            "@@(A1)",
        ] {
            let printed = round_trip(s);
            let reparsed = round_trip(&printed);
            assert_eq!(printed, reparsed, "{s}");
        }
    }

    #[test]
    fn precedence_is_1_2_3s() {
        use BinaryOp::*;
        // -2^2 = -(2^2)
        match parse("-2^2", HOME).unwrap() {
            Expr::Unary(UnaryOp::Neg, e) => assert!(matches!(*e, Expr::Binary(Pow, ..))),
            other => panic!("{other:?}"),
        }
        // 1+2*3: Mul binds tighter
        match parse("1+2*3", HOME).unwrap() {
            Expr::Binary(Add, _, r) => assert!(matches!(*r, Expr::Binary(Mul, ..))),
            other => panic!("{other:?}"),
        }
        // A1=1#AND#B1=2: comparisons before #AND#
        match parse("A1=1#AND#B1=2", HOME).unwrap() {
            Expr::Binary(And, l, _) => assert!(matches!(*l, Expr::Binary(Eq, ..))),
            other => panic!("{other:?}"),
        }
        // 2^3^2 = (2^3)^2, left to right
        match parse("2^3^2", HOME).unwrap() {
            Expr::Binary(Pow, l, _) => assert!(matches!(*l, Expr::Binary(Pow, ..))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn references_and_separators() {
        let e = parse("@SUM(b:$A$1..C3;5)", HOME).unwrap();
        let Expr::Function { name, args } = e else {
            panic!()
        };
        assert_eq!(name, "SUM");
        assert_eq!(args.len(), 2);
        match &args[0] {
            Expr::Range(a, b) => {
                assert_eq!(a.addr, Address::new(1, 0, 0));
                assert!(!a.col_relative && !a.row_relative);
                assert_eq!(b.addr, Address::new(1, 2, 2));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse("AB12", HOME).unwrap(), Expr::Cell(_)));
        assert!(matches!(parse("ABC12", HOME).unwrap(), Expr::Name { .. }));
        assert!(matches!(parse("SALES", HOME).unwrap(), Expr::Name { .. }));
        assert_eq!(parse("10%", HOME), Ok(Expr::Number(0.1)));
        assert!(parse("@SUM(1", HOME).is_err());
        assert!(parse("1+", HOME).is_err());
    }
}
