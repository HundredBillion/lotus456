//! Decode 1-2-3's stored formulas (reverse-Polish token bytes) into an
//! expression tree, and print them back in 1-2-3 syntax.

use crate::address::{Address, CellRef};
use crate::functions::{self, Arity, ADDIN_CALL, EXTENDED_CALL};
use crate::number::{f80_to_f64, snum16_to_f64, snum32_to_f64};
use crate::text::{self, decode_text, Charset};
use std::fmt::Write as _;

/// Which file generation the formula bytes come from. The two differ in
/// how numeric constants are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormulaDialect {
    /// .wks / .wk1 (Release 1A-2): column-row addresses with relative
    /// offsets, operators numbered 6 lower, LICS text.
    Wk1,
    /// .wk3 / .wk4: 10-byte floats, 16-bit packed small numbers.
    Wk3,
    /// .123 (1-2-3 97 and later): 8-byte floats, 32-bit packed small numbers.
    R97,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Cell(CellRef),
    Range(CellRef, CellRef),
    /// A named range. `absolute` is the `$NAME` form.
    Name {
        name: String,
        absolute: bool,
    },
    /// A reference that was deleted (1-2-3 shows ERR).
    RefError,
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// Parentheses the user typed; kept so formulas print as written.
    Paren(Box<Expr>),
    /// `name` is without the leading `@`.
    Function {
        name: String,
        args: Vec<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Plus,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Eq,
    Ne,
    Le,
    Ge,
    Lt,
    Gt,
    And,
    Or,
    Concat,
}

impl BinaryOp {
    fn from_opcode(op: u8) -> Option<Self> {
        use BinaryOp::*;
        Some(match op {
            15 => Add,
            16 => Sub,
            17 => Mul,
            18 => Div,
            19 => Pow,
            20 => Eq,
            21 => Ne,
            22 => Le,
            23 => Ge,
            24 => Lt,
            25 => Gt,
            26 => And,
            27 => Or,
            30 => Concat,
            _ => return None,
        })
    }

