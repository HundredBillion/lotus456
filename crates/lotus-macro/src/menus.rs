//! 1-2-3's menu bar as scripts see it: the MenuBar and Menu classes
//! (CurrentApplication.CurrentMenuBar, NewMenu, AddItem, AddMenu...).
//!
//! The menu bar is kept with the workspace, so a menu a script adds (the
//! sample scripts.123's Opened script adds a "Script" menu) stays after
//! the script ends; the app shows it and runs an item's sub when chosen.
//!
//! What 1-2-3 9.8 does, from a probe (analysis/scripts/probes/menu/m1):
//! - the bar starts as File, Edit, View, Create, Range, Sheet, Window, Help;
//! - GetMenu, GetItemText, GetItemType and RemoveItem count from 1; past
//!   the end they take the last entry, a negative position counts back from
//!   the end (-1 the last), and 0 is error 3000;
//! - AddItem and AddMenu put the new entry after `position` entries: 0
//!   first, -1 last;
//! - a menu added to the bar is held by reference: items added to it later
//!   show in the bar;
//! - ResetMenuBar puts the default bar back, for every reference to it;
//! - GetItemType gives `$Menu`, `$Item` or `$Separator`.

use std::any::Any;

use lotus_script::{ProductObject, ProductRef, RunError, Value};

/// The default menus (text and long prompt), as 1-2-3 9.8 reports them.
pub const BUILTIN: [(&str, &str); 8] = [
    (
        "&File",
        "Manage files, add-ins, defaults, SmartIcons; print; access Internet and team features",
    ),
    (
        "&Edit",
        "Rearrange data and objects; manage links; create and edit scripts",
    ),
    (
        "&View",
        "Control the display settings for the sheet, workbook, and 1-2-3",
    ),
    (
        "&Create",
        "Create sheets, graphic objects, and @functions; embed data from other applications",
    ),
    ("&Range", "Work with and analyze ranges of data"),
    ("&Sheet", "Work with sheets and outlines"),
    ("&Window", "Control how 1-2-3 displays windows"),
    (
        "&Help",
        "Open 1-2-3 Help; access Lotus Support on the Internet",
    ),
];

/// One entry of a menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// An item that runs sub `sub` of the global script.
    Item {
        text: String,
        prompt: String,
        sub: String,
        checked: bool,
        enabled: bool,
    },
    Separator,
    /// A submenu (or, in the bar, a menu): its place in [`Menus::menus`].
    Menu(usize),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Menu {
    pub text: String,
    pub prompt: String,
    pub entries: Vec<Entry>,
    /// One of 1-2-3's own menus (Lotus 456 has its own menus for these).
    pub builtin: bool,
}

/// All the menus scripts have made; menu 0 is the menu bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Menus {
    pub menus: Vec<Menu>,
}

impl Default for Menus {
    fn default() -> Self {
        let mut menus = vec![Menu::default()];
        for (text, prompt) in BUILTIN {
            menus.push(Menu {
                text: text.into(),
                prompt: prompt.into(),
                entries: Vec::new(),
                builtin: true,
            });
        }
        let mut m = Menus { menus };
        m.reset();
        m
    }
}

/// A menu text without its `&` shortcut marks (`&&` is an `&`).
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                out.push('&');
                it.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn bad_position() -> RunError {
    RunError::new(
        3000,
        "Invalid position specified.\n\nBe sure to specify a position other than 0.",
    )
}

/// The entry at 1-based `pos` of `len` (see the module notes).
fn at(pos: i32, len: usize) -> Result<usize, RunError> {
    if pos == 0 || len == 0 {
        return Err(bad_position());
    }
    Ok(if pos > 0 {
        (pos as usize).min(len) - 1
    } else {
        len.saturating_sub(pos.unsigned_abs() as usize)
    })
}

/// Where an entry added at `pos` goes among `len`.
fn insert_at(pos: i32, len: usize) -> usize {
    if pos >= 0 {
        (pos as usize).min(len)
    } else {
        (len + 1).saturating_sub(pos.unsigned_abs() as usize)
    }
}

impl Menus {
    /// The default menu bar again.
    pub fn reset(&mut self) {
        self.menus[0].entries = (1..=BUILTIN.len()).map(Entry::Menu).collect();
    }

