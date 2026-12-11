//! Splits LotusScript source into tokens.
//!
//! Follows "Script and statement construction rules", "Literal string
//! construction rules" and "Literal number construction rules" in the
//! LotusScript Language Reference (lsln40en.hlp): `'` and `Rem` comments,
//! `%Rem ... %End Rem` blocks, ` _` line continuation, strings in `"..."`,
//! `|...|` or `{...}` (the last two may span lines; a doubled closing
//! delimiter stands for itself), numbers with the `% & ! # @` suffixes and
//! the `&H`, `&O`, `&B` prefixes, and `~` to take the next character into
//! a name. `[...]` (1-2-3's range notation, `[A1..B4]`) is one token.

use crate::value::Value;
use crate::ScriptError;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// A name, as written (case kept), and its type suffix.
    Ident(String, Option<char>),
    /// A numeric or string literal.
    Lit(Value),
    /// `[text]`.
    Bracket(String),
    /// Punctuation and operators: `( ) , ; . ! : = < > <= >= <> + - * / \ ^ & #`.
    Op(&'static str),
    /// `%Include "file"`.
    Include(String),
    /// The end of a line.
    Newline,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    /// Whether whitespace came just before this token (for `a (b)` vs `a(b)`).
    pub space_before: bool,
}

/// The names `%If` tests. 1-2-3 9.8 runs on 32-bit Windows.
fn directive_constant(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "WIN32" | "WIN95" | "WINNT" | "WIN40" | "OLE"
    )
}

pub fn lex(src: &str) -> Result<Vec<Token>, ScriptError> {
    let chars: Vec<char> = src.chars().collect();
    let mut lx = Lexer {
        c: chars,
        i: 0,
        line: 1,
        out: Vec::new(),
        cond: Vec::new(),
    };
    lx.run()?;
    Ok(lx.out)
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    line: u32,
    out: Vec<Token>,
    /// `%If` nesting: (this branch active, some branch taken).
    cond: Vec<(bool, bool)>,
}

impl Lexer {
    fn peek(&self, k: usize) -> char {
        *self.c.get(self.i + k).unwrap_or(&'\0')
    }

    fn err(&self, msg: impl Into<String>) -> ScriptError {
        ScriptError::syntax(self.line, msg)
    }

    fn active(&self) -> bool {
        self.cond.iter().all(|c| c.0)
    }

    fn push(&mut self, tok: Tok, space_before: bool) {
        if self.active() {
            self.out.push(Token {
                tok,
                line: self.line,
                space_before,
            });
        }
    }

    fn at_statement_start(&self) -> bool {
        matches!(
            self.out.last().map(|t| &t.tok),
            None | Some(Tok::Newline) | Some(Tok::Op(":"))
        )
    }

    fn skip_to_eol(&mut self) {
        while self.i < self.c.len() && self.peek(0) != '\n' {
            self.i += 1;
        }
    }

    fn rest_of_line(&mut self) -> String {
        let s = self.i;
        self.skip_to_eol();
        self.c[s..self.i]
            .iter()
            .collect::<String>()
            .trim()
            .to_string()
    }

    fn newline(&mut self) {
        if !matches!(self.out.last().map(|t| &t.tok), None | Some(Tok::Newline)) {
            self.push(Tok::Newline, false);
        }
        self.line += 1;
    }

