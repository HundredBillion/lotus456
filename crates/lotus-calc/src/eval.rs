//! Expression evaluation and cell recalculation.

use crate::functions;
use crate::Value;
use lotus_file::formula::{BinaryOp, Expr, UnaryOp};
use lotus_file::{Address, Cell, Workbook};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// How references to other formula cells are resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Recalculate everything from the constants up.
    Recalc,
    /// Use the value 1-2-3 saved for every other formula cell. This checks
    /// each formula on its own, so one wrong function does not spread.
    UseSavedValues,
}

/// A rectangular block of cells, possibly across sheets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: Address,
    pub end: Address,
}

impl Range {
    pub(crate) fn normalized(a: Address, b: Address) -> Self {
        Range {
            start: Address::new(a.sheet.min(b.sheet), a.col.min(b.col), a.row.min(b.row)),
            end: Address::new(a.sheet.max(b.sheet), a.col.max(b.col), a.row.max(b.row)),
        }
    }
    pub fn rows(&self) -> u32 {
        (self.end.row - self.start.row) as u32 + 1
    }
    pub fn cols(&self) -> u32 {
        (self.end.col - self.start.col) as u32 + 1
    }
    pub fn sheets(&self) -> u32 {
        (self.end.sheet - self.start.sheet) as u32 + 1
    }
    pub fn is_single(&self) -> bool {
        self.start == self.end
    }
}

/// A function argument: a plain value, or a reference that functions such
/// as @SUM read cell by cell.
#[derive(Debug, Clone)]
pub enum Arg {
    Value(Value),
    Ref(Range),
}

/// What @INFO reports about the running program. The defaults are those
/// of 1-2-3 in Ready mode with one workbook open.
#[derive(Debug, Clone)]
pub struct Session {
    /// @INFO("mode"): 1 Ready, 3 Menu, 4 Value, 5 Point, 6 Edit, ...
    pub mode: u8,
    /// Open workbooks.
    pub files: usize,
    /// The top left cell showing in the window.
    pub origin: Option<Address>,
    /// Screen width and height in pixels.
    pub screen: Option<(u32, u32)>,
    pub manual_recalc: bool,
    /// The full path of the workbook's file, for @ISFILE(name;0).
    pub path: Option<String>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            mode: 1,
            files: 1,
            origin: None,
            screen: None,
            manual_recalc: false,
            path: None,
        }
    }
}

pub struct Engine<'a> {
    pub(crate) wb: &'a Workbook,
    mode: Mode,
    /// Where the cell pointer is, for @CELLPOINTER.
    pointer: Option<Address>,
    /// What @INFO reports about the program around the workbook.
    session: Session,
    /// Fixed @NOW value (a date number), or None for the system clock.
    clock: Option<f64>,
    /// State of the @RAND generator (xorshift).
    rng: std::cell::Cell<u64>,
    values: RefCell<HashMap<Address, Value>>,
    reusable: std::cell::Cell<bool>,
    /// Formula cells being calculated right now, inner-most last.
    active: RefCell<HashSet<Address>>,
    /// Cells waiting, in [`Engine::value`]'s work list, for a cell deeper
    /// down: each depends on the next, so a reference back to one is
    /// circular.
    waiting: RefCell<HashSet<Address>>,
    /// How many formula cells are being calculated inside one another.
    depth: std::cell::Cell<usize>,
    /// The cell met at [`MAX_DEPTH`], to be calculated first; while set,
    /// nothing more is calculated or remembered.
    deeper: std::cell::Cell<Option<Address>>,
}

/// How many formula cells may be calculated inside one another before a
/// chain is broken up, so that long chains (each row adding to the one
/// above, thousands of rows down) do not run out of stack.
const MAX_DEPTH: usize = 64;

impl<'a> Engine<'a> {
    pub fn new(wb: &'a Workbook) -> Self {
        Self::with_mode(wb, Mode::Recalc)
    }

    pub fn with_mode(wb: &'a Workbook, mode: Mode) -> Self {
        Engine {
            wb,
            mode,
            clock: None,
            pointer: None,
            session: Session::default(),
            rng: std::cell::Cell::new(0),
            values: RefCell::default(),
            reusable: std::cell::Cell::new(true),
            active: RefCell::default(),
            waiting: RefCell::default(),
            depth: std::cell::Cell::new(0),
            deeper: std::cell::Cell::new(None),
        }
    }