    /// The menus a script added to the bar (not 1-2-3's own), in order.
    pub fn added(&self) -> Vec<usize> {
        self.menus[0]
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Menu(id) if !self.menus[*id].builtin => Some(*id),
                _ => None,
            })
            .collect()
    }

    fn entry(&self, m: usize, pos: i32) -> Result<&Entry, RunError> {
        let e = &self.menus[m].entries;
        Ok(&e[at(pos, e.len())?])
    }

    /// A member of menu `m` (0: the menu bar).
    pub fn get(&mut self, m: usize, name: &str, args: &[Value]) -> Result<Value, RunError> {
        let pos = |k: usize| -> Result<i32, RunError> {
            args.get(k)
                .ok_or_else(|| RunError::code(449))
                .and_then(int_arg)
        };
        Ok(match name.to_ascii_uppercase().as_str() {
            "MENUTEXT" => Value::str(self.menus[m].text.as_str()),
            "MENUPROMPT" => Value::str(self.menus[m].prompt.as_str()),
            "NAME" | "DESCRIPTION" => Value::str(""),
            "GETMENU" => match self.entry(m, pos(0)?)? {
                Entry::Menu(id) => menu_obj(*id),
                _ => return Err(RunError::new(3000, "Invalid position specified.")),
            },
            "GETITEMTYPE" => Value::str(match self.entry(m, pos(0)?)? {
                Entry::Menu(_) => "$Menu",
                Entry::Item { .. } => "$Item",
                Entry::Separator => "$Separator",
            }),
            "GETITEMTEXT" => Value::str(match self.entry(m, pos(0)?)? {
                Entry::Menu(id) => self.menus[*id].text.clone(),
                Entry::Item { text, .. } => text.clone(),
                Entry::Separator => String::new(),
            }),
            "ADDITEM" => {
                let text = str_arg(args.get(1))?;
                let prompt = str_arg(args.get(2))?;
                let sub = str_arg(args.get(4))?;
                self.add(
                    m,
                    pos(0)?,
                    Entry::Item {
                        text,
                        prompt,
                        sub,
                        checked: false,
                        enabled: true,
                    },
                );
                Value::Empty
            }
            "ADDMENU" => {
                let id = menu_arg(args.get(1))?;
                self.add(m, pos(0)?, Entry::Menu(id));
                Value::Empty
            }
            "ADDSEPARATOR" => {
                self.add(m, pos(0)?, Entry::Separator);
                Value::Empty
            }
            "REMOVEITEM" => {
                let e = &mut self.menus[m].entries;
                let k = at(pos(0)?, e.len())?;
                e.remove(k);
                Value::Empty
            }
            "REPLACEMENU" => {
                let id = menu_arg(args.get(1))?;
                let e = &mut self.menus[m].entries;
                let k = at(pos(0)?, e.len())?;
                e[k] = Entry::Menu(id);
                Value::Empty
            }
            u @ ("CHECKITEM" | "UNCHECKITEM" | "ENABLEITEM" | "DISABLEITEM") => {
                let e = &mut self.menus[m].entries;
                let k = at(pos(0)?, e.len())?;
                if let Entry::Item {
                    checked, enabled, ..
                } = &mut e[k]
                {
                    match u {
                        "CHECKITEM" => *checked = true,
                        "UNCHECKITEM" => *checked = false,
                        "ENABLEITEM" => *enabled = true,
                        _ => *enabled = false,
                    }
                }
                Value::Empty
            }
            _ => return Err(no_member(m, name)),
        })
    }

    pub fn set(&mut self, m: usize, name: &str, value: &Value) -> Result<(), RunError> {
        match name.to_ascii_uppercase().as_str() {
            "MENUTEXT" => self.menus[m].text = str_arg(Some(value))?,
            "MENUPROMPT" => self.menus[m].prompt = str_arg(Some(value))?,
            _ => return Err(no_member(m, name)),
        }
        Ok(())
    }

    fn add(&mut self, m: usize, pos: i32, e: Entry) {
        let list = &mut self.menus[m].entries;
        let k = insert_at(pos, list.len());
        list.insert(k, e);
    }

    /// A new empty menu (Application.NewMenu).
    pub fn new_menu(&mut self) -> Value {
        self.menus.push(Menu::default());
        menu_obj(self.menus.len() - 1)
    }
}

/// A script's reference to a menu: 0 is the current menu bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuObj(pub usize);

impl ProductObject for MenuObj {
    fn class_name(&self) -> String {
        if self.0 == 0 { "MenuBar" } else { "Menu" }.into()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn ProductObject) -> bool {
        other.as_any().downcast_ref::<MenuObj>() == Some(self)
    }
}

pub fn menu_obj(id: usize) -> Value {
    Value::Product(ProductRef::new(MenuObj(id)))
}

fn no_member(m: usize, name: &str) -> RunError {
    let class = if m == 0 { "MenuBar" } else { "Menu" };
    crate::script::no_member(class, name)
}

fn int_arg(v: &Value) -> Result<i32, RunError> {
    match v {
        Value::Int(n) => Ok(*n as i32),
        Value::Long(n) => Ok(*n),
        Value::Single(x) => Ok(x.round() as i32),
        Value::Double(x) => Ok(x.round() as i32),
        Value::Str(s) => s.trim().parse().map_err(|_| RunError::code(13)),
        _ => Err(RunError::code(13)),
    }
}

fn str_arg(v: Option<&Value>) -> Result<String, RunError> {
    match v {
        Some(Value::Str(s)) => Ok(s.to_string()),
        Some(Value::Empty) | None => Ok(String::new()),
        Some(Value::Int(n)) => Ok(n.to_string()),
        Some(Value::Long(n)) => Ok(n.to_string()),
        Some(Value::Double(x)) => Ok(x.to_string()),
        _ => Err(RunError::code(13)),
    }
}

fn menu_arg(v: Option<&Value>) -> Result<usize, RunError> {
    match v {
        Some(Value::Product(p)) => p
            .downcast::<MenuObj>()
            .map(|m| m.0)
            .ok_or_else(|| RunError::code(13)),
        _ => Err(RunError::code(13)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_follow_1_2_3() {
        // GetMenu past the end gives the last; -1 the last; 0 an error.
        assert_eq!(at(9, 8).unwrap(), 7);
        assert_eq!(at(-1, 8).unwrap(), 7);
        assert_eq!(at(-2, 8).unwrap(), 6);
        assert_eq!(at(1, 8).unwrap(), 0);
        assert_eq!(at(0, 8).unwrap_err().code, 3000);
        // AddMenu(2, m) goes after the second; 0 first; -1 last.
        assert_eq!(insert_at(2, 8), 2);
        assert_eq!(insert_at(0, 8), 0);
        assert_eq!(insert_at(-1, 8), 8);
        assert_eq!(plain("Scrip&t"), "Script");
    }
}