    pub fn symbol(self) -> &'static str {
        use BinaryOp::*;
        match self {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Pow => "^",
            Eq => "=",
            Ne => "<>",
            Le => "<=",
            Ge => ">=",
            Lt => "<",
            Gt => ">",
            And => "#AND#",
            Or => "#OR#",
            Concat => "&",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormulaError {
    #[error("formula ends early at byte {0}")]
    Truncated(usize),
    #[error("unknown formula opcode {opcode} at byte {offset}")]
    UnknownOpcode { opcode: u8, offset: usize },
    #[error("operator at byte {0} has too few operands")]
    StackUnderflow(usize),
    #[error("formula has no return token")]
    NoReturn,
    #[error("formula leaves {0} values instead of one")]
    Unbalanced(usize),
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
    charset: Charset,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormulaError> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.b.len());
        let end = end.ok_or(FormulaError::Truncated(self.pos))?;
        let s = &self.b[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, FormulaError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, FormulaError> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn zstring(&mut self) -> Result<String, FormulaError> {
        let rest = &self.b[self.pos..];
        let len = rest
            .iter()
            .position(|&c| c == 0)
            .ok_or(FormulaError::Truncated(self.pos))?;
        let s = text::decode(&rest[..len], self.charset);
        self.pos += len + 1;
        Ok(s)
    }
    /// A .wk1 reference: u16 column, u16 row. Bit 15 marks a relative part,
    /// stored as an offset from the formula's cell: 8 bits for the column,
    /// 13 bits for the row (1-2-3 9.8's .wk1 writer, main123w.dll).
    fn wk1_cell(&mut self, home: Address) -> Result<CellRef, FormulaError> {
        let col = self.u16()?;
        let row = self.u16()?;
        let col_relative = col & 0x8000 != 0;
        let row_relative = row & 0x8000 != 0;
        let col = if col_relative {
            home.col.wrapping_add(col as u8)
        } else {
            col as u8
        };
        let row = if row_relative {
            // sign-extend the 13-bit offset
            let off = ((row & 0x1FFF) as i16) << 3 >> 3;
            home.row.wrapping_add(off as u16)
        } else {
            row & 0x3FFF
        };
        Ok(CellRef {
            addr: Address {
                sheet: home.sheet,
                col,
                row,
            },
            col_relative,
            row_relative,
            sheet_relative: true,
        })
    }
    fn cell(&mut self, rel_bits: u8) -> Result<CellRef, FormulaError> {
        let row = self.u16()?;
        let sheet = self.u8()?;
        let col = self.u8()?;
        Ok(CellRef {
            addr: Address { sheet, col, row },
            col_relative: rel_bits & 0x01 != 0,
            row_relative: rel_bits & 0x02 != 0,
            // Kept as stored: a same-sheet reference prints without a sheet
            // prefix either way, but the bit decides what a copy does.
            sheet_relative: rel_bits & 0x04 != 0,
        })
    }
}

/// Prefix 1-2-3 puts on the name of a built-in function stored as an
/// add-in call, because its number does not fit in a one-byte opcode.
const BUILTIN_ADDIN_PREFIX: &str = "@<<@123>>";

/// The function name in an add-in call's data. 1-2-3 9.8 writes two bytes
/// (`18 01` in every sample), then e.g. `@<<@123>>ISEMPTY(`, then NUL.
/// Returns the name without `@`, prefix or `(`.
fn addin_name(data: &[u8], dialect: FormulaDialect) -> String {
    let start = if data.first() == Some(&b'@') {
        0
    } else {
        2.min(data.len())
    };
    let raw = data[start..].split(|&c| c == 0).next().unwrap_or(&[]);
    let text = decode_text(raw);
    let text = text.strip_prefix(BUILTIN_ADDIN_PREFIX).unwrap_or(&text);
    let text = text.strip_prefix('@').unwrap_or(text);
    let text = text.strip_suffix('(').unwrap_or(text);
    match functions::by_name(text) {
        Some(f) => wk3_swap(f, dialect).display_name().to_string(),
        None => text.to_string(),
    }
}

/// .wk3/.wk4 number @SUMPOSITIVE and @SUMNEGATIVE the other way round:
/// 1-2-3 9.8 swaps functions 288 and 289 both when it reads and when it
/// writes those files (VA 0x3C277AB and 0x3C27A21).
pub(crate) fn wk3_swap(f: functions::Function, dialect: FormulaDialect) -> functions::Function {
    match (dialect, f.number) {
        (FormulaDialect::Wk3, 288) => functions::by_number(289).unwrap_or(f),
        (FormulaDialect::Wk3, 289) => functions::by_number(288).unwrap_or(f),
        _ => f,
    }
}

/// In memory 1-2-3 stores a function past 255 as `05 <number>` then opcode
/// 166 with one extra argument. If the last argument is such a number,
/// remove it and return the function's name.
fn extended_name(args: &mut Vec<Expr>) -> Option<String> {
    let Some(Expr::Number(n)) = args.last() else {
        return None;
    };
    let n = *n;
    if n.fract() != 0.0 || !(256.0..=functions::LAST as f64).contains(&n) {
        return None;
    }
    let f = functions::by_number(n as u16)?;
    args.pop();
    Some(f.display_name().to_string())
}

/// Decode formula token bytes. `home` is the cell that holds the formula.
pub fn decode(bytes: &[u8], dialect: FormulaDialect, home: Address) -> Result<Expr, FormulaError> {
    let charset = match dialect {
        FormulaDialect::Wk1 => Charset::Lics,
        _ => Charset::Lmbcs,
    };
    let mut r = Reader {
        b: bytes,
        pos: 0,
        charset,
    };
    if dialect == FormulaDialect::Wk1 {
        return decode_wk1(&mut r, home);
    }
    let mut stack: Vec<Expr> = Vec::new();

    loop {
        let at = r.pos;
        let op = r.u8().map_err(|_| FormulaError::NoReturn)?;
        let pop = |stack: &mut Vec<Expr>| stack.pop().ok_or(FormulaError::StackUnderflow(at));
        match op {
            0 => {
                let v = match dialect {
                    FormulaDialect::R97 => f64::from_le_bytes(r.take(8)?.try_into().unwrap()),
                    _ => f80_to_f64(r.take(10)?.try_into().unwrap()),
                };
                stack.push(Expr::Number(v));
            }
            1 => {
                let bits = r.u8()?;
                stack.push(Expr::Cell(r.cell(bits)?));
            }
            2 => {
                let bits = r.u8()?;
                let a = r.cell(bits)?;
                let b = r.cell(bits >> 3)?;
                stack.push(Expr::Range(a, b));
            }
            3 => break,
            4 => {
                let e = pop(&mut stack)?;
                stack.push(Expr::Paren(Box::new(e)));
            }
            5 => {
                let v = match dialect {
                    FormulaDialect::R97 => {
                        let s = r.take(4)?;
                        snum32_to_f64(u32::from_le_bytes(s.try_into().unwrap()))
                    }
                    _ => snum16_to_f64(r.u16()? as i16),
                };
                stack.push(Expr::Number(v));
            }
            6 => stack.push(Expr::Text(r.zstring()?)),
            7 | 8 => stack.push(Expr::Name {
                name: r.zstring()?,
                absolute: op == 8,
            }),
            9..=11 => {
                r.take(match op {
                    9 => 4,
                    10 => 5,
                    _ => 10,
                })?;
                stack.push(Expr::RefError);
            }
            14..=30 => apply_operator(&mut stack, op, at)?,
            31..=255 => {
                let f = functions::by_number(op as u16).ok_or(FormulaError::UnknownOpcode {
                    opcode: op,
                    offset: at,
                })?;
                let (name, argc) = if f.number == ADDIN_CALL {
                    // count byte, u16 length, then that many bytes holding the name.
                    let n = r.u8()? as usize;
                    let len = r.u16()? as usize;
                    (addin_name(r.take(len)?, dialect), n)
                } else {
                    match f.arity() {
                        Arity::Fixed(n) => (f.display_name().to_string(), n as usize),
                        Arity::Variable { .. } => (f.display_name().to_string(), r.u8()? as usize),
                    }
                };
                apply_function(&mut stack, f.number, name, argc, at)?;
            }
            _ => {
                return Err(FormulaError::UnknownOpcode {
                    opcode: op,
                    offset: at,
                })
            }
        }
    }

    match stack.len() {
        1 => Ok(stack.pop().unwrap()),
        n => Err(FormulaError::Unbalanced(n)),
    }
}

/// Apply an operator token (Release 3+ numbering, 14-30) to the stack.
fn apply_operator(stack: &mut Vec<Expr>, op: u8, at: usize) -> Result<(), FormulaError> {
    let underflow = FormulaError::StackUnderflow(at);
    let unary = match op {
        14 => Some(UnaryOp::Neg),
        28 => Some(UnaryOp::Not),
        29 => Some(UnaryOp::Plus),
        _ => None,
    };
    if let Some(u) = unary {
        let e = stack.pop().ok_or(underflow)?;
        stack.push(Expr::Unary(u, Box::new(e)));
        return Ok(());
    }
    let b = BinaryOp::from_opcode(op).ok_or(FormulaError::UnknownOpcode {
        opcode: op,
        offset: at,
    })?;
    let rhs = stack.pop().ok_or(underflow.clone())?;
    let lhs = stack.pop().ok_or(underflow)?;
    stack.push(Expr::Binary(b, Box::new(lhs), Box::new(rhs)));
    Ok(())
}

fn apply_function(
    stack: &mut Vec<Expr>,
    number: u16,
    name: String,
    argc: usize,
    at: usize,
) -> Result<(), FormulaError> {
    if stack.len() < argc {
        return Err(FormulaError::StackUnderflow(at));
    }
    let mut args = stack.split_off(stack.len() - argc);
    let name = if number == EXTENDED_CALL {
        extended_name(&mut args).unwrap_or(name)
    } else {
        name
    };
    stack.push(Expr::Function { name, args });
    Ok(())
}

/// Decode .wks / .wk1 formula tokens.
fn decode_wk1(r: &mut Reader, home: Address) -> Result<Expr, FormulaError> {
    let mut stack: Vec<Expr> = Vec::new();
    loop {
        let at = r.pos;
        let op = r.u8().map_err(|_| FormulaError::NoReturn)?;
        match op {
            0 => {
                let v = f64::from_le_bytes(r.take(8)?.try_into().unwrap());
                stack.push(Expr::Number(v));
            }
            1 => {
                let c = r.wk1_cell(home)?;
                stack.push(Expr::Cell(c));
            }
            2 => {
                let a = r.wk1_cell(home)?;
                let b = r.wk1_cell(home)?;
                stack.push(Expr::Range(a, b));
            }
            3 => break,
            4 => {
                let e = stack.pop().ok_or(FormulaError::StackUnderflow(at))?;
                stack.push(Expr::Paren(Box::new(e)));
            }
            5 => {
                let v = r.u16()? as i16;
                stack.push(Expr::Number(v as f64));
            }
            6 => stack.push(Expr::Text(r.zstring()?)),
            7 => {} // no-op
            // Operators are numbered 6 lower than in Release 3+.
            8..=0x18 => apply_operator(&mut stack, op + 6, at)?,
            _ => {
                let unknown = FormulaError::UnknownOpcode {
                    opcode: op,
                    offset: at,
                };
                let (number, counted) = functions::wk1_function(op).ok_or(unknown.clone())?;
                let f = functions::by_number(number).ok_or(unknown)?;
                let argc = if counted {
                    r.u8()? as usize
                } else {
                    functions::wk1_fixed_args(f) as usize
                };
                apply_function(&mut stack, f.number, f.name.to_string(), argc, at)?;
            }
        }
    }
    match stack.len() {
        1 => Ok(stack.pop().unwrap()),
        n => Err(FormulaError::Unbalanced(n)),
    }
}

impl Expr {
    /// Print in 1-2-3 syntax, e.g. `@SUM(A1..A10)*2`.
    pub fn to_lotus(&self, home: Address) -> String {
        let mut s = String::new();
        self.write(&mut s, home);
        s
    }

    fn write(&self, s: &mut String, home: Address) {
        match self {
            Expr::Number(v) => {
                let _ = write!(s, "{}", format_number(*v));
            }
            Expr::Text(t) => {
                s.push('"');
                s.push_str(t);
                s.push('"');
            }
            Expr::Cell(c) => s.push_str(&c.display_from(home.sheet)),
            Expr::Range(a, b) => {
                s.push_str(&a.display_from(home.sheet));
                s.push_str("..");
                // The end of a range only repeats the sheet when it differs from the start.
                s.push_str(&b.display_from(a.addr.sheet));
            }
            Expr::Name { name, absolute } => {
                if *absolute {
                    s.push('$');
                }
                s.push_str(name);
            }
            Expr::RefError => s.push_str("ERR"),
            Expr::Unary(op, e) => {
                s.push_str(match op {
                    UnaryOp::Neg => "-",
                    UnaryOp::Plus => "+",
                    UnaryOp::Not => "#NOT#",
                });
                e.write(s, home);
            }
            Expr::Binary(op, a, b) => {
                a.write(s, home);
                s.push_str(op.symbol());
                b.write(s, home);
            }
            Expr::Paren(e) => {
                s.push('(');
                e.write(s, home);
                s.push(')');
            }
            Expr::Function { name, args } => {
                s.push('@');
                s.push_str(name);
                if !args.is_empty() {
                    s.push('(');
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            s.push(',');
                        }
                        a.write(s, home);
                    }
                    s.push(')');
                }
            }
        }
    }
}

