//! A LotusScript interpreter.
//!
//! LotusScript is the BASIC of Lotus SmartSuite; 1-2-3 9.8 keeps scripts
//! in its `.123` files. This crate reads and runs the language; the
//! product's objects (1-2-3's Range, Document, Sheet...) come from a
//! [`Host`].
//!
//! ```
//! use lotus_script::{Interp, Recorder};
//! let mut it = Interp::new(Box::new(Recorder::default()));
//! it.load(lotus_script::compile("Sub Hello\n Print 1 + 1\nEnd Sub").unwrap()).unwrap();
//! assert_eq!(it.proc_names(), ["Hello"]);
//! it.call("Hello", vec![]).unwrap();
//! ```
//!
//! Behaviour follows the LotusScript Language Reference that ships with
//! 1-2-3 9.8 (lsln40en.hlp), and where it is vague, LotusScript itself,
//! run in 1-2-3 9.8 under Wine (tools/wine/script-probe.sh; the results
//! are in tests/data/probes.txt).

pub mod ast;
mod builtins;
mod class_heap;
mod convert;
pub mod error;
mod files;
mod format;
pub mod interp;
pub mod lexer;
mod ops;
pub mod parser;
pub mod value;

use std::path::PathBuf;

pub use error::{RunError, ScriptError};
pub use interp::Interp;
pub use value::{ProductObject, ProductRef, Value};

/// Read a module's source. `%Include` files are left out (the constants
/// of lsconst.lss are built in); see [`compile_with`].
pub fn compile(src: &str) -> Result<ast::Module, ScriptError> {
    compile_with(src, &|_| None)
}

/// Read a module's source, taking the text of `%Include` files from
/// `include` (None: left out).
pub fn compile_with(
    src: &str,
    include: &dyn Fn(&str) -> Option<String>,
) -> Result<ast::Module, ScriptError> {
    let tokens = expand(lexer::lex(src)?, include, 0)?;
    parser::parse(tokens)
}

fn expand(
    tokens: Vec<lexer::Token>,
    include: &dyn Fn(&str) -> Option<String>,
    depth: usize,
) -> Result<Vec<lexer::Token>, ScriptError> {
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        if let lexer::Tok::Include(name) = &t.tok {
            if depth < 16 {
                if let Some(text) = include(name) {
                    let mut inner = expand(lexer::lex(&text)?, include, depth + 1)?;
                    inner.retain(|x| x.tok != lexer::Tok::Eof);
                    out.extend(inner);
                    continue;
                }
            }
        }
        out.push(t);
    }
    Ok(out)
}

/// Format a value as LotusScript's Format function does.
pub fn format_value(v: &Value, pattern: &str) -> Result<String, RunError> {
    format::format(v, pattern)
}

/// What a script reaches outside the language: the product's objects,
/// the screen, files, the clock. Every method has a default that does
/// without.
pub trait Host {
    /// Print without a file number: one line.
    fn print(&mut self, _line: &str) {}
    /// MessageBox: returns the button pressed (IDOK = 1...).
    fn msg_box(&mut self, _message: &str, _buttons: i32, _title: &str) -> i32 {
        1
    }
    /// InputBox: the text typed, or None for Cancel.
    fn input_box(&mut self, _prompt: &str, _title: &str, _default: &str) -> Option<String> {
        None
    }
    fn beep(&mut self) {}
    fn sleep(&mut self, _seconds: f64) {}
    /// Yield: let the product handle its events.
    fn yield_now(&mut self) {}
    /// Whether the script should stop (the user pressed Ctrl+Break).
    fn should_stop(&mut self) -> bool {
        false
    }
    /// Now: a date number with the time as fraction.
    fn now(&mut self) -> f64 {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        25569.0 + secs / 86400.0
    }
    /// Timer: seconds since midnight.
    fn timer(&mut self) -> f64 {
        let n = self.now();
        (n - n.floor()) * 86400.0
    }
    /// The local file a script's path names, or None to refuse it.
    fn map_path(&mut self, _path: &str) -> Option<PathBuf> {
        None
    }
    fn cur_dir(&mut self) -> String {
        String::new()
    }
    fn change_dir(&mut self, _path: &str) -> Result<(), RunError> {
        Err(RunError::code(error::E_PATH_ACCESS))
    }
    /// Dir(pattern) / Dir(): the next file name, "" when there are no more.
    fn dir(&mut self, _pattern: Option<&str>) -> Result<String, RunError> {
        Ok(String::new())
    }
    fn shell(&mut self, _command: &str) -> Result<i64, RunError> {
        Err(RunError::code(error::E_ILLEGAL_CALL))
    }

    // The product's objects.

