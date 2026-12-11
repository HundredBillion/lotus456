//! Encode formulas into 1-2-3's token bytes: the inverse of
//! [`crate::formula::decode`], for the .wk3/.wk4 and .123 dialects.
//!
//! Tokens are postfix: operands, then the operator or function, then
//! opcode 3 (return). The .123 rules were checked by re-encoding every
//! formula in 1-2-3 9.8's sample files and comparing bytes
//! (tests/samples.rs).

use crate::address::CellRef;
use crate::formula::{BinaryOp, Expr, FormulaDialect, UnaryOp};
use crate::functions::{self, Arity, ADDIN_CALL};
use crate::Address;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    #[error("@{name} takes {want} arguments, not {got}")]
    Arguments { name: String, want: u8, got: usize },
    #[error("@{0} has more than 255 arguments")]
    TooManyArguments(String),
    #[error("the .wk1 format cannot hold {0}")]
    NotInWk1(String),
}

/// Encode `e`, the formula in cell `home`, for `dialect`.
pub fn encode(e: &Expr, dialect: FormulaDialect, home: Address) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::new();
    if dialect == FormulaDialect::Wk1 {
        wk1(e, home, &mut out)?;
    } else {
        modern(e, dialect, &mut out)?;
    }
    out.push(3);
    Ok(out)
}

fn ref_bits(r: &CellRef) -> u8 {
    u8::from(r.col_relative) | u8::from(r.row_relative) << 1 | u8::from(r.sheet_relative) << 2
}

fn push_addr(out: &mut Vec<u8>, a: Address) {
    out.extend_from_slice(&a.row.to_le_bytes());
    out.push(a.sheet);
    out.push(a.col);
}

/// LMBCS bytes for `s`, NUL-terminated.
fn zstring(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&crate::text::encode_lmbcs(s));
    out.push(0);
}

/// A number constant. 1-2-3 9 writes most small numbers as opcode 5 with
/// a packed 32-bit value (.123) or 16-bit value (.wk3/.wk4), and 0 always
/// as a full float. (It is not consistent: the samples hold 30 both as
/// `3 x 10` and as `30`, and 34700 both packed and as a float; either
/// form reads back the same.)
fn number(out: &mut Vec<u8>, v: f64, dialect: FormulaDialect) {
    if v == 0.0 {
        if dialect == FormulaDialect::R97 {
            out.push(0);
            out.extend_from_slice(&v.to_le_bytes());
        } else {
            out.push(0);
            out.extend_from_slice(&crate::number::f64_to_f80(v));
        }
        return;
    }
    if dialect == FormulaDialect::R97 {
        if let Some(packed) = crate::number::f64_to_snum32(v) {
            out.push(5);
            out.extend_from_slice(&packed.to_le_bytes());
        } else {
            out.push(0);
            out.extend_from_slice(&v.to_le_bytes());
        }
    } else if let Some(packed) = crate::number::f64_to_snum16(v) {
        out.push(5);
        out.extend_from_slice(&packed.to_le_bytes());
    } else {
        out.push(0);
        out.extend_from_slice(&crate::number::f64_to_f80(v));
    }
}

fn binary_opcode(op: BinaryOp) -> u8 {
    use BinaryOp::*;
    match op {
        Add => 15,
        Sub => 16,
        Mul => 17,
        Div => 18,
        Pow => 19,
        Eq => 20,
        Ne => 21,
        Le => 22,
        Ge => 23,
        Lt => 24,
        Gt => 25,
        And => 26,
        Or => 27,
        Concat => 30,
    }
}

fn unary_opcode(op: UnaryOp) -> u8 {
    match op {
        UnaryOp::Neg => 14,
        UnaryOp::Not => 28,
        UnaryOp::Plus => 29,
    }
}

