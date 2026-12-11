//! Parses LotusScript tokens into a [`Module`].
//!
//! Statement syntax follows the LotusScript Language Reference; operator
//! precedence is its "Operator order of precedence" table, from highest:
//! `^`, unary `-`, `* /`, `\`, `Mod`, `+ -`, `&`, the comparisons (with
//! `Like`, `Is`, `IsA`), `Not`, `And`, `Or`, `Xor`, `Eqv`, `Imp`.

use crate::ast::*;
use crate::lexer::{Tok, Token};
use crate::value::{Ty, Value};
use crate::ScriptError;

/// Words that end an expression or a statement and so cannot be names.
const RESERVED: &[&str] = &[
    "AND", "OR", "NOT", "XOR", "EQV", "IMP", "MOD", "LIKE", "IS", "ISA", "THEN", "ELSE", "ELSEIF",
    "END", "TO", "STEP", "NEXT", "LOOP", "WEND", "AS", "CASE", "FROM", "CALL",
];

pub fn parse(tokens: Vec<Token>) -> Result<Module, ScriptError> {
    let mut p = Parser {
        t: tokens,
        i: 0,
        with_depth: 0,
    };
    p.module()
}

struct Parser {
    t: Vec<Token>,
    i: usize,
    with_depth: usize,
}

type R<T> = Result<T, ScriptError>;

impl Parser {
    fn tok(&self) -> &Tok {
        &self.t[self.i.min(self.t.len() - 1)].tok
    }
    fn tok_at(&self, k: usize) -> &Tok {
        &self.t[(self.i + k).min(self.t.len() - 1)].tok
    }
    fn line(&self) -> u32 {
        self.t[self.i.min(self.t.len() - 1)].line
    }
    fn err<T>(&self, msg: impl Into<String>) -> R<T> {
        Err(ScriptError::syntax(self.line(), msg))
    }
    fn bump(&mut self) -> Tok {
        let t = self.tok().clone();
        if self.i < self.t.len() - 1 {
            self.i += 1;
        }
        t
    }
    /// Whether the current token is the keyword `w`.
    fn is(&self, w: &str) -> bool {
        matches!(self.tok(), Tok::Ident(s, None) if s.eq_ignore_ascii_case(w))
    }
    fn is_at(&self, k: usize, w: &str) -> bool {
        matches!(self.tok_at(k), Tok::Ident(s, None) if s.eq_ignore_ascii_case(w))
    }
    fn eat(&mut self, w: &str) -> bool {
        if self.is(w) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, w: &str) -> R<()> {
        if self.eat(w) {
            Ok(())
        } else {
            self.err(format!("expected {w}, found {:?}", self.tok()))
        }
    }
    fn is_op(&self, op: &str) -> bool {
        matches!(self.tok(), Tok::Op(o) if *o == op)
    }
    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect_op(&mut self, op: &str) -> R<()> {
        if self.eat_op(op) {
            Ok(())
        } else {
            self.err(format!("expected {op}, found {:?}", self.tok()))
        }
    }
    fn at_end_of_statement(&self) -> bool {
        matches!(self.tok(), Tok::Newline | Tok::Eof | Tok::Op(":")) || self.is("ELSE")
    }
    fn end_statement(&mut self) -> R<()> {
        match self.tok() {
            Tok::Newline | Tok::Op(":") => {
                self.bump();
                Ok(())
            }
            Tok::Eof => Ok(()),
            t => self.err(format!("unexpected {t:?} at end of statement")),
        }
    }
    fn skip_newlines(&mut self) {
        while matches!(self.tok(), Tok::Newline | Tok::Op(":")) {
            self.bump();
        }
    }

    /// A name (any word but a reserved one).
    fn name(&mut self) -> R<Name> {
        match self.tok().clone() {
            Tok::Ident(text, suffix) => {
                if suffix.is_none() && RESERVED.contains(&text.to_ascii_uppercase().as_str()) {
                    return self.err(format!("{text} is a keyword"));
                }
                self.bump();
                Ok(Name { text, suffix })
            }
            t => self.err(format!("expected a name, found {t:?}")),
        }
    }

    /// A member name after `.`: any word, keywords included.
    fn member_name(&mut self) -> R<Name> {
        match self.tok().clone() {
            Tok::Ident(text, suffix) => {
                self.bump();
                Ok(Name { text, suffix })
            }
            t => self.err(format!("expected a member name, found {t:?}")),
        }
    }

    fn word(&mut self) -> R<String> {
        match self.bump() {
            Tok::Ident(text, _) => Ok(text),
            t => self.err(format!("expected a word, found {t:?}")),
        }
    }

    // ---------------------------------------------------------------
    // Module level

