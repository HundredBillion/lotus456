//! The parsed form of a LotusScript module.

use crate::value::{Ty, Value};

/// A name as written, with its type suffix. Names compare without case.
#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub text: String,
    pub suffix: Option<char>,
}

impl Name {
    pub fn new(text: &str) -> Name {
        Name {
            text: text.to_string(),
            suffix: None,
        }
    }
    /// The name in upper case, the key it is looked up by.
    pub fn key(&self) -> String {
        self.text.to_ascii_uppercase()
    }
    pub fn is(&self, word: &str) -> bool {
        self.suffix.is_none() && self.text.eq_ignore_ascii_case(word)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Pow,
    Mul,
    Div,
    IntDiv,
    Mod,
    Add,
    Sub,
    Concat,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Like,
    Is,
    IsA,
    And,
    Or,
    Xor,
    Eqv,
    Imp,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(Value),
    Name(Name),
    /// `obj.member`
    Dot(Box<Expr>, Name),
    /// `.member` inside With.
    WithDot(Name),
    /// `f(args)` or `a(i)`: a call or an index.
    Call(Box<Expr>, Vec<Arg>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `New Class(args)`.
    New(String, Vec<Arg>),
    /// `[A1..B4]`: the product's bracket notation.
    Bracket(String),
    Me,
    Nothing,
    /// `(expr)` written in parentheses: passed by value.
    Paren(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    /// An argument left out (`f(a, , c)`).
    Missing,
    Expr(Expr),
}

/// A type as written in `As ...`.
#[derive(Debug, Clone, PartialEq)]
pub enum TyRef {
    Builtin(Ty),
    /// `String * n`
    FixedStr(Expr),
    /// A class, a user-defined type or a product class, resolved when run.
    Named(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub name: Name,
    /// `None` for a scalar; `Some(bounds)` for an array (empty = dynamic).
    pub array: Option<Vec<(Option<Expr>, Expr)>>,
    pub list: bool,
    pub ty: Option<TyRef>,
    /// `As New Class(args)`.
    pub new: Option<Vec<Arg>>,
    pub public: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DimKind {
    Dim,
    Static,
    Public,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ExitKind {
    Sub,
    Function,
    Property,
    Do,
    For,
    ForAll,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaseItem {
    Value(Expr),
    Range(Expr, Expr),
    /// `Is < 5`
    Is(BinOp, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum OnErr {
    GoTo(String),
    ResumeNext,
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ResumeKind {
    Same,
    Next,
    Label(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrintItem {
    Expr(Expr),
    Semi,
    Comma,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OpenMode {
    Input,
    Output,
    Append,
    Random,
    Binary,
}

/// Array bounds as declared: (lower, upper), lower left out for Option Base.
pub type Bounds = Vec<(Option<Expr>, Expr)>;

/// One array of a ReDim: its name, new bounds, type.
pub type ReDimVar = (Expr, Bounds, Option<TyRef>);

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Dim(DimKind, Vec<VarDecl>),
    ReDim {
        preserve: bool,
        vars: Vec<ReDimVar>,
    },
    Const(Vec<(Name, Expr)>),
    Assign(Expr, Expr),
    Set(Expr, Expr),
    Call(Expr, Vec<Arg>),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Select(Expr, Vec<(Vec<CaseItem>, Vec<Stmt>)>, Option<Vec<Stmt>>),
    For {
        var: Expr,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
    },
    ForAll {
        var: Name,
        coll: Expr,
        body: Vec<Stmt>,
    },
    /// Do [While|Until c] ... Loop [While|Until c]: (until, condition).
    Do {
        pre: Option<(bool, Expr)>,
        post: Option<(bool, Expr)>,
        body: Vec<Stmt>,
    },
    While(Expr, Vec<Stmt>),
    With(Expr, Vec<Stmt>),
    Exit(ExitKind),
    End,
    Stop,
    GoTo(String),
    GoSub(String),
    Return,
    OnGoTo {
        expr: Expr,
        labels: Vec<String>,
        gosub: bool,
    },
    Label(String),
    OnError(OnErr),
    /// On Error n GoTo label: a handler for error n only.
    OnErrorCode(Expr, OnErr),
    Resume(ResumeKind),
    Error(Expr, Option<Expr>),
    Print(Option<Expr>, Vec<PrintItem>),
    Write(Expr, Vec<Expr>),
    Input {
        file: Option<Expr>,
        prompt: Option<Expr>,
        targets: Vec<Expr>,
    },
    LineInput {
        file: Option<Expr>,
        prompt: Option<Expr>,
        target: Expr,
    },
    Open {
        path: Expr,
        mode: OpenMode,
        file: Expr,
        len: Option<Expr>,
    },
    Close(Vec<Expr>),
    Get(Expr, Option<Expr>, Expr),
    Put(Expr, Option<Expr>, Expr),
    Seek(Expr, Expr),
    Erase(Vec<Expr>),
    /// Mid(target, start[, len]) = value
    MidAssign(Expr, Expr, Option<Expr>, Expr),
    LSet(Expr, Expr),
    RSet(Expr, Expr),
    Randomize(Option<Expr>),
    Delete(Expr),
    /// On Event name From source Call handler / Remove.
    OnEvent {
        event: Name,
        source: Expr,
        handler: Option<Expr>,
    },
    /// A statement that changes files: Kill, MkDir, RmDir, ChDir, ChDrive,
    /// FileCopy, Name, SetFileAttr, by keyword.
    FileOp(String, Vec<Expr>),
    /// Beep, Yield, Sleep n and other statements of one word.
    Simple(String, Vec<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProcKind {
    Sub,
    Function,
    PropertyGet,
    PropertySet,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: Name,
    pub byval: bool,
    pub array: bool,
    pub list: bool,
    pub ty: Option<TyRef>,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcDef {
    pub kind: ProcKind,
    pub name: Name,
    pub params: Vec<Param>,
    pub ret: Option<TyRef>,
    pub body: Vec<Stmt>,
    /// `Static Sub`: its variables keep their values between calls.
    pub is_static: bool,
    pub public: Option<bool>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassDef {
    pub name: String,
    pub base: Option<String>,
    pub members: Vec<VarDecl>,
    pub procs: Vec<ProcDef>,
    pub public: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDef {
    pub name: String,
    pub fields: Vec<VarDecl>,
}

/// An external function (`Declare Function ... Lib "..."`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    pub name: Name,
    pub lib: String,
    pub alias: Option<String>,
    pub params: Vec<Param>,
    pub ret: Option<TyRef>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub declare: bool,
    pub public: bool,
    pub base: i32,
    pub nocase: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Module {
    pub options: Options,
    /// Module-level declarations (Dim, Const...), run when the module loads.
    pub decls: Vec<Stmt>,
    pub procs: Vec<ProcDef>,
    pub classes: Vec<ClassDef>,
    pub types: Vec<TypeDef>,
    pub externs: Vec<ExternDecl>,
    /// `Deftype` ranges: the type of undeclared names by first letter.
    pub deftypes: Vec<(char, char, Ty)>,
    pub uses: Vec<String>,
    pub includes: Vec<String>,
}