fn modern(e: &Expr, dialect: FormulaDialect, out: &mut Vec<u8>) -> Result<(), EncodeError> {
    match e {
        Expr::Number(v) => number(out, *v, dialect),
        Expr::Text(t) => {
            out.push(6);
            zstring(out, t);
        }
        Expr::Cell(r) => {
            out.push(1);
            out.push(ref_bits(r));
            push_addr(out, r.addr);
        }
        Expr::Range(a, b) => {
            out.push(2);
            // Bit 7: the range is in normal order (every sample range typed
            // backwards, like I107..I11, has it clear).
            let (p, q) = (a.addr, b.addr);
            let ordered = p.sheet <= q.sheet && p.col <= q.col && p.row <= q.row;
            out.push(u8::from(ordered) << 7 | ref_bits(a) | ref_bits(b) << 3);
            push_addr(out, a.addr);
            push_addr(out, b.addr);
        }
        Expr::Name { name, absolute } => {
            out.push(if *absolute { 8 } else { 7 });
            zstring(out, name);
        }
        Expr::RefError => {
            // A reference to deleted cells. The decoder reads opcodes 9-11
            // as ERR; the one sample (shell.12m B:A15) uses 10 and 5 bytes.
            out.push(10);
            out.extend_from_slice(&[0; 5]);
        }
        Expr::Paren(a) => {
            modern(a, dialect, out)?;
            out.push(4);
        }
        Expr::Unary(op, a) => {
            modern(a, dialect, out)?;
            out.push(unary_opcode(*op));
        }
        Expr::Binary(op, a, b) => {
            modern(a, dialect, out)?;
            modern(b, dialect, out)?;
            out.push(binary_opcode(*op));
        }
        Expr::Function { name, args } => {
            for a in args {
                modern(a, dialect, out)?;
            }
            let argc = u8::try_from(args.len())
                .map_err(|_| EncodeError::TooManyArguments(name.clone()))?;
            // Functions from 166 up are stored in memory as an extended call
            // (opcode 166), and 1-2-3 9.8 writes every one of those as an
            // add-in call (writer at VA 0x3C279D2).
            let f = functions::by_name(name).map(|f| crate::formula::wk3_swap(f, dialect));
            match f.filter(|f| f.number < 166 && !f.is_internal()) {
                Some(f) => {
                    out.push(f.number as u8);
                    match f.arity() {
                        Arity::Fixed(n) if n == argc => {}
                        Arity::Fixed(n) => {
                            return Err(EncodeError::Arguments {
                                name: name.clone(),
                                want: n,
                                got: args.len(),
                            })
                        }
                        Arity::Variable { .. } => out.push(argc),
                    }
                }
                None => {
                    // Functions numbered past 255 (and add-in functions) are
                    // add-in calls: count, u16 length, then `18 01`, the name
                    // as `@<<@123>>NAME(` for built-ins, and a NUL.
                    let text = if let Some(f) = f {
                        format!("@<<@123>>{}(", f.name)
                    } else {
                        format!("@{name}(")
                    };
                    let mut data = vec![0x18, 0x01];
                    data.extend_from_slice(&crate::text::encode_lmbcs(&text));
                    data.push(0);
                    out.push(ADDIN_CALL as u8);
                    out.push(argc);
                    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                    out.extend_from_slice(&data);
                }
            }
        }
    }
    Ok(())
}

