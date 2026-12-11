//! Database @functions: @DSUM, @DAVG, @DCOUNT, @DPURECOUNT, @DGET, @DMAX,
//! @DMIN, @DSTD, @DSTDS, @DVAR, @DVARS.
//!
//! `@Dxxx(input;field;[criteria])` (Release 2's three-argument form is the
//! same call). Rules from 1-2-3's help, "Database @function arguments":
//! - input: a range whose first row holds the field names.
//! - field: a field name in quotes, a cell containing one, or a field
//!   offset number (0 = first column).
//! - criteria: a formula in which field names stand for the record being
//!   tested (`BROKER="Dunbar"`), or a criteria range (first row field
//!   names; conditions in one row must all hold, any row may match).
//!   Omitted: every record. Text matches ignore case.
//! - In a criteria formula a blank field counts as 0, so `BROKER="Dunbar"`
//!   also selects records with no broker (the help's 38,200 example).
//! - With several input tables a record is one row from each table, every
//!   combination taken; the criteria (a formula naming fields of at least
//!   two of the tables, or a criteria range) pick the combinations to use.
//!   A field is named `TABLE.field` (table = the input's range name) or by
//!   its name alone if only one table has it; a field offset number is ERR.
//!
//! What 1-2-3 9.8 does where the help says otherwise or nothing
//! (`tools/wine/calc-probe.sh`): `?` and `*` are not wildcards in a
//! criteria formula (`ITEM="p*"` matches only the label p*; they still
//! are in a criteria range); `TABLE.field` works with one table too.
//! 1-2-3 saves the inputs as plain ranges, so a table's name is any range
//! name for exactly its range. A field name that is also a range name is
//! taken as the range when the formula is typed (`Price` becomes F1..G4
//! if PRICE names F1..G4), so such a field must be written `TABLE.field`.

use super::stats::Criterion;
use super::{mean, variance, Call};
use crate::eval::{Arg, Range};
use crate::Value;
use lotus_file::formula::Expr;
use lotus_file::{Address, CellRef};

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

/// An input table: its range, the range names for exactly that range (for
/// `NAME.field`), and its field names by column.
struct Table {
    names: Vec<String>,
    range: Range,
    fields: Vec<(u8, String)>,
}

impl Table {
    fn cell(&self, col: u8, record: u16) -> Address {
        Address::new(self.range.start.sheet, col, self.range.start.row + record)
    }
}

/// A field: which table, which column.
type Field = (usize, u8);

/// Find a field by name: `TABLE.field`, or a name only one table has.
/// `Ok(None)`: no such field; `Err`: the name is in several tables.
fn find(tables: &[Table], name: &str) -> Result<Option<Field>, Value> {
    let name = name.trim();
    if let Some((t, f)) = name.split_once('.') {
        for (i, table) in tables.iter().enumerate() {
            if table.names.iter().any(|n| n.eq_ignore_ascii_case(t)) {
                if let Some(&(col, _)) =
                    table.fields.iter().find(|(_, h)| h.eq_ignore_ascii_case(f))
                {
                    return Ok(Some((i, col)));
                }
            }
        }
    }
    let mut hits = tables.iter().enumerate().filter_map(|(i, t)| {
        t.fields
            .iter()
            .find(|(_, h)| h.eq_ignore_ascii_case(name))
            .map(|&(col, _)| (i, col))
    });
    let first = hits.next();
    match hits.next() {
        Some(_) => Err(Value::Err),
        None => Ok(first),
    }
}