/// Shortest text that reads back as the same number; ERR and NA for the
/// values .123 files save for formulas with those results.
pub fn format_number(v: f64) -> String {
    match v.to_bits() {
        crate::SAVED_ERR => return "ERR".into(),
        crate::SAVED_NA => return "NA".into(),
        _ => {}
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Address = Address {
        sheet: 0,
        col: 0,
        row: 0,
    };

    fn cell(bits: u8, row: u16, sheet: u8, col: u8) -> Vec<u8> {
        let mut v = vec![1, bits];
        v.extend(row.to_le_bytes());
        v.extend([sheet, col]);
        v
    }

    fn snum32(n: u32) -> Vec<u8> {
        let mut v = vec![5];
        v.extend((n << 6).to_le_bytes());
        v
    }

    #[test]
    fn sum_of_a_range_times_two() {
        // @SUM(B1..B3)*2, R97 dialect
        let mut f = vec![2, 0x1B]; // range, all relative (0b011 | 0b011<<3)
        f.extend(0u16.to_le_bytes());
        f.extend([0, 1]);
        f.extend(2u16.to_le_bytes());
        f.extend([0, 1]);
        f.extend([80, 1]); // @SUM, 1 arg
        f.extend(snum32(2));
        f.extend([17, 3]); // *, return
        let e = decode(&f, FormulaDialect::R97, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "@SUM(B1..B3)*2");
    }

    #[test]
    fn if_with_absolute_ref_text_and_parens() {
        // @IF(($A$1>0),"yes","no")
        let mut f = cell(0, 0, 0, 0);
        f.extend(snum32(0));
        f.extend([25, 4]); // >, parens
        f.extend(b"\x06yes\0\x06no\0");
        f.extend([59, 3]); // @IF (fixed 3), return
        let e = decode(&f, FormulaDialect::R97, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), r#"@IF(($A$1>0),"yes","no")"#);
    }

    #[test]
    fn other_sheet_reference_shows_sheet_letter() {
        let f = [cell(0x07, 4, 2, 3), vec![3]].concat();
        let e = decode(&f, FormulaDialect::Wk3, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "C:D5");
    }

    #[test]
    fn wk3_constants_use_ten_byte_floats_and_snum16() {
        let mut f = vec![0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0xFF, 0x3F]; // 1.0 as f80
        f.extend([5, 84, 0]); // snum16 42
        f.extend([15, 3]);
        let e = decode(&f, FormulaDialect::Wk3, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "1+42");
    }

    #[test]
    fn named_ranges_and_negation() {
        let f = b"\x07SALES\0\x0e\x08RATE\0\x11\x03";
        let e = decode(f, FormulaDialect::R97, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "-SALES*$RATE");
    }

    #[test]
    fn function_past_255_stored_as_addin_call() {
        // From loan.12m: @ISEMPTY(E6) is `7a 01 <len 20> 18 01 "@<<@123>>ISEMPTY(" 00`.
        let mut f = cell(0x07, 5, 0, 4);
        f.extend([122, 1, 20, 0, 0x18, 0x01]);
        f.extend(b"@<<@123>>ISEMPTY(\0");
        f.push(3);
        let e = decode(&f, FormulaDialect::R97, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "@ISEMPTY(E6)");
    }

    #[test]
    fn function_past_255_in_memory_form() {
        // `05 <285>` then opcode 166 with one extra argument = @NETWORKDAYS(A1,B1).
        let mut f = cell(0x07, 0, 0, 0);
        f.extend(cell(0x07, 0, 0, 1));
        f.extend(snum32(285));
        f.extend([166, 3, 3]);
        let e = decode(&f, FormulaDialect::R97, HOME).unwrap();
        assert_eq!(e.to_lotus(HOME), "@NETWORKDAYS(A1,B1)");
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert_eq!(
            decode(&[15, 3], FormulaDialect::R97, HOME),
            Err(FormulaError::StackUnderflow(0))
        );
        assert_eq!(
            decode(&[1, 0, 0], FormulaDialect::R97, HOME),
            Err(FormulaError::Truncated(2))
        );
        assert_eq!(
            decode(&[], FormulaDialect::R97, HOME),
            Err(FormulaError::NoReturn)
        );
        assert!(matches!(
            decode(&[12, 3], FormulaDialect::R97, HOME),
            Err(FormulaError::UnknownOpcode { opcode: 12, .. })
        ));
    }
}
