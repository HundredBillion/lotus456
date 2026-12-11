//! Objects drawn on sheets (buttons, pictures) as scripts see them:
//! Document.DrawnObjects, Bind of an object's name, and the members of
//! ButtonControl and the other drawn object classes.
//!
//! What 1-2-3 9.8 does, from a probe (`dr1`) and the sample scripts.123:
//! - Left, Top, Width and Height are in twips, from the corner of A1;
//! - an object's CopyToClipboard and a range's Paste put a copy of it at
//!   the range's first cell, and the copy is then the Selection;
//! - setting an object's Name raises its NameChange event (the table of
//!   contents in scripts.123 runs its Goto that way).
//!
//! An object's script is loaded the first time one of its events is
//! raised, on its own, as a click loads it
//! ([`crate::session::ScriptSession::click_button`]).

use lotus_file::scripts::{DrawnKind, ScriptOwner};
use lotus_file::Address;
use lotus_script::{HostEvent, RunError, Value};

use crate::script::{int_of, no_member, obj, text_of, Obj, Session123};

/// What Bind is given to find an object by its key (an object's script
/// is loaded with it, so that its BindEvents finds that object and no
/// other with the same name).
const KEY_MARK: &str = "\u{1}drawn:";

/// What Bind is given to find the object with `key`.
pub(crate) fn key_name(key: u32) -> String {
    format!("{KEY_MARK}{key}")
}

fn gone() -> RunError {
    RunError::new(13001, "The object no longer exists")
}