fn eval(c: &Call, name: &str) -> Value {
    if !matches!(
        name,
        "DSUM"
            | "DAVG"
            | "DCOUNT"
            | "DPURECOUNT"
            | "DGET"
            | "DMAX"
            | "DMIN"
            | "DSTD"
            | "DSTDS"
            | "DVAR"
            | "DVARS"
    ) {
        return super::NOT_MINE;
    }
    // Arguments are read from the right: criteria, field, then inputs. With
    // two arguments there is no criteria.
    let (inputs, field_i, crit_i) = match c.n() {
        2 => (1, 1, None),
        n if n >= 3 => (n - 2, n - 2, Some(n - 1)),
        _ => return Value::Err,
    };
    let mut tables = Vec::new();
    for i in 0..inputs {
        let range = tri!(c.range(i));
        if range.rows() < 2 {
            return Value::Err;
        }
        tables.push(Table {
            names: c
                .eng
                .wb
                .names
                .iter()
                .filter(|n| Range::normalized(n.start, n.end) == range)
                .map(|n| n.name.clone())
                .collect(),
            range,
            fields: headers(c, range),
        });
    }
    let field = tri!(field_of(c, field_i, &tables));
    let records = match crit_i {
        // Several tables must be joined by criteria.
        None if tables.len() > 1 => return Value::Err,
        None => (1..tables[0].range.rows() as u16)
            .map(|r| vec![r])
            .collect(),
        Some(i) => tri!(matching_records(c, i, &tables)),
    };
    let values: Vec<Value> = records
        .iter()
        .map(|rec| c.eng.value(tables[field.0].cell(field.1, rec[field.0])))
        .collect();
    let numbers = || -> Result<Vec<f64>, Value> {
        let mut out = Vec::new();
        for v in &values {
            match v {
                Value::Number(n) => out.push(*n),
                Value::Text(_) | Value::Blank => {}
                e => return Err(e.clone()),
            }
        }
        Ok(out)
    };
    match name {
        "DGET" => match values.as_slice() {
            [v] => v.clone(),
            _ => Value::Err,
        },
        "DCOUNT" => {
            Value::Number(values.iter().filter(|v| !matches!(v, Value::Blank)).count() as f64)
        }
        "DPURECOUNT" => Value::Number(
            values
                .iter()
                .filter(|v| matches!(v, Value::Number(_)))
                .count() as f64,
        ),
        _ => {
            let v = tri!(numbers());
            if v.is_empty() {
                return if name == "DSUM" {
                    Value::Number(0.0)
                } else {
                    Value::Err
                };
            }
            Value::number(match name {
                "DSUM" => v.iter().sum(),
                "DAVG" => mean(&v),
                "DMAX" => v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                "DMIN" => v.iter().copied().fold(f64::INFINITY, f64::min),
                "DVAR" => variance(&v, false),
                "DVARS" => variance(&v, true),
                "DSTD" => variance(&v, false).sqrt(),
                _ => variance(&v, true).sqrt(),
            })
        }
    }
}

/// A range's field names, by column.
fn headers(c: &Call, table: Range) -> Vec<(u8, String)> {
    (table.start.col..=table.end.col)
        .filter_map(|col| {
            match c
                .eng
                .value(Address::new(table.start.sheet, col, table.start.row))
            {
                Value::Text(t) => Some((col, t.trim().to_string())),
                _ => None,
            }
        })
        .collect()
}

fn field_of(c: &Call, i: usize, tables: &[Table]) -> Result<Field, Value> {
    match c.value(i) {
        // An offset number names a column of the only table.
        Value::Number(n) if tables.len() == 1 => {
            let off = n.trunc();
            let table = tables[0].range;
            if off < 0.0 || off >= table.cols() as f64 {
                Err(Value::Err)
            } else {
                Ok((0, table.start.col + off as u8))
            }
        }
        Value::Text(t) => find(tables, &t)?.ok_or(Value::Err),
        e if e.is_error() => Err(e),
        _ => Err(Value::Err),
    }
}

/// Every combination of records, one from each table (record numbers
/// are row offsets from the header row), first table slowest.
fn combinations(tables: &[Table]) -> Vec<Vec<u16>> {
    let mut out = vec![Vec::new()];
    for t in tables {
        out = out
            .into_iter()
            .flat_map(|rec| {
                (1..t.range.rows() as u16).map(move |r| {
                    let mut rec = rec.clone();
                    rec.push(r);
                    rec
                })
            })
            .collect();
    }
    out
}