/// .wks/.wk1: references are u16 column, u16 row, with bit 15 marking a
/// relative part stored as an offset from the formula's cell; numbers are
/// f64 (opcode 0) or i16 (opcode 5); operators are numbered 6 lower.
fn wk1(e: &Expr, home: Address, out: &mut Vec<u8>) -> Result<(), EncodeError> {
    let cell = |out: &mut Vec<u8>, r: &CellRef| -> Result<(), EncodeError> {
        if r.addr.sheet != home.sheet {
            return Err(EncodeError::NotInWk1("references to other sheets".into()));
        }
        let col = if r.col_relative {
            0x8000 | (r.addr.col.wrapping_sub(home.col) as u16)
        } else {
            r.addr.col as u16
        };
        let row = if r.row_relative {
            0x8000 | (r.addr.row.wrapping_sub(home.row) & 0x1FFF)
        } else {
            r.addr.row
        };
        out.extend_from_slice(&col.to_le_bytes());
        out.extend_from_slice(&row.to_le_bytes());
        Ok(())
    };
    match e {
        Expr::Number(v) => {
            if v.fract() == 0.0
                && (-32768.0..=32767.0).contains(v)
                && !(*v == 0.0 && v.is_sign_negative())
            {
                out.push(5);
                out.extend_from_slice(&(*v as i16).to_le_bytes());
            } else {
                out.push(0);
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        Expr::Text(t) => {
            out.push(6);
            out.extend_from_slice(&crate::text::encode_lics(t));
            out.push(0);
        }
        Expr::Cell(r) => {
            out.push(1);
            cell(out, r)?;
        }
        Expr::Range(a, b) => {
            out.push(2);
            cell(out, a)?;
            cell(out, b)?;
        }
        Expr::Name { .. } => {
            return Err(EncodeError::NotInWk1(
                "range names inside formulas (Release 2 stores the address)".into(),
            ))
        }
        Expr::RefError => return Err(EncodeError::NotInWk1("ERR references".into())),
        Expr::Paren(a) => {
            wk1(a, home, out)?;
            out.push(4);
        }
        Expr::Unary(op, a) => {
            wk1(a, home, out)?;
            out.push(unary_opcode(*op) - 6);
        }
        Expr::Binary(op, a, b) => {
            wk1(a, home, out)?;
            wk1(b, home, out)?;
            out.push(binary_opcode(*op) - 6);
        }
        Expr::Function { name, args } => {
            let f = functions::by_name(name)
                .ok_or_else(|| EncodeError::NotInWk1(format!("@{name}")))?;
            let (op, counted) = functions::wk1_opcode(f.number)
                .ok_or_else(|| EncodeError::NotInWk1(format!("@{name}")))?;
            for a in args {
                wk1(a, home, out)?;
            }
            out.push(op);
            if counted {
                out.push(
                    u8::try_from(args.len())
                        .map_err(|_| EncodeError::TooManyArguments(name.clone()))?,
                );
            } else if functions::wk1_fixed_args(f) as usize != args.len() {
                return Err(EncodeError::Arguments {
                    name: name.clone(),
                    want: functions::wk1_fixed_args(f),
                    got: args.len(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::decode;
    use crate::parse::parse;

    #[test]
    fn round_trips_through_decode() {
        let home: Address = "B:C7".parse().unwrap();
        for text in [
            "A1+B:$C$2*-3.25",
            "@SUM(A1..B5;10)/@ROWS(A:A1..C:D4)",
            "(1+2)^2>=3#AND##NOT#(A1=\"x\")",
            "@IF(A1<0;\"neg\"&\"!\";@ROUND(A1;2))",
            "TOTAL*2+$RATE",
            "@ISEMPTY(A1)+@PI",
            "100000*12345678.5",
        ] {
            let e = parse(text, home).unwrap();
            for d in [FormulaDialect::Wk3, FormulaDialect::R97] {
                let bytes = encode(&e, d, home).unwrap();
                let back = decode(&bytes, d, home).unwrap();
                assert_eq!(back.to_lotus(home), e.to_lotus(home), "{text} {d:?}");
            }
        }
    }

    #[test]
    fn wk1_round_trips() {
        let home: Address = "A:C7".parse().unwrap();
        for text in [
            "A1+$B$2*-3.25",
            "@SUM(A1..B5;10)/2",
            "@IF(A1<0;\"neg\";@ROUND(A1;2))",
        ] {
            let e = parse(text, home).unwrap();
            let bytes = encode(&e, FormulaDialect::Wk1, home).unwrap();
            let back = decode(&bytes, FormulaDialect::Wk1, home).unwrap();
            assert_eq!(back.to_lotus(home), e.to_lotus(home), "{text}");
        }
    }
}