    fn run(&mut self) -> Result<(), ScriptError> {
        let mut space = true;
        while self.i < self.c.len() {
            let ch = self.peek(0);
            match ch {
                '\n' => {
                    self.newline();
                    self.i += 1;
                    space = true;
                    continue;
                }
                '\r' | ' ' | '\t' | '\u{1a}' => {
                    self.i += 1;
                    space = true;
                    continue;
                }
                '\'' => {
                    self.skip_to_eol();
                    continue;
                }
                '%' if self.at_statement_start() || self.out.is_empty() => {
                    self.directive()?;
                    continue;
                }
                _ => {}
            }
            if !self.active() {
                self.skip_to_eol();
                continue;
            }
            // Line continuation: `_` not part of a name, then only a comment.
            if ch == '_'
                && (space || self.i == 0 || !is_ident_char(self.c[self.i - 1]))
                && !is_ident_char(self.peek(1))
            {
                let mut k = self.i + 1;
                while k < self.c.len() && matches!(self.c[k], ' ' | '\t' | '\r') {
                    k += 1;
                }
                if k >= self.c.len() || self.c[k] == '\n' || self.c[k] == '\'' {
                    while k < self.c.len() && self.c[k] != '\n' {
                        k += 1;
                    }
                    self.i = (k + 1).min(self.c.len());
                    self.line += 1;
                    space = true;
                    continue;
                }
            }
            let sp = space;
            space = false;
            if ch.is_alphabetic() || ch == '~' || (ch == '$' && self.peek(1).is_alphabetic()) {
                // `$name`: a constant the product defines (1-2-3's `$block`).
                self.ident(sp)?;
            } else if ch.is_ascii_digit() || (ch == '.' && self.peek(1).is_ascii_digit()) {
                self.number(sp)?;
            } else if ch == '&' && matches!(self.peek(1).to_ascii_uppercase(), 'H' | 'O' | 'B') {
                let digits_follow = match self.peek(1).to_ascii_uppercase() {
                    'H' => self.peek(2).is_ascii_hexdigit(),
                    'O' => ('0'..='7').contains(&self.peek(2)),
                    _ => matches!(self.peek(2), '0' | '1'),
                };
                if digits_follow {
                    self.radix(sp)?;
                } else {
                    self.i += 1;
                    self.push(Tok::Op("&"), sp);
                }
            } else if ch == '"' || ch == '|' || ch == '{' {
                self.string(sp)?;
            } else if ch == '[' {
                let s = self.i + 1;
                while self.i < self.c.len() && self.peek(0) != ']' && self.peek(0) != '\n' {
                    self.i += 1;
                }
                if self.peek(0) != ']' {
                    return Err(self.err("missing ]"));
                }
                let text: String = self.c[s..self.i].iter().collect();
                self.i += 1;
                self.push(Tok::Bracket(text), sp);
            } else {
                let two: String = [ch, self.peek(1)].iter().collect();
                let op: &'static str = match two.as_str() {
                    "<=" | "=<" => "<=",
                    ">=" | "=>" => ">=",
                    "<>" | "><" => "<>",
                    _ => "",
                };
                if !op.is_empty() {
                    self.i += 2;
                    self.push(Tok::Op(op), sp);
                    continue;
                }
                let op: &'static str = match ch {
                    '(' => "(",
                    ')' => ")",
                    ',' => ",",
                    ';' => ";",
                    '.' => ".",
                    '!' => "!",
                    ':' => ":",
                    '=' => "=",
                    '<' => "<",
                    '>' => ">",
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    '/' => "/",
                    '\\' => "\\",
                    '^' => "^",
                    '&' => "&",
                    '#' => "#",
                    _ => return Err(self.err(format!("unexpected character {ch:?}"))),
                };
                self.i += 1;
                self.push(Tok::Op(op), sp);
            }
        }
        if !self.cond.is_empty() {
            return Err(self.err("%If without %End If"));
        }
        self.newline();
        self.push(Tok::Eof, false);
        Ok(())
    }

    fn directive(&mut self) -> Result<(), ScriptError> {
        self.i += 1;
        let s = self.i;
        while self.peek(0).is_alphanumeric() {
            self.i += 1;
        }
        let word: String = self.c[s..self.i]
            .iter()
            .collect::<String>()
            .to_ascii_uppercase();
        match word.as_str() {
            "REM" => {
                // Up to a line starting with %End Rem.
                loop {
                    self.skip_to_eol();
                    if self.i >= self.c.len() {
                        return Err(self.err("%Rem without %End Rem"));
                    }
                    self.i += 1;
                    self.line += 1;
                    let mut k = self.i;
                    while k < self.c.len() && matches!(self.c[k], ' ' | '\t') {
                        k += 1;
                    }
                    let rest: String = self.c[k..(k + 8).min(self.c.len())].iter().collect();
                    if rest.to_ascii_uppercase().starts_with("%END REM") {
                        self.i = k;
                        self.skip_to_eol();
                        return Ok(());
                    }
                }
            }
            "INCLUDE" => {
                let rest = self.rest_of_line();
                let name = rest.trim_matches(|c| c == '"' || c == '|' || c == ' ');
                let name = name.split('"').next().unwrap_or(name).to_string();
                self.push(Tok::Include(name), true);
                Ok(())
            }
            "IF" => {
                let cond = self.directive_condition();
                self.cond.push((cond, cond));
                Ok(())
            }
            "ELSEIF" => {
                let cond = self.directive_condition();
                let top = self
                    .cond
                    .last_mut()
                    .ok_or_else(|| ScriptError::syntax(0, "%ElseIf without %If"))?;
                top.0 = !top.1 && cond;
                top.1 |= cond;
                Ok(())
            }
            "ELSE" => {
                let top = self
                    .cond
                    .last_mut()
                    .ok_or_else(|| ScriptError::syntax(0, "%Else without %If"))?;
                top.0 = !top.1;
                top.1 = true;
                Ok(())
            }
            "END" => {
                let rest = self.rest_of_line();
                if rest.to_ascii_uppercase().starts_with("IF") {
                    self.cond
                        .pop()
                        .ok_or_else(|| self.err("%End If without %If"))?;
                    Ok(())
                } else {
                    Err(self.err(format!("unknown directive %End {rest}")))
                }
            }
            _ => Err(self.err(format!("unknown directive %{word}"))),
        }
    }

    fn directive_condition(&mut self) -> bool {
        let rest = self.rest_of_line();
        let name = rest.split_whitespace().next().unwrap_or("");
        let name = name.trim_end_matches(|c: char| c.eq_ignore_ascii_case(&'t'));
        directive_constant(rest.split_whitespace().next().unwrap_or(name))
    }

    fn ident(&mut self, sp: bool) -> Result<(), ScriptError> {
        let mut name = String::new();
        if self.peek(0) == '$' {
            name.push('$');
            self.i += 1;
        }
        loop {
            let ch = self.peek(0);
            if ch == '~' {
                let next = self.peek(1);
                if next == '\0' || next == '\n' {
                    return Err(self.err("~ at end of line"));
                }
                name.push(next);
                self.i += 2;
            } else if is_ident_char(ch) {
                name.push(ch);
                self.i += 1;
            } else {
                break;
            }
        }
        let mut suffix = None;
        let ch = self.peek(0);
        if matches!(ch, '%' | '!' | '#' | '@' | '$') {
            suffix = Some(ch);
            self.i += 1;
        } else if ch == '&' && self.amp_is_suffix() {
            suffix = Some('&');
            self.i += 1;
        }
        if suffix.is_none() && name.eq_ignore_ascii_case("rem") && self.at_statement_start() {
            self.skip_to_eol();
            return Ok(());
        }
        self.push(Tok::Ident(name, suffix), sp);
        Ok(())
    }

    /// At `&` right after a name: whether it is the Long suffix (`x& = 1`,
    /// `x& > 255`, `x&_` before a line continuation) rather than the
    /// concatenation operator (`x & y`, `x&"a"`).
    fn amp_is_suffix(&self) -> bool {
        let next = self.peek(1);
        if next == '_' {
            return !is_ident_char(self.peek(2));
        }
        if is_ident_char(next) || matches!(next, '"' | '|' | '{' | '(' | '[') {
            return false;
        }
        let mut k = self.i + 1;
        while k < self.c.len() && matches!(self.c[k], ' ' | '\t') {
            k += 1;
        }
        // An operand follows a concatenation; anything else ends the name.
        match self.c.get(k) {
            None => true,
            Some(&c) => {
                !(is_ident_char(c) || matches!(c, '"' | '|' | '{' | '(' | '[' | '.' | '~' | '$'))
            }
        }
    }

    fn number(&mut self, sp: bool) -> Result<(), ScriptError> {
        let s = self.i;
        let mut is_float = false;
        while self.peek(0).is_ascii_digit() {
            self.i += 1;
        }
        if self.peek(0) == '.' && self.peek(1).is_ascii_digit()
            || self.peek(0) == '.' && !self.peek(1).is_alphabetic()
        {
            is_float = true;
            self.i += 1;
            while self.peek(0).is_ascii_digit() {
                self.i += 1;
            }
        }
        if matches!(self.peek(0), 'e' | 'E' | 'd' | 'D')
            && (self.peek(1).is_ascii_digit()
                || (matches!(self.peek(1), '+' | '-') && self.peek(2).is_ascii_digit()))
        {
            is_float = true;
            self.i += 2;
            while self.peek(0).is_ascii_digit() {
                self.i += 1;
            }
        }
        let text: String = self.c[s..self.i]
            .iter()
            .map(|&c| if c == 'd' || c == 'D' { 'E' } else { c })
            .collect();
        let suffix = match self.peek(0) {
            c @ ('%' | '!' | '#' | '@') => {
                self.i += 1;
                Some(c)
            }
            '&' if !is_ident_char(self.peek(1)) && self.peek(1) != ' ' => {
                self.i += 1;
                Some('&')
            }
            _ => None,
        };
        let v = if is_float || matches!(suffix, Some('!' | '#' | '@')) {
            let f: f64 = text
                .parse()
                .map_err(|_| self.err(format!("bad number {text}")))?;
            match suffix {
                Some('!') => Value::Single(f as f32),
                Some('@') => Value::Currency((f * 10000.0).round() as i64),
                Some('%') => Value::Int(f.round() as i16),
                Some('&') => Value::Long(f.round() as i32),
                _ => Value::Double(f),
            }
        } else {
            let n: f64 = text
                .parse()
                .map_err(|_| self.err(format!("bad number {text}")))?;
            match suffix {
                Some('%') => {
                    if n > 32767.0 {
                        return Err(self.err("Overflow"));
                    }
                    Value::Int(n as i16)
                }
                Some('&') => {
                    if n > 2147483647.0 {
                        return Err(self.err("Overflow"));
                    }
                    Value::Long(n as i32)
                }
                _ if n <= 32767.0 => Value::Int(n as i16),
                _ if n <= 2147483647.0 => Value::Long(n as i32),
                _ => Value::Double(n),
            }
        };
        self.push(Tok::Lit(v), sp);
        Ok(())
    }

    fn radix(&mut self, sp: bool) -> Result<(), ScriptError> {
        let kind = self.peek(1).to_ascii_uppercase();
        self.i += 2;
        let base = match kind {
            'H' => 16,
            'O' => 8,
            _ => 2,
        };
        let s = self.i;
        while self.peek(0).is_digit(base) {
            self.i += 1;
        }
        let digits: String = self.c[s..self.i].iter().collect();
        let n = u64::from_str_radix(&digits, base).map_err(|_| self.err("bad number"))?;
        if n > u32::MAX as u64 {
            return Err(self.err("Overflow"));
        }
        let suffix = match self.peek(0) {
            c @ ('%' | '&') => {
                self.i += 1;
                Some(c)
            }
            _ => None,
        };
        let small = match base {
            16 => n <= 0xFFFF,
            _ => n <= 0x7FFF,
        };
        let v = match suffix {
            Some('&') => Value::Long(n as u32 as i32),
            Some(_) => Value::Int(n as u16 as i16),
            None if small => Value::Int(n as u16 as i16),
            None => Value::Long(n as u32 as i32),
        };
        self.push(Tok::Lit(v), sp);
        Ok(())
    }

    fn string(&mut self, sp: bool) -> Result<(), ScriptError> {
        let open = self.peek(0);
        let close = match open {
            '"' => '"',
            '|' => '|',
            _ => '}',
        };
        self.i += 1;
        let mut s = String::new();
        let start_line = self.line;
        loop {
            let ch = self.peek(0);
            if self.i >= self.c.len() {
                return Err(ScriptError::syntax(start_line, "unterminated string"));
            }
            if ch == close {
                if self.peek(1) == close {
                    s.push(close);
                    self.i += 2;
                    continue;
                }
                self.i += 1;
                break;
            }
            if ch == '\n' {
                if open == '"' {
                    return Err(ScriptError::syntax(start_line, "unterminated string"));
                }
                self.line += 1;
            }
            if ch != '\r' {
                s.push(ch);
            }
            self.i += 1;
        }
        self.push(Tok::Lit(Value::Str(s.into())), sp);
        Ok(())
    }
}

pub fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