    /// Seed a repaint from calculations for the same, unchanged workbook.
    pub fn with_cached_values(mut self, values: HashMap<Address, Value>) -> Self {
        self.values = RefCell::new(values);
        self
    }

    /// Only carry values across repaints if all evaluated functions were
    /// independent of the clock, pointer, filesystem and host session.
    pub fn into_repaint_cache(self) -> HashMap<Address, Value> {
        if self.reusable.get() {
            self.values.into_inner()
        } else {
            HashMap::new()
        }
    }

    /// Set the file name 1-2-3 would report for this workbook.
    pub fn with_file_name(mut self, name: impl Into<String>) -> Self {
        self.session.path = Some(name.into());
        self
    }

    /// Use `now` (a date number with time fraction) for @NOW and @TODAY,
    /// e.g. the local time of the user interface, instead of the system
    /// clock in UTC.
    pub fn with_clock(mut self, now: f64) -> Self {
        self.clock = Some(now);
        self
    }

    /// Tell the engine where the cell pointer is (for @CELLPOINTER).
    pub fn with_pointer(mut self, at: Address) -> Self {
        self.pointer = Some(at);
        self
    }

    /// Tell the engine about the program around it, for @INFO.
    pub fn with_session(mut self, session: Session) -> Self {
        self.session = session;
        self
    }

    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    pub(crate) fn pointer(&self) -> Option<Address> {
        self.pointer
    }

    pub(crate) fn now(&self) -> f64 {
        self.clock.unwrap_or_else(|| {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            // 1 January 1970 is date number 25569.
            25569.0 + secs / 86400.0
        })
    }

