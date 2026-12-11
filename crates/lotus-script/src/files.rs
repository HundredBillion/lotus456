//! Print, Write and Input, to the screen and to files, and the file
//! statements.
//!
//! What Print and Write produce was checked in 1-2-3 9.8
//! (tests/data/probes.txt): Print writes a number with a space for its
//! sign when it is not negative and a space after it, strings, Booleans
//! (`True`), Null (`Null`) and dates as they are; `,` goes to the next
//! tab stop (columns 14, 28, 42...). Write puts strings in quotes, numbers without
//! spaces, `#TRUE#`, `#NULL#`, and separates items with commas.
//!
//! Files are reached through [`Host::map_path`](crate::Host::map_path),
//! which turns a script's path into a local one or refuses it.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};

use crate::ast::{Expr, OpenMode, PrintItem};
use crate::convert::{number_text, to_f64, to_text};
use crate::error::*;
use crate::interp::Interp;
use crate::value::Value;

pub(crate) struct OpenFile {
    file: std::fs::File,
    mode: OpenMode,
    /// The column the next Print starts at (for `,` tab stops).
    col: usize,
    rec_len: usize,
    /// Input read ahead and not yet used.
    pending: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Files {
    open: HashMap<i32, OpenFile>,
}

impl Files {
    pub fn close(&mut self, n: i32) {
        if let Some(mut f) = self.open.remove(&n) {
            let _ = f.file.flush();
        }
    }
    pub fn close_all(&mut self) {
        let keys: Vec<i32> = self.open.keys().copied().collect();
        for k in keys {
            self.close(k);
        }
    }
    pub fn free(&self) -> i32 {
        (1..=255).find(|n| !self.open.contains_key(n)).unwrap_or(0)
    }
    fn get(&mut self, n: i32) -> Result<&mut OpenFile, RunError> {
        self.open
            .get_mut(&n)
            .ok_or_else(|| RunError::code(E_BAD_FILE))
    }
    pub fn seek(&mut self, n: i32, pos: i64) -> Result<(), RunError> {
        let f = self.get(n)?;
        let at = if f.mode == OpenMode::Random {
            (pos - 1) as u64 * f.rec_len as u64
        } else {
            (pos - 1) as u64
        };
        f.pending.clear();
        f.file
            .seek(SeekFrom::Start(at))
            .map_err(|_| RunError::code(57))?;
        Ok(())
    }
    /// EOF(n): no more input.
    pub fn eof(&mut self, n: i32) -> Result<bool, RunError> {
        let f = self.get(n)?;
        if !f.pending.is_empty() {
            return Ok(false);
        }
        let mut b = [0u8; 1];
        match f.file.read(&mut b) {
            Ok(0) => Ok(true),
            Ok(_) => {
                f.pending.push(b[0]);
                Ok(false)
            }
            Err(_) => Err(RunError::code(57)),
        }
    }
    pub fn lof(&mut self, n: i32) -> Result<u64, RunError> {
        let f = self.get(n)?;
        Ok(f.file.metadata().map_err(|_| RunError::code(57))?.len())
    }
    pub fn loc(&mut self, n: i32) -> Result<u64, RunError> {
        let f = self.get(n)?;
        let p = f.file.stream_position().map_err(|_| RunError::code(57))? - f.pending.len() as u64;
        Ok(match f.mode {
            OpenMode::Random => p / f.rec_len.max(1) as u64,
            _ => p,
        })
    }
    pub fn mode_of(&self, n: i32) -> Option<OpenMode> {
        self.open.get(&n).map(|f| f.mode)
    }
    fn read_byte(&mut self, n: i32) -> Result<Option<u8>, RunError> {
        let f = self.get(n)?;
        if let Some(b) = f.pending.pop() {
            return Ok(Some(b));
        }
        let mut b = [0u8; 1];
        match f.file.read(&mut b) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(b[0])),
            Err(_) => Err(RunError::code(57)),
        }
    }
    fn unread(&mut self, n: i32, b: u8) {
        if let Some(f) = self.open.get_mut(&n) {
            f.pending.push(b);
        }
    }
    /// One line, without its CR LF or LF.
    fn read_line(&mut self, n: i32) -> Result<String, RunError> {
        let mut out = Vec::new();
        let mut any = false;
        while let Some(b) = self.read_byte(n)? {
            any = true;
            if b == b'\n' {
                break;
            }
            if b == b'\r' {
                if let Some(c) = self.read_byte(n)? {
                    if c != b'\n' {
                        self.unread(n, c);
                    }
                }
                break;
            }
            out.push(b);
        }
        if !any {
            return Err(RunError::code(E_PAST_END));
        }
        Ok(decode(&out))
    }
    /// One field for Input #: quoted text, or text up to a comma or the
    /// end of the line.
    fn read_field(&mut self, n: i32) -> Result<String, RunError> {
        let mut b = self.read_byte(n)?;
        while matches!(b, Some(b' ' | b'\t')) {
            b = self.read_byte(n)?;
        }
        let Some(first) = b else {
            return Err(RunError::code(E_PAST_END));
        };
        let mut out = Vec::new();
        if first == b'"' {
            while let Some(c) = self.read_byte(n)? {
                if c == b'"' {
                    break;
                }
                out.push(c);
            }
            // Skip to after the separator.
            while let Some(c) = self.read_byte(n)? {
                if c == b',' || c == b'\n' {
                    break;
                }
                if c == b'\r' {
                    if let Some(d) = self.read_byte(n)? {
                        if d != b'\n' {
                            self.unread(n, d);
                        }
                    }
                    break;
                }
            }
            return Ok(decode(&out));
        }
        let mut c = Some(first);
        while let Some(x) = c {
            if x == b',' || x == b'\n' {
                break;
            }
            if x == b'\r' {
                if let Some(d) = self.read_byte(n)? {
                    if d != b'\n' {
                        self.unread(n, d);
                    }
                }
                break;
            }
            out.push(x);
            c = self.read_byte(n)?;
        }
        Ok(decode(&out).trim_end().to_string())
    }
}