    /// Whether `name` is a class of the product (for `Dim x As Range`).
    fn is_product_class(&self, _name: &str) -> bool {
        false
    }
    /// A name the script does not define: a product variable or function
    /// (CurrentDocument, Selection, Bind(...)); None if there is none.
    /// A function of a Windows library declared with `Declare ... Lib`
    /// (`lib` as declared, `entry` its alias or name). `args` can be
    /// changed (by-reference arguments; a record is shared, so its fields
    /// can be set in place).
    fn external(&mut self, lib: &str, entry: &str, _args: &mut [Value]) -> Result<Value, RunError> {
        Err(RunError::new(
            48,
            format!(
                "{lib}: {entry}: Error in loading DLL (Lotus 456 does not run Windows libraries)"
            ),
        ))
    }
    fn global(&mut self, _name: &str, _args: &[Value]) -> Result<Option<Value>, RunError> {
        Ok(None)
    }
    /// Assign to a product variable; false if there is none by that name.
    fn set_global(&mut self, _name: &str, _value: &Value) -> Result<bool, RunError> {
        Ok(false)
    }
    /// `[A1..B4]`: the product's bracket notation.
    fn bracket(&mut self, text: &str) -> Result<Value, RunError> {
        Err(RunError::new(
            159,
            format!("[{text}]: {}", error::message(159)),
        ))
    }
    /// Read a property, or call a method for its value (`""` = the
    /// object's default member, as in `coll(1)`).
    fn get(&mut self, obj: &ProductRef, name: &str, _args: &[Value]) -> Result<Value, RunError> {
        Err(RunError::new(
            error::E_NO_MEMBER,
            format!(
                "{}.{name}: {}",
                obj.0.class_name(),
                error::message(error::E_NO_MEMBER)
            ),
        ))
    }
    /// Call a method as a statement.
    fn call(&mut self, obj: &ProductRef, name: &str, args: &[Value]) -> Result<Value, RunError> {
        self.get(obj, name, args)
    }
    fn set(
        &mut self,
        obj: &ProductRef,
        name: &str,
        _args: &[Value],
        _value: Value,
    ) -> Result<(), RunError> {
        Err(RunError::new(
            error::E_NO_MEMBER,
            format!(
                "{}.{name}: {}",
                obj.0.class_name(),
                error::message(error::E_NO_MEMBER)
            ),
        ))
    }
    /// As [`Host::set`], for a value that came from a Variant expression
    /// (LotusScript converts it to the property's type where it would
    /// refuse a typed value).
    fn set_from_variant(
        &mut self,
        obj: &ProductRef,
        name: &str,
        args: &[Value],
        value: Value,
    ) -> Result<(), RunError> {
        self.set(obj, name, args, value)
    }
    /// `New Class(args)` for a product class; None if there is none.
    fn new_object(&mut self, _class: &str, _args: &[Value]) -> Result<Option<Value>, RunError> {
        Ok(None)
    }
    /// The items of a product collection, for ForAll.
    fn items(&mut self, _obj: &ProductRef) -> Result<Vec<Value>, RunError> {
        Err(RunError::code(205))
    }
    /// A script attached a handler to `event` of `source`.
    fn event_hooked(&mut self, _source: &Value, _event: &str) {}
    /// An event the product raised, for the handlers attached to it; the
    /// interpreter asks after each call to the product's objects.
    fn next_event(&mut self) -> Option<HostEvent> {
        None
    }
    /// Modules to load (each apart, as [`Interp::load_private`] does)
    /// before the next events run: their text and the name their
    /// BindEvents is called with. The product asks for an object's script
    /// when it raises an event of an object whose script is not loaded.
    fn take_loads(&mut self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// A modal dialog was shown: a token for [`Host::modal_event`].
    fn take_modal(&mut self) -> Option<u64> {
        None
    }
    /// The next event of the modal dialog `token` (waiting for the user),
    /// or None once it has closed.
    fn modal_event(&mut self, _token: u64) -> Option<HostEvent> {
        None
    }
}

/// An event of a product object: `On Event <event> From <source>` handlers
/// run with `args`.
#[derive(Debug, Clone)]
pub struct HostEvent {
    pub source: Value,
    pub event: String,
    pub args: Vec<Value>,
}

/// A [`Host`] for tests and the command line: keeps what was printed and
/// answers MessageBox and InputBox from lists. Files are allowed under
/// `root` when it is set.
#[derive(Default, Debug)]
pub struct Recorder {
    pub printed: Vec<String>,
    pub messages: Vec<String>,
    pub answers: std::collections::VecDeque<Option<String>>,
    pub buttons: std::collections::VecDeque<i32>,
    pub root: Option<PathBuf>,
    /// A fixed clock (date number), or None for the system clock.
    pub clock: Option<f64>,
}

impl Host for Recorder {
    fn print(&mut self, line: &str) {
        self.printed.push(line.to_string());
    }
    fn msg_box(&mut self, message: &str, _buttons: i32, _title: &str) -> i32 {
        self.messages.push(message.to_string());
        self.buttons.pop_front().unwrap_or(1)
    }
    fn input_box(&mut self, prompt: &str, _title: &str, _default: &str) -> Option<String> {
        self.messages.push(prompt.to_string());
        self.answers.pop_front().flatten()
    }
    fn now(&mut self) -> f64 {
        match self.clock {
            Some(c) => c,
            None => {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                25569.0 + secs / 86400.0
            }
        }
    }
    fn map_path(&mut self, path: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        // C:\dir\name.txt -> root/dir/name.txt
        let p = path.replace('\\', "/");
        let p = p
            .split_once(':')
            .map_or(p.as_str(), |(_, rest)| rest)
            .trim_start_matches('/');
        Some(root.join(p))
    }
}