    fn module(&mut self) -> R<Module> {
        let mut m = Module {
            options: Options::default(),
            ..Default::default()
        };
        loop {
            self.skip_newlines();
            if matches!(self.tok(), Tok::Eof) {
                break;
            }
            if let Tok::Include(f) = self.tok().clone() {
                self.bump();
                m.includes.push(f);
                continue;
            }
            let public = if self.is("PUBLIC") && !self.is_at(1, "CONST")
                || self.is("PRIVATE") && !self.is_at(1, "CONST")
            {
                // Public/Private before Sub, Function, Property, Class, Type.
                let k = if self.is("PUBLIC") {
                    Some(true)
                } else {
                    Some(false)
                };
                let next_is_proc = ["SUB", "FUNCTION", "PROPERTY", "CLASS", "TYPE", "STATIC"]
                    .iter()
                    .any(|w| self.is_at(1, w));
                if next_is_proc {
                    self.bump();
                    k
                } else {
                    None
                }
            } else {
                None
            };
            if self.is("OPTION") {
                self.bump();
                let w = self.word()?.to_ascii_uppercase();
                match w.as_str() {
                    "DECLARE" | "EXPLICIT" => m.options.declare = true,
                    "PUBLIC" => m.options.public = true,
                    "BASE" => match self.bump() {
                        Tok::Lit(v) => {
                            m.options.base = crate::interp::to_i64(&v).unwrap_or(0) as i32
                        }
                        _ => return self.err("Option Base needs 0 or 1"),
                    },
                    "COMPARE" => loop {
                        let o = self.word()?.to_ascii_uppercase();
                        match o.as_str() {
                            "NOCASE" | "TEXT" => m.options.nocase = true,
                            "CASE" | "BINARY" => m.options.nocase = false,
                            _ => {}
                        }
                        if !self.eat_op(",") {
                            break;
                        }
                    },
                    _ => return self.err(format!("unknown option {w}")),
                }
                self.end_statement()?;
                continue;
            }
            if self.is("USE") || self.is("USELSX") {
                self.bump();
                if let Tok::Lit(Value::Str(s)) = self.bump() {
                    m.uses.push(s.to_string());
                }
                self.end_statement()?;
                continue;
            }
            if self.is("DEFINT")
                || self.is("DEFLNG")
                || self.is("DEFSNG")
                || self.is("DEFDBL")
                || self.is("DEFCUR")
                || self.is("DEFSTR")
                || self.is("DEFVAR")
            {
                let w = self.word()?.to_ascii_uppercase();
                let ty = match &w[3..] {
                    "INT" => Ty::Int,
                    "LNG" => Ty::Long,
                    "SNG" => Ty::Single,
                    "DBL" => Ty::Double,
                    "CUR" => Ty::Currency,
                    "STR" => Ty::Str(None),
                    _ => Ty::Variant,
                };
                loop {
                    let a = self.word()?;
                    let first = a.chars().next().unwrap_or('A').to_ascii_uppercase();
                    let last = if self.eat_op("-") {
                        self.word()?
                            .chars()
                            .next()
                            .unwrap_or('Z')
                            .to_ascii_uppercase()
                    } else {
                        first
                    };
                    m.deftypes.push((first, last, ty.clone()));
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.end_statement()?;
                continue;
            }
            if self.is("STATIC")
                && (self.is_at(1, "SUB") || self.is_at(1, "FUNCTION") || self.is_at(1, "PROPERTY"))
            {
                self.bump();
                let mut p = self.proc(public)?;
                p.is_static = true;
                m.procs.push(p);
                continue;
            }
            if self.is("SUB") || self.is("FUNCTION") || self.is("PROPERTY") {
                let p = self.proc(public)?;
                m.procs.push(p);
                continue;
            }
            if self.is("CLASS") {
                let c = self.class(public)?;
                m.classes.push(c);
                continue;
            }
            if self.is("TYPE") {
                let t = self.type_def()?;
                m.types.push(t);
                continue;
            }
            if self.is("DECLARE") {
                self.bump();
                if let Some(e) = self.declare()? {
                    m.externs.push(e);
                }
                continue;
            }
            // Dim, Const, Public x, Private x...
            let s = self.statement()?;
            // Executable statements at module level (in %Include files)
            // run when the module loads, with the declarations.
            m.decls.push(s);
        }
        Ok(m)
    }

    /// After `Declare`: a forward declaration (dropped) or an external
    /// function.
    fn declare(&mut self) -> R<Option<ExternDecl>> {
        self.eat("PUBLIC");
        self.eat("PRIVATE");
        if self.eat("CLASS") || self.eat("TYPE") {
            self.name()?;
            self.skip_rest_of_statement();
            return Ok(None);
        }
        let is_fn = self.is("FUNCTION");
        let is_prop = self.is("PROPERTY");
        if !(self.eat("SUB") || self.eat("FUNCTION") || self.eat("PROPERTY")) {
            return self.err("Declare what?");
        }
        if is_prop {
            self.skip_rest_of_statement();
            return Ok(None);
        }
        let name = self.name()?;
        if self.eat("LIB") {
            let lib = match self.bump() {
                Tok::Lit(Value::Str(s)) => s.to_string(),
                // A constant naming the library.
                Tok::Ident(n, _) => n,
                _ => return self.err("Lib needs a string"),
            };
            let alias = if self.eat("ALIAS") {
                match self.bump() {
                    Tok::Lit(Value::Str(s)) => Some(s.to_string()),
                    _ => return self.err("Alias needs a string"),
                }
            } else {
                None
            };
            let params = self.params()?;
            let ret = if is_fn && self.eat("AS") {
                Some(self.ty_ref()?)
            } else {
                None
            };
            self.end_statement()?;
            return Ok(Some(ExternDecl {
                name,
                lib,
                alias,
                params,
                ret,
            }));
        }
        self.skip_rest_of_statement();
        Ok(None)
    }

    fn skip_rest_of_statement(&mut self) {
        while !matches!(self.tok(), Tok::Newline | Tok::Eof) {
            self.bump();
        }
    }

    fn proc(&mut self, public: Option<bool>) -> R<ProcDef> {
        let line = self.line();
        let kind = if self.eat("SUB") {
            ProcKind::Sub
        } else if self.eat("FUNCTION") {
            ProcKind::Function
        } else {
            self.expect("PROPERTY")?;
            if self.eat("GET") {
                ProcKind::PropertyGet
            } else if self.eat("SET") {
                ProcKind::PropertySet
            } else {
                return self.err("Property Get or Property Set");
            }
        };
        let name = self.member_name()?;
        let params = if self.is_op("(") {
            self.params()?
        } else {
            Vec::new()
        };
        let ret = if kind != ProcKind::Sub && self.eat("AS") {
            Some(self.ty_ref()?)
        } else {
            None
        };
        self.end_statement()?;
        let end_word = match kind {
            ProcKind::Sub => "SUB",
            ProcKind::Function => "FUNCTION",
            _ => "PROPERTY",
        };
        let body = self.block(&|p| p.is("END") && p.is_at(1, end_word))?;
        self.expect("END")?;
        self.bump();
        self.end_statement()?;
        Ok(ProcDef {
            kind,
            name,
            params,
            ret,
            body,
            is_static: false,
            public,
            line,
        })
    }

    fn params(&mut self) -> R<Vec<Param>> {
        let mut out = Vec::new();
        if !self.eat_op("(") {
            return Ok(out);
        }
        if self.eat_op(")") {
            return Ok(out);
        }
        loop {
            let optional = self.eat("OPTIONAL");
            let byval = self.eat("BYVAL");
            self.eat("BYREF");
            let name = self.name()?;
            let (mut array, mut list) = (false, false);
            if self.eat_op("(") {
                self.expect_op(")")?;
                array = true;
            }
            if self.eat("LIST") {
                list = true;
            }
            let ty = if self.eat("AS") {
                Some(self.ty_ref()?)
            } else {
                None
            };
            out.push(Param {
                name,
                byval,
                array,
                list,
                ty,
                optional,
            });
            if !self.eat_op(",") {
                break;
            }
        }
        self.expect_op(")")?;
        Ok(out)
    }

    fn ty_ref(&mut self) -> R<TyRef> {
        let w = self.word()?;
        Ok(match w.to_ascii_uppercase().as_str() {
            "INTEGER" => TyRef::Builtin(Ty::Int),
            "LONG" => TyRef::Builtin(Ty::Long),
            "SINGLE" => TyRef::Builtin(Ty::Single),
            "DOUBLE" => TyRef::Builtin(Ty::Double),
            "CURRENCY" => TyRef::Builtin(Ty::Currency),
            "VARIANT" => TyRef::Builtin(Ty::Variant),
            "BOOLEAN" => TyRef::Builtin(Ty::Bool),
            "STRING" => {
                if self.eat_op("*") {
                    TyRef::FixedStr(self.unary()?)
                } else {
                    TyRef::Builtin(Ty::Str(None))
                }
            }
            _ => {
                // Product classes can be qualified: Lotus123.Range.
                let mut name = w;
                while self.is_op(".") {
                    self.bump();
                    name = self.word()?;
                }
                TyRef::Named(name)
            }
        })
    }

    fn class(&mut self, public: Option<bool>) -> R<ClassDef> {
        self.expect("CLASS")?;
        let name = self.name()?.text;
        let base = if self.eat("AS") {
            Some(self.word()?)
        } else {
            None
        };
        self.end_statement()?;
        let mut c = ClassDef {
            name,
            base,
            members: Vec::new(),
            procs: Vec::new(),
            public,
        };
        loop {
            self.skip_newlines();
            if self.is("END") && self.is_at(1, "CLASS") {
                self.bump();
                self.bump();
                self.end_statement()?;
                break;
            }
            if matches!(self.tok(), Tok::Eof) {
                return self.err("Class without End Class");
            }
            let mut vis = None;
            if self.eat("PUBLIC") {
                vis = Some(true);
            } else if self.eat("PRIVATE") {
                vis = Some(false);
            }
            let is_static = self.eat("STATIC");
            if self.is("SUB") || self.is("FUNCTION") || self.is("PROPERTY") {
                let mut p = self.proc(vis)?;
                p.is_static = is_static;
                c.procs.push(p);
                continue;
            }
            if self.eat("DIM") || vis.is_some() || is_static {
                loop {
                    let mut d = self.var_decl()?;
                    d.public = vis;
                    c.members.push(d);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                self.end_statement()?;
                continue;
            }
            // A member declared without Dim: `x As Integer`.
            loop {
                let d = self.var_decl()?;
                c.members.push(d);
                if !self.eat_op(",") {
                    break;
                }
            }
            self.end_statement()?;
        }
        Ok(c)
    }

    fn type_def(&mut self) -> R<TypeDef> {
        self.expect("TYPE")?;
        let name = self.name()?.text;
        self.end_statement()?;
        let mut fields = Vec::new();
        loop {
            self.skip_newlines();
            if self.is("END") && self.is_at(1, "TYPE") {
                self.bump();
                self.bump();
                self.end_statement()?;
                break;
            }
            if matches!(self.tok(), Tok::Eof) {
                return self.err("Type without End Type");
            }
            fields.push(self.var_decl()?);
            self.end_statement()?;
        }
        Ok(TypeDef { name, fields })
    }

    /// `name[(bounds)] [List] [As [New] type]`
    fn var_decl(&mut self) -> R<VarDecl> {
        let name = self.name()?;
        let mut array = None;
        if self.eat_op("(") {
            let mut bounds = Vec::new();
            if !self.is_op(")") {
                loop {
                    let a = self.expr()?;
                    if self.eat("TO") {
                        let b = self.expr()?;
                        bounds.push((Some(a), b));
                    } else {
                        bounds.push((None, a));
                    }
                    if !self.eat_op(",") {
                        break;
                    }
                }
            }
            self.expect_op(")")?;
            array = Some(bounds);
        }
        let list = self.eat("LIST");
        let mut ty = None;
        let mut new = None;
        if self.eat("AS") {
            if self.eat("NEW") {
                let class = self.word()?;
                let args = if self.is_op("(") {
                    self.call_args()?
                } else {
                    Vec::new()
                };
                ty = Some(TyRef::Named(class));
                new = Some(args);
            } else {
                ty = Some(self.ty_ref()?);
            }
        }
        Ok(VarDecl {
            name,
            array,
            list,
            ty,
            new,
            public: None,
        })
    }

    /// Statements up to (not including) the one `stop` matches.
    fn block(&mut self, stop: &dyn Fn(&Parser) -> bool) -> R<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            self.skip_newlines();
            if matches!(self.tok(), Tok::Eof) {
                return self.err("unexpected end of script");
            }
            if stop(self) {
                return Ok(out);
            }
            out.push(self.statement()?);
        }
    }

