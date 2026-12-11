//! Dialog boxes made with LotusScript's dialog editor: the LotusDialog
//! class and its controls (LotusCommandButton, LotusTextBox...), as the
//! Lotus Dialogs help (ldcn40en.hlp) describes them and 1-2-3 reports
//! them (docs/format-notes.md, "Dialog box layout").
//!
//! A dialog's properties can be used only while it is shown (error 13051
//! before). Showing it raises its Load event; the user's clicks raise the
//! controls' Click events, through [`ScriptUi::dialog_action`] and the
//! interpreter's event pump ([`lotus_script::Host::modal_event`]).

use std::any::Any;
use std::collections::VecDeque;

use lotus_file::scripts::{ControlClass, Dialog};
use lotus_script::{HostEvent, ProductObject, ProductRef, RunError, Value};

use crate::script::ScriptUi;

/// A dialog's objects a script can hold.
#[derive(Debug, Clone, PartialEq)]
pub enum DlgObj {
    Dialog(usize),
    /// A control: the dialog, the control (in file order).
    Control(usize, usize),
    /// A dialog's Controls collection.
    Controls(usize),
    /// The font of a control (or of the dialog).
    Font(usize, Option<usize>),
}

impl ProductObject for DlgObj {
    fn class_name(&self) -> String {
        match self {
            DlgObj::Dialog(_) => "LotusDialog".into(),
            DlgObj::Control(..) => "LotusControl".into(),
            DlgObj::Controls(_) => "LotusControls".into(),
            DlgObj::Font(..) => "Font".into(),
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn ProductObject) -> bool {
        other.as_any().downcast_ref::<DlgObj>() == Some(self)
    }
}

pub fn dobj(o: DlgObj) -> Value {
    Value::Product(ProductRef::new(o))
}

/// A control as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlState {
    pub name: String,
    pub class: ControlClass,
    /// The caption, or a text box's or combo box's text.
    pub caption: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub tab_index: u32,
    pub tab_stop: bool,
    pub default: bool,
    pub cancel: bool,
    pub frame: Option<usize>,
    pub visible: bool,
    pub enabled: bool,
    /// A check box's or option button's Value (0, 1; 2 for a grey check).
    pub value: i32,
    /// A list or combo box's items, and the selected one (-1: none).
    pub items: Vec<String>,
    pub list_index: i32,
    pub tag: String,
}

/// A dialog box as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogState {
    pub name: String,
    pub caption: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub controls: Vec<ControlState>,
    pub shown: bool,
    pub modal: bool,
    /// The control with the focus.
    pub focus: Option<usize>,
    pub tag: String,
}

impl DialogState {
    pub fn new(d: &Dialog) -> DialogState {
        let controls = d
            .controls
            .iter()
            .map(|c| ControlState {
                name: c.name.clone(),
                class: c.class,
                caption: c.caption.clone(),
                left: c.left,
                top: c.top,
                width: c.width,
                height: c.height,
                tab_index: c.tab_index,
                tab_stop: c.tab_stop,
                default: c.default,
                cancel: c.cancel,
                frame: c.frame,
                visible: true,
                enabled: true,
                value: 0,
                items: Vec::new(),
                list_index: -1,
                tag: String::new(),
            })
            .collect();
        DialogState {
            name: d.name.clone(),
            caption: d.caption.clone(),
            left: d.left,
            top: d.top,
            width: d.width,
            height: d.height,
            controls,
            shown: false,
            modal: false,
            focus: None,
            tag: String::new(),
        }
    }