/// The records (one row number per table) that meet criteria argument `i`.
fn matching_records(c: &Call, i: usize, tables: &[Table]) -> Result<Vec<Vec<u16>>, Value> {
    // A reference is a criteria range; anything else a criteria formula.
    let crit_expr = &c.args[i];
    let mut named = Vec::new();
    tables_named(crit_expr, tables, c, &mut named)?;
    if let Arg::Ref(cr) = c.arg(i) {
        if cr.rows() >= 2 && named.is_empty() {
            return Ok(combinations(tables)
                .into_iter()
                .filter(|rec| range_criteria_match(c, cr, tables, rec))
                .collect());
        }
    }
    // A formula must name fields of at least two of several tables.
    named.sort_unstable();
    named.dedup();
    if tables.len() > 1 && named.len() < 2 {
        return Err(Value::Err);
    }
    let mut out = Vec::new();
    for rec in combinations(tables) {
        let e = bind_fields(crit_expr, tables, &rec, c);
        let v = c.eng.calculate(&e, c.home);
        match v.as_number() {
            Ok(n) if n != 0.0 => out.push(rec),
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// The tables whose fields `e` mentions (a name that is a field makes it a
/// formula, even if 1-2-3 would also take it as a range); ERR for a field
/// name several tables have.
fn tables_named(e: &Expr, tables: &[Table], c: &Call, out: &mut Vec<usize>) -> Result<(), Value> {
    match e {
        Expr::Name { name, .. } if !is_range_name(c, name) => {
            if let Some((t, _)) = find(tables, name)? {
                out.push(t);
            }
        }
        Expr::Unary(_, a) | Expr::Paren(a) => tables_named(a, tables, c, out)?,
        Expr::Binary(_, a, b) => {
            tables_named(a, tables, c, out)?;
            tables_named(b, tables, c, out)?;
        }
        Expr::Function { args, .. } => {
            for a in args {
                tables_named(a, tables, c, out)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether `name` is a range name: 1-2-3 takes it as the range, not as a
/// field of the same name, when the formula is typed.
fn is_range_name(c: &Call, name: &str) -> bool {
    c.eng
        .wb
        .names
        .iter()
        .any(|n| n.name.eq_ignore_ascii_case(name))
}

/// `e` with field names replaced by the record's cells (a blank cell
/// becomes 0, as 1-2-3 does).
fn bind_fields(e: &Expr, tables: &[Table], rec: &[u16], c: &Call) -> Expr {
    let bind = |x: &Expr| bind_fields(x, tables, rec, c);
    match e {
        Expr::Name { name, .. } if is_range_name(c, name) => e.clone(),
        Expr::Name { name, .. } => match find(tables, name) {
            Ok(Some((t, col))) => {
                let at = tables[t].cell(col, rec[t]);
                match c.eng.value(at) {
                    Value::Blank => Expr::Number(0.0),
                    _ => Expr::Cell(CellRef {
                        addr: at,
                        col_relative: false,
                        row_relative: false,
                        sheet_relative: false,
                    }),
                }
            }
            _ => e.clone(),
        },
        Expr::Binary(op, a, b) => Expr::Binary(*op, Box::new(bind(a)), Box::new(bind(b))),
        Expr::Unary(op, a) => Expr::Unary(*op, Box::new(bind(a))),
        Expr::Paren(a) => Expr::Paren(Box::new(bind(a))),
        Expr::Function { name, args } => Expr::Function {
            name: name.clone(),
            args: args.iter().map(bind).collect(),
        },
        other => other.clone(),
    }
}

/// A criteria range: row 1 field names, each later row a set of
/// conditions that must all hold; a record matches if any row does.
fn range_criteria_match(c: &Call, cr: Range, tables: &[Table], rec: &[u16]) -> bool {
    let names: Vec<(u8, Field)> = (cr.start.col..=cr.end.col)
        .filter_map(
            |col| match c.eng.value(Address::new(cr.start.sheet, col, cr.start.row)) {
                Value::Text(t) => match find(tables, &t) {
                    Ok(Some(f)) => Some((col, f)),
                    _ => None,
                },
                _ => None,
            },
        )
        .collect();
    for crow in cr.start.row + 1..=cr.end.row {
        let mut all = true;
        for &(ccol, (t, tcol)) in &names {
            let cond_at = Address::new(cr.start.sheet, ccol, crow);
            let r = rec[t];
            let record = c.eng.value(tables[t].cell(tcol, r));
            let ok = match c.eng.wb.get(cond_at) {
                None => true,
                // A formula condition refers to the first record; move it
                // to this record.
                Some(lotus_file::Cell::Formula { expr: Ok(e), .. }) => {
                    let moved = shift_rows(e, i32::from(r) - 1);
                    c.eng
                        .calculate(&moved, cond_at)
                        .as_number()
                        .is_ok_and(|n| n != 0.0)
                }
                Some(_) => match c.eng.value(cond_at) {
                    Value::Text(t) if t.trim().is_empty() => true,
                    Value::Text(t) => Criterion::parse(&t).matches(&record),
                    v @ Value::Number(_) => {
                        Criterion::Compare(super::stats::Op::Eq, v).matches(&record)
                    }
                    _ => false,
                },
            };
            if !ok {
                all = false;
                break;
            }
        }
        if all {
            return true;
        }
    }
    false
}

/// Move the relative row parts of every reference in `e` by `dr` rows.
fn shift_rows(e: &Expr, dr: i32) -> Expr {
    let mv = |r: &CellRef| {
        let mut r = *r;
        if r.row_relative {
            r.addr.row = (i32::from(r.addr.row) + dr).clamp(0, i32::from(u16::MAX)) as u16;
        }
        r
    };
    match e {
        Expr::Cell(r) => Expr::Cell(mv(r)),
        Expr::Range(a, b) => Expr::Range(mv(a), mv(b)),
        Expr::Unary(op, a) => Expr::Unary(*op, Box::new(shift_rows(a, dr))),
        Expr::Paren(a) => Expr::Paren(Box::new(shift_rows(a, dr))),
        Expr::Binary(op, a, b) => Expr::Binary(
            *op,
            Box::new(shift_rows(a, dr)),
            Box::new(shift_rows(b, dr)),
        ),
        Expr::Function { name, args } => Expr::Function {
            name: name.clone(),
            args: args.iter().map(|a| shift_rows(a, dr)).collect(),
        },
        other => other.clone(),
    }
}
