//! LotusScript values: the scalar types, Variant contents, arrays, lists,
//! objects.
//!
//! The scalar types are those of "Data types" in the LotusScript Language
//! Reference: Integer (16-bit), Long (32-bit), Single, Double, Currency (a
//! 64-bit count of ten-thousandths), String, and the Variant-only Empty,
//! Null, Date/Time and Boolean. `DataType` numbers them as `V_*` in
//! lsconst.lss.

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::interp::Instance;

#[derive(Clone)]
pub enum Value {
    Empty,
    Null,
    /// The Boolean result of a comparison or of TRUE / FALSE.
    Bool(bool),
    Int(i16),
    Long(i32),
    Single(f32),
    Double(f64),
    /// Ten-thousandths.
    Currency(i64),
    /// Days since 30 December 1899, time as the fraction.
    Date(f64),
    Str(Rc<str>),
    Array(Rc<RefCell<Array>>),
    List(Rc<RefCell<List>>),
    /// An instance of a class defined in a script.
    Object(Rc<RefCell<Instance>>),
    /// An object of the product (1-2-3's Range, Document...).
    Product(ProductRef),
    /// An instance of a user-defined type (copied on assignment).
    Record(Rc<RefCell<Record>>),
    Nothing,
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Empty => write!(f, "Empty"),
            Value::Null => write!(f, "Null"),
            Value::Bool(b) => write!(f, "Bool({b})"),
            Value::Int(n) => write!(f, "Int({n})"),
            Value::Long(n) => write!(f, "Long({n})"),
            Value::Single(n) => write!(f, "Single({n})"),
            Value::Double(n) => write!(f, "Double({n})"),
            Value::Currency(n) => write!(f, "Currency({})", *n as f64 / 10000.0),
            Value::Date(n) => write!(f, "Date({n})"),
            Value::Str(s) => write!(f, "Str({s:?})"),
            Value::Array(a) => write!(f, "Array({:?})", a.borrow().dims),
            Value::List(l) => write!(f, "List({})", l.borrow().items.len()),
            Value::Object(o) => write!(f, "Object({})", o.borrow().class.name),
            Value::Product(p) => write!(f, "Product({})", p.0.class_name()),
            Value::Record(r) => write!(f, "Record({})", r.borrow().type_name),
            Value::Nothing => write!(f, "Nothing"),
        }
    }
}