    /// The controls in tab order (as the Controls collection has them).
    pub fn tab_order(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.controls.len()).collect();
        v.sort_by_key(|&i| self.controls[i].tab_index);
        v
    }

    /// Where control `c` is in the dialog (its frame's place added), in
    /// twips: left, top.
    pub fn place(&self, c: usize) -> (i32, i32) {
        let k = &self.controls[c];
        let (mut x, mut y) = (k.left, k.top);
        let mut f = k.frame;
        let mut guard = 0;
        while let Some(i) = f {
            x += self.controls[i].left;
            y += self.controls[i].top;
            f = self.controls[i].frame;
            guard += 1;
            if guard > 16 {
                break;
            }
        }
        (x, y)
    }

    pub fn control(&self, name: &str) -> Option<usize> {
        self.controls
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// What the user did in a shown dialog.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogAction {
    /// Pressed a command button, or clicked a check box or option button.
    Click(usize),
    /// Changed a text box's (or combo box's) text.
    Text(usize, String),
    /// Picked an item of a list or combo box.
    Pick(usize, i32),
    /// Closed the dialog (Esc, or its close box).
    Close,
}

/// 1-2-3's dialogs for one run of scripts.
#[derive(Debug, Default)]
pub struct Dialogs {
    pub list: Vec<DialogState>,
    pub events: VecDeque<HostEvent>,
    /// A modal dialog shown, for the interpreter's pump.
    pub modal: Option<usize>,
    /// (object, event) pairs scripts attached handlers to.
    pub hooked: Vec<(DlgObj, String)>,
}

const E_NOT_DISPLAYED: i32 = 13051;

fn not_displayed() -> RunError {
    RunError::new(
        E_NOT_DISPLAYED,
        "Property may not be used until dialog is displayed",
    )
}

fn no_member(class: &str, name: &str) -> RunError {
    RunError::new(
        lotus_script::error::E_NO_MEMBER,
        format!("{class}.{name}: not in Lotus 456 yet"),
    )
}

fn arg(args: &[Value], k: usize) -> Result<&Value, RunError> {
    args.get(k)
        .ok_or_else(|| RunError::code(lotus_script::error::E_ARG_COUNT))
}