/// Files are written in Windows-1252 (1-2-3 9.8 is a Windows program);
/// text that does not fit is written as UTF-8.
fn encode(s: &str) -> Vec<u8> {
    if s.chars()
        .all(|c| (c as u32) < 0x80 || ((c as u32) >= 0xA0 && (c as u32) < 0x100))
    {
        s.chars().map(|c| c as u32 as u8).collect()
    } else {
        s.as_bytes().to_vec()
    }
}

fn decode(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

pub(crate) fn open(
    it: &mut Interp<'_>,
    path: &str,
    mode: OpenMode,
    n: i32,
    len: Option<usize>,
) -> Result<(), RunError> {
    if !(1..=255).contains(&n) {
        return Err(RunError::code(E_BAD_FILE));
    }
    if it.files.open.contains_key(&n) {
        return Err(RunError::code(E_FILE_OPEN));
    }
    let local = it
        .host
        .map_path(path)
        .ok_or_else(|| RunError::code(E_PATH_ACCESS))?;
    let mut o = std::fs::OpenOptions::new();
    match mode {
        OpenMode::Input => o.read(true),
        OpenMode::Output => o.write(true).create(true).truncate(true),
        OpenMode::Append => o.append(true).create(true),
        OpenMode::Random | OpenMode::Binary => o.read(true).write(true).create(true),
    };
    let file = o.open(&local).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::code(E_FILE_NOT_FOUND),
        std::io::ErrorKind::PermissionDenied => RunError::code(70),
        _ => RunError::code(101),
    })?;
    it.files.open.insert(
        n,
        OpenFile {
            file,
            mode,
            col: 0,
            rec_len: len.unwrap_or(128),
            pending: Vec::new(),
        },
    );
    Ok(())
}

/// A number as Print shows it: a space for the sign of a number that is
/// not negative, and a space after.
pub(crate) fn print_text(v: &Value) -> Result<String, RunError> {
    Ok(match v {
        Value::Int(_)
        | Value::Long(_)
        | Value::Single(_)
        | Value::Double(_)
        | Value::Currency(_) => {
            let t = to_text(v)?;
            if t.starts_with('-') {
                format!("{t} ")
            } else {
                format!(" {t} ")
            }
        }
        Value::Null => "Null".into(),
        Value::Empty => String::new(),
        Value::Bool(_) | Value::Str(_) | Value::Date(_) => to_text(v)?,
        _ => return Err(RunError::code(E_TYPE_MISMATCH)),
    })
}

/// A value as Write # writes it.
fn write_text(v: &Value) -> Result<String, RunError> {
    Ok(match v {
        Value::Str(s) => format!("\"{s}\""),
        Value::Bool(b) => if *b { "#TRUE#" } else { "#FALSE#" }.into(),
        Value::Null => "#NULL#".into(),
        Value::Empty => String::new(),
        Value::Date(d) => {
            let (y, m, dd) = crate::convert::ymd(d.trunc() as i64);
            let frac = d - d.trunc();
            if frac == 0.0 {
                format!("#{y:04}-{m:02}-{dd:02}#")
            } else {
                let secs = (frac * 86400.0).round() as i64;
                format!(
                    "#{y:04}-{m:02}-{dd:02} {:02}:{:02}:{:02}#",
                    secs / 3600,
                    secs / 60 % 60,
                    secs % 60
                )
            }
        }
        Value::Single(x) => number_text(*x as f64, 7),
        Value::Double(x) => number_text(*x, 15),
        other => to_text(other)?,
    })
}