    // ---------------------------------------------------------------
    // Statements

    fn statement(&mut self) -> R<Stmt> {
        let line = self.line();
        let kind = self.statement_kind()?;
        Ok(Stmt { line, kind })
    }

    fn statement_kind(&mut self) -> R<StmtKind> {
        // A label: `name:` at the start of a statement.
        if let (Tok::Ident(w, None), Tok::Op(":")) = (self.tok().clone(), self.tok_at(1).clone()) {
            if !RESERVED.contains(&w.to_ascii_uppercase().as_str()) && !is_statement_word(&w) {
                self.bump();
                self.bump();
                return Ok(StmtKind::Label(w));
            }
        }
        if let Tok::Lit(Value::Int(_) | Value::Long(_)) = self.tok() {
            // A line number used as a label.
            if let Tok::Lit(v) = self.bump() {
                return Ok(StmtKind::Label(format!(
                    "{}",
                    crate::interp::to_i64(&v).unwrap_or(0)
                )));
            }
        }
        if let Tok::Include(_) = self.tok() {
            // An %Include the caller had no text for.
            self.bump();
            return Ok(StmtKind::Label(String::new()));
        }
        let word = match self.tok() {
            Tok::Ident(w, None) => w.to_ascii_uppercase(),
            _ => String::new(),
        };
        let k = match word.as_str() {
            "DIM" | "STATIC" | "PUBLIC" | "PRIVATE" => {
                self.bump();
                let kind = match word.as_str() {
                    "DIM" => DimKind::Dim,
                    "STATIC" => DimKind::Static,
                    "PUBLIC" => DimKind::Public,
                    _ => DimKind::Private,
                };
                if self.eat("CONST") {
                    return self.const_list();
                }
                let mut v = Vec::new();
                loop {
                    v.push(self.var_decl()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                StmtKind::Dim(kind, v)
            }
            "CONST" => {
                self.bump();
                return self.const_list();
            }
            "REDIM" => {
                self.bump();
                let preserve = self.eat("PRESERVE");
                let mut vars = Vec::new();
                loop {
                    let n = self.name()?;
                    self.expect_op("(")?;
                    let mut bounds = Vec::new();
                    loop {
                        let a = self.expr()?;
                        if self.eat("TO") {
                            bounds.push((Some(a), self.expr()?));
                        } else {
                            bounds.push((None, a));
                        }
                        if !self.eat_op(",") {
                            break;
                        }
                    }
                    self.expect_op(")")?;
                    let ty = if self.eat("AS") {
                        Some(self.ty_ref()?)
                    } else {
                        None
                    };
                    vars.push((Expr::Name(n), bounds, ty));
                    if !self.eat_op(",") {
                        break;
                    }
                }
                StmtKind::ReDim { preserve, vars }
            }
            "LET" => {
                self.bump();
                let target = self.postfix()?;
                self.expect_op("=")?;
                StmtKind::Assign(target, self.expr()?)
            }
            "SET" => {
                self.bump();
                let target = self.postfix()?;
                self.expect_op("=")?;
                StmtKind::Set(target, self.expr()?)
            }
            "CALL" => {
                self.bump();
                let e = self.postfix()?;
                match e {
                    Expr::Call(f, args) => StmtKind::Call(*f, args),
                    other => StmtKind::Call(other, Vec::new()),
                }
            }
            "IF" => return self.if_statement(),
            "SELECT" => return self.select(),
            "FOR" => {
                self.bump();
                if self.eat("ALL") {
                    return self.forall();
                }
                return self.for_loop();
            }
            "FORALL" => {
                self.bump();
                return self.forall();
            }
            "DO" => return self.do_loop(),
            "WHILE" => {
                self.bump();
                let c = self.expr()?;
                self.end_statement()?;
                let body = self.block(&|p| p.is("WEND"))?;
                self.bump();
                StmtKind::While(c, body)
            }
            "WITH" => {
                self.bump();
                let obj = self.expr()?;
                self.end_statement()?;
                self.with_depth += 1;
                let body = self.block(&|p| p.is("END") && p.is_at(1, "WITH"));
                self.with_depth -= 1;
                let body = body?;
                self.bump();
                self.bump();
                StmtKind::With(obj, body)
            }
            "EXIT" => {
                self.bump();
                let w = self.word()?.to_ascii_uppercase();
                StmtKind::Exit(match w.as_str() {
                    "SUB" => ExitKind::Sub,
                    "FUNCTION" => ExitKind::Function,
                    "PROPERTY" => ExitKind::Property,
                    "DO" => ExitKind::Do,
                    "FOR" => ExitKind::For,
                    "FORALL" => ExitKind::ForAll,
                    _ => return self.err(format!("Exit {w}")),
                })
            }
            "END" => {
                self.bump();
                if !self.at_end_of_statement() {
                    self.expr()?;
                }
                StmtKind::End
            }
            "STOP" => {
                self.bump();
                StmtKind::Stop
            }
            "GOTO" => {
                self.bump();
                StmtKind::GoTo(self.label()?)
            }
            "GOSUB" => {
                self.bump();
                StmtKind::GoSub(self.label()?)
            }
            "RETURN" => {
                self.bump();
                StmtKind::Return
            }
            "ON" => {
                self.bump();
                if self.eat("ERROR") {
                    if !self.is("GOTO") && !self.is("RESUME") {
                        // On Error n GoTo label / Resume Next: for one error.
                        let code = self.expr()?;
                        let what = if self.eat("GOTO") {
                            OnErr::GoTo(self.label()?)
                        } else {
                            self.expect("RESUME")?;
                            self.expect("NEXT")?;
                            OnErr::ResumeNext
                        };
                        self.end_statement_or_else()?;
                        return Ok(StmtKind::OnErrorCode(code, what));
                    }
                    if self.eat("GOTO") {
                        let l = self.label()?;
                        if l == "0" {
                            StmtKind::OnError(OnErr::Off)
                        } else {
                            StmtKind::OnError(OnErr::GoTo(l))
                        }
                    } else {
                        self.expect("RESUME")?;
                        self.expect("NEXT")?;
                        StmtKind::OnError(OnErr::ResumeNext)
                    }
                } else if self.eat("EVENT") {
                    let event = self.member_name()?;
                    self.expect("FROM")?;
                    let source = self.expr()?;
                    if self.eat("REMOVE") {
                        let handler = if self.at_end_of_statement() {
                            None
                        } else {
                            Some(self.postfix()?)
                        };
                        let _ = handler;
                        StmtKind::OnEvent {
                            event,
                            source,
                            handler: None,
                        }
                    } else {
                        self.expect("CALL")?;
                        let h = self.postfix()?;
                        StmtKind::OnEvent {
                            event,
                            source,
                            handler: Some(h),
                        }
                    }
                } else {
                    let expr = self.expr()?;
                    let gosub = if self.eat("GOSUB") {
                        true
                    } else {
                        self.expect("GOTO")?;
                        false
                    };
                    let mut labels = vec![self.label()?];
                    while self.eat_op(",") {
                        labels.push(self.label()?);
                    }
                    StmtKind::OnGoTo {
                        expr,
                        labels,
                        gosub,
                    }
                }
            }
            "RESUME" => {
                self.bump();
                if self.at_end_of_statement() {
                    StmtKind::Resume(ResumeKind::Same)
                } else if self.eat("NEXT") {
                    StmtKind::Resume(ResumeKind::Next)
                } else {
                    let l = self.label()?;
                    if l == "0" {
                        StmtKind::Resume(ResumeKind::Same)
                    } else {
                        StmtKind::Resume(ResumeKind::Label(l))
                    }
                }
            }
            "ERROR" if !self.is_op_at(1, "(") && !self.is_op_at(1, "$") => {
                self.bump();
                let n = self.expr()?;
                let msg = if self.eat_op(",") {
                    Some(self.expr()?)
                } else {
                    None
                };
                StmtKind::Error(n, msg)
            }
            "PRINT" => {
                self.bump();
                let file = if self.eat_op("#") {
                    let f = self.expr()?;
                    self.expect_op(",").or_else(|_| {
                        if self.at_end_of_statement() {
                            Ok(())
                        } else {
                            self.err("expected ,")
                        }
                    })?;
                    Some(f)
                } else {
                    None
                };
                StmtKind::Print(file, self.print_items()?)
            }
            "WRITE" => {
                self.bump();
                self.expect_op("#")?;
                let f = self.expr()?;
                let mut items = Vec::new();
                if self.eat_op(",") {
                    while !self.at_end_of_statement() {
                        items.push(self.expr()?);
                        if !self.eat_op(",") && !self.eat_op(";") {
                            break;
                        }
                    }
                }
                StmtKind::Write(f, items)
            }
            "INPUT" if !self.is_op_at(1, "(") && !self.is_op_at(1, "$") => {
                self.bump();
                let file = if self.eat_op("#") {
                    let f = self.expr()?;
                    self.expect_op(",")?;
                    Some(f)
                } else {
                    None
                };
                let prompt = if file.is_none() {
                    if let Tok::Lit(Value::Str(_)) = self.tok() {
                        let p = self.expr()?;
                        if !self.eat_op(";") {
                            self.expect_op(",")?;
                        }
                        Some(p)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let mut targets = vec![self.postfix()?];
                while self.eat_op(",") {
                    targets.push(self.postfix()?);
                }
                StmtKind::Input {
                    file,
                    prompt,
                    targets,
                }
            }
            "LINE" if self.is_at(1, "INPUT") => {
                self.bump();
                self.bump();
                let file = if self.eat_op("#") {
                    let f = self.expr()?;
                    self.expect_op(",")?;
                    Some(f)
                } else {
                    None
                };
                let prompt = if file.is_none() {
                    if let Tok::Lit(Value::Str(_)) = self.tok() {
                        let p = self.expr()?;
                        if !self.eat_op(";") {
                            self.expect_op(",")?;
                        }
                        Some(p)
                    } else {
                        None
                    }
                } else {
                    None
                };
                StmtKind::LineInput {
                    file,
                    prompt,
                    target: self.postfix()?,
                }
            }
            "OPEN" => {
                self.bump();
                let path = self.expr()?;
                let mut mode = OpenMode::Random;
                if self.eat("FOR") {
                    let w = self.word()?.to_ascii_uppercase();
                    mode = match w.as_str() {
                        "INPUT" => OpenMode::Input,
                        "OUTPUT" => OpenMode::Output,
                        "APPEND" => OpenMode::Append,
                        "BINARY" => OpenMode::Binary,
                        _ => OpenMode::Random,
                    };
                }
                // Access, lock and charset clauses are taken and ignored.
                while !self.is("AS") && !self.at_end_of_statement() {
                    self.bump();
                }
                self.expect("AS")?;
                self.eat_op("#");
                let file = self.expr()?;
                let len = if self.eat("LEN") {
                    self.expect_op("=")?;
                    Some(self.expr()?)
                } else {
                    None
                };
                StmtKind::Open {
                    path,
                    mode,
                    file,
                    len,
                }
            }
            "CLOSE" => {
                self.bump();
                let mut files = Vec::new();
                while !self.at_end_of_statement() {
                    self.eat_op("#");
                    files.push(self.expr()?);
                    if !self.eat_op(",") {
                        break;
                    }
                }
                StmtKind::Close(files)
            }
            "GET" | "PUT" => {
                self.bump();
                self.eat_op("#");
                let f = self.expr()?;
                self.expect_op(",")?;
                let rec = if self.is_op(",") {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect_op(",")?;
                let v = self.postfix()?;
                if word == "GET" {
                    StmtKind::Get(f, rec, v)
                } else {
                    StmtKind::Put(f, rec, v)
                }
            }
            "SEEK" if !self.is_op_at(1, "(") => {
                self.bump();
                self.eat_op("#");
                let f = self.expr()?;
                self.expect_op(",")?;
                StmtKind::Seek(f, self.expr()?)
            }
            "ERASE" => {
                self.bump();
                let mut v = vec![self.postfix()?];
                while self.eat_op(",") {
                    v.push(self.postfix()?);
                }
                StmtKind::Erase(v)
            }
            "MID" | "MID$" if self.mid_assignment() => {
                self.bump();
                self.expect_op("(")?;
                let target = self.postfix()?;
                self.expect_op(",")?;
                let start = self.expr()?;
                let len = if self.eat_op(",") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect_op(")")?;
                self.expect_op("=")?;
                StmtKind::MidAssign(target, start, len, self.expr()?)
            }
            "LSET" | "RSET" => {
                self.bump();
                let t = self.postfix()?;
                self.expect_op("=")?;
                let v = self.expr()?;
                if word == "LSET" {
                    StmtKind::LSet(t, v)
                } else {
                    StmtKind::RSet(t, v)
                }
            }
            "RANDOMIZE" => {
                self.bump();
                StmtKind::Randomize(if self.at_end_of_statement() {
                    None
                } else {
                    Some(self.expr()?)
                })
            }
            "DELETE" => {
                self.bump();
                StmtKind::Delete(self.postfix()?)
            }
            "KILL" | "MKDIR" | "RMDIR" | "CHDIR" | "CHDRIVE" | "FILECOPY" | "SETFILEATTR" => {
                self.bump();
                let mut a = vec![self.expr()?];
                while self.eat_op(",") {
                    a.push(self.expr()?);
                }
                StmtKind::FileOp(word, a)
            }
            "NAME"
                if !self.is_op_at(1, "=") && !self.is_op_at(1, ".") && !self.is_op_at(1, "(") =>
            {
                self.bump();
                let a = self.expr()?;
                self.expect("AS")?;
                let b = self.expr()?;
                StmtKind::FileOp("NAME".into(), vec![a, b])
            }
            "BEEP" | "YIELD" | "SLEEP" | "RESET" if !self.is_op_at(1, "=") => {
                self.bump();
                let mut a = Vec::new();
                if !self.at_end_of_statement() {
                    a.push(self.expr()?);
                }
                StmtKind::Simple(word, a)
            }
            _ => return self.assignment_or_call(),
        };
        if !self.is("ELSE") {
            self.end_statement()?;
        }
        Ok(k)
    }

    fn is_op_at(&self, k: usize, op: &str) -> bool {
        matches!(self.tok_at(k), Tok::Op(o) if *o == op)
    }

    /// Whether `Mid(...)` here is the Mid statement (`Mid(...) = v`).
    fn mid_assignment(&self) -> bool {
        if !self.is_op_at(1, "(") {
            return false;
        }
        let mut depth = 0;
        let mut k = 1;
        loop {
            match self.tok_at(k) {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return self.is_op_at(k + 1, "=");
                    }
                }
                Tok::Newline | Tok::Eof => return false,
                _ => {}
            }
            k += 1;
        }
    }

    fn label(&mut self) -> R<String> {
        match self.bump() {
            Tok::Ident(w, _) => Ok(w),
            Tok::Lit(v) => Ok(format!("{}", crate::interp::to_i64(&v).unwrap_or(0))),
            t => self.err(format!("expected a label, found {t:?}")),
        }
    }

    fn const_list(&mut self) -> R<StmtKind> {
        let mut v = Vec::new();
        loop {
            let n = self.name()?;
            if self.eat("AS") {
                self.ty_ref()?;
            }
            self.expect_op("=")?;
            v.push((n, self.expr()?));
            if !self.eat_op(",") {
                break;
            }
        }
        self.end_statement()?;
        Ok(StmtKind::Const(v))
    }

    fn print_items(&mut self) -> R<Vec<PrintItem>> {
        let mut items = Vec::new();
        while !self.at_end_of_statement() {
            if self.eat_op(";") {
                items.push(PrintItem::Semi);
            } else if self.eat_op(",") {
                items.push(PrintItem::Comma);
            } else {
                items.push(PrintItem::Expr(self.expr()?));
            }
        }
        Ok(items)
    }

    fn assignment_or_call(&mut self) -> R<StmtKind> {
        // `f (a), b`: a space before `(` means the parentheses belong to
        // the first argument, not to the call.
        let spaced_paren = matches!(self.tok(), Tok::Ident(..))
            && self.is_op_at(1, "(")
            && self.t[(self.i + 1).min(self.t.len() - 1)].space_before
            && !self.paren_then_assign();
        let target = if spaced_paren {
            Expr::Name(self.name()?)
        } else {
            self.postfix()?
        };
        if self.eat_op("=") {
            let v = self.expr()?;
            self.end_statement_or_else()?;
            return Ok(StmtKind::Assign(target, v));
        }
        let k = if self.at_end_of_statement() {
            match target {
                Expr::Call(f, args) => StmtKind::Call(*f, args),
                other => StmtKind::Call(other, Vec::new()),
            }
        } else {
            let args = self.bare_args()?;
            StmtKind::Call(target, args)
        };
        self.end_statement_or_else()?;
        Ok(k)
    }

    /// `a (1) = 5`: a spaced parenthesis followed by `=` is an index.
    fn paren_then_assign(&self) -> bool {
        let mut depth = 0;
        let mut k = 1;
        loop {
            match self.tok_at(k) {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return self.is_op_at(k + 1, "=") || self.is_op_at(k + 1, ".");
                    }
                }
                Tok::Newline | Tok::Eof => return false,
                _ => {}
            }
            k += 1;
        }
    }

    fn end_statement_or_else(&mut self) -> R<()> {
        if self.is("ELSE") {
            Ok(())
        } else {
            self.end_statement()
        }
    }

    /// Arguments of a call written without parentheses.
    fn bare_args(&mut self) -> R<Vec<Arg>> {
        let mut args = Vec::new();
        loop {
            if self.is_op(",") {
                args.push(Arg::Missing);
                self.bump();
                continue;
            }
            args.push(Arg::Expr(self.expr()?));
            if !self.eat_op(",") {
                break;
            }
            if self.at_end_of_statement() {
                args.push(Arg::Missing);
                break;
            }
        }
        Ok(args)
    }

    fn if_statement(&mut self) -> R<StmtKind> {
        self.expect("IF")?;
        let cond = self.expr()?;
        self.expect("THEN")?;
        if !matches!(self.tok(), Tok::Newline | Tok::Eof) {
            // Single-line If: If c Then s1: s2 [Else s3: s4]
            let mut then = Vec::new();
            let mut els = None;
            loop {
                if let Tok::Lit(Value::Int(_) | Value::Long(_)) = self.tok() {
                    let l = self.label()?;
                    then.push(Stmt {
                        line: self.line(),
                        kind: StmtKind::GoTo(l),
                    });
                } else {
                    then.push(self.statement()?);
                }
                if self.is("ELSE") || matches!(self.tok(), Tok::Newline | Tok::Eof) {
                    break;
                }
                if matches!(self.t[self.i.saturating_sub(1)].tok, Tok::Newline) {
                    break;
                }
            }
            if self.eat("ELSE") {
                let mut e = Vec::new();
                loop {
                    if let Tok::Lit(Value::Int(_) | Value::Long(_)) = self.tok() {
                        let l = self.label()?;
                        e.push(Stmt {
                            line: self.line(),
                            kind: StmtKind::GoTo(l),
                        });
                    } else {
                        e.push(self.statement()?);
                    }
                    if matches!(self.tok(), Tok::Newline | Tok::Eof)
                        || matches!(self.t[self.i.saturating_sub(1)].tok, Tok::Newline)
                    {
                        break;
                    }
                }
                els = Some(e);
            }
            if matches!(self.tok(), Tok::Newline) {
                self.bump();
            }
            return Ok(StmtKind::If(vec![(cond, then)], els));
        }
        self.end_statement()?;
        let stop = |p: &Parser| {
            p.is("ELSEIF") || p.is("ELSE") || (p.is("END") && p.is_at(1, "IF")) || p.is("ENDIF")
        };
        let mut arms = vec![(cond, self.block(&stop)?)];
        let mut els = None;
        loop {
            if self.eat("ELSEIF") {
                let c = self.expr()?;
                self.expect("THEN")?;
                self.end_statement()?;
                arms.push((c, self.block(&stop)?));
            } else if self.eat("ELSE") {
                if self.is("IF") {
                    // `Else If` on one line is ElseIf.
                    self.bump();
                    let c = self.expr()?;
                    self.expect("THEN")?;
                    self.end_statement()?;
                    arms.push((c, self.block(&stop)?));
                    continue;
                }
                self.end_statement()?;
                els = Some(self.block(&|p| (p.is("END") && p.is_at(1, "IF")) || p.is("ENDIF"))?);
            } else {
                if !self.eat("ENDIF") {
                    self.expect("END")?;
                    self.expect("IF")?;
                }
                self.end_statement()?;
                break;
            }
        }
        Ok(StmtKind::If(arms, els))
    }

    fn select(&mut self) -> R<StmtKind> {
        self.expect("SELECT")?;
        self.expect("CASE")?;
        let e = self.expr()?;
        self.end_statement()?;
        let mut cases = Vec::new();
        let mut els = None;
        loop {
            self.skip_newlines();
            if self.is("END") && self.is_at(1, "SELECT") {
                self.bump();
                self.bump();
                self.end_statement()?;
                break;
            }
            self.expect("CASE")?;
            let stop = |p: &Parser| p.is("CASE") || (p.is("END") && p.is_at(1, "SELECT"));
            if self.eat("ELSE") {
                self.end_statement_or_colon()?;
                els = Some(self.block(&stop)?);
                continue;
            }
            let mut items = Vec::new();
            loop {
                if self.eat("IS") {
                    let op = match self.bump() {
                        Tok::Op("=") => BinOp::Eq,
                        Tok::Op("<>") => BinOp::Ne,
                        Tok::Op("<") => BinOp::Lt,
                        Tok::Op(">") => BinOp::Gt,
                        Tok::Op("<=") => BinOp::Le,
                        Tok::Op(">=") => BinOp::Ge,
                        t => return self.err(format!("Case Is {t:?}")),
                    };
                    items.push(CaseItem::Is(op, self.expr()?));
                } else {
                    let a = self.expr()?;
                    if self.eat("TO") {
                        items.push(CaseItem::Range(a, self.expr()?));
                    } else {
                        items.push(CaseItem::Value(a));
                    }
                }
                if !self.eat_op(",") {
                    break;
                }
            }
            self.end_statement_or_colon()?;
            cases.push((items, self.block(&stop)?));
        }
        Ok(StmtKind::Select(e, cases, els))
    }

    fn end_statement_or_colon(&mut self) -> R<()> {
        if matches!(self.tok(), Tok::Eof) {
            return Ok(());
        }
        self.end_statement()
    }

    fn for_loop(&mut self) -> R<StmtKind> {
        let var = Expr::Name(self.name()?);
        self.expect_op("=")?;
        let from = self.expr()?;
        self.expect("TO")?;
        let to = self.expr()?;
        let step = if self.eat("STEP") {
            Some(self.expr()?)
        } else {
            None
        };
        self.end_statement()?;
        let body = self.block(&|p| p.is("NEXT"))?;
        self.bump();
        // `Next i, j` closes two loops: leave `Next j` for the outer one.
        if !self.at_end_of_statement() {
            self.name()?;
            if self.is_op(",") {
                self.t[self.i] = Token {
                    tok: Tok::Ident("Next".into(), None),
                    line: self.line(),
                    space_before: true,
                };
                return Ok(StmtKind::For {
                    var,
                    from,
                    to,
                    step,
                    body,
                });
            }
        }
        self.end_statement()?;
        Ok(StmtKind::For {
            var,
            from,
            to,
            step,
            body,
        })
    }

    fn forall(&mut self) -> R<StmtKind> {
        let var = self.name()?;
        self.expect("IN")?;
        let coll = self.expr()?;
        self.end_statement()?;
        let body = self.block(&|p| p.is("END") && p.is_at(1, "FORALL"))?;
        self.bump();
        self.bump();
        self.end_statement()?;
        Ok(StmtKind::ForAll { var, coll, body })
    }

    fn do_loop(&mut self) -> R<StmtKind> {
        self.expect("DO")?;
        let pre = if self.eat("WHILE") {
            Some((false, self.expr()?))
        } else if self.eat("UNTIL") {
            Some((true, self.expr()?))
        } else {
            None
        };
        self.end_statement()?;
        let body = self.block(&|p| p.is("LOOP"))?;
        self.bump();
        let post = if self.eat("WHILE") {
            Some((false, self.expr()?))
        } else if self.eat("UNTIL") {
            Some((true, self.expr()?))
        } else {
            None
        };
        self.end_statement()?;
        Ok(StmtKind::Do { pre, post, body })
    }

    // ---------------------------------------------------------------
    // Expressions

    pub fn expr(&mut self) -> R<Expr> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> R<Expr> {
        // Levels from loosest to tightest.
        const LEVELS: &[&[(&str, BinOp)]] = &[
            &[("IMP", BinOp::Imp)],
            &[("EQV", BinOp::Eqv)],
            &[("XOR", BinOp::Xor)],
            &[("OR", BinOp::Or)],
            &[("AND", BinOp::And)],
        ];
        if level < LEVELS.len() {
            let mut lhs = self.binary(level + 1)?;
            'outer: loop {
                for (w, op) in LEVELS[level] {
                    if self.is(w) {
                        self.bump();
                        let rhs = self.binary(level + 1)?;
                        lhs = Expr::Binary(*op, Box::new(lhs), Box::new(rhs));
                        continue 'outer;
                    }
                }
                return Ok(lhs);
            }
        }
        self.not()
    }