    /// A random number in [0, 1).
    pub(crate) fn random(&self) -> f64 {
        let mut x = self.rng.get();
        if x == 0 {
            x = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E37_79B9_7F4A_7C15)
                | 1;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng.set(x);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// `<<name>>` for references that include the file, or "" if unknown.
    pub(crate) fn file_prefix(&self) -> String {
        self.file_name()
            .map(|n| format!("<<{n}>>"))
            .unwrap_or_default()
    }

    pub(crate) fn file_name(&self) -> Option<&str> {
        self.session.path.as_deref()
    }

    /// Evaluate formula text typed in 1-2-3 syntax, as if entered in `home`.
    pub fn evaluate(
        &self,
        text: &str,
        home: Address,
    ) -> Result<Value, lotus_file::parse::ParseError> {
        let e = lotus_file::parse::parse(text, home)?;
        Ok(self.calculate(&e, home))
    }

    /// The value of a cell. Formula cells are calculated once, after the
    /// cells they depend on, and the result is remembered. A circular
    /// reference gives the value 1-2-3 saved.
    pub fn value(&self, at: Address) -> Value {
        if self.depth.get() > 0 {
            return self.value_inside(at);
        }
        // Called from outside a formula: work down long chains a piece at a
        // time. Each try either finishes or names a deeper cell to do first.
        let mut work = vec![at];
        while let Some(&c) = work.last() {
            if self.values.borrow().contains_key(&c) {
                work.pop();
                if let Some(&next) = work.last() {
                    self.waiting.borrow_mut().remove(&next);
                }
                continue;
            }
            let v = self.value_inside(c);
            match self.deeper.take() {
                Some(d) => {
                    self.waiting.borrow_mut().insert(c);
                    work.push(d);
                }
                // Not a formula, or a circular one: nothing was remembered.
                None if !self.values.borrow().contains_key(&c) => {
                    self.waiting.borrow_mut().clear();
                    return v;
                }
                None => {}
            }
        }
        self.values
            .borrow()
            .get(&at)
            .cloned()
            .unwrap_or(Value::Blank)
    }

    fn value_inside(&self, at: Address) -> Value {
        if let Some(v) = self.values.borrow().get(&at) {
            return v.clone();
        }
        if self.deeper.get().is_some() {
            // This try is being abandoned; the value does not matter.
            return Value::Err;
        }
        let v = match self.wb.get(at) {
            None => Value::Blank,
            Some(Cell::Number(n)) => Value::Number(*n),
            Some(Cell::Label { text, .. }) => Value::Text(text.clone()),
            Some(Cell::Error) => Value::Err,
            Some(Cell::NotAvailable) => Value::Na,
            Some(Cell::Formula {
                cached: Some(n), ..
            }) if self.mode == Mode::UseSavedValues => saved(*n),
            Some(Cell::Formula {
                cached_text: Some(t),
                ..
            }) if self.mode == Mode::UseSavedValues => Value::Text(t.clone()),
            Some(Cell::Formula {
                expr,
                cached,
                cached_text,
                ..
            }) => {
                if self.waiting.borrow().contains(&at) || !self.active.borrow_mut().insert(at) {
                    // Circular: fall back to the saved value.
                    return match (cached, cached_text) {
                        (Some(n), _) => saved(*n),
                        (_, Some(t)) => Value::Text(t.clone()),
                        _ => Value::Err,
                    };
                }
                if self.depth.get() >= MAX_DEPTH {
                    self.active.borrow_mut().remove(&at);
                    self.deeper.set(Some(at));
                    return Value::Err;
                }
                self.depth.set(self.depth.get() + 1);
                let v = match expr {
                    Ok(e) => self.calculate(e, at),
                    Err(_) => Value::Err,
                };
                self.depth.set(self.depth.get() - 1);
                self.active.borrow_mut().remove(&at);
                if self.deeper.get().is_some() {
                    return v;
                }
                v
            }
        };
        self.values.borrow_mut().insert(at, v.clone());
        v
    }

    /// Calculate one formula as if it were in cell `home`. A formula that
    /// only points at an empty cell gives 0, as in 1-2-3.
    pub fn calculate(&self, e: &Expr, home: Address) -> Value {
        match self.eval(e, home) {
            Value::Blank => Value::Number(0.0),
            v => v,
        }
    }

    pub(crate) fn eval(&self, e: &Expr, home: Address) -> Value {
        match self.arg(e, home) {
            Arg::Value(v) => v,
            Arg::Ref(r) if r.is_single() => self.value(r.start),
            // A multi-cell range where one value is needed.
            Arg::Ref(_) => Value::Err,
        }
    }

    /// Evaluate an expression, keeping references as references.
    pub(crate) fn arg(&self, e: &Expr, home: Address) -> Arg {
        match e {
            Expr::Cell(c) => Arg::Ref(Range::normalized(c.addr, c.addr)),
            Expr::Range(a, b) => Arg::Ref(Range::normalized(a.addr, b.addr)),
            Expr::Name { name, .. } => match self.wb.name(name) {
                Some(n) => Arg::Ref(Range::normalized(n.start, n.end)),
                None => Arg::Value(Value::Err),
            },
            Expr::Paren(inner) => self.arg(inner, home),
            other => Arg::Value(self.eval_value(other, home)),
        }
    }

    fn eval_value(&self, e: &Expr, home: Address) -> Value {
        match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(t) => Value::Text(t.clone()),
            Expr::RefError => Value::Err,
            Expr::Cell(_) | Expr::Range(..) | Expr::Name { .. } | Expr::Paren(_) => {
                self.eval(e, home)
            }
            Expr::Unary(op, inner) => {
                let v = self.eval(inner, home);
                match v.as_number() {
                    Err(err) => err,
                    Ok(n) => match op {
                        UnaryOp::Neg => Value::number(-n),
                        UnaryOp::Plus => v_or_number(v, n),
                        UnaryOp::Not => Value::bool(n == 0.0),
                    },
                }
            }
            Expr::Binary(op, a, b) => self.binary(*op, a, b, home),
            Expr::Function { name, args } => {
                if !matches!(
                    name.as_str(),
                    "SUM" | "AVG" | "COUNT" | "MIN" | "MAX" | "ABS" | "ROUND" | "IF"
                ) {
                    self.reusable.set(false);
                }
                functions::call(self, name, args, home)
            }
        }
    }

    fn binary(&self, op: BinaryOp, a: &Expr, b: &Expr, home: Address) -> Value {
        use BinaryOp::*;
        let x = self.eval(a, home);
        let y = self.eval(b, home);
        match op {
            Concat => match (x.as_text(), y.as_text()) {
                (Ok(s), Ok(t)) => Value::Text(s + &t),
                (Err(e), _) | (_, Err(e)) => e,
            },
            Eq | Ne | Lt | Gt | Le | Ge => match compare(&x, &y) {
                Err(e) => e,
                Ok(ord) => Value::bool(match op {
                    Eq => ord.is_eq(),
                    Ne => !ord.is_eq(),
                    Lt => ord.is_lt(),
                    Gt => ord.is_gt(),
                    Le => ord.is_le(),
                    _ => ord.is_ge(),
                }),
            },
            _ => {
                let (p, q) = match (x.as_number(), y.as_number()) {
                    (Ok(p), Ok(q)) => (p, q),
                    (Err(e), _) | (_, Err(e)) => return e,
                };
                match op {
                    Add => Value::number(p + q),
                    Sub => Value::number(p - q),
                    Mul => Value::number(p * q),
                    Div if q == 0.0 => Value::Err,
                    Div => Value::number(p / q),
                    Pow => Value::number(p.powf(q)),
                    And => Value::bool(p != 0.0 && q != 0.0),
                    Or => Value::bool(p != 0.0 || q != 0.0),
                    _ => unreachable!(),
                }
            }
        }
    }

