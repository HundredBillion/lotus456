//! Runs a parsed LotusScript program.
//!
//! A tree-walking interpreter. Variables are shared cells (`VarRef`), so a
//! variable passed by reference is the same cell in the called procedure;
//! an array element or member passed by reference is copied in and
//! written back when the call returns. Errors go to the procedure's
//! `On Error` handler; `Resume` and `Resume Next` return to the statement
//! that failed, however deep in blocks it was (the interpreter keeps the
//! path of block positions to it).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::ast::*;
use crate::convert::{coerce, to_bool, to_f64, to_text};
use crate::error::*;
use crate::ops;
use crate::value::*;
use crate::Host;

pub use crate::convert::to_i64 as to_i64_checked;

/// A whole number from a literal value (for the parser).
pub fn to_i64(v: &Value) -> Option<i64> {
    crate::convert::to_i64(v).ok()
}

/// A variable: its declared type and value.
#[derive(Debug)]
pub struct Var {
    pub ty: Ty,
    pub value: Value,
    pub constant: bool,
}

pub type VarRef = Rc<RefCell<Var>>;

/// A reference to an instance of a script class.
pub type ObjRef = Rc<RefCell<Instance>>;

fn var(ty: Ty, value: Value) -> VarRef {
    Rc::new(RefCell::new(Var {
        ty,
        value,
        constant: false,
    }))
}

/// A procedure and where it belongs.
#[derive(Debug)]
pub struct Proc {
    pub def: ProcDef,
    pub module: usize,
    /// The class it is a method of.
    pub class: Option<String>,
}

#[derive(Debug)]
pub struct ClassInfo {
    pub name: String,
    pub base: Option<Rc<ClassInfo>>,
    pub members: Vec<VarDecl>,
    pub methods: HashMap<String, Rc<Proc>>,
    pub getters: HashMap<String, Rc<Proc>>,
    pub setters: HashMap<String, Rc<Proc>>,
    pub module: usize,
}

impl ClassInfo {
    fn find<'a>(&'a self, f: impl Fn(&'a ClassInfo) -> Option<&'a Rc<Proc>>) -> Option<Rc<Proc>> {
        let mut c = Some(self);
        while let Some(k) = c {
            if let Some(p) = f(k) {
                return Some(p.clone());
            }
            c = k.base.as_deref();
        }
        None
    }
    pub fn method(&self, key: &str) -> Option<Rc<Proc>> {
        self.find(|c| c.methods.get(key))
    }
    pub fn getter(&self, key: &str) -> Option<Rc<Proc>> {
        self.find(|c| c.getters.get(key))
    }
    pub fn setter(&self, key: &str) -> Option<Rc<Proc>> {
        self.find(|c| c.setters.get(key))
    }
    /// Whether this class is `name` or derives from it.
    pub fn is_a(&self, name: &str) -> bool {
        let mut c = Some(self);
        while let Some(k) = c {
            if k.name.eq_ignore_ascii_case(name) {
                return true;
            }
            c = k.base.as_deref();
        }
        false
    }
}

/// An instance of a script class.
#[derive(Debug)]
pub struct Instance {
    pub class: Rc<ClassInfo>,
    pub fields: HashMap<String, VarRef>,
    pub deleted: bool,
}

/// What ended a block early.
#[derive(Debug)]
enum Flow {
    Normal,
    Exit(ExitKind),
    GoTo(String),
    Return,
    Resume(Vec<(usize, usize)>, bool),
}

/// Where to pick up inside a compound statement on Resume: which of its
/// blocks, the rest of the path, and whether to go past the statement.
#[derive(Clone, Copy)]
struct ResumeIn<'p> {
    branch: usize,
    rest: &'p [(usize, usize)],
    next: bool,
}

/// A run-time error code the interpreter uses for the End statement.
pub(crate) const END: i32 = -1;
/// The run was stopped from outside.
pub(crate) const STOPPED: i32 = -2;

struct Frame {
    locals: HashMap<String, VarRef>,
    me: Option<ObjRef>,
    proc: Option<Rc<Proc>>,
    module: usize,
    on_error: OnErr,
    /// Handlers for particular error numbers.
    on_error_codes: Vec<(i32, OnErr)>,
    handling: bool,
    path: Vec<(usize, usize)>,
    err_path: Vec<(usize, usize)>,
    with: Vec<Value>,
    gosub: usize,
}

#[derive(Debug)]
pub struct EventHook {
    pub source: Value,
    pub event: String,
    pub proc: Rc<Proc>,
    pub me: Option<ObjRef>,
}

/// The state of the error functions (Err, Erl, Error$).
#[derive(Debug, Default, Clone)]
struct ErrState {
    code: i32,
    message: String,
    line: u32,
}

const MAX_DEPTH: usize = 400;

/// A module's own names: its procedures and module-level variables.
#[derive(Default)]
struct Scope {
    /// The module whose names this one sees next (a dialog's globals for
    /// its controls' scripts); after the chain, the shared names.
    parent: Option<usize>,
    globals: HashMap<String, VarRef>,
    procs: HashMap<String, Rc<Proc>>,
    getters: HashMap<String, Rc<Proc>>,
    setters: HashMap<String, Rc<Proc>>,
}

pub struct Interp<'h> {
    pub host: Box<dyn Host + 'h>,
    pub(crate) options: Vec<Options>,
    deftypes: Vec<Vec<(char, char, Ty)>>,
    globals: HashMap<String, VarRef>,
    procs: HashMap<String, Rc<Proc>>,
    getters: HashMap<String, Rc<Proc>>,
    setters: HashMap<String, Rc<Proc>>,
    classes: HashMap<String, Rc<ClassInfo>>,
    types: HashMap<String, Rc<TypeDef>>,
    /// `Declare ... Lib` functions, by name.
    externs: HashMap<String, Rc<crate::ast::ExternDecl>>,
    statics: HashMap<(usize, String), VarRef>,
    /// The private names of modules loaded with [`Interp::load_private`],
    /// by module number.
    private: HashMap<usize, Scope>,
    next_parent: Option<usize>,
    /// The value being assigned came from a Variant expression.
    rhs_variant: bool,
    frames: Vec<Frame>,
    pub events: Vec<EventHook>,
    err: ErrState,
    pub(crate) files: crate::files::Files,
    /// The column the next Print to the screen starts at.
    pub(crate) print_col: usize,
    pub(crate) screen_line: String,
    pub(crate) rng: u32,
    // Drop after the interpreter and host have released their roots.
    class_heap: crate::class_heap::ClassHeap,
}

type R<T> = Result<T, RunError>;

fn first_err<T>(code: i32) -> R<T> {
    Err(RunError::code(code))
}