    fn not(&mut self) -> R<Expr> {
        if self.eat("NOT") {
            let e = self.not()?;
            return Ok(Expr::Unary(UnOp::Not, Box::new(e)));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> R<Expr> {
        let mut lhs = self.concat()?;
        loop {
            let op = match self.tok() {
                Tok::Op("=") => BinOp::Eq,
                Tok::Op("<>") => BinOp::Ne,
                Tok::Op("<") => BinOp::Lt,
                Tok::Op(">") => BinOp::Gt,
                Tok::Op("<=") => BinOp::Le,
                Tok::Op(">=") => BinOp::Ge,
                _ if self.is("LIKE") => BinOp::Like,
                _ if self.is("IS") => BinOp::Is,
                _ if self.is("ISA") => BinOp::IsA,
                _ => return Ok(lhs),
            };
            self.bump();
            let rhs = self.concat()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn concat(&mut self) -> R<Expr> {
        let mut lhs = self.additive()?;
        while self.eat_op("&") {
            let rhs = self.additive()?;
            lhs = Expr::Binary(BinOp::Concat, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn additive(&mut self) -> R<Expr> {
        let mut lhs = self.modulo()?;
        loop {
            let op = if self.eat_op("+") {
                BinOp::Add
            } else if self.eat_op("-") {
                BinOp::Sub
            } else {
                return Ok(lhs);
            };
            let rhs = self.modulo()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn modulo(&mut self) -> R<Expr> {
        let mut lhs = self.intdiv()?;
        while self.eat("MOD") {
            let rhs = self.intdiv()?;
            lhs = Expr::Binary(BinOp::Mod, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn intdiv(&mut self) -> R<Expr> {
        let mut lhs = self.multiplicative()?;
        while self.eat_op("\\") {
            let rhs = self.multiplicative()?;
            lhs = Expr::Binary(BinOp::IntDiv, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn multiplicative(&mut self) -> R<Expr> {
        let mut lhs = self.unary()?;
        loop {
            let op = if self.eat_op("*") {
                BinOp::Mul
            } else if self.eat_op("/") {
                BinOp::Div
            } else {
                return Ok(lhs);
            };
            let rhs = self.unary()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn unary(&mut self) -> R<Expr> {
        if self.eat_op("-") {
            let e = self.unary()?;
            return Ok(Expr::Unary(UnOp::Neg, Box::new(e)));
        }
        if self.eat_op("+") {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> R<Expr> {
        let mut lhs = self.postfix()?;
        while self.eat_op("^") {
            // The exponent may carry its own sign: 2 ^ -1.
            let rhs = if self.eat_op("-") {
                Expr::Unary(UnOp::Neg, Box::new(self.postfix()?))
            } else {
                self.postfix()?
            };
            lhs = Expr::Binary(BinOp::Pow, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn call_args(&mut self) -> R<Vec<Arg>> {
        self.expect_op("(")?;
        let mut args = Vec::new();
        if self.eat_op(")") {
            return Ok(args);
        }
        loop {
            if self.is_op(",") || self.is_op(")") {
                args.push(Arg::Missing);
            } else {
                args.push(Arg::Expr(self.expr()?));
            }
            if !self.eat_op(",") {
                break;
            }
        }
        self.expect_op(")")?;
        Ok(args)
    }

    /// A primary followed by any number of `.member` and `(args)`.
    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.is_op(".") {
                self.bump();
                let m = self.member_name()?;
                e = Expr::Dot(Box::new(e), m);
            } else if self.is_op("(") && !self.t[self.i].space_before
                || self.is_op("(")
                    && matches!(e, Expr::Name(_) | Expr::Dot(..) | Expr::WithDot(_))
                    && self.call_paren_allowed()
            {
                let args = self.call_args()?;
                e = Expr::Call(Box::new(e), args);
            } else {
                return Ok(e);
            }
        }
    }

    /// `f (x)` inside an expression is still a call.
    fn call_paren_allowed(&self) -> bool {
        true
    }

    fn primary(&mut self) -> R<Expr> {
        match self.tok().clone() {
            Tok::Lit(v) => {
                self.bump();
                Ok(Expr::Lit(v))
            }
            Tok::Bracket(s) => {
                self.bump();
                Ok(Expr::Bracket(s))
            }
            Tok::Op("(") => {
                self.bump();
                let e = self.expr()?;
                self.expect_op(")")?;
                Ok(Expr::Paren(Box::new(e)))
            }
            // `.member` inside With; outside, the product's default object
            // (Word Pro's `.ActiveDocument`).
            Tok::Op(".") => {
                self.bump();
                let m = self.member_name()?;
                Ok(Expr::WithDot(m))
            }
            Tok::Ident(w, suffix) => {
                let up = w.to_ascii_uppercase();
                if suffix.is_none() {
                    match up.as_str() {
                        "TRUE" => {
                            self.bump();
                            return Ok(Expr::Lit(Value::Bool(true)));
                        }
                        "FALSE" => {
                            self.bump();
                            return Ok(Expr::Lit(Value::Bool(false)));
                        }
                        "NULL" => {
                            self.bump();
                            return Ok(Expr::Lit(Value::Null));
                        }
                        "EMPTY" => {
                            self.bump();
                            return Ok(Expr::Lit(Value::Empty));
                        }
                        "NOTHING" => {
                            self.bump();
                            return Ok(Expr::Nothing);
                        }
                        "PI" => {
                            self.bump();
                            return Ok(Expr::Lit(Value::Double(std::f64::consts::PI)));
                        }
                        "ME" => {
                            self.bump();
                            return Ok(Expr::Me);
                        }
                        // `Bind Class(name)`: the product object of that
                        // class and name; passed on as Bind(name, "Class").
                        "BIND"
                            if matches!(self.tok_at(1), Tok::Ident(..))
                                && self.is_op_at(2, "(") =>
                        {
                            self.bump();
                            let class = self.word()?;
                            let mut args = self.call_args()?;
                            args.push(Arg::Expr(Expr::Lit(Value::str(class))));
                            return Ok(Expr::Call(Box::new(Expr::Name(Name::new("Bind"))), args));
                        }
                        "NEW" => {
                            self.bump();
                            let class = self.word()?;
                            let args = if self.is_op("(") {
                                self.call_args()?
                            } else {
                                Vec::new()
                            };
                            return Ok(Expr::New(class, args));
                        }
                        _ => {}
                    }
                }
                Ok(Expr::Name(self.name()?))
            }
            t => self.err(format!("unexpected {t:?} in an expression")),
        }
    }
}

/// Words that begin statements, which `word:` must not be taken as a label.
fn is_statement_word(w: &str) -> bool {
    matches!(
        w.to_ascii_uppercase().as_str(),
        "PRINT"
            | "BEEP"
            | "RETURN"
            | "STOP"
            | "YIELD"
            | "RESUME"
            | "DO"
            | "LOOP"
            | "ELSE"
            | "END"
            | "EXIT"
            | "NEXT"
            | "WEND"
            | "CASE"
            | "CALL"
            | "SELECT"
            | "IF"
            | "FOR"
            | "WHILE"
            | "WITH"
            | "SET"
            | "LET"
            | "DIM"
            | "REDIM"
            | "GOTO"
            | "GOSUB"
            | "CLOSE"
            | "RESET"
            | "RANDOMIZE"
    )
}