impl PartialEq for Value {
    /// Same type and contents; objects are equal when they are the same object.
    fn eq(&self, other: &Self) -> bool {
        use Value::*;
        match (self, other) {
            (Empty, Empty) | (Null, Null) | (Nothing, Nothing) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (Long(a), Long(b)) => a == b,
            (Single(a), Single(b)) => a == b,
            (Double(a), Double(b)) => a == b,
            (Currency(a), Currency(b)) => a == b,
            (Date(a), Date(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Array(a), Array(b)) => Rc::ptr_eq(a, b),
            (List(a), List(b)) => Rc::ptr_eq(a, b),
            (Object(a), Object(b)) => Rc::ptr_eq(a, b),
            (Product(a), Product(b)) => a.same(b),
            (Record(a), Record(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Value {
    pub fn str(s: impl Into<Rc<str>>) -> Value {
        Value::Str(s.into())
    }

    /// The `V_*` number `DataType` returns.
    pub fn data_type(&self) -> i32 {
        match self {
            Value::Empty => 0,
            Value::Null => 1,
            Value::Int(_) => 2,
            Value::Long(_) => 3,
            Value::Single(_) => 4,
            Value::Double(_) => 5,
            Value::Currency(_) => 6,
            Value::Date(_) => 7,
            Value::Str(_) => 8,
            Value::Nothing => 9,
            Value::Bool(_) => 11,
            Value::Array(a) => 0x2000 + a.borrow().elem.data_type(),
            Value::List(l) => 0x0800 + l.borrow().elem.data_type(),
            Value::Object(_) => 34,
            Value::Product(_) => 35,
            Value::Record(_) => 33,
        }
    }

    pub fn is_numeric_type(&self) -> bool {
        matches!(
            self,
            Value::Bool(_)
                | Value::Int(_)
                | Value::Long(_)
                | Value::Single(_)
                | Value::Double(_)
                | Value::Currency(_)
                | Value::Date(_)
        )
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_) | Value::Product(_) | Value::Nothing)
    }
}

/// A declared data type.
#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Variant,
    Int,
    Long,
    Single,
    Double,
    Currency,
    /// `String`, or `String * n` (fixed length).
    Str(Option<usize>),
    Bool,
    /// A class (script or product), by name as written.
    Object(String),
    /// A user-defined type, by name.
    Record(String),
}

impl Ty {
    pub fn data_type(&self) -> i32 {
        match self {
            Ty::Variant => 12,
            Ty::Int => 2,
            Ty::Long => 3,
            Ty::Single => 4,
            Ty::Double => 5,
            Ty::Currency => 6,
            Ty::Str(_) => 8,
            Ty::Bool => 11,
            Ty::Object(_) => 34,
            Ty::Record(_) => 33,
        }
    }

    /// The type a suffix character gives a name.
    pub fn of_suffix(c: char) -> Option<Ty> {
        Some(match c {
            '%' => Ty::Int,
            '&' => Ty::Long,
            '!' => Ty::Single,
            '#' => Ty::Double,
            '@' => Ty::Currency,
            '$' => Ty::Str(None),
            _ => return None,
        })
    }

    /// The value a new variable of this type starts with (records and
    /// objects are made by the interpreter).
    pub fn initial(&self) -> Value {
        match self {
            Ty::Variant => Value::Empty,
            Ty::Int => Value::Int(0),
            Ty::Long => Value::Long(0),
            Ty::Single => Value::Single(0.0),
            Ty::Double => Value::Double(0.0),
            Ty::Currency => Value::Currency(0),
            Ty::Str(None) => Value::str(""),
            Ty::Str(Some(n)) => Value::Str(" ".repeat(0).repeat(*n).into()),
            Ty::Bool => Value::Bool(false),
            Ty::Object(_) => Value::Nothing,
            Ty::Record(_) => Value::Empty,
        }
    }
}

/// An array: its bounds (lower, upper) per dimension, row-major with the
/// last subscript varying fastest... as LotusScript stores them, the first
/// subscript varies fastest (column-major); see [`Array::index`].
#[derive(Debug, Clone)]
pub struct Array {
    pub elem: Ty,
    pub dims: Vec<(i32, i32)>,
    pub data: Vec<Value>,
    /// Declared without bounds (`Dim a() As T`), so ReDim may change it.
    pub dynamic: bool,
}

impl Array {
    pub fn new(elem: Ty, dims: Vec<(i32, i32)>, fill: impl Fn() -> Value) -> Array {
        let n: usize = dims
            .iter()
            .map(|(l, u)| (u - l + 1).max(0) as usize)
            .product();
        Array {
            elem,
            data: (0..n).map(|_| fill()).collect(),
            dims,
            dynamic: false,
        }
    }

    /// The position of the element at `subs`, or None when out of range.
    pub fn index(&self, subs: &[i32]) -> Option<usize> {
        if subs.len() != self.dims.len() {
            return None;
        }
        let mut at = 0usize;
        let mut stride = 1usize;
        for (s, (l, u)) in subs.iter().zip(&self.dims) {
            if s < l || s > u {
                return None;
            }
            at += (s - l) as usize * stride;
            stride *= (u - l + 1) as usize;
        }
        Some(at)
    }
}

/// A list: elements by tag, in the order they were added.
#[derive(Debug, Clone)]
pub struct List {
    pub elem: Ty,
    pub items: Vec<(String, Value)>,
    /// Tags compare without case (Option Compare NoCase in the module).
    pub nocase: bool,
}

impl List {
    pub fn position(&self, tag: &str) -> Option<usize> {
        self.items.iter().position(|(t, _)| {
            if self.nocase {
                t.to_lowercase() == tag.to_lowercase()
            } else {
                t == tag
            }
        })
    }
}

/// An instance of a user-defined type.
#[derive(Debug, Clone)]
pub struct Record {
    pub type_name: String,
    /// Field name (upper case) and value, in declaration order.
    pub fields: Vec<(String, Value)>,
}

/// What a product object is to the interpreter: a class name and data the
/// host knows how to use.
pub trait ProductObject: Any + fmt::Debug {
    fn class_name(&self) -> String;
    fn as_any(&self) -> &dyn Any;
    /// Whether `other` is the same product object (for `Is`).
    fn same(&self, other: &dyn ProductObject) -> bool {
        std::ptr::eq(
            self as *const Self as *const u8,
            other as *const dyn ProductObject as *const u8,
        )
    }
}

#[derive(Clone, Debug)]
pub struct ProductRef(pub Rc<dyn ProductObject>);

impl ProductRef {
    pub fn new(o: impl ProductObject) -> ProductRef {
        ProductRef(Rc::new(o))
    }
    pub fn same(&self, other: &ProductRef) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.same(other.0.as_ref())
    }
    pub fn downcast<T: 'static>(&self) -> Option<&T> {
        self.0.as_any().downcast_ref::<T>()
    }
}