impl<'h> Interp<'h> {
    pub fn new(host: Box<dyn Host + 'h>) -> Interp<'h> {
        Interp {
            host,
            options: Vec::new(),
            deftypes: Vec::new(),
            globals: HashMap::new(),
            procs: HashMap::new(),
            getters: HashMap::new(),
            setters: HashMap::new(),
            classes: HashMap::new(),
            types: HashMap::new(),
            externs: HashMap::new(),
            statics: HashMap::new(),
            private: HashMap::new(),
            next_parent: None,
            rhs_variant: false,
            frames: Vec::new(),
            events: Vec::new(),
            err: ErrState::default(),
            files: Default::default(),
            print_col: 0,
            screen_line: String::new(),
            rng: 0x50000,
            class_heap: Default::default(),
        }
    }

    /// Load a module: its procedures, classes and types, then run its
    /// module-level declarations and its `Initialize` sub if it has one.
    pub fn load(&mut self, m: Module) -> Result<(), RunError> {
        self.load_module(m, false).map(|_| ())
    }
    /// Load a module whose names are its own, as 1-2-3 keeps a dialog's
    /// scripts apart from the workbook's and from other dialogs'. It sees
    /// its own names, then those of `parent` (and its parent...), then the
    /// shared ones ([`Interp::load`]); other modules see none of its names
    /// unless loaded with it as their parent. Returns the module's number,
    /// for [`Interp::call_in`].
    pub fn load_private(&mut self, m: Module, parent: Option<usize>) -> Result<usize, RunError> {
        self.next_parent = parent;
        self.load_module(m, true)
    }

    fn load_module(&mut self, m: Module, private: bool) -> Result<usize, RunError> {
        let mi = self.options.len();
        let is_public = |_: Option<bool>| !private;
        if private {
            let parent = self.next_parent.take();
            self.private.insert(
                mi,
                Scope {
                    parent,
                    ..Scope::default()
                },
            );
        }
        self.options.push(m.options.clone());
        self.deftypes.push(m.deftypes.clone());
        for t in m.types {
            self.types.insert(t.name.to_ascii_uppercase(), Rc::new(t));
        }
        for e in m.externs {
            self.externs.insert(e.name.key(), Rc::new(e));
        }
        // Classes in order, so a base class is there before its derived ones.
        let mut pending = m.classes;
        while !pending.is_empty() {
            let before = pending.len();
            let mut rest = Vec::new();
            for c in pending {
                let base = match &c.base {
                    Some(b) => match self.classes.get(&b.to_ascii_uppercase()) {
                        Some(info) => Some(info.clone()),
                        None if self.host.is_product_class(b) => None,
                        None => {
                            rest.push(c);
                            continue;
                        }
                    },
                    None => None,
                };
                let mut info = ClassInfo {
                    name: c.name.clone(),
                    base,
                    members: c.members.clone(),
                    methods: HashMap::new(),
                    getters: HashMap::new(),
                    setters: HashMap::new(),
                    module: mi,
                };
                for p in c.procs {
                    let key = p.name.key();
                    let kind = p.kind;
                    let proc = Rc::new(Proc {
                        def: p,
                        module: mi,
                        class: Some(c.name.clone()),
                    });
                    match kind {
                        ProcKind::PropertyGet => info.getters.insert(key, proc),
                        ProcKind::PropertySet => info.setters.insert(key, proc),
                        _ => info.methods.insert(key, proc),
                    };
                }
                self.classes
                    .insert(c.name.to_ascii_uppercase(), Rc::new(info));
            }
            if rest.len() == before {
                return Err(RunError::new(
                    E_NOT_DEFINED,
                    format!("class {} has an unknown base class", rest[0].name),
                ));
            }
            pending = rest;
        }
        for p in m.procs {
            let key = p.name.key();
            let kind = p.kind;
            let public = is_public(p.public);
            let proc = Rc::new(Proc {
                def: p,
                module: mi,
                class: None,
            });
            if private {
                let sc = self.private.get_mut(&mi).expect("scope");
                match kind {
                    ProcKind::PropertyGet => sc.getters.insert(key.clone(), proc.clone()),
                    ProcKind::PropertySet => sc.setters.insert(key.clone(), proc.clone()),
                    _ => sc.procs.insert(key.clone(), proc.clone()),
                };
            }
            if public {
                match kind {
                    ProcKind::PropertyGet => self.getters.insert(key, proc),
                    ProcKind::PropertySet => self.setters.insert(key, proc),
                    _ => self.procs.insert(key, proc),
                };
            }
        }
        // Module-level declarations run in a frame of their own whose
        // variables become the globals.
        self.frames.push(self.frame(None, None, mi));
        let r = self.exec_block(&m.decls);
        let f = self.frames.pop().unwrap();
        r?;
        if private {
            let sc = self.private.get_mut(&mi).expect("scope");
            sc.globals.extend(f.locals);
            if self.private[&mi].procs.contains_key("INITIALIZE") {
                self.call_in(mi, "Initialize", Vec::new())?;
            }
        } else {
            self.globals.extend(f.locals);
            if self.procs.contains_key("INITIALIZE") {
                self.call("Initialize", Vec::new())?;
            }
        }
        Ok(mi)
    }

    /// Call a procedure of module `module` (loaded with
    /// [`Interp::load_private`]), its private ones included.
    pub fn call_in(
        &mut self,
        module: usize,
        name: &str,
        args: Vec<Value>,
    ) -> Result<Value, RunError> {
        let key = name.to_ascii_uppercase();
        let proc = self
            .private
            .get(&module)
            .and_then(|s| s.procs.get(&key))
            .or_else(|| self.procs.get(&key))
            .cloned()
            .ok_or_else(|| {
                RunError::new(E_NOT_DEFINED, format!("{name}: {}", message(E_NOT_DEFINED)))
            })?;
        let args = args.into_iter().map(|v| var(Ty::Variant, v)).collect();
        match self.invoke(&proc, None, args) {
            Err(e) if e.code == END => Ok(Value::Empty),
            r => r,
        }
    }

    /// Whether module `module` has a procedure `name` of its own.
    pub fn module_has_proc(&self, module: usize, name: &str) -> bool {
        self.private
            .get(&module)
            .is_some_and(|s| s.procs.contains_key(&name.to_ascii_uppercase()))
    }

    /// Look `f` up along the current module's scope chain.
    fn in_scopes<T: Clone>(&self, f: impl Fn(&Scope) -> Option<&T>) -> Option<T> {
        let mut m = self.frames.last().map(|f| f.module);
        let mut guard = 0;
        while let Some(s) = m.and_then(|k| self.private.get(&k)) {
            if let Some(x) = f(s) {
                return Some(x.clone());
            }
            m = s.parent;
            guard += 1;
            if guard > 32 {
                break;
            }
        }
        None
    }

    fn proc_(&self, key: &str) -> Option<Rc<Proc>> {
        self.in_scopes(|s| s.procs.get(key))
            .or_else(|| self.procs.get(key).cloned())
    }

    fn getter_(&self, key: &str) -> Option<Rc<Proc>> {
        self.in_scopes(|s| s.getters.get(key))
            .or_else(|| self.getters.get(key).cloned())
    }

    fn setter_(&self, key: &str) -> Option<Rc<Proc>> {
        self.in_scopes(|s| s.setters.get(key))
            .or_else(|| self.setters.get(key).cloned())
    }

    fn global_(&self, key: &str) -> Option<VarRef> {
        self.in_scopes(|s| s.globals.get(key))
            .or_else(|| self.globals.get(key).cloned())
    }

    fn frame(&self, proc: Option<Rc<Proc>>, me: Option<ObjRef>, module: usize) -> Frame {
        Frame {
            locals: HashMap::new(),
            me,
            proc,
            module,
            on_error: OnErr::Off,
            on_error_codes: Vec::new(),
            handling: false,
            path: Vec::new(),
            err_path: Vec::new(),
            with: Vec::new(),
            gosub: 0,
        }
    }

    fn f(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("a frame")
    }

    fn fr(&self) -> &Frame {
        self.frames.last().expect("a frame")
    }

    fn nocase(&self) -> bool {
        self.frames
            .last()
            .and_then(|f| self.options.get(f.module))
            .is_some_and(|o| o.nocase)
    }

    fn option_base(&self) -> i32 {
        self.frames
            .last()
            .and_then(|f| self.options.get(f.module))
            .map_or(0, |o| o.base)
    }

    /// Whether the procedure `name` is defined.
    pub fn has_proc(&self, name: &str) -> bool {
        self.procs.contains_key(&name.to_ascii_uppercase())
    }

    /// The names of the procedures defined, as written.
    pub fn proc_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .procs
            .values()
            .map(|p| p.def.name.text.clone())
            .collect();
        v.sort();
        v
    }

    /// Call a sub or function by name, as `Call name(args)` would.
    pub fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value, RunError> {
        let proc = self
            .procs
            .get(&name.to_ascii_uppercase())
            .cloned()
            .ok_or_else(|| {
                RunError::new(E_NOT_DEFINED, format!("{name}: {}", message(E_NOT_DEFINED)))
            })?;
        let args = args.into_iter().map(|v| var(Ty::Variant, v)).collect();
        match self.invoke(&proc, None, args) {
            Err(e) if e.code == END => Ok(Value::Empty),
            r => r,
        }
    }

    /// Run the handlers attached to `event` of `source` (On Event ... From).
    pub fn fire(&mut self, source: &Value, event: &str, args: Vec<Value>) -> Result<(), RunError> {
        self.fire_value(source, event, args).map(|_| ())
    }

    /// As [`Interp::fire`], giving what the last handler returned (a
    /// Function handler's value: PreClose's `$Block` or `$Continue`);
    /// None when no handler is attached.
    pub fn fire_value(
        &mut self,
        source: &Value,
        event: &str,
        args: Vec<Value>,
    ) -> Result<Option<Value>, RunError> {
        let hooks: Vec<(Rc<Proc>, Option<ObjRef>)> = self
            .events
            .iter()
            .filter(|h| h.event.eq_ignore_ascii_case(event) && same_object(&h.source, source))
            .map(|h| (h.proc.clone(), h.me.clone()))
            .collect();
        let mut last = None;
        for (p, me) in hooks {
            let a = args.iter().cloned().map(|v| var(Ty::Variant, v)).collect();
            match self.invoke(&p, me, a) {
                Err(e) if e.code == END => return Ok(last),
                r => last = Some(r?),
            }
        }
        Ok(last)
    }

    /// Run the events the product raised (a dialog's Load when it is
    /// shown, a control's Click from DoClick...), then, if a modal dialog
    /// was shown, its events until it closes.
    /// Whether a script attached a handler to `source`'s `event`.
    pub fn hooked(&self, source: &Value, event: &str) -> bool {
        self.events
            .iter()
            .any(|h| h.event.eq_ignore_ascii_case(event) && same_object(&h.source, source))
    }

    pub fn pump(&mut self) -> Result<(), RunError> {
        // The modal loop belongs to this pump, not to one inside a handler
        // of the events before it (a Load script using the dialog).
        let modal = self.host.take_modal();
        for (source, name) in self.host.take_loads() {
            let program = crate::compile(&source).map_err(|e| match e {
                crate::ScriptError::Run(r) => r,
                e => RunError::new(crate::error::E_ILLEGAL_CALL, e.to_string()),
            })?;
            let m = self.load_private(program, None)?;
            if self.module_has_proc(m, "BindEvents") {
                self.call_in(m, "BindEvents", vec![Value::str(name.as_str())])?;
            }
        }
        while let Some(e) = self.host.next_event() {
            self.fire(&e.source, &e.event, e.args)?;
        }
        if let Some(token) = modal {
            while let Some(e) = self.host.modal_event(token) {
                self.fire(&e.source, &e.event, e.args)?;
                while let Some(e) = self.host.next_event() {
                    self.fire(&e.source, &e.event, e.args)?;
                }
            }
        }
        Ok(())
    }

    /// A global variable's value.
    pub fn global(&self, name: &str) -> Option<Value> {
        self.globals
            .get(&name.to_ascii_uppercase())
            .map(|v| v.borrow().value.clone())
    }

    // ------------------------------------------------------------------
    // Procedures

    /// Run `proc` with `args` (already evaluated to cells).
    fn invoke(&mut self, proc: &Rc<Proc>, me: Option<ObjRef>, args: Vec<VarRef>) -> R<Value> {
        if self.frames.len() > MAX_DEPTH {
            return first_err(28);
        }
        let def = &proc.def;
        if args.len() > def.params.len() {
            return Err(RunError::new(
                E_ARG_COUNT,
                format!("{}: {}", def.name.text, message(E_ARG_COUNT)),
            ));
        }
        let mut frame = self.frame(Some(proc.clone()), me, proc.module);
        for (k, p) in def.params.iter().enumerate() {
            let key = p.name.key();
            let ty = self.param_type(p, proc.module)?;
            let cell = match args.get(k) {
                Some(a) if !p.byval => {
                    // By reference: the caller's cell, converted if its type
                    // differs (then it is a copy).
                    let same = a.borrow().ty == ty || ty == Ty::Variant || p.array || p.list;
                    if same {
                        a.clone()
                    } else {
                        let v = coerce(a.borrow().value.clone(), &ty)?;
                        var(ty, v)
                    }
                }
                Some(a) => {
                    let v = copy_value(&a.borrow().value);
                    let v = if p.array || p.list {
                        v
                    } else {
                        coerce(v, &ty)?
                    };
                    var(ty, v)
                }
                None if p.optional => var(ty.clone(), ty.initial()),
                None => {
                    return Err(RunError::new(
                        E_ARG_COUNT,
                        format!("{}: {}", def.name.text, message(E_ARG_COUNT)),
                    ))
                }
            };
            frame.locals.insert(key, cell);
        }
        if def.kind != ProcKind::Sub && def.kind != ProcKind::PropertySet {
            let ty = match &def.ret {
                Some(t) => self.resolve_ty(t, proc.module)?,
                None => self.suffix_type(&def.name, proc.module),
            };
            let init = self.initial_value(&ty)?;
            frame.locals.insert(def.name.key(), var(ty, init));
        }
        self.frames.push(frame);
        let r = self.run_body(&proc.def.body);
        let frame = self.frames.pop().unwrap();
        match r {
            Ok(()) => {}
            Err(mut e) => {
                if e.line == 0 {
                    e.line = proc.def.line;
                }
                return Err(e);
            }
        }
        if def.kind == ProcKind::Sub || def.kind == ProcKind::PropertySet {
            return Ok(Value::Empty);
        }
        let v = frame
            .locals
            .get(&def.name.key())
            .map(|v| v.borrow().value.clone());
        Ok(v.unwrap_or(Value::Empty))
    }