impl Session123<'_> {
    /// Where the object with `key` is in `wb.drawn`.
    pub(crate) fn drawn_pos(&self, key: u32) -> Result<usize, RunError> {
        self.ws
            .borrow()
            .wb
            .drawn
            .iter()
            .position(|d| d.key == key)
            .ok_or_else(gone)
    }

    /// The object at `k` in `wb.drawn`, for a script.
    pub(crate) fn drawn_value(&self, k: usize) -> Value {
        let ws = self.ws.borrow();
        let d = &ws.wb.drawn[k];
        obj(Obj::Drawn(d.key, d.kind))
    }

    /// The object named `name` (on the current sheet first), or the one a
    /// [`KEY_MARK`] text names.
    pub(crate) fn drawn_named(&self, name: &str) -> Option<usize> {
        let ws = self.ws.borrow();
        if let Some(key) = name.strip_prefix(KEY_MARK).and_then(|k| k.parse().ok()) {
            return ws.wb.drawn.iter().position(|d| d.key == key);
        }
        let named = |k: &usize| ws.wb.drawn[*k].name.eq_ignore_ascii_case(name.trim());
        let all = 0..ws.wb.drawn.len();
        all.clone()
            .filter(named)
            .find(|&k| ws.wb.drawn[k].sheet == ws.pointer.sheet)
            .or_else(|| all.into_iter().find(named))
    }

    /// Document.DrawnObjects, in the order the file has them.
    pub(crate) fn drawn_items(&self) -> Vec<Value> {
        (0..self.ws.borrow().wb.drawn.len())
            .map(|k| self.drawn_value(k))
            .collect()
    }

    /// DrawnObjects(name or number).
    pub(crate) fn drawn_item(&self, v: &Value) -> Result<Value, RunError> {
        let k = match v {
            Value::Str(s) => self.drawn_named(s),
            v => {
                let n = int_of(v)?;
                usize::try_from(n)
                    .ok()
                    .filter(|&n| n < self.ws.borrow().wb.drawn.len())
            }
        };
        k.map(|k| self.drawn_value(k))
            .ok_or_else(|| RunError::new(13001, "Argument out of range"))
    }

    /// Load the script of the object with `key` (once), so that its
    /// events can run.
    fn load_object_script(&mut self, key: u32) -> Result<(), RunError> {
        if !self.loaded.borrow_mut().insert(key) {
            return Ok(());
        }
        let k = self.drawn_pos(key)?;
        let ws = self.ws.borrow();
        let index = ws.wb.drawn[k].index;
        if let Some(m) = ws
            .wb
            .scripts
            .iter()
            .find(|m| m.owner == ScriptOwner::Object(index))
        {
            self.loads.push((m.source.clone(), key_name(key)));
        }
        Ok(())
    }

    /// Raise `event` of the object with `key`, after the statement that
    /// caused it.
    fn raise(&mut self, key: u32, kind: DrawnKind, event: &str) -> Result<(), RunError> {
        self.load_object_script(key)?;
        let me = obj(Obj::Drawn(key, kind));
        self.dialogs.events.push_back(HostEvent {
            source: me.clone(),
            event: event.into(),
            args: vec![me],
        });
        Ok(())
    }

    pub(crate) fn drawn_get(
        &mut self,
        key: u32,
        kind: DrawnKind,
        m: &str,
        _args: &[Value],
    ) -> Result<Value, RunError> {
        let k = self.drawn_pos(key)?;
        let class = Obj::Drawn(key, kind);
        let u = m.to_ascii_uppercase();
        let mut ws = self.ws.borrow_mut();
        let d = &ws.wb.drawn[k];
        Ok(match u.as_str() {
            "NAME" => Value::str(d.name.as_str()),
            "TEXT" if kind == DrawnKind::Button => Value::str(d.text.as_str()),
            "LEFT" => Value::Long(d.left),
            "TOP" => Value::Long(d.top),
            "WIDTH" => Value::Long(d.right - d.left),
            "HEIGHT" => Value::Long(d.bottom - d.top),
            "ISLOCKED" => Value::Bool(d.locked),
            "VISIBLE" => Value::Bool(true),
            "HIDDEN" => Value::Bool(false),
            "PARENT" => obj(Obj::Sheet(d.sheet)),
            "COPYTOCLIPBOARD" | "COPY" => {
                ws.drawn_clip = Some(d.clone());
                ws.clipboard = None;
                Value::Empty
            }
            "CUTTOCLIPBOARD" | "CUT" | "CLEAR" | "DELETE" | "REMOVE" => {
                let d = ws.wb.drawn.remove(k);
                if u.starts_with("CUT") {
                    ws.drawn_clip = Some(d);
                    ws.clipboard = None;
                }
                if ws.selected_drawn == Some(key) {
                    ws.selected_drawn = None;
                }
                ws.changed = true;
                Value::Empty
            }
            "SELECT" => {
                ws.selected_drawn = Some(key);
                Value::Empty
            }
            // To the object's sheet, at the cell under its top left corner.
            "GOTO" => {
                let (s, left, top) = (d.sheet, d.left.max(0) as u32, d.top.max(0) as u32);
                let mut col = 0u8;
                while col < 255 && ws.wb.col_left_twips(s, col + 1) <= left {
                    col += 1;
                }
                let mut row = 0u16;
                while row < 65535 && ws.wb.row_top_twips(s, row + 1) <= top {
                    row += 1;
                }
                ws.pointer = Address::new(s, col, row);
                ws.selection = None;
                Value::Empty
            }
            _ => {
                return Err(no_member(
                    &lotus_script::ProductObject::class_name(&class),
                    m,
                ))
            }
        })
    }

    pub(crate) fn drawn_set(
        &mut self,
        key: u32,
        kind: DrawnKind,
        m: &str,
        value: Value,
    ) -> Result<(), RunError> {
        let k = self.drawn_pos(key)?;
        let u = m.to_ascii_uppercase();
        let renamed = {
            let mut ws = self.ws.borrow_mut();
            let d = &mut ws.wb.drawn[k];
            let mut renamed = false;
            match u.as_str() {
                "NAME" => {
                    d.name = text_of(&value)?;
                    renamed = true;
                }
                "TEXT" if kind == DrawnKind::Button => d.text = text_of(&value)?,
                "LEFT" => {
                    let w = d.right - d.left;
                    d.left = int_of(&value)? as i32;
                    d.right = d.left + w;
                }
                "TOP" => {
                    let h = d.bottom - d.top;
                    d.top = int_of(&value)? as i32;
                    d.bottom = d.top + h;
                }
                "WIDTH" => d.right = d.left + int_of(&value)?.max(0) as i32,
                "HEIGHT" => d.bottom = d.top + int_of(&value)?.max(0) as i32,
                "ISLOCKED" => {
                    d.locked = match value {
                        Value::Bool(b) => b,
                        v => int_of(&v)? != 0,
                    }
                }
                _ => {
                    let class = Obj::Drawn(key, kind);
                    return Err(no_member(
                        &lotus_script::ProductObject::class_name(&class),
                        m,
                    ));
                }
            }
            ws.changed = true;
            renamed
        };
        if renamed {
            self.raise(key, kind, "NameChange")?;
        }
        Ok(())
    }

    /// Range.Paste with a drawn object copied: a copy of it with its top
    /// left corner at `at`, selected. False when no object was copied.
    pub(crate) fn paste_drawn(&mut self, at: Address) -> bool {
        let mut ws = self.ws.borrow_mut();
        let Some(mut d) = ws.drawn_clip.clone() else {
            return false;
        };
        let (w, h) = (d.right - d.left, d.bottom - d.top);
        d.left = ws.wb.col_left_twips(at.sheet, at.col) as i32;
        d.top = ws.wb.row_top_twips(at.sheet, at.row) as i32;
        d.right = d.left + w;
        d.bottom = d.top + h;
        d.sheet = at.sheet;
        d.origin = None;
        d.key = ws.wb.drawn.iter().map(|x| x.key + 1).max().unwrap_or(0);
        // A name of its own, as 1-2-3 gives a new object: "Button 18".
        let word = match d.kind {
            DrawnKind::Button => "Button",
            DrawnKind::Picture => "Picture",
            DrawnKind::Other(_) => "Object",
        };
        let n = ws
            .wb
            .drawn
            .iter()
            .filter_map(|x| x.name.strip_prefix(word)?.trim().parse::<u32>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        d.name = format!("{word} {n}");
        ws.selected_drawn = Some(d.key);
        ws.wb.drawn.push(d);
        ws.changed = true;
        true
    }

    /// The selected drawn object, if one is.
    pub(crate) fn selected_drawn(&self) -> Option<Value> {
        let key = self.ws.borrow().selected_drawn?;
        let k = self.drawn_pos(key).ok()?;
        Some(self.drawn_value(k))
    }
}