    /// Every cell in a range that is not blank, as (address, value).
    /// Values of the non-blank cells of `r` in 1-2-3's range order: sheet
    /// by sheet, column by column, top to bottom.
    pub(crate) fn cells_in_column_order(&self, r: Range) -> Vec<Value> {
        let mut cells = self.cells_in(r);
        cells.sort_by_key(|(a, _)| (a.sheet, a.col, a.row));
        cells.into_iter().map(|(_, v)| v).collect()
    }

    pub(crate) fn cells_in(&self, r: Range) -> Vec<(Address, Value)> {
        let mut out = Vec::new();
        for s in r.start.sheet..=r.end.sheet {
            let Some(sheet) = self.wb.sheets.get(s as usize) else {
                continue;
            };
            for (&(row, col), _) in sheet.cells.range((r.start.row, 0)..=(r.end.row, u8::MAX)) {
                if col < r.start.col || col > r.end.col {
                    continue;
                }
                let at = Address::new(s, col, row);
                out.push((at, self.value(at)));
            }
        }
        out
    }
}

/// A formula's saved value: a number, or ERR / NA as .123 files mark them.
pub(crate) fn saved(n: f64) -> Value {
    match n.to_bits() {
        lotus_file::SAVED_ERR => Value::Err,
        lotus_file::SAVED_NA => Value::Na,
        _ => Value::Number(n),
    }
}

fn v_or_number(v: Value, n: f64) -> Value {
    match v {
        Value::Text(_) => v,
        _ => Value::Number(n),
    }
}

/// 1-2-3 comparison: two strings compare as text (ignoring case), anything
/// else compares as numbers (labels and blanks are 0). A blank cell
/// compared with a string is the empty string.
pub(crate) fn compare(x: &Value, y: &Value) -> Result<std::cmp::Ordering, Value> {
    match (x, y) {
        (Value::Text(_), Value::Text(_) | Value::Blank) | (Value::Blank, Value::Text(_)) => {
            let s = x.as_text()?.to_lowercase();
            let t = y.as_text()?.to_lowercase();
            Ok(s.cmp(&t))
        }
        _ => {
            let p = x.as_number()?;
            let q = y.as_number()?;
            fuzzy_cmp(p, q).ok_or(Value::Err)
        }
    }
}

/// How 1-2-3 compares two numbers (main123w.dll 0x3ba43b0), for its
/// comparison operators and its own calculations: equal when they differ
/// by 2^-52 of the larger or less, so `0.1+0.2=0.3` is true there. Never
/// across a sign, zero, or the bit that puts one at 2 or more in size and
/// the other below (`2-2^-51=2` is false).
pub(crate) fn fuzzy_cmp(a: f64, b: f64) -> Option<std::cmp::Ordering> {
    let ord = a.partial_cmp(&b)?;
    let (ha, hb) = (a.to_bits() >> 32, b.to_bits() >> 32);
    if ord.is_eq() || (ha ^ hb) & 0xC000_0000 != 0 || ha & 0x7FF0_0000 == 0 || hb & 0x7FF0_0000 == 0
    {
        return Some(ord);
    }
    if exponent(a.abs().max(b.abs())) - exponent((a - b).abs()) >= 52 {
        Some(std::cmp::Ordering::Equal)
    } else {
        Some(ord)
    }
}

/// The binary exponent of x > 0 (as the x87 FXTRACT gives it).
fn exponent(x: f64) -> i32 {
    let bits = x.to_bits();
    match ((bits >> 52) & 0x7FF) as i32 {
        0 => -1074 + 63 - (bits & ((1 << 52) - 1)).leading_zeros() as i32,
        e => e - 1023,
    }
}