    fn run_body(&mut self, body: &[Stmt]) -> R<()> {
        let mut flow = self.exec_block(body)?;
        loop {
            match flow {
                Flow::Normal | Flow::Exit(_) | Flow::Return => return Ok(()),
                Flow::GoTo(l) => {
                    return Err(RunError::new(
                        E_NOT_DEFINED,
                        format!("label {l} not defined"),
                    ))
                }
                Flow::Resume(path, next) => {
                    flow = self.exec_block_at(body, &path, next)?;
                }
            }
        }
    }

    fn param_type(&self, p: &Param, module: usize) -> R<Ty> {
        Ok(match &p.ty {
            Some(t) => self.resolve_ty(t, module)?,
            None if p.array || p.list => Ty::Variant,
            None => self.suffix_type(&p.name, module),
        })
    }

    /// The type of an undeclared or untyped name: its suffix, or the
    /// Deftype for its first letter, or Variant.
    fn suffix_type(&self, n: &Name, module: usize) -> Ty {
        if let Some(t) = n.suffix.and_then(Ty::of_suffix) {
            return t;
        }
        let first = n.text.chars().next().unwrap_or('A').to_ascii_uppercase();
        self.deftypes
            .get(module)
            .and_then(|d| d.iter().find(|(a, b, _)| *a <= first && first <= *b))
            .map_or(Ty::Variant, |(_, _, t)| t.clone())
    }

    fn resolve_ty(&self, t: &TyRef, _module: usize) -> R<Ty> {
        Ok(match t {
            TyRef::Builtin(t) => t.clone(),
            TyRef::FixedStr(_) => Ty::Str(None),
            TyRef::Named(n) => {
                let up = n.to_ascii_uppercase();
                if self.types.contains_key(&up) {
                    Ty::Record(n.clone())
                } else {
                    Ty::Object(n.clone())
                }
            }
        })
    }

    fn resolve_ty_full(&mut self, t: &TyRef, module: usize) -> R<Ty> {
        if let TyRef::FixedStr(e) = t {
            let n = crate::convert::to_i64(&self.eval(e)?)?;
            return Ok(Ty::Str(Some(n.max(0) as usize)));
        }
        self.resolve_ty(t, module)
    }

    /// The value a new variable of `ty` starts with: an empty instance for
    /// a user-defined type.
    fn initial_value(&self, ty: &Ty) -> R<Value> {
        match ty {
            Ty::Record(name) => self.new_record(name),
            Ty::Str(Some(n)) => Ok(Value::str("\0".repeat(*n))),
            t => Ok(t.initial()),
        }
    }

    fn new_record(&self, name: &str) -> R<Value> {
        let t = self
            .types
            .get(&name.to_ascii_uppercase())
            .cloned()
            .ok_or_else(|| RunError::new(E_NOT_DEFINED, format!("type {name} not defined")))?;
        let mut fields = Vec::new();
        for f in &t.fields {
            let ty = match &f.ty {
                Some(TyRef::FixedStr(Expr::Lit(n))) => {
                    Ty::Str(Some(to_i64(n).unwrap_or(0).max(0) as usize))
                }
                Some(t) => self.resolve_ty(t, 0)?,
                None => self.suffix_type(&f.name, 0),
            };
            let v = match &f.array {
                Some(bounds) if !bounds.is_empty() => {
                    let mut dims = Vec::new();
                    for (lo, hi) in bounds {
                        let lo = match lo {
                            Some(Expr::Lit(v)) => to_i64(v).unwrap_or(0) as i32,
                            _ => 0,
                        };
                        let hi = match hi {
                            Expr::Lit(v) => to_i64(v).unwrap_or(0) as i32,
                            Expr::Unary(UnOp::Neg, b) => match &**b {
                                Expr::Lit(v) => -(to_i64(v).unwrap_or(0) as i32),
                                _ => 0,
                            },
                            _ => 0,
                        };
                        dims.push((lo, hi));
                    }
                    let init = self.initial_value(&ty)?;
                    Value::Array(Rc::new(RefCell::new(Array::new(ty.clone(), dims, || {
                        copy_value(&init)
                    }))))
                }
                _ => self.initial_value(&ty)?,
            };
            fields.push((f.name.key(), v));
        }
        Ok(Value::Record(Rc::new(RefCell::new(Record {
            type_name: t.name.clone(),
            fields,
        }))))
    }

    // ------------------------------------------------------------------
    // Blocks and statements

    fn exec_block(&mut self, stmts: &[Stmt]) -> R<Flow> {
        self.exec_block_from(stmts, 0, None)
    }

    fn exec_block_at(&mut self, stmts: &[Stmt], path: &[(usize, usize)], next: bool) -> R<Flow> {
        let Some(&(i, branch)) = path.first() else {
            return Ok(Flow::Normal);
        };
        if path.len() == 1 {
            return self.exec_block_from(stmts, if next { i + 1 } else { i }, None);
        }
        self.exec_block_from(
            stmts,
            i,
            Some(ResumeIn {
                branch,
                rest: &path[1..],
                next,
            }),
        )
    }

    fn exec_block_from(
        &mut self,
        stmts: &[Stmt],
        start: usize,
        resume: Option<ResumeIn>,
    ) -> R<Flow> {
        let depth = self.fr().path.len();
        self.f().path.push((start, 0));
        let r = self.exec_block_inner(stmts, start, resume, depth);
        self.f().path.truncate(depth);
        r
    }