impl Interp<'_> {
    fn file_number(&mut self, e: &Expr) -> Result<i32, RunError> {
        Ok(crate::convert::to_i64(&self.eval(e)?)? as i32)
    }

    pub(crate) fn print(
        &mut self,
        file: Option<&Expr>,
        items: &[PrintItem],
    ) -> Result<(), RunError> {
        let n = match file {
            Some(f) => Some(self.file_number(f)?),
            None => None,
        };
        let mut col = match n {
            Some(n) => self.files.get(n)?.col,
            None => self.print_col,
        };
        let mut out = String::new();
        for it in items {
            match it {
                PrintItem::Expr(e) => {
                    let v = self.eval(e)?;
                    let t = print_text(&v)?;
                    col += t.chars().count();
                    out.push_str(&t);
                }
                PrintItem::Semi => {}
                PrintItem::Comma => {
                    // Tab stops are at columns 14, 28, 42... counting from
                    // 1 (checked in 1-2-3 9.8).
                    let next = ((col + 1) / 14 + 1) * 14 - 1;
                    out.push_str(&" ".repeat(next - col));
                    col = next;
                }
            }
        }
        let newline = !matches!(items.last(), Some(PrintItem::Semi | PrintItem::Comma));
        if newline {
            col = 0;
        }
        match n {
            Some(n) => {
                if newline {
                    out.push_str("\r\n");
                }
                let f = self.files.get(n)?;
                if matches!(f.mode, OpenMode::Input) {
                    return Err(RunError::code(E_BAD_FILE_MODE));
                }
                f.col = col;
                f.file
                    .write_all(&encode(&out))
                    .map_err(|_| RunError::code(57))?;
            }
            None => {
                self.print_col = col;
                self.screen_line.push_str(&out);
                if newline {
                    let line = std::mem::take(&mut self.screen_line);
                    self.host.print(&line);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn write(&mut self, file: &Expr, items: &[Expr]) -> Result<(), RunError> {
        let n = self.file_number(file)?;
        let mut parts = Vec::new();
        for e in items {
            let v = self.eval(e)?;
            parts.push(write_text(&v)?);
        }
        let line = parts.join(",") + "\r\n";
        let f = self.files.get(n)?;
        if matches!(f.mode, OpenMode::Input) {
            return Err(RunError::code(E_BAD_FILE_MODE));
        }
        f.col = 0;
        f.file
            .write_all(&encode(&line))
            .map_err(|_| RunError::code(57))
    }

    pub(crate) fn input(
        &mut self,
        file: Option<&Expr>,
        prompt: Option<&Expr>,
        targets: &[Expr],
    ) -> Result<(), RunError> {
        match file {
            Some(f) => {
                let n = self.file_number(f)?;
                for t in targets {
                    let field = self.files.read_field(n)?;
                    let v = input_value(field);
                    self.assign(t, v, false)?;
                }
                Ok(())
            }
            None => {
                let p = match prompt {
                    Some(p) => to_text(&self.eval(p)?)?,
                    None => String::new(),
                };
                let answer = self
                    .host
                    .input_box(&format!("{p}?"), "", "")
                    .unwrap_or_default();
                let fields: Vec<&str> = answer.split(',').collect();
                for (k, t) in targets.iter().enumerate() {
                    let v = input_value(fields.get(k).copied().unwrap_or("").trim().to_string());
                    self.assign(t, v, false)?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn line_input(
        &mut self,
        file: Option<&Expr>,
        prompt: Option<&Expr>,
        target: &Expr,
    ) -> Result<(), RunError> {
        let line = match file {
            Some(f) => {
                let n = self.file_number(f)?;
                self.files.read_line(n)?
            }
            None => {
                let p = match prompt {
                    Some(p) => to_text(&self.eval(p)?)?,
                    None => String::new(),
                };
                self.host.input_box(&p, "", "").unwrap_or_default()
            }
        };
        self.assign(target, Value::str(line), false)
    }
}

/// A field read by Input: a number when it reads as one, else text.
fn input_value(s: String) -> Value {
    match s.as_str() {
        "#TRUE#" => Value::Bool(true),
        "#FALSE#" => Value::Bool(false),
        "#NULL#" => Value::Null,
        _ => match crate::convert::parse_number(&s) {
            // The narrowest type that holds it (checked in 1-2-3 9.8: 12
            // reads as an Integer).
            Some(x) if !s.is_empty() && x.fract() == 0.0 && x.abs() <= 32767.0 => {
                Value::Int(x as i16)
            }
            Some(x) if !s.is_empty() && x.fract() == 0.0 && x.abs() <= 2147483647.0 => {
                Value::Long(x as i32)
            }
            Some(x) if !s.is_empty() => Value::Double(x),
            _ => Value::str(s),
        },
    }
}

/// Get #: read a value of the type of `like` (binary and random files).
pub(crate) fn get(
    it: &mut Interp<'_>,
    n: i32,
    rec: Option<i64>,
    like: &Value,
) -> Result<Value, RunError> {
    if let Some(r) = rec {
        it.files.seek(n, r)?;
    }
    let mut take = |k: usize| -> Result<Vec<u8>, RunError> {
        let mut b = Vec::with_capacity(k);
        for _ in 0..k {
            match it.files.read_byte(n)? {
                Some(x) => b.push(x),
                None => break,
            }
        }
        Ok(b)
    };
    Ok(match like {
        Value::Int(_) => {
            let b = take(2)?;
            Value::Int(i16::from_le_bytes([
                b.first().copied().unwrap_or(0),
                b.get(1).copied().unwrap_or(0),
            ]))
        }
        Value::Long(_) => {
            let b = take(4)?;
            let mut a = [0u8; 4];
            a[..b.len()].copy_from_slice(&b);
            Value::Long(i32::from_le_bytes(a))
        }
        Value::Single(_) => {
            let b = take(4)?;
            let mut a = [0u8; 4];
            a[..b.len()].copy_from_slice(&b);
            Value::Single(f32::from_le_bytes(a))
        }
        Value::Double(_) | Value::Date(_) => {
            let b = take(8)?;
            let mut a = [0u8; 8];
            a[..b.len()].copy_from_slice(&b);
            Value::Double(f64::from_le_bytes(a))
        }
        Value::Str(s) => {
            let k = s.chars().count();
            let b = take(k)?;
            Value::str(decode(&b))
        }
        _ => {
            let b = take(128)?;
            Value::str(decode(&b))
        }
    })
}

pub(crate) fn put(
    it: &mut Interp<'_>,
    n: i32,
    rec: Option<i64>,
    v: &Value,
) -> Result<(), RunError> {
    if let Some(r) = rec {
        it.files.seek(n, r)?;
    }
    let bytes = match v {
        Value::Int(x) => x.to_le_bytes().to_vec(),
        Value::Long(x) => x.to_le_bytes().to_vec(),
        Value::Single(x) => x.to_le_bytes().to_vec(),
        Value::Double(x) | Value::Date(x) => x.to_le_bytes().to_vec(),
        Value::Currency(c) => c.to_le_bytes().to_vec(),
        Value::Bool(b) => (if *b { -1i16 } else { 0 }).to_le_bytes().to_vec(),
        other => encode(&to_text(other)?),
    };
    let f = it.files.get(n)?;
    f.pending.clear();
    f.file.write_all(&bytes).map_err(|_| RunError::code(57))
}

pub(crate) fn file_op(it: &mut Interp<'_>, op: &str, args: &[Value]) -> Result<(), RunError> {
    let path = |it: &mut Interp<'_>, v: &Value| -> Result<std::path::PathBuf, RunError> {
        let p = to_text(v)?;
        it.host
            .map_path(&p)
            .ok_or_else(|| RunError::code(E_PATH_ACCESS))
    };
    let io = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => RunError::code(E_FILE_NOT_FOUND),
        std::io::ErrorKind::AlreadyExists => RunError::code(58),
        _ => RunError::code(E_PATH_ACCESS),
    };
    match op {
        "KILL" => std::fs::remove_file(path(it, &args[0])?).map_err(io),
        "MKDIR" => std::fs::create_dir(path(it, &args[0])?).map_err(io),
        "RMDIR" => std::fs::remove_dir(path(it, &args[0])?).map_err(io),
        "FILECOPY" => {
            let a = path(it, &args[0])?;
            let b = path(it, &args[1])?;
            std::fs::copy(a, b).map(|_| ()).map_err(io)
        }
        "NAME" => {
            let a = path(it, &args[0])?;
            let b = path(it, &args[1])?;
            if b.exists() {
                return Err(RunError::code(58));
            }
            std::fs::rename(a, b).map_err(io)
        }
        "CHDIR" | "CHDRIVE" => {
            let p = to_text(&args[0])?;
            it.host.change_dir(&p)
        }
        _ => {
            let _ = to_f64(&args[0]);
            Ok(())
        }
    }
}

/// One character from file `n` (Input$).
pub(crate) fn read_char(it: &mut Interp<'_>, n: i32) -> Result<Option<char>, RunError> {
    Ok(it.files.read_byte(n)?.map(|b| b as char))
}