fn text(v: &Value) -> Result<String, RunError> {
    Ok(match v {
        Value::Str(s) => s.to_string(),
        Value::Empty => String::new(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        v => lotus_script::format_value(v, "")?,
    })
}

fn int(v: &Value) -> Result<i64, RunError> {
    match v {
        Value::Int(n) => Ok(*n as i64),
        Value::Long(n) => Ok(*n as i64),
        Value::Double(x) => Ok(x.round() as i64),
        Value::Single(x) => Ok(x.round() as i64),
        Value::Currency(c) => Ok((*c as f64 / 10000.0).round() as i64),
        Value::Bool(b) => Ok(if *b { -1 } else { 0 }),
        Value::Str(s) => s.trim().parse().map_err(|_| RunError::code(13)),
        Value::Empty => Ok(0),
        _ => Err(RunError::code(13)),
    }
}

fn truth(v: &Value) -> Result<bool, RunError> {
    Ok(int(v)? != 0)
}

fn index_error() -> RunError {
    RunError::new(13001, "Argument out of range")
}

impl Dialogs {
    pub fn new(defs: &[Dialog]) -> Dialogs {
        Dialogs {
            list: defs.iter().map(DialogState::new).collect(),
            ..Default::default()
        }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.list
            .iter()
            .position(|d| d.name.eq_ignore_ascii_case(name))
    }

    /// `Dlg` or `Dlg.Control`, as BindEvents is given: the object.
    pub fn bind(&self, name: &str) -> Option<Value> {
        let (d, c) = match name.split_once('.') {
            Some((d, c)) => (d, Some(c)),
            None => (name, None),
        };
        let di = self.find(d)?;
        match c {
            None => Some(dobj(DlgObj::Dialog(di))),
            Some(c) => self.list[di]
                .control(c)
                .map(|ci| dobj(DlgObj::Control(di, ci))),
        }
    }

    fn raise(&mut self, o: DlgObj, event: &str) {
        let v = dobj(o);
        self.events.push_back(HostEvent {
            source: v.clone(),
            event: event.into(),
            args: vec![v],
        });
    }

    fn is_hooked(&self, o: &DlgObj, event: &str) -> bool {
        self.hooked
            .iter()
            .any(|(x, e)| x == o && e.eq_ignore_ascii_case(event))
    }

    pub fn hook(&mut self, source: &Value, event: &str) {
        if let Value::Product(p) = source {
            if let Some(o) = p.downcast::<DlgObj>() {
                self.hooked.push((o.clone(), event.to_string()));
            }
        }
    }

    pub fn show(&mut self, d: usize, modal: bool) {
        let s = &mut self.list[d];
        if s.shown {
            return;
        }
        s.shown = true;
        s.modal = modal;
        s.focus = s
            .tab_order()
            .into_iter()
            .find(|&i| s.controls[i].tab_stop && s.controls[i].class != ControlClass::Label);
        self.raise(DlgObj::Dialog(d), "Load");
        if modal {
            self.modal = Some(d);
        }
    }

    pub fn close(&mut self, d: usize) {
        if self.list[d].shown {
            self.list[d].shown = false;
            self.raise(DlgObj::Dialog(d), "Unload");
        }
    }

    /// A click on control `c`: what it does to the dialog, then its Click.
    pub fn click(&mut self, d: usize, c: usize) {
        let k = &self.list[d].controls[c];
        if !k.enabled || !k.visible {
            return;
        }
        let (class, closes) = (k.class, k.default || k.cancel);
        match class {
            ControlClass::CheckBox => {
                let v = &mut self.list[d].controls[c].value;
                *v = if *v == 0 { 1 } else { 0 };
            }
            ControlClass::OptionButton => self.set_option(d, c),
            _ => {}
        }
        s_focus(&mut self.list[d], c);
        let o = DlgObj::Control(d, c);
        if class == ControlClass::CommandButton && closes && !self.is_hooked(&o, "Click") {
            // OK / Cancel with no script of their own close the dialog.
            self.close(d);
            return;
        }
        self.raise(o, "Click");
    }

    /// Option button `c` on; the others of its group (same frame) off.
    fn set_option(&mut self, d: usize, c: usize) {
        let s = &mut self.list[d];
        let frame = s.controls[c].frame;
        for (i, k) in s.controls.iter_mut().enumerate() {
            if k.class == ControlClass::OptionButton && k.frame == frame {
                k.value = (i == c) as i32;
            }
        }
    }

    /// What the user did, from the screen.
    pub fn act(&mut self, d: usize, a: DialogAction) {
        match a {
            DialogAction::Click(c) => self.click(d, c),
            DialogAction::Text(c, t) => {
                self.list[d].controls[c].caption = t;
                self.raise(DlgObj::Control(d, c), "Change");
            }
            DialogAction::Pick(c, i) => {
                let k = &mut self.list[d].controls[c];
                k.list_index = i;
                if k.class == ControlClass::ComboBox {
                    if let Some(t) = k.items.get(i as usize) {
                        k.caption = t.clone();
                    }
                }
                self.raise(DlgObj::Control(d, c), "Pick");
            }
            DialogAction::Close => {
                let s = &self.list[d];
                match s
                    .controls
                    .iter()
                    .position(|k| k.class == ControlClass::CommandButton && k.cancel)
                {
                    Some(c) => self.click(d, c),
                    None => self.close(d),
                }
            }
        }
    }

    /// The next event of modal dialog `d`, asking the user when nothing is
    /// waiting; None once it has closed.
    pub fn modal_event(&mut self, d: usize, ui: &mut dyn ScriptUi) -> Option<HostEvent> {
        let mut guard = 0;
        loop {
            if let Some(e) = self.events.pop_front() {
                return Some(e);
            }
            if !self.list.get(d)?.shown {
                return None;
            }
            if ui.should_stop() {
                self.close(d);
                continue;
            }
            let a = ui.dialog_action(&self.list[d]);
            self.act(d, a);
            guard += 1;
            if guard > 100_000 {
                self.close(d);
            }
        }
    }

    // ------------------------------------------------------------------
    // Members

    pub fn get(&mut self, o: &DlgObj, name: &str, args: &[Value]) -> Result<Value, RunError> {
        let m = name.to_ascii_uppercase();
        match *o {
            DlgObj::Dialog(d) => self.dialog_get(d, &m, name, args),
            DlgObj::Control(d, c) => self.control_get(d, c, &m, name, args),
            DlgObj::Controls(d) => {
                let s = &self.list[d];
                if !s.shown {
                    return Err(not_displayed());
                }
                match m.as_str() {
                    "COUNT" => Ok(Value::Long(s.controls.len() as i32)),
                    "" | "ITEM" => self.item(d, arg(args, 0)?),
                    _ => Err(no_member("LotusControls", name)),
                }
            }
            DlgObj::Font(..) => match m.as_str() {
                "NAME" => Ok(Value::str("MS Sans Serif")),
                "SIZE" => Ok(Value::Currency(82500)),
                "BOLD" | "ITALIC" | "UNDERLINE" | "STRIKETHROUGH" => Ok(Value::Bool(false)),
                "WEIGHT" => Ok(Value::Int(400)),
                "CHARSET" => Ok(Value::Int(0)),
                _ => Err(no_member("Font", name)),
            },
        }
    }

    /// Controls(k): by tab-order number (from 1) or by name.
    fn item(&self, d: usize, k: &Value) -> Result<Value, RunError> {
        let s = &self.list[d];
        if let Value::Str(n) = k {
            return s
                .control(n)
                .map(|c| dobj(DlgObj::Control(d, c)))
                .ok_or_else(index_error);
        }
        let i = int(k)?;
        let order = s.tab_order();
        let c = usize::try_from(i - 1)
            .ok()
            .and_then(|i| order.get(i))
            .ok_or_else(index_error)?;
        Ok(dobj(DlgObj::Control(d, *c)))
    }

    pub fn items(&self, o: &DlgObj) -> Option<Result<Vec<Value>, RunError>> {
        match *o {
            DlgObj::Controls(d) => Some(if self.list[d].shown {
                Ok(self.list[d]
                    .tab_order()
                    .into_iter()
                    .map(|c| dobj(DlgObj::Control(d, c)))
                    .collect())
            } else {
                Err(not_displayed())
            }),
            _ => None,
        }
    }

    fn dialog_get(
        &mut self,
        d: usize,
        m: &str,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RunError> {
        match m {
            "SHOW" => {
                let style = args.first().map(int).transpose()?.unwrap_or(1);
                self.show(d, style == 1);
                return Ok(Value::Bool(true));
            }
            "NAME" => return Ok(Value::str(self.list[d].name.as_str())),
            _ => {}
        }
        if !self.list[d].shown {
            return Err(not_displayed());
        }
        let s = &mut self.list[d];
        Ok(match m {
            "CAPTION" => Value::str(s.caption.as_str()),
            "LEFT" => Value::Long(s.left),
            "TOP" => Value::Long(s.top),
            "WIDTH" => Value::Long(s.width),
            "HEIGHT" => Value::Long(s.height),
            "COUNT" => Value::Long(s.controls.len() as i32),
            "MODAL" => Value::Bool(s.modal),
            "VISIBLE" | "DISPLAYED" | "ENABLED" => Value::Bool(true),
            "BACKCOLOR" => Value::Long(0xC0C0C0),
            "FORECOLOR" => Value::Long(0),
            "TAG" => Value::str(s.tag.as_str()),
            "CONTROLS" => dobj(DlgObj::Controls(d)),
            "ITEM" => return self.item(d, arg(args, 0)?),
            "ACTIVECONTROL" => match s.focus {
                Some(c) => dobj(DlgObj::Control(d, c)),
                None => Value::Nothing,
            },
            "FONT" => dobj(DlgObj::Font(d, None)),
            "CLOSE" | "HIDE" => {
                self.close(d);
                Value::Bool(true)
            }
            "REFRESH" | "SETFOCUS" | "ZORDER" => Value::Empty,
            "MOVE" => {
                let v: Vec<i64> = args.iter().map(int).collect::<Result<_, _>>()?;
                let s = &mut self.list[d];
                for (k, x) in v.iter().enumerate() {
                    match k {
                        0 => s.left = *x as i32,
                        1 => s.top = *x as i32,
                        2 => s.width = *x as i32,
                        3 => s.height = *x as i32,
                        _ => {}
                    }
                }
                Value::Empty
            }
            _ => match s.control(name) {
                Some(c) => dobj(DlgObj::Control(d, c)),
                None => return Err(no_member("LotusDialog", name)),
            },
        })
    }

    fn control_get(
        &mut self,
        d: usize,
        c: usize,
        m: &str,
        name: &str,
        args: &[Value],
    ) -> Result<Value, RunError> {
        if m == "NAME" {
            return Ok(Value::str(self.list[d].controls[c].name.as_str()));
        }
        if !self.list[d].shown {
            return Err(not_displayed());
        }
        let class = self.list[d].controls[c].class;
        let is_list = matches!(class, ControlClass::ListBox | ControlClass::ComboBox);
        match m {
            "DOCLICK" => {
                self.click(d, c);
                return Ok(Value::Empty);
            }
            "SETFOCUS" => {
                s_focus(&mut self.list[d], c);
                return Ok(Value::Empty);
            }
            "ADDITEM" if is_list => {
                let t = text(arg(args, 0)?)?;
                let k = &mut self.list[d].controls[c];
                match args.get(1).filter(|v| !matches!(v, Value::Empty)) {
                    Some(i) => {
                        let i = int(i)?;
                        if i < 0 || i as usize > k.items.len() {
                            return Err(index_error());
                        }
                        k.items.insert(i as usize, t);
                    }
                    None => k.items.push(t),
                }
                return Ok(Value::Empty);
            }
            "REMOVEITEM" if is_list => {
                let i = int(arg(args, 0)?)?;
                let k = &mut self.list[d].controls[c];
                if i < 0 || i as usize >= k.items.len() {
                    return Err(index_error());
                }
                k.items.remove(i as usize);
                if k.list_index >= k.items.len() as i32 {
                    k.list_index = k.items.len() as i32 - 1;
                }
                return Ok(Value::Empty);
            }
            "REPLACEITEM" if is_list => {
                let i = int(arg(args, 0)?)?;
                let t = text(arg(args, 1)?)?;
                let k = &mut self.list[d].controls[c];
                let slot = usize::try_from(i)
                    .ok()
                    .and_then(|i| k.items.get_mut(i))
                    .ok_or_else(index_error)?;
                *slot = t;
                return Ok(Value::Empty);
            }
            "CLEAR" if is_list => {
                let k = &mut self.list[d].controls[c];
                k.items.clear();
                k.list_index = -1;
                return Ok(Value::Empty);
            }
            "SELECTITEM" if is_list => {
                let i = int(arg(args, 0)?)?;
                let k = &mut self.list[d].controls[c];
                if i < -1 || i >= k.items.len() as i64 {
                    return Err(index_error());
                }
                k.list_index = i as i32;
                if class == ControlClass::ComboBox {
                    k.caption = k.items.get(i as usize).cloned().unwrap_or_default();
                }
                return Ok(Value::Empty);
            }
            "LIST" if is_list => {
                let i = int(arg(args, 0)?)?;
                let k = &self.list[d].controls[c];
                return usize::try_from(i)
                    .ok()
                    .and_then(|i| k.items.get(i))
                    .map(|x| Value::str(x.as_str()))
                    .ok_or_else(index_error);
            }
            "SELECTED" if is_list => {
                let i = int(arg(args, 0)?)?;
                return Ok(Value::Bool(self.list[d].controls[c].list_index as i64 == i));
            }
            _ => {}
        }
        let k = &self.list[d].controls[c];
        Ok(match m {
            "CAPTION" | "TEXT" => {
                if class == ControlClass::ListBox {
                    // A list box's Caption/Text: its selected item.
                    k.items
                        .get(k.list_index.max(0) as usize)
                        .filter(|_| k.list_index >= 0)
                        .cloned()
                        .map(|x| Value::str(x.as_str()))
                        .unwrap_or(Value::str(""))
                } else {
                    Value::str(k.caption.as_str())
                }
            }
            "LEFT" => Value::Long(k.left),
            "TOP" => Value::Long(k.top),
            "WIDTH" => Value::Long(k.width),
            "HEIGHT" => Value::Long(k.height),
            "TABINDEX" => Value::Int(k.tab_index as i16),
            "TABSTOP" => Value::Bool(k.tab_stop),
            "VISIBLE" => Value::Bool(k.visible),
            "ENABLED" => Value::Bool(k.enabled),
            "DEFAULT" => Value::Int(k.default as i16),
            "CANCEL" => Value::Int(k.cancel as i16),
            "VALUE" => Value::Int(k.value as i16),
            "TAG" => Value::str(k.tag.as_str()),
            "BACKCOLOR" => Value::Long(
                if matches!(
                    class,
                    ControlClass::TextBox | ControlClass::ListBox | ControlClass::ComboBox
                ) {
                    0xFFFFFF
                } else {
                    0xC0C0C0
                },
            ),
            "FORECOLOR" => Value::Long(0),
            "PARENT" => dobj(DlgObj::Dialog(d)),
            "FONT" => dobj(DlgObj::Font(d, Some(c))),
            "LISTCOUNT" if is_list => Value::Long(k.items.len() as i32),
            "LISTINDEX" if is_list => Value::Long(k.list_index),
            "SORTED" | "MULTISELECT" if is_list => Value::Bool(false),
            "MAXLENGTH" => Value::Long(0),
            "MULTILINE" => Value::Bool(false),
            "REFRESH" | "ZORDER" | "MOVE" => Value::Empty,
            _ => return Err(no_member(class.script_name(), name)),
        })
    }

    pub fn set(&mut self, o: &DlgObj, name: &str, v: Value) -> Result<(), RunError> {
        let m = name.to_ascii_uppercase();
        match *o {
            DlgObj::Dialog(d) => {
                if !self.list[d].shown {
                    return Err(not_displayed());
                }
                let s = &mut self.list[d];
                match m.as_str() {
                    "CAPTION" => s.caption = text(&v)?,
                    "LEFT" => s.left = int(&v)? as i32,
                    "TOP" => s.top = int(&v)? as i32,
                    "WIDTH" => s.width = int(&v)? as i32,
                    "HEIGHT" => s.height = int(&v)? as i32,
                    "TAG" => s.tag = text(&v)?,
                    "VISIBLE" if !truth(&v)? => self.close(d),
                    "VISIBLE" | "ENABLED" | "BACKCOLOR" | "FORECOLOR" => {}
                    _ => return Err(no_member("LotusDialog", name)),
                }
                Ok(())
            }
            DlgObj::Control(d, c) => {
                if !self.list[d].shown {
                    return Err(not_displayed());
                }
                let class = self.list[d].controls[c].class;
                let k = &mut self.list[d].controls[c];
                match m.as_str() {
                    "CAPTION" | "TEXT" => {
                        let t = text(&v)?;
                        if class == ControlClass::ListBox {
                            if let Some(i) = k.items.iter().position(|x| *x == t) {
                                k.list_index = i as i32;
                            }
                        } else {
                            let changed = k.caption != t;
                            k.caption = t;
                            if changed
                                && matches!(class, ControlClass::TextBox | ControlClass::ComboBox)
                            {
                                self.raise(DlgObj::Control(d, c), "Change");
                            }
                        }
                    }
                    "LEFT" => k.left = int(&v)? as i32,
                    "TOP" => k.top = int(&v)? as i32,
                    "WIDTH" => k.width = int(&v)? as i32,
                    "HEIGHT" => k.height = int(&v)? as i32,
                    "TABINDEX" => k.tab_index = int(&v)?.max(0) as u32,
                    "TABSTOP" => k.tab_stop = truth(&v)?,
                    "VISIBLE" => k.visible = truth(&v)?,
                    "ENABLED" => k.enabled = truth(&v)?,
                    "DEFAULT" => k.default = truth(&v)?,
                    "CANCEL" => k.cancel = truth(&v)?,
                    "TAG" => k.tag = text(&v)?,
                    "VALUE" => {
                        let x = int(&v)?;
                        match class {
                            ControlClass::OptionButton if x != 0 => self.set_option(d, c),
                            ControlClass::OptionButton => k.value = 0,
                            _ => k.value = if x < 0 { 1 } else { x as i32 },
                        }
                    }
                    "LISTINDEX"
                        if matches!(class, ControlClass::ListBox | ControlClass::ComboBox) =>
                    {
                        let i = int(&v)?;
                        if i < -1 || i >= k.items.len() as i64 {
                            return Err(index_error());
                        }
                        k.list_index = i as i32;
                        if class == ControlClass::ComboBox {
                            k.caption = k.items.get(i as usize).cloned().unwrap_or_default();
                        }
                    }
                    "BACKCOLOR" | "FORECOLOR" | "MAXLENGTH" | "MULTILINE" => {}
                    _ => return Err(no_member(class.script_name(), name)),
                }
                Ok(())
            }
            DlgObj::Controls(_) => Err(no_member("LotusControls", name)),
            DlgObj::Font(..) => Ok(()),
        }
    }
}

fn s_focus(s: &mut DialogState, c: usize) {
    if s.controls[c].class != ControlClass::Label && s.controls[c].class != ControlClass::Frame {
        s.focus = Some(c);
    }
}

/// The dialog's text form, for terminals and tests: each control in tab
/// order with what it shows.
pub fn describe(s: &DialogState) -> Vec<String> {
    let mut out = vec![format!("[{}]", s.caption)];
    for (n, c) in s.tab_order().into_iter().enumerate() {
        let k = &s.controls[c];
        if !k.visible {
            continue;
        }
        let line = match k.class {
            ControlClass::CommandButton => {
                format!(
                    "<{}>{}",
                    k.caption,
                    if k.default {
                        " (Enter)"
                    } else if k.cancel {
                        " (Esc)"
                    } else {
                        ""
                    }
                )
            }
            ControlClass::CheckBox => {
                format!("[{}] {}", if k.value != 0 { "x" } else { " " }, k.caption)
            }
            ControlClass::OptionButton => {
                format!("({}) {}", if k.value != 0 { "*" } else { " " }, k.caption)
            }
            ControlClass::TextBox => format!("{}: \"{}\"", k.name, k.caption),
            ControlClass::ComboBox => format!("{}: \"{}\" of {:?}", k.name, k.caption, k.items),
            ControlClass::ListBox => format!(
                "{}: {:?}{}",
                k.name,
                k.items,
                if k.list_index >= 0 {
                    format!(" #{}", k.list_index)
                } else {
                    String::new()
                }
            ),
            ControlClass::Label => k.caption.clone(),
            ControlClass::Frame => format!("-- {} --", k.caption),
            ControlClass::Image => "(picture)".into(),
            ControlClass::Other(_) => format!("({})", k.name),
        };
        out.push(format!("{:>2} {}", n + 1, line));
    }
    out
}