    fn exec_block_inner(
        &mut self,
        stmts: &[Stmt],
        start: usize,
        mut resume: Option<ResumeIn>,
        depth: usize,
    ) -> R<Flow> {
        let mut i = start;
        while i < stmts.len() {
            self.f().path[depth] = (i, 0);
            self.f().path.truncate(depth + 1);
            let r = match resume.take() {
                Some(ri) => self.exec_stmt(&stmts[i], Some(ri)),
                None => self.exec_stmt(&stmts[i], None),
            };
            let flow = match r {
                Ok(f) => f,
                Err(mut e) => {
                    if e.code == END || e.code == STOPPED {
                        return Err(e);
                    }
                    if e.line == 0 {
                        e.line = stmts[i].line;
                    }
                    self.f().path.truncate(depth + 1);
                    match self.handle_error(e)? {
                        None => Flow::Normal,
                        Some(f) => f,
                    }
                }
            };
            match flow {
                Flow::Normal => i += 1,
                Flow::GoTo(l) => match find_label(stmts, &l) {
                    Some(j) => i = j + 1,
                    None => return Ok(Flow::GoTo(l)),
                },
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    /// An error in the current procedure: Ok(None) to go on with the next
    /// statement (On Error Resume Next), Ok(Some(GoTo)) for a handler,
    /// Err to pass it to the caller.
    fn handle_error(&mut self, e: RunError) -> R<Option<Flow>> {
        let f = self.frames.last_mut().unwrap();
        let rule = f
            .on_error_codes
            .iter()
            .find(|(c, _)| *c == e.code)
            .map(|(_, r)| r.clone())
            .unwrap_or_else(|| f.on_error.clone());
        match rule {
            OnErr::Off => Err(e),
            OnErr::ResumeNext => {
                self.err = ErrState {
                    code: e.code,
                    message: e.message,
                    line: e.line,
                };
                Ok(None)
            }
            OnErr::GoTo(label) => {
                if f.handling {
                    return Err(e);
                }
                f.handling = true;
                f.err_path = f.path.clone();
                self.err = ErrState {
                    code: e.code,
                    message: e.message,
                    line: e.line,
                };
                Ok(Some(Flow::GoTo(label)))
            }
        }
    }

    fn exec_stmt(&mut self, s: &Stmt, resume: Option<ResumeIn>) -> R<Flow> {
        if self.host.should_stop() {
            return Err(RunError::new(STOPPED, "stopped"));
        }
        match &s.kind {
            StmtKind::Dim(kind, vars) => {
                for d in vars {
                    self.declare(d, *kind)?;
                }
            }
            StmtKind::Const(list) => {
                for (n, e) in list {
                    let v = self.eval(e)?;
                    let ty = match n.suffix.and_then(Ty::of_suffix) {
                        Some(t) => t,
                        None => Ty::Variant,
                    };
                    let v = coerce(v, &ty)?;
                    let cell = Rc::new(RefCell::new(Var {
                        ty,
                        value: v,
                        constant: true,
                    }));
                    self.f().locals.insert(n.key(), cell);
                }
            }
            StmtKind::ReDim { preserve, vars } => {
                for (target, bounds, ty) in vars {
                    self.redim(target, bounds, ty.as_ref(), *preserve)?;
                }
            }
            StmtKind::Assign(target, e) => {
                let v = self.eval(e)?;
                if v.is_object() && !matches!(v, Value::Nothing) {
                    // Object values need Set, except into Variants.
                    if let Expr::Name(n) = target {
                        if let Some(cell) = self.lookup_var(n) {
                            if matches!(cell.borrow().ty, Ty::Object(_)) {
                                return Err(RunError::code(202));
                            }
                        }
                    }
                }
                // A product property may take a Variant's value where it
                // refuses a typed one (1-2-3's Range.Contents).
                self.rhs_variant = self.is_variant(e);
                let r = self.assign(target, v, false);
                self.rhs_variant = false;
                r?;
            }
            StmtKind::Set(target, e) => {
                let v = self.eval(e)?;
                if !v.is_object() {
                    return first_err(E_TYPE_MISMATCH);
                }
                self.assign(target, v, true)?;
            }
            StmtKind::Call(f, args) => {
                self.call_statement(f, args)?;
            }
            StmtKind::If(arms, els) => {
                if let Some(ri) = resume {
                    let block = if ri.branch < arms.len() {
                        &arms[ri.branch].1
                    } else {
                        els.as_ref().unwrap()
                    };
                    self.set_branch(ri.branch);
                    return self.exec_block_at(block, ri.rest, ri.next);
                }
                for (k, (c, body)) in arms.iter().enumerate() {
                    let v = self.eval(c)?;
                    if self.truth(&v)? {
                        self.set_branch(k);
                        return self.exec_block(body);
                    }
                }
                if let Some(e) = els {
                    self.set_branch(arms.len());
                    return self.exec_block(e);
                }
            }
            StmtKind::Select(e, cases, els) => {
                if let Some(ri) = resume {
                    let block = if ri.branch < cases.len() {
                        &cases[ri.branch].1
                    } else {
                        els.as_ref().unwrap()
                    };
                    self.set_branch(ri.branch);
                    return self.exec_block_at(block, ri.rest, ri.next);
                }
                let v = self.eval(e)?;
                for (k, (items, body)) in cases.iter().enumerate() {
                    if self.case_matches(&v, items)? {
                        self.set_branch(k);
                        return self.exec_block(body);
                    }
                }
                if let Some(b) = els {
                    self.set_branch(cases.len());
                    return self.exec_block(b);
                }
            }
            StmtKind::For {
                var: v,
                from,
                to,
                step,
                body,
            } => return self.for_loop(v, from, to, step.as_ref(), body, resume),
            StmtKind::ForAll { var: v, coll, body } => return self.forall(v, coll, body, resume),
            StmtKind::Do { pre, post, body } => {
                return self.do_loop(pre.as_ref(), post.as_ref(), body, resume)
            }
            StmtKind::While(c, body) => {
                let mut resume = resume;
                loop {
                    if resume.is_none() {
                        let v = self.eval(c)?;
                        if !self.truth(&v)? {
                            break;
                        }
                    }
                    let flow = match resume.take() {
                        Some(ri) => self.exec_block_at(body, ri.rest, ri.next)?,
                        None => self.exec_block(body)?,
                    };
                    match flow {
                        Flow::Normal => {}
                        other => return Ok(other),
                    }
                }
            }
            StmtKind::With(e, body) => {
                let obj = self.eval(e)?;
                self.f().with.push(obj);
                let r = match resume {
                    Some(ri) => self.exec_block_at(body, ri.rest, ri.next),
                    None => self.exec_block(body),
                };
                self.f().with.pop();
                return r;
            }
            StmtKind::Exit(k) => return Ok(Flow::Exit(*k)),
            StmtKind::End => return Err(RunError::new(END, "End")),
            StmtKind::Stop => return Err(RunError::new(END, "Stop")),
            StmtKind::GoTo(l) => return Ok(Flow::GoTo(l.clone())),
            StmtKind::Label(_) => {}
            StmtKind::GoSub(l) => return self.gosub(l),
            StmtKind::Return => {
                if self.fr().gosub == 0 {
                    return first_err(E_RETURN_WITHOUT_GOSUB);
                }
                return Ok(Flow::Return);
            }
            StmtKind::OnGoTo {
                expr,
                labels,
                gosub,
            } => {
                let n = crate::convert::to_i64(&self.eval(expr)?)?;
                if !(0..=255).contains(&n) {
                    return first_err(E_ILLEGAL_CALL);
                }
                if n >= 1 && (n as usize) <= labels.len() {
                    let l = &labels[n as usize - 1];
                    return if *gosub {
                        self.gosub(l)
                    } else {
                        Ok(Flow::GoTo(l.clone()))
                    };
                }
            }
            StmtKind::OnError(o) => {
                let f = self.f();
                f.on_error = o.clone();
                if !matches!(o, OnErr::GoTo(_)) || !f.handling {
                    // On Error clears the error state.
                }
                if matches!(o, OnErr::Off | OnErr::ResumeNext) {
                    self.err = ErrState::default();
                }
            }
            StmtKind::OnErrorCode(code, o) => {
                let c = crate::convert::to_i64(&self.eval(code)?)? as i32;
                let f = self.f();
                f.on_error_codes.retain(|(x, _)| *x != c);
                if !matches!(o, OnErr::Off) {
                    f.on_error_codes.push((c, o.clone()));
                }
            }
            StmtKind::Resume(k) => {
                if !self.fr().handling {
                    return first_err(E_RESUME_WITHOUT_ERROR);
                }
                let f = self.f();
                f.handling = false;
                let path = std::mem::take(&mut f.err_path);
                self.err = ErrState::default();
                return Ok(match k {
                    ResumeKind::Same => Flow::Resume(path, false),
                    ResumeKind::Next => Flow::Resume(path, true),
                    ResumeKind::Label(l) => Flow::GoTo(l.clone()),
                });
            }
            StmtKind::Error(n, msg) => {
                let code = crate::convert::to_i64(&self.eval(n)?)? as i32;
                let message = match msg {
                    Some(m) => to_text(&self.eval(m)?)?,
                    None => message(code).to_string(),
                };
                return Err(RunError::new(code, message));
            }
            StmtKind::Print(file, items) => self.print(file.as_ref(), items)?,
            StmtKind::Write(file, items) => self.write(file, items)?,
            StmtKind::Input {
                file,
                prompt,
                targets,
            } => self.input(file.as_ref(), prompt.as_ref(), targets)?,
            StmtKind::LineInput {
                file,
                prompt,
                target,
            } => self.line_input(file.as_ref(), prompt.as_ref(), target)?,
            StmtKind::Open {
                path,
                mode,
                file,
                len,
            } => {
                let p = to_text(&self.eval(path)?)?;
                let n = crate::convert::to_i64(&self.eval(file)?)? as i32;
                let len = match len {
                    Some(e) => Some(crate::convert::to_i64(&self.eval(e)?)? as usize),
                    None => None,
                };
                crate::files::open(self, &p, *mode, n, len)?;
            }
            StmtKind::Close(files) => {
                if files.is_empty() {
                    self.files.close_all();
                } else {
                    for f in files {
                        let n = crate::convert::to_i64(&self.eval(f)?)? as i32;
                        self.files.close(n);
                    }
                }
            }
            StmtKind::Get(f, rec, target) => {
                let n = crate::convert::to_i64(&self.eval(f)?)? as i32;
                let rec = match rec {
                    Some(r) => Some(crate::convert::to_i64(&self.eval(r)?)?),
                    None => None,
                };
                let cur = self.eval(target)?;
                let v = crate::files::get(self, n, rec, &cur)?;
                self.assign(target, v, false)?;
            }
            StmtKind::Put(f, rec, value) => {
                let n = crate::convert::to_i64(&self.eval(f)?)? as i32;
                let rec = match rec {
                    Some(r) => Some(crate::convert::to_i64(&self.eval(r)?)?),
                    None => None,
                };
                let v = self.eval(value)?;
                crate::files::put(self, n, rec, &v)?;
            }
            StmtKind::Seek(f, pos) => {
                let n = crate::convert::to_i64(&self.eval(f)?)? as i32;
                let p = crate::convert::to_i64(&self.eval(pos)?)?;
                self.files.seek(n, p)?;
            }
            StmtKind::Erase(targets) => {
                for t in targets {
                    self.erase(t)?;
                }
            }
            StmtKind::MidAssign(target, start, len, value) => {
                let cur = to_text(&self.eval(target)?)?;
                let start = crate::convert::to_i64(&self.eval(start)?)?;
                if start < 1 {
                    return first_err(E_ILLEGAL_CALL);
                }
                let new = to_text(&self.eval(value)?)?;
                let mut chars: Vec<char> = cur.chars().collect();
                let mut n = new.chars().count();
                if let Some(l) = len {
                    n = n.min(crate::convert::to_i64(&self.eval(l)?)?.max(0) as usize);
                }
                let at = (start - 1) as usize;
                for (k, c) in new.chars().take(n).enumerate() {
                    if at + k < chars.len() {
                        chars[at + k] = c;
                    }
                }
                let s: String = chars.into_iter().collect();
                self.assign(target, Value::str(s), false)?;
            }
            StmtKind::LSet(target, value) | StmtKind::RSet(target, value) => {
                let cur = to_text(&self.eval(target)?)?;
                let width = cur.chars().count();
                let new: String = to_text(&self.eval(value)?)?.chars().take(width).collect();
                let pad = " ".repeat(width - new.chars().count());
                let s = if matches!(s.kind, StmtKind::LSet(..)) {
                    new + &pad
                } else {
                    pad + &new
                };
                self.assign(target, Value::str(s), false)?;
            }
            StmtKind::Randomize(seed) => {
                let n = match seed {
                    Some(e) => to_f64(&self.eval(e)?)?,
                    None => self.host.timer(),
                };
                self.rng = (n.to_bits() ^ (n.to_bits() >> 32)) as u32 & 0xFFFFFF;
            }
            StmtKind::Delete(target) => {
                let v = self.eval(target)?;
                if let Value::Object(o) = &v {
                    self.delete_instance(o)?;
                }
                if matches!(target, Expr::Name(_)) {
                    self.assign(target, Value::Nothing, true)?;
                }
            }
            StmtKind::OnEvent {
                event,
                source,
                handler,
            } => {
                let src = self.eval(source)?;
                let key = event.key();
                match handler {
                    None => self.events.retain(|h| {
                        !(h.event.eq_ignore_ascii_case(&key) && same_object(&h.source, &src))
                    }),
                    Some(h) => {
                        let (proc, me) = self.handler_proc(h)?;
                        self.events.retain(|x| {
                            !(x.event.eq_ignore_ascii_case(&key)
                                && same_object(&x.source, &src)
                                && Rc::ptr_eq(&x.proc, &proc))
                        });
                        self.host.event_hooked(&src, &key);
                        self.events.push(EventHook {
                            source: src,
                            event: key,
                            proc,
                            me,
                        });
                    }
                }
            }
            StmtKind::FileOp(op, args) => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.eval(a)?);
                }
                crate::files::file_op(self, op, &vals)?;
            }
            StmtKind::Simple(w, args) => {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.eval(a)?);
                }
                match w.as_str() {
                    "BEEP" => self.host.beep(),
                    "RESET" => self.files.close_all(),
                    "SLEEP" => {
                        let secs = vals.first().map(to_f64).transpose()?.unwrap_or(0.0);
                        self.host.sleep(secs);
                    }
                    _ => self.host.yield_now(),
                }
            }
        }
        Ok(Flow::Normal)
    }

    fn set_branch(&mut self, b: usize) {
        let f = self.f();
        if let Some(last) = f.path.last_mut() {
            last.1 = b;
        }
    }

    fn gosub(&mut self, label: &str) -> R<Flow> {
        let body = match &self.fr().proc {
            Some(p) => p.clone(),
            None => return first_err(E_NOT_DEFINED),
        };
        let Some(j) = find_label(&body.def.body, label) else {
            return Err(RunError::new(
                E_NOT_DEFINED,
                format!("label {label} not defined"),
            ));
        };
        self.f().gosub += 1;
        let saved = self.fr().path.clone();
        self.f().path.clear();
        let r = self.exec_block_from(&body.def.body, j + 1, None);
        self.f().path = saved;
        self.f().gosub -= 1;
        match r? {
            Flow::Return | Flow::Normal => Ok(Flow::Normal),
            other => Ok(other),
        }
    }

    fn truth(&self, v: &Value) -> R<bool> {
        match v {
            Value::Null => Ok(false),
            other => to_bool(other),
        }
    }

    fn case_matches(&mut self, v: &Value, items: &[CaseItem]) -> R<bool> {
        let nocase = self.nocase();
        for it in items {
            let hit = match it {
                CaseItem::Value(e) => {
                    let x = self.eval(e)?;
                    ops::compare(v, &x, nocase)? == std::cmp::Ordering::Equal
                }
                CaseItem::Range(a, b) => {
                    let lo = self.eval(a)?;
                    let hi = self.eval(b)?;
                    ops::compare(v, &lo, nocase)? != std::cmp::Ordering::Less
                        && ops::compare(v, &hi, nocase)? != std::cmp::Ordering::Greater
                }
                CaseItem::Is(op, e) => {
                    let x = self.eval(e)?;
                    let r = ops::binary(*op, v, &x, nocase)?;
                    self.truth(&r)?
                }
            };
            if hit {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn for_loop(
        &mut self,
        v: &Expr,
        from: &Expr,
        to: &Expr,
        step: Option<&Expr>,
        body: &[Stmt],
        resume: Option<ResumeIn>,
    ) -> R<Flow> {
        let end = self.eval(to)?;
        let step = match step {
            Some(s) => self.eval(s)?,
            None => Value::Int(1),
        };
        let st = to_f64(&step)?;
        let mut resume = resume;
        if resume.is_none() {
            let start = self.eval(from)?;
            self.assign(v, start, false)?;
        }
        loop {
            if resume.is_none() {
                let cur = to_f64(&self.eval(v)?)?;
                let e = to_f64(&end)?;
                if (st >= 0.0 && cur > e) || (st < 0.0 && cur < e) {
                    break;
                }
            }
            let flow = match resume.take() {
                Some(ri) => self.exec_block_at(body, ri.rest, ri.next)?,
                None => self.exec_block(body)?,
            };
            match flow {
                Flow::Normal => {}
                Flow::Exit(ExitKind::For) => return Ok(Flow::Normal),
                other => return Ok(other),
            }
            let cur = self.eval(v)?;
            let next = ops::binary(BinOp::Add, &cur, &step, false)?;
            self.assign(v, next, false)?;
        }
        Ok(Flow::Normal)
    }

    fn forall(
        &mut self,
        v: &Name,
        coll: &Expr,
        body: &[Stmt],
        resume: Option<ResumeIn>,
    ) -> R<Flow> {
        if resume.is_some() {
            // The position in the collection is not kept: go on after it.
            return Ok(Flow::Normal);
        }
        let c = self.eval(coll)?;
        // ForAll's variable is an alias for each element in turn.
        let cells: Vec<VarRef> = match &c {
            Value::Array(a) => {
                let n = a.borrow().data.len();
                (0..n).map(|k| element_cell(a, k)).collect()
            }
            Value::List(l) => {
                let n = l.borrow().items.len();
                (0..n).map(|k| list_cell(l, k)).collect()
            }
            Value::Product(p) => {
                let items = self.host.items(p)?;
                items.into_iter().map(|x| var(Ty::Variant, x)).collect()
            }
            _ => return first_err(E_TYPE_MISMATCH),
        };
        let tags: Vec<String> = match &c {
            Value::List(l) => l.borrow().items.iter().map(|(t, _)| t.clone()).collect(),
            _ => Vec::new(),
        };
        let key = v.key();
        let saved = self.fr().locals.get(&key).cloned();
        let mut out = Flow::Normal;
        for (k, cell) in cells.iter().enumerate() {
            self.f().locals.insert(key.clone(), cell.clone());
            if let Some(t) = tags.get(k) {
                self.f().locals.insert(
                    format!("\u{1}LISTTAG:{key}"),
                    var(Ty::Variant, Value::str(t.as_str())),
                );
            }
            let flow = self.exec_block(body);
            // Write the alias back into the collection.
            match &c {
                Value::Array(a) => {
                    let val = cell.borrow().value.clone();
                    a.borrow_mut().data[k] = val;
                }
                Value::List(l) => {
                    let val = cell.borrow().value.clone();
                    if let Some(item) = l.borrow_mut().items.get_mut(k) {
                        item.1 = val;
                    }
                }
                _ => {}
            }
            match flow? {
                Flow::Normal => {}
                Flow::Exit(ExitKind::ForAll) => break,
                other => {
                    out = other;
                    break;
                }
            }
        }
        match saved {
            Some(s) => {
                self.f().locals.insert(key, s);
            }
            None => {
                self.f().locals.remove(&key);
            }
        }
        Ok(out)
    }

    fn do_loop(
        &mut self,
        pre: Option<&(bool, Expr)>,
        post: Option<&(bool, Expr)>,
        body: &[Stmt],
        resume: Option<ResumeIn>,
    ) -> R<Flow> {
        let mut resume = resume;
        loop {
            if resume.is_none() {
                if let Some((until, c)) = pre {
                    let v = self.eval(c)?;
                    if self.truth(&v)? == *until {
                        break;
                    }
                }
            }
            let flow = match resume.take() {
                Some(ri) => self.exec_block_at(body, ri.rest, ri.next)?,
                None => self.exec_block(body)?,
            };
            match flow {
                Flow::Normal => {}
                Flow::Exit(ExitKind::Do) => return Ok(Flow::Normal),
                other => return Ok(other),
            }
            if let Some((until, c)) = post {
                let v = self.eval(c)?;
                if self.truth(&v)? == *until {
                    break;
                }
            }
        }
        Ok(Flow::Normal)
    }

    // ------------------------------------------------------------------
    // Declarations

    fn declare(&mut self, d: &VarDecl, kind: DimKind) -> R<()> {
        let module = self.fr().module;
        let ty = match &d.ty {
            Some(t) => self.resolve_ty_full(t, module)?,
            None => self.suffix_type(&d.name, module),
        };
        let key = d.name.key();
        if kind == DimKind::Static {
            let proc_id = self
                .fr()
                .proc
                .as_ref()
                .map_or(0, |p| Rc::as_ptr(p) as usize);
            if let Some(cell) = self.statics.get(&(proc_id, key.clone())).cloned() {
                self.f().locals.insert(key, cell);
                return Ok(());
            }
            let cell = self.new_var(d, ty)?;
            self.statics.insert((proc_id, key.clone()), cell.clone());
            self.f().locals.insert(key, cell);
            return Ok(());
        }
        // Static procedures keep all their variables.
        if let Some(p) = self.fr().proc.clone() {
            if p.def.is_static {
                let proc_id = Rc::as_ptr(&p) as usize;
                if let Some(cell) = self.statics.get(&(proc_id, key.clone())).cloned() {
                    self.f().locals.insert(key, cell);
                    return Ok(());
                }
                let cell = self.new_var(d, ty)?;
                self.statics.insert((proc_id, key.clone()), cell.clone());
                self.f().locals.insert(key, cell);
                return Ok(());
            }
        }
        let cell = self.new_var(d, ty)?;
        self.f().locals.insert(key, cell);
        Ok(())
    }

    fn new_var(&mut self, d: &VarDecl, ty: Ty) -> R<VarRef> {
        if d.list {
            return Ok(var(
                ty.clone(),
                Value::List(Rc::new(RefCell::new(List {
                    elem: ty,
                    items: Vec::new(),
                    nocase: self.nocase(),
                }))),
            ));
        }
        if let Some(bounds) = &d.array {
            let base = self.option_base();
            let mut dims = Vec::new();
            for (lo, hi) in bounds {
                let lo = match lo {
                    Some(e) => crate::convert::to_i64(&self.eval(e)?)? as i32,
                    None => base,
                };
                let hi = crate::convert::to_i64(&self.eval(hi)?)? as i32;
                if hi < lo {
                    return first_err(E_SUBSCRIPT);
                }
                dims.push((lo, hi));
            }
            let init = self.initial_value(&ty)?;
            let mut arr = Array::new(ty.clone(), dims, || copy_value(&init));
            arr.dynamic = bounds.is_empty();
            return Ok(var(ty, Value::Array(Rc::new(RefCell::new(arr)))));
        }
        let value = match &d.new {
            Some(args) => {
                let class = match &d.ty {
                    Some(TyRef::Named(n)) => n.clone(),
                    _ => return first_err(E_TYPE_MISMATCH),
                };
                self.new_object(&class, args)?
            }
            None => self.initial_value(&ty)?,
        };
        Ok(var(ty, value))
    }

    fn redim(
        &mut self,
        target: &Expr,
        bounds: &[(Option<Expr>, Expr)],
        ty: Option<&TyRef>,
        preserve: bool,
    ) -> R<()> {
        let base = self.option_base();
        let mut dims = Vec::new();
        for (lo, hi) in bounds {
            let lo = match lo {
                Some(e) => crate::convert::to_i64(&self.eval(e)?)? as i32,
                None => base,
            };
            let hi = crate::convert::to_i64(&self.eval(hi)?)? as i32;
            if hi < lo {
                return first_err(E_SUBSCRIPT);
            }
            dims.push((lo, hi));
        }
        let Expr::Name(n) = target else {
            return first_err(E_TYPE_MISMATCH);
        };
        let module = self.fr().module;
        let cell = match self.lookup_var(n) {
            Some(c) => c,
            None => {
                let ty = match ty {
                    Some(t) => self.resolve_ty_full(t, module)?,
                    None => self.suffix_type(n, module),
                };
                let c = var(ty, Value::Empty);
                self.f().locals.insert(n.key(), c.clone());
                c
            }
        };
        let elem_ty = {
            let c = cell.borrow();
            match &c.value {
                Value::Array(a) => {
                    if !a.borrow().dynamic {
                        return first_err(170);
                    }
                    a.borrow().elem.clone()
                }
                _ => match ty {
                    Some(t) => self.resolve_ty(t, module)?,
                    None => c.ty.clone(),
                },
            }
        };
        let init = self.initial_value(&elem_ty)?;
        let mut arr = Array::new(elem_ty, dims, || copy_value(&init));
        arr.dynamic = true;
        if preserve {
            if let Value::Array(old) = &cell.borrow().value {
                let old = old.borrow();
                // Keep elements whose subscripts exist in both.
                let n = old.data.len();
                for k in 0..n {
                    let subs = subscripts(&old.dims, k);
                    if let Some(j) = arr.index(&subs) {
                        arr.data[j] = old.data[k].clone();
                    }
                }
            }
        }
        cell.borrow_mut().value = Value::Array(Rc::new(RefCell::new(arr)));
        Ok(())
    }

    fn erase(&mut self, t: &Expr) -> R<()> {
        // Erase a list element: Erase l("tag").
        if let Expr::Call(f, args) = t {
            let l = self.eval(f)?;
            if let Value::List(l) = l {
                let tag = to_text(&self.eval_arg(&args[0])?)?;
                let mut l = l.borrow_mut();
                let k = l
                    .position(&tag)
                    .ok_or_else(|| RunError::code(E_LIST_ITEM))?;
                l.items.remove(k);
                return Ok(());
            }
            return first_err(E_TYPE_MISMATCH);
        }
        let v = self.eval(t)?;
        match v {
            Value::Array(a) => {
                let mut a = a.borrow_mut();
                if a.dynamic {
                    a.dims.clear();
                    a.data.clear();
                } else {
                    let init = self.initial_value(&a.elem)?;
                    for x in a.data.iter_mut() {
                        *x = copy_value(&init);
                    }
                }
                Ok(())
            }
            Value::List(l) => {
                l.borrow_mut().items.clear();
                Ok(())
            }
            _ => first_err(E_TYPE_MISMATCH),
        }
    }

    // ------------------------------------------------------------------
    // Names

    /// The cell of a variable visible here: a local, a member of the
    /// current object, or a global.
    pub(crate) fn lookup_var(&self, n: &Name) -> Option<VarRef> {
        let key = n.key();
        let f = self.frames.last()?;
        if let Some(v) = f.locals.get(&key) {
            return Some(v.clone());
        }
        if let Some(me) = &f.me {
            if let Some(v) = me.borrow().fields.get(&key) {
                return Some(v.clone());
            }
        }
        self.global_(&key)
    }

    fn implicit(&mut self, n: &Name) -> R<VarRef> {
        let module = self.fr().module;
        if self.options.get(module).is_some_and(|o| o.declare) {
            return Err(RunError::new(
                E_NOT_DEFINED,
                format!("Variable not declared: {}", n.text),
            ));
        }
        let ty = self.suffix_type(n, module);
        let init = self.initial_value(&ty)?;
        let c = var(ty, init);
        self.f().locals.insert(n.key(), c.clone());
        Ok(c)
    }

    pub(crate) fn eval(&mut self, e: &Expr) -> R<Value> {
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Paren(e) => self.eval(e),
            Expr::Nothing => Ok(Value::Nothing),
            Expr::Me => match &self.fr().me {
                Some(m) => Ok(Value::Object(m.clone())),
                None => first_err(E_OBJECT_NOT_SET),
            },
            Expr::Bracket(s) => self.host.bracket(s),
            Expr::Unary(UnOp::Neg, e) => {
                let v = self.eval(e)?;
                ops::neg(&v)
            }
            Expr::Unary(UnOp::Not, e) => {
                let v = self.eval(e)?;
                ops::not(&v)
            }
            Expr::Binary(op, a, b) => {
                let x = self.eval(a)?;
                let y = self.eval(b)?;
                match op {
                    BinOp::Is => Ok(Value::Bool(same_object(&x, &y))),
                    BinOp::IsA => {
                        let class = to_text(&y)?;
                        Ok(Value::Bool(match &x {
                            Value::Object(o) => o.borrow().class.is_a(&class),
                            Value::Product(p) => p.0.class_name().eq_ignore_ascii_case(&class),
                            _ => false,
                        }))
                    }
                    _ => {
                        let (av, bv) = (self.is_variant(a), self.is_variant(b));
                        if let Some(r) = ops::variant_number_vs_text(*op, &x, &y, av, bv) {
                            return Ok(r);
                        }
                        ops::binary_promoting(*op, &x, &y, self.nocase(), av || bv)
                    }
                }
            }
            Expr::New(class, args) => self.new_object(class, args),
            Expr::Name(n) => self.eval_name(n),
            Expr::Dot(obj, m) => {
                let o = self.eval(obj)?;
                self.member(&o, m, &[], false)
            }
            Expr::WithDot(m) => {
                let o = self.with_object()?;
                self.member(&o, m, &[], false)
            }
            Expr::Call(f, args) => self.eval_call(f, args, false),
        }
    }

    /// Whether an expression's type is Variant (for overflow promotion).
    fn is_variant(&self, e: &Expr) -> bool {
        match e {
            Expr::Lit(_) | Expr::Bracket(_) | Expr::New(..) | Expr::Me | Expr::Nothing => false,
            Expr::Paren(e) | Expr::Unary(_, e) => self.is_variant(e),
            Expr::Binary(_, a, b) => self.is_variant(a) || self.is_variant(b),
            Expr::Name(n) => match self.lookup_var(n) {
                Some(c) => c.borrow().ty == Ty::Variant,
                None => {
                    let key = n.key();
                    match self.proc_(&key).or_else(|| self.getter_(&key)) {
                        Some(p) => {
                            p.def.ret.is_none() && n.suffix.is_none() && p.def.name.suffix.is_none()
                        }
                        None => n.suffix.is_none() && !crate::builtins::is_builtin(&key),
                    }
                }
            },
            Expr::Call(f, _) => match &**f {
                Expr::Name(n) => match self.lookup_var(n) {
                    Some(c) => match &c.borrow().value {
                        Value::Array(a) => a.borrow().elem == Ty::Variant,
                        Value::List(l) => l.borrow().elem == Ty::Variant,
                        _ => true,
                    },
                    None => {
                        let key = n.key();
                        match self.proc_(&key) {
                            Some(p) => p.def.ret.is_none() && p.def.name.suffix.is_none(),
                            None => key == "CVAR",
                        }
                    }
                },
                _ => true,
            },
            Expr::Dot(..) | Expr::WithDot(_) => true,
        }
    }

    /// The object of the innermost With; outside With, the product's
    /// default object.
    fn with_object(&mut self) -> R<Value> {
        if let Some(v) = self.fr().with.last() {
            return Ok(v.clone());
        }
        match self.host.global(".", &[])? {
            Some(v) => Ok(v),
            None => first_err(E_OBJECT_NOT_SET),
        }
    }

    fn eval_name(&mut self, n: &Name) -> R<Value> {
        if let Some(v) = self.lookup_var(n) {
            let v = v.borrow();
            return Ok(match &v.value {
                Value::Object(o) if o.borrow().deleted => Value::Nothing,
                other => other.clone(),
            });
        }
        let key = n.key();
        // A method of the current object, called without arguments.
        if let Some(me) = self.fr().me.clone() {
            let class = me.borrow().class.clone();
            if let Some(p) = class.getter(&key) {
                return self.invoke(&p, Some(me), Vec::new());
            }
            if let Some(p) = class.method(&key) {
                return self.invoke(&p, Some(me), Vec::new());
            }
        }
        if let Some(p) = self.getter_(&key) {
            return self.invoke(&p, None, Vec::new());
        }
        if let Some(p) = self.proc_(&key) {
            return self.invoke(&p, None, Vec::new());
        }
        if let Some(v) = crate::builtins::call(self, &key, n.suffix, Vec::new(), false)? {
            return Ok(v);
        }
        if let Some(v) = crate::builtins::constant(&key) {
            return Ok(v);
        }
        if let Some(v) = self.host.global(&n.text, &[])? {
            return Ok(v);
        }
        let c = self.implicit(n)?;
        let v = c.borrow().value.clone();
        Ok(v)
    }

    /// The value of an argument expression.
    fn eval_arg(&mut self, a: &Arg) -> R<Value> {
        match a {
            Arg::Missing => Ok(Value::Empty),
            Arg::Expr(e) => self.eval(e),
        }
    }

    fn eval_args(&mut self, args: &[Arg]) -> R<Vec<Value>> {
        args.iter().map(|a| self.eval_arg(a)).collect()
    }

    /// `f(args)`: an index into an array or list, or a call.
    fn eval_call(&mut self, f: &Expr, args: &[Arg], statement: bool) -> R<Value> {
        match f {
            Expr::Name(n) => {
                if let Some(cell) = self.lookup_var(n) {
                    let v = cell.borrow().value.clone();
                    match v {
                        Value::Array(_) | Value::List(_) => {
                            let idx = self.eval_args(args)?;
                            return index(&v, &idx);
                        }
                        Value::Product(p) => {
                            // A product collection's default item: coll(1).
                            let idx = self.eval_args(args)?;
                            return self.host.get(&p, "", &idx);
                        }
                        _ => {}
                    }
                }
                let key = n.key();
                if key == "LISTTAG" {
                    if let [Arg::Expr(Expr::Name(x))] = args {
                        return self.list_tag(&x.text);
                    }
                }
                if key == "ISELEMENT" {
                    // IsElement(list(tag)).
                    if let [Arg::Expr(Expr::Call(l, tag))] = args {
                        let l = self.eval(l)?;
                        let tag = to_text(&self.eval_arg(tag.first().unwrap_or(&Arg::Missing))?)?;
                        return match l {
                            Value::List(l) => Ok(Value::Bool(l.borrow().position(&tag).is_some())),
                            _ => first_err(192),
                        };
                    }
                }
                if let Some(me) = self.fr().me.clone() {
                    let class = me.borrow().class.clone();
                    if let Some(p) = class.method(&key).or_else(|| class.getter(&key)) {
                        let cells = self.arg_cells(&p.def.params, args)?;
                        let r =
                            self.invoke(&p, Some(me), cells.iter().map(|c| c.0.clone()).collect());
                        self.write_back(cells)?;
                        return r;
                    }
                }
                if let Some(p) = self.proc_(&key).or_else(|| self.getter_(&key)) {
                    let cells = self.arg_cells(&p.def.params, args)?;
                    let r = self.invoke(&p, None, cells.iter().map(|c| c.0.clone()).collect());
                    self.write_back(cells)?;
                    return r;
                }
                // A function of a Windows library (`Declare ... Lib`): the
                // host does what it can of it. Records go by reference, so
                // the host fills them in (OPENFILENAME).
                if let Some(e) = self.externs.get(&key).cloned() {
                    let cells = self.arg_cells(&e.params, args)?;
                    let vals: Vec<Value> =
                        cells.iter().map(|c| c.0.borrow().value.clone()).collect();
                    let entry = e.alias.clone().unwrap_or_else(|| e.name.text.clone());
                    let mut out = vals.clone();
                    let r = self.host.external(&e.lib, &entry, &mut out)?;
                    for ((cell, _), v) in cells.iter().zip(out) {
                        if !matches!(v, Value::Record(_)) {
                            cell.borrow_mut().value = v;
                        }
                    }
                    self.write_back(cells)?;
                    return Ok(r);
                }
                let vals = self.eval_args(args)?;
                if let Some(v) =
                    crate::builtins::call(self, &key, n.suffix, vals.clone(), statement)?
                {
                    return Ok(v);
                }
                if let Some(v) = self.host.global(&n.text, &vals)? {
                    return Ok(v);
                }
                Err(RunError::new(
                    E_NOT_DEFINED,
                    format!("{}: {}", n.text, message(E_NOT_DEFINED)),
                ))
            }
            Expr::Dot(obj, m) => {
                let o = self.eval(obj)?;
                self.member_call(&o, m, args, statement)
            }
            Expr::WithDot(m) => {
                let o = self.with_object()?;
                self.member_call(&o, m, args, statement)
            }
            other => {
                let v = self.eval(other)?;
                let idx = self.eval_args(args)?;
                index(&v, &idx)
            }
        }
    }

    fn member_call(&mut self, o: &Value, m: &Name, args: &[Arg], statement: bool) -> R<Value> {
        if let Value::Object(inst) = o {
            let class = inst.borrow().class.clone();
            let key = m.key();
            if let Some(p) = class.method(&key).or_else(|| class.getter(&key)) {
                let cells = self.arg_cells(&p.def.params, args)?;
                let r = self.invoke(
                    &p,
                    Some(inst.clone()),
                    cells.iter().map(|c| c.0.clone()).collect(),
                );
                self.write_back(cells)?;
                return r;
            }
        }
        let vals = self.eval_args(args)?;
        self.member(o, m, &vals, statement)
    }

    /// `obj.m` or `obj.m(args)` read: a field, a property, a method.
    fn member(&mut self, o: &Value, m: &Name, args: &[Value], statement: bool) -> R<Value> {
        let key = m.key();
        match o {
            Value::Object(inst) => {
                if inst.borrow().deleted {
                    return first_err(E_OBJECT_NOT_SET);
                }
                let field = inst.borrow().fields.get(&key).cloned();
                if let Some(f) = field {
                    let v = f.borrow().value.clone();
                    return if args.is_empty() {
                        Ok(v)
                    } else {
                        index(&v, args)
                    };
                }
                let class = inst.borrow().class.clone();
                if let Some(p) = class.getter(&key).or_else(|| class.method(&key)) {
                    let cells = args.iter().cloned().map(|v| var(Ty::Variant, v)).collect();
                    return self.invoke(&p, Some(inst.clone()), cells);
                }
                Err(RunError::new(
                    E_NO_MEMBER,
                    format!("Instance member {} does not exist", m.text),
                ))
            }
            Value::Product(p) => {
                let r = if statement {
                    self.host.call(p, &m.text, args)
                } else {
                    self.host.get(p, &m.text, args)
                }?;
                self.pump()?;
                Ok(r)
            }
            Value::Record(r) => {
                let v = r
                    .borrow()
                    .fields
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| {
                        RunError::new(
                            E_NO_MEMBER,
                            format!("Instance member {} does not exist", m.text),
                        )
                    })?;
                if args.is_empty() {
                    Ok(v)
                } else {
                    index(&v, args)
                }
            }
            Value::Nothing => first_err(E_OBJECT_NOT_SET),
            _ => first_err(E_NOT_OBJECT),
        }
    }

    /// Cells for a call's arguments: the caller's own cell for a variable
    /// passed by reference, a copy otherwise. The second item is the
    /// expression to write a copy back to after the call.
    fn arg_cells(&mut self, params: &[Param], args: &[Arg]) -> R<Vec<(VarRef, Option<Expr>)>> {
        let mut out = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let byref = params.get(k).is_some_and(|p| !p.byval);
            match a {
                Arg::Missing => out.push((var(Ty::Variant, Value::Empty), None)),
                Arg::Expr(Expr::Name(n)) if byref => {
                    let cell = match self.lookup_var(n) {
                        Some(c) => c,
                        None if self.is_callable(n) => {
                            let v = self.eval_name(n)?;
                            out.push((var(Ty::Variant, v), None));
                            continue;
                        }
                        None => self.implicit(n)?,
                    };
                    out.push((cell, None));
                }
                Arg::Expr(e @ (Expr::Call(..) | Expr::Dot(..) | Expr::WithDot(_)))
                    if byref && self.is_place(e) =>
                {
                    let v = self.eval(e)?;
                    out.push((var(Ty::Variant, v), Some(e.clone())));
                }
                Arg::Expr(e) => {
                    let v = self.eval(e)?;
                    out.push((var(Ty::Variant, v), None));
                }
            }
        }
        Ok(out)
    }

    fn is_callable(&self, n: &Name) -> bool {
        let key = n.key();
        self.proc_(&key).is_some()
            || self.getter_(&key).is_some()
            || crate::builtins::is_builtin(&key)
    }

    /// Whether an argument expression names a place that a call can write
    /// back to: an array or list element, or a member of a script object.
    fn is_place(&self, e: &Expr) -> bool {
        match e {
            Expr::Call(f, _) => match &**f {
                Expr::Name(n) => self
                    .lookup_var(n)
                    .is_some_and(|c| matches!(c.borrow().value, Value::Array(_) | Value::List(_))),
                _ => false,
            },
            Expr::Dot(..) | Expr::WithDot(_) => true,
            _ => false,
        }
    }

    fn write_back(&mut self, cells: Vec<(VarRef, Option<Expr>)>) -> R<()> {
        for (cell, target) in cells {
            if let Some(t) = target {
                let v = cell.borrow().value.clone();
                // A member that cannot be written (a read-only property) is
                // left as it was.
                let _ = self.assign(&t, v, false);
            }
        }
        Ok(())
    }

    /// The statement `f args` / `Call f(args)`.
    fn call_statement(&mut self, f: &Expr, args: &[Arg]) -> R<()> {
        match f {
            Expr::Name(_) | Expr::Dot(..) | Expr::WithDot(_) => {
                self.eval_call(f, args, true)?;
            }
            Expr::Call(g, a) if args.is_empty() => {
                self.eval_call(g, a, true)?;
            }
            Expr::Bracket(_) => {
                self.eval(f)?;
            }
            _ => return first_err(E_ILLEGAL_CALL),
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Assignment

    pub(crate) fn assign(&mut self, target: &Expr, v: Value, set: bool) -> R<()> {
        match target {
            Expr::Name(n) => {
                let key = n.key();
                if let Some(cell) = self.lookup_var(n) {
                    return store(&cell, v, set);
                }
                if let Some(me) = self.fr().me.clone() {
                    let class = me.borrow().class.clone();
                    if let Some(p) = class.setter(&key) {
                        self.invoke(&p, Some(me), vec![var(Ty::Variant, v)])?;
                        return Ok(());
                    }
                }
                if let Some(p) = self.setter_(&key) {
                    self.invoke(&p, None, vec![var(Ty::Variant, v)])?;
                    return Ok(());
                }
                if key == "ERR" {
                    let code = crate::convert::to_i64(&v)? as i32;
                    self.err.code = code;
                    self.err.message = if code == 0 {
                        String::new()
                    } else {
                        message(code).to_string()
                    };
                    return Ok(());
                }
                if self.host.set_global(&n.text, &v)? {
                    return Ok(());
                }
                let cell = self.implicit(n)?;
                store(&cell, v, set)
            }
            Expr::Call(f, args) => {
                let idx = self.eval_args(args)?;
                match &**f {
                    Expr::Name(n) => {
                        let cell = match self.lookup_var(n) {
                            Some(c) => c,
                            None => self.implicit(n)?,
                        };
                        let cur = cell.borrow().value.clone();
                        match cur {
                            Value::Array(a) => set_element(&a, &idx, v, set),
                            Value::List(l) => set_list(&l, &idx, v, set),
                            Value::Empty
                                if idx.len() == 1 && !matches!(cell.borrow().ty, Ty::Variant) =>
                            {
                                first_err(E_TYPE_MISMATCH)
                            }
                            Value::Product(p) => self.host.set(&p, "", &idx, v),
                            _ => first_err(E_TYPE_MISMATCH),
                        }
                    }
                    Expr::Dot(obj, m) => {
                        let o = self.eval(obj)?;
                        self.set_member(&o, m, &idx, v, set)
                    }
                    Expr::WithDot(m) => {
                        let o = self.with_object()?;
                        self.set_member(&o, m, &idx, v, set)
                    }
                    _ => first_err(E_ILLEGAL_CALL),
                }
            }
            Expr::Dot(obj, m) => {
                let o = self.eval(obj)?;
                self.set_member(&o, m, &[], v, set)
            }
            Expr::WithDot(m) => {
                let o = self.with_object()?;
                self.set_member(&o, m, &[], v, set)
            }
            Expr::Bracket(s) => {
                let o = self.host.bracket(s)?;
                match o {
                    Value::Product(p) => self.host.set(&p, "", &[], v),
                    _ => first_err(E_ILLEGAL_CALL),
                }
            }
            _ => first_err(E_ILLEGAL_CALL),
        }
    }

    fn set_member(&mut self, o: &Value, m: &Name, idx: &[Value], v: Value, set: bool) -> R<()> {
        let key = m.key();
        match o {
            Value::Object(inst) => {
                let field = inst.borrow().fields.get(&key).cloned();
                if let Some(f) = field {
                    if idx.is_empty() {
                        return store(&f, v, set);
                    }
                    let cur = f.borrow().value.clone();
                    return match cur {
                        Value::Array(a) => set_element(&a, idx, v, set),
                        Value::List(l) => set_list(&l, idx, v, set),
                        _ => first_err(E_TYPE_MISMATCH),
                    };
                }
                let class = inst.borrow().class.clone();
                if let Some(p) = class.setter(&key) {
                    let mut cells: Vec<VarRef> =
                        idx.iter().cloned().map(|x| var(Ty::Variant, x)).collect();
                    cells.push(var(Ty::Variant, v));
                    self.invoke(&p, Some(inst.clone()), cells)?;
                    return Ok(());
                }
                Err(RunError::new(
                    E_NO_MEMBER,
                    format!("Instance member {} does not exist", m.text),
                ))
            }
            Value::Product(p) => {
                if std::mem::take(&mut self.rhs_variant) {
                    self.host.set_from_variant(p, &m.text, idx, v)?;
                } else {
                    self.host.set(p, &m.text, idx, v)?;
                }
                self.pump()
            }
            Value::Record(r) => {
                let mut r = r.borrow_mut();
                let slot = r
                    .fields
                    .iter_mut()
                    .find(|(k, _)| *k == key)
                    .ok_or_else(|| {
                        RunError::new(
                            E_NO_MEMBER,
                            format!("Instance member {} does not exist", m.text),
                        )
                    })?;
                if idx.is_empty() {
                    let v = match &slot.1 {
                        Value::Int(_) => Value::Int(crate::convert::to_int(&v)?),
                        Value::Long(_) => Value::Long(crate::convert::to_long(&v)?),
                        Value::Single(_) => coerce(v, &Ty::Single)?,
                        Value::Double(_) => coerce(v, &Ty::Double)?,
                        Value::Currency(_) => coerce(v, &Ty::Currency)?,
                        Value::Str(s) if s.contains('\0') || s.is_empty() => {
                            coerce(v, &Ty::Str(None))?
                        }
                        Value::Str(_) => coerce(v, &Ty::Str(None))?,
                        _ => copy_value(&v),
                    };
                    slot.1 = v;
                    Ok(())
                } else {
                    match &slot.1 {
                        Value::Array(a) => set_element(a, idx, v, set),
                        _ => first_err(E_TYPE_MISMATCH),
                    }
                }
            }
            Value::Nothing => first_err(E_OBJECT_NOT_SET),
            _ => first_err(E_NOT_OBJECT),
        }
    }

    // ------------------------------------------------------------------
    // Objects

    fn new_object(&mut self, class: &str, args: &[Arg]) -> R<Value> {
        let Some(info) = self.classes.get(&class.to_ascii_uppercase()).cloned() else {
            let vals = self.eval_args(args)?;
            return match self.host.new_object(class, &vals)? {
                Some(v) => Ok(v),
                None => Err(RunError::new(
                    E_NOT_DEFINED,
                    format!("class {class} not defined"),
                )),
            };
        };
        let inst = Rc::new(RefCell::new(Instance {
            class: info.clone(),
            fields: HashMap::new(),
            deleted: false,
        }));
        self.class_heap.track(&inst);
        // Members, base class first.
        let mut chain = Vec::new();
        let mut c = Some(info.clone());
        while let Some(k) = c {
            c = k.base.clone();
            chain.push(k);
        }
        chain.reverse();
        for k in &chain {
            self.frames
                .push(self.frame(None, Some(inst.clone()), k.module));
            let mut r = Ok(());
            for d in &k.members {
                let module = k.module;
                let ty = match &d.ty {
                    Some(t) => self.resolve_ty_full(t, module),
                    None => Ok(self.suffix_type(&d.name, module)),
                };
                r = ty.and_then(|ty| self.new_var(d, ty)).map(|cell| {
                    inst.borrow_mut().fields.insert(d.name.key(), cell);
                });
                if r.is_err() {
                    break;
                }
            }
            self.frames.pop();
            r?;
        }
        // Constructors, base class first, each with the same arguments.
        let vals = self.eval_args(args)?;
        for k in &chain {
            if let Some(p) = k.methods.get("NEW").cloned() {
                let n = p.def.params.len().min(vals.len());
                let cells = vals[..n]
                    .iter()
                    .cloned()
                    .map(|v| var(Ty::Variant, v))
                    .collect();
                self.invoke(&p, Some(inst.clone()), cells)?;
            }
        }
        Ok(Value::Object(inst))
    }

    fn delete_instance(&mut self, o: &Rc<RefCell<Instance>>) -> R<()> {
        if o.borrow().deleted {
            return Ok(());
        }
        let mut c = Some(o.borrow().class.clone());
        while let Some(k) = c {
            if let Some(p) = k.methods.get("DELETE").cloned() {
                self.invoke(&p, Some(o.clone()), Vec::new())?;
            }
            c = k.base.clone();
        }
        o.borrow_mut().deleted = true;
        self.events
            .retain(|h| !h.me.as_ref().is_some_and(|m| Rc::ptr_eq(m, o)));
        Ok(())
    }

    /// The procedure an `On Event ... Call` names, and the object it runs
    /// on when it is a method.
    fn handler_proc(&mut self, h: &Expr) -> R<(Rc<Proc>, Option<ObjRef>)> {
        match h {
            Expr::Name(n) => {
                let key = n.key();
                if let Some(me) = self.fr().me.clone() {
                    let class = me.borrow().class.clone();
                    if let Some(p) = class.method(&key) {
                        return Ok((p, Some(me)));
                    }
                }
                match self.proc_(&key) {
                    Some(p) => Ok((p, None)),
                    None => Err(RunError::new(
                        E_NOT_DEFINED,
                        format!("{}: {}", n.text, message(E_NOT_DEFINED)),
                    )),
                }
            }
            Expr::Dot(obj, m) => {
                let o = self.eval(obj)?;
                if let Value::Object(inst) = o {
                    let class = inst.borrow().class.clone();
                    if let Some(p) = class.method(&m.key()) {
                        return Ok((p, Some(inst)));
                    }
                }
                first_err(E_NOT_DEFINED)
            }
            _ => first_err(E_ILLEGAL_CALL),
        }
    }

    // ------------------------------------------------------------------
    // Error functions

    pub(crate) fn err_code(&self) -> i32 {
        self.err.code
    }
    pub(crate) fn err_message(&self) -> String {
        self.err.message.clone()
    }
    /// Erl: the line of the error, counted from the top of the module
    /// (as 1-2-3 9.8 counts, over the script's whole text).
    pub(crate) fn err_line(&self) -> u32 {
        self.err.line
    }

    /// LISTTAG(x) inside ForAll x In list: the tag of the element x
    /// stands for.
    pub(crate) fn list_tag(&mut self, name: &str) -> R<Value> {
        let key = format!("\u{1}LISTTAG:{}", name.to_ascii_uppercase());
        match self.fr().locals.get(&key) {
            Some(t) => Ok(t.borrow().value.clone()),
            None => first_err(169),
        }
    }
}

/// Store `v` into a variable cell, converting it to the variable's type.
fn store(cell: &VarRef, v: Value, set: bool) -> R<()> {
    let mut c = cell.borrow_mut();
    if c.constant {
        return first_err(E_ILLEGAL_CALL);
    }
    let v = match (&c.ty, v) {
        (Ty::Object(_), v @ (Value::Object(_) | Value::Product(_) | Value::Nothing)) => v,
        (Ty::Object(_), _) => return first_err(E_TYPE_MISMATCH),
        (Ty::Variant, v) => {
            if !set && v.is_object() && !matches!(v, Value::Nothing) {
                // `v = obj` into a Variant is allowed (it holds a reference).
            }
            copy_value(&v)
        }
        (_, Value::Array(a)) => {
            // An array assigned to an array variable must be dynamic.
            if let Value::Array(cur) = &c.value {
                if !cur.borrow().dynamic {
                    return first_err(E_TYPE_MISMATCH);
                }
            }
            Value::Array(Rc::new(RefCell::new(a.borrow().clone())))
        }
        (Ty::Record(_), v @ Value::Record(_)) => copy_value(&v),
        (ty, v) => {
            if let Value::Array(_) | Value::List(_) = &c.value {
                return first_err(E_TYPE_MISMATCH);
            }
            coerce(v, ty)?
        }
    };
    c.value = v;
    Ok(())
}

/// A copy of a value for assignment: arrays, lists and records are copied
/// (they are values); objects stay shared.
pub(crate) fn copy_value(v: &Value) -> Value {
    match v {
        Value::Array(a) => {
            let a = a.borrow();
            let mut c = a.clone();
            c.data = a.data.iter().map(copy_value).collect();
            Value::Array(Rc::new(RefCell::new(c)))
        }
        Value::List(l) => {
            let l = l.borrow();
            let mut c = l.clone();
            c.items = l
                .items
                .iter()
                .map(|(k, v)| (k.clone(), copy_value(v)))
                .collect();
            Value::List(Rc::new(RefCell::new(c)))
        }
        Value::Record(r) => {
            let r = r.borrow();
            Value::Record(Rc::new(RefCell::new(Record {
                type_name: r.type_name.clone(),
                fields: r
                    .fields
                    .iter()
                    .map(|(k, v)| (k.clone(), copy_value(v)))
                    .collect(),
            })))
        }
        other => other.clone(),
    }
}

fn subscripts(dims: &[(i32, i32)], mut k: usize) -> Vec<i32> {
    let mut out = Vec::new();
    for (l, u) in dims {
        let n = (u - l + 1) as usize;
        out.push(l + (k % n) as i32);
        k /= n;
    }
    out
}

fn index(v: &Value, idx: &[Value]) -> R<Value> {
    match v {
        Value::Array(a) => {
            let a = a.borrow();
            if a.dims.is_empty() {
                return first_err(E_UNINIT_ARRAY);
            }
            let subs = idx
                .iter()
                .map(crate::convert::to_long)
                .collect::<R<Vec<i32>>>()?;
            let k = a.index(&subs).ok_or_else(|| RunError::code(E_SUBSCRIPT))?;
            Ok(a.data[k].clone())
        }
        Value::List(l) => {
            if idx.len() != 1 {
                return first_err(191);
            }
            let tag = to_text(&idx[0])?;
            let l = l.borrow();
            let k = l
                .position(&tag)
                .ok_or_else(|| RunError::code(E_LIST_ITEM))?;
            Ok(l.items[k].1.clone())
        }
        _ => first_err(E_TYPE_MISMATCH),
    }
}

fn set_element(a: &Rc<RefCell<Array>>, idx: &[Value], v: Value, _set: bool) -> R<()> {
    let mut a = a.borrow_mut();
    if a.dims.is_empty() {
        return first_err(E_UNINIT_ARRAY);
    }
    let subs = idx
        .iter()
        .map(crate::convert::to_long)
        .collect::<R<Vec<i32>>>()?;
    let k = a.index(&subs).ok_or_else(|| RunError::code(E_SUBSCRIPT))?;
    let v = match &a.elem {
        Ty::Variant | Ty::Object(_) | Ty::Record(_) => copy_value(&v),
        t => coerce(v, t)?,
    };
    a.data[k] = v;
    Ok(())
}

fn set_list(l: &Rc<RefCell<List>>, idx: &[Value], v: Value, _set: bool) -> R<()> {
    if idx.len() != 1 {
        return first_err(191);
    }
    let tag = to_text(&idx[0])?;
    let mut l = l.borrow_mut();
    let v = match &l.elem {
        Ty::Variant | Ty::Object(_) | Ty::Record(_) => copy_value(&v),
        t => coerce(v, t)?,
    };
    match l.position(&tag) {
        Some(k) => l.items[k].1 = v,
        None => l.items.push((tag, v)),
    }
    Ok(())
}

/// A cell that stands for element `k` of an array during ForAll.
fn element_cell(a: &Rc<RefCell<Array>>, k: usize) -> VarRef {
    let a = a.borrow();
    var(a.elem.clone(), a.data[k].clone())
}

fn list_cell(l: &Rc<RefCell<List>>, k: usize) -> VarRef {
    let l = l.borrow();
    var(l.elem.clone(), l.items[k].1.clone())
}

fn find_label(stmts: &[Stmt], label: &str) -> Option<usize> {
    stmts
        .iter()
        .position(|s| matches!(&s.kind, StmtKind::Label(l) if l.eq_ignore_ascii_case(label)))
}

pub(crate) fn same_object(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => Rc::ptr_eq(x, y),
        (Value::Product(x), Value::Product(y)) => x.same(y),
        (Value::Nothing, Value::Nothing) => true,
        (Value::Object(x), Value::Nothing) | (Value::Nothing, Value::Object(x)) => {
            x.borrow().deleted
        }
        _ => false,
    }
}
