//! LotusScript kept in .123 files (see docs/format-notes.md, "LotusScript
//! in .123 files").
//!
//! A script module is a 0x304 record (its source and compiled lengths),
//! 0x307 (the events it handles), 0x305 and the source as UTF-16 in 0x10D
//! records, then the compiled code. The workbook's modules are inside its
//! document object (`00 02 3e 01`); a drawn button's inside the button's
//! object (`00 14 22 01`). A dialog box is a 0x306 record and one blob in
//! 0x10D records holding its layout and its modules (the dialog's, its
//! "(Name Globals)" and one per control), each source after its byte
//! length. Only the source is read: 1-2-3's compiled code is left alone.

use crate::container::pieces;

/// What a script module belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptOwner {
    /// The workbook's global script: subs any script or macro can call.
    Globals,
    /// The workbook itself: its events (Opened, PreClose...).
    Document,
    /// A button on a sheet: the `n`th button object in the file (its
    /// [`Button::index`]).
    Object(usize),
    /// A range (`A:B1`, or a range name): the Script Editor attaches
    /// scripts to the selected cells when they are its Object.
    Range(String),
    /// A dialog box, or one of its controls (`control` is the control's
    /// name, or `(Name Globals)` for the dialog's own globals).
    Dialog {
        dialog: String,
        control: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScriptModule {
    pub owner: ScriptOwner,
    /// The events the module handles, as the 0x307 record lists them.
    pub events: Vec<String>,
    /// The source text, LF line ends, with the Script Editor's section
    /// lines (`'++LotusScript Development Environment:...`).
    pub source: String,
}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units).replace("\r\n", "\n")
}

/// The strings of a 0x307 record: a count, then (u16 length, u16 kind,
/// NUL-terminated text) entries.
fn events(p: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 4;
    while i + 4 <= p.len() {
        let len = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
        let start = i + 4;
        let end = (start + len).min(p.len());
        let text: String = p[start..end]
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as char)
            .collect();
        if !text.is_empty() {
            out.push(text);
        }
        i = end;
    }
    out
}

/// What a drawn object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawnKind {
    /// A button (ButtonControl; record 0x392).
    Button,
    /// A picture (a bitmap; record 0x38E).
    Picture,
    /// Another drawing, by its properties record.
    Other(u16),
}

/// An object drawn on a sheet: a button (1-2-3's ButtonControl), a
/// picture... Its place is in twips from the sheet's top left corner (the
/// corner of cell A1).
///
/// In the file it is an object `00 14 22 01` (0x104 to 0x105, holding its
/// script), its properties record (0x392 for a button, 0x38E for a
/// picture: u16 name length at 14, the name with its NUL, 48 bytes, the
/// rectangle as four i32, more; for a button the last u16 is its text's
/// length with its NUL), 0x10D records (a button's text; a picture's
/// image), then 0x395 (not after a frame, 0x394), inside the sheet's
/// drawing container. `records` keeps them all, so that saving can write
/// the object again, changed, copied or moved.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnObject {
    /// Which `00 14 22 01` object of the file it is (its script's
    /// [`ScriptOwner::Object`]); for a copy, the one it was copied from.
    pub index: usize,
    pub kind: DrawnKind,
    /// The sheet it is on.
    pub sheet: u8,
    pub name: String,
    /// The text on it (a button's Text: the sample scripts use it to name
    /// a range).
    pub text: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// Its records as the file had them (or as copied).
    pub records: Vec<(u16, Vec<u8>)>,
    /// Where its 0x104 record was in the file's records; None for a copy
    /// made since.
    pub origin: Option<usize>,
    /// Which object it is while the workbook is open, for scripts that
    /// hold it while others come and go (not saved): the file's are
    /// numbered in order, and a copy gets the next number.
    pub key: u32,
    /// IsLocked, as a script set it (not read from the file or saved
    /// yet).
    pub locked: bool,
}

/// Buttons are drawn objects.
pub type Button = DrawnObject;

impl DrawnObject {
    /// Its records, with its name, text and place as they are now.
    pub fn records_now(&self) -> Vec<(u16, Vec<u8>)> {
        let mut out = self.records.clone();
        let Some(k) = out.iter().position(|(op, _)| matches!(op, 0x392 | 0x38E)) else {
            return out;
        };
        let p = out[k].1.clone();
        let Some(old) = p
            .get(14..16)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
        else {
            return out;
        };
        if p.len() < 16 + old + 64 {
            return out;
        }
        let mut name: Vec<u8> = crate::text::encode_lmbcs(&self.name);
        name.push(0);
        let mut q = p[..14].to_vec();
        q.extend((name.len() as u16).to_le_bytes());
        q.extend(&name);
        q.extend(&p[16 + old..16 + old + 48]);
        for v in [self.left, self.top, self.right, self.bottom] {
            q.extend(v.to_le_bytes());
        }
        q.extend(&p[16 + old + 64..]);
        if self.kind == DrawnKind::Button {
            let mut text = crate::text::encode_lmbcs(&self.text);
            text.push(0);
            let n = q.len();
            if n >= 2 {
                q[n - 2..].copy_from_slice(&(text.len() as u16).to_le_bytes());
            }
            if let Some(t) = out.get_mut(k + 1).filter(|(op, _)| *op == 0x10D) {
                t.1 = text;
            }
        }
        out[k].1 = q;
        out
    }
}

const BUTTON: [u8; 4] = [0x00, 0x14, 0x22, 0x01];
const SHEET: [u8; 4] = [0x00, 0x02, 0x1a, 0x01];

/// A drawn object's record (0x392): u16 name length at 14, the name, two
/// doubles (scales, 1.0), 32 bytes, then the rectangle (four i32 twips).
fn drawn_props(p: &[u8]) -> Option<(String, [i32; 4])> {
    let n = u16::from_le_bytes(p.get(14..16)?.try_into().ok()?) as usize;
    let name: String = p
        .get(16..16 + n)?
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect();
    let at = 16 + n + 48;
    let r: Vec<i32> = (0..4)
        .map(|k| {
            Some(i32::from_le_bytes(
                p.get(at + 4 * k..at + 4 * k + 4)?.try_into().ok()?,
            ))
        })
        .collect::<Option<_>>()?;
    Some((name, [r[0], r[1], r[2], r[3]]))
}

/// The script modules of a .123 file's records (BOF to EOF), in order.
/// Use [`read_all`] when also inspecting dialogs or drawn objects to parse the records once.
pub fn read_scripts(records: &[u8]) -> Vec<ScriptModule> {
    read_all(records).modules
}

/// The dialog boxes of a .123 file's records (BOF to EOF), in order.
/// Use [`read_all`] when also inspecting modules or drawn objects to parse the records once.
pub fn read_dialogs(records: &[u8]) -> Vec<Dialog> {
    read_all(records).dialogs
}

/// What a .123 file has for LotusScript.
#[derive(Debug, Default)]
pub struct FileScripts {
    pub modules: Vec<ScriptModule>,
    pub dialogs: Vec<Dialog>,
    pub drawn: Vec<DrawnObject>,
    /// How many sheet objects the file has (its sheets, empty ones too).
    pub sheets: usize,
}

/// The script modules, the dialog boxes and the buttons.
///
/// A button is an object `00 14 22 01` (holding its script module) inside
/// its sheet's object (`00 02 1a 01`, the sheets in order); right after it
/// come its drawn record (0x392: name and place) and its text (0x10D).
pub fn read_all(records: &[u8]) -> FileScripts {
    let Some(recs) = pieces(records) else {
        return FileScripts::default();
    };
    let mut out = Vec::new();
    let mut dialogs = Vec::new();
    let mut drawn = Vec::new();
    // Open objects: their class tag, for a range object its text, for a
    // button its number.
    let mut stack: Vec<([u8; 4], Option<String>, Option<usize>)> = Vec::new();
    let mut button_objects = 0;
    let mut sheets = 0usize;
    // The drawn object just closed: its number, its 0x104 record and the
    // record closing it.
    let mut closed: Option<(usize, usize, usize)> = None;
    // Open drawn objects: their number and 0x104 record.
    let mut opened: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < recs.len() {
        let r = recs[k];
        match r.op {
            0x104 => {
                let mut tag = [0u8; 4];
                let n = r.payload.len().min(4);
                tag[..n].copy_from_slice(&r.payload[..n]);
                let button = (tag == BUTTON).then(|| {
                    button_objects += 1;
                    button_objects - 1
                });
                if let Some(b) = button {
                    opened.push((b, k));
                }
                if tag == SHEET {
                    sheets += 1;
                }
                stack.push((tag, None, button));
            }
            // A drawn object's properties, right after its object closes.
            0x380..=0x3FF if closed.is_some_and(|(_, _, at)| at + 1 == k) => {
                let (index, start, _) = closed.take().expect("checked");
                if let Some((name, [left, top, right, bottom])) = drawn_props(r.payload) {
                    let kind = match r.op {
                        0x392 => DrawnKind::Button,
                        0x38E => DrawnKind::Picture,
                        op => DrawnKind::Other(op),
                    };
                    let text = match kind {
                        DrawnKind::Button => recs
                            .get(k + 1)
                            .filter(|n| n.op == 0x10D)
                            .map(|n| {
                                n.payload
                                    .iter()
                                    .take_while(|&&c| c != 0)
                                    .map(|&c| c as char)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    // Its records: the object, the properties, the 0x10D
                    // records after them and the 0x395 closing it (when
                    // there is one: a frame, 0x394, has none).
                    let mut end = k + 1;
                    while recs.get(end).is_some_and(|x| x.op == 0x10D) {
                        end += 1;
                    }
                    if recs.get(end).is_some_and(|x| x.op == 0x395) {
                        end += 1;
                    }
                    let records: Vec<(u16, Vec<u8>)> = recs[start..end]
                        .iter()
                        .map(|x| (x.op, x.payload.to_vec()))
                        .collect();
                    drawn.push(DrawnObject {
                        index,
                        kind,
                        sheet: sheets.saturating_sub(1) as u8,
                        name,
                        text,
                        left,
                        top,
                        right,
                        bottom,
                        records,
                        origin: Some(recs[start].at),
                        key: drawn.len() as u32,
                        locked: false,
                    });
                }
            }
            0x643 => {
                if let Some(top) = stack.last_mut() {
                    let t = r.payload.strip_suffix(&[0]).unwrap_or(r.payload);
                    top.1 = Some(t.iter().map(|&c| c as char).collect());
                }
            }
            0x105 => {
                if let Some((_, _, Some(b))) = stack.pop() {
                    let start = opened.pop().map_or(k, |(_, s)| s);
                    closed = Some((b, start, k));
                }
            }
            0x304 | 0x306 => {
                let events = match recs.get(k + 1) {
                    Some(n) if n.op == 0x307 => events(n.payload),
                    _ => Vec::new(),
                };
                // The source (or the dialog's blob): the 0x10D records after
                // the next 0x305.
                let mut j = k + 1;
                while j < recs.len()
                    && recs[j].op != 0x305
                    && recs[j].op != 0x107
                    && recs[j].op != 0x304
                {
                    j += 1;
                }
                let mut blob = Vec::new();
                if recs.get(j).is_some_and(|x| x.op == 0x305) {
                    j += 1;
                    while j < recs.len() && recs[j].op == 0x10D {
                        blob.extend_from_slice(recs[j].payload);
                        j += 1;
                    }
                }
                if r.op == 0x306 {
                    out.extend(dialog_modules(&blob));
                    dialogs.extend(dialog_layout(&blob));
                } else {
                    let src_len = r
                        .payload
                        .get(4..8)
                        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
                    let button = stack.iter().rev().find_map(|(_, _, b)| *b);
                    let in_button = button.is_some();
                    let range = stack
                        .iter()
                        .rev()
                        .find(|(t, _, _)| *t == [0x00, 0x06, 0x1a, 0x01])
                        .and_then(|(_, text, _)| text.clone());
                    let owner = if let Some(b) = button {
                        ScriptOwner::Object(b)
                    } else if let Some(r) = range {
                        ScriptOwner::Range(r)
                    } else if events.is_empty() {
                        ScriptOwner::Globals
                    } else {
                        ScriptOwner::Document
                    };
                    let source = utf16(&blob[..src_len.min(blob.len())]);
                    if !source.trim().is_empty() || in_button {
                        out.push(ScriptModule {
                            owner,
                            events,
                            source,
                        });
                    }
                }
                k = j;
                continue;
            }
            _ => {}
        }
        k += 1;
    }
    FileScripts {
        modules: out,
        dialogs,
        drawn,
        sheets,
    }
}

/// The modules in a dialog box's blob: each source follows its length in
/// bytes (u32) and comes after its owner's name.
fn dialog_modules(b: &[u8]) -> Vec<ScriptModule> {
    let marker: Vec<u8> = "'++LotusScript Development Environment:"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    // The dialog's name: a u32 count of characters at 12, then the name.
    let dialog = b
        .get(12..16)
        .map(|n| u32::from_le_bytes(n.try_into().unwrap()) as usize)
        .and_then(|n| b.get(16..16 + 2 * n.saturating_sub(1)))
        .map(utf16)
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut i = 0;
    let mut prev = 0;
    while let Some(off) = b[i..]
        .windows(marker.len())
        .position(|w| w == marker.as_slice())
    {
        let at = i + off;
        let Some(len) = at
            .checked_sub(4)
            .and_then(|p| b.get(p..at))
            .map(|x| u32::from_le_bytes(x.try_into().unwrap()) as usize)
        else {
            break;
        };
        if len % 2 != 0 || at + len > b.len() {
            i = at + marker.len();
            continue;
        }
        let owner_name = last_string(&b[prev..at - 4]);
        let control = match &owner_name {
            Some(n) if *n != dialog => Some(n.clone()),
            _ => None,
        };
        out.push(ScriptModule {
            owner: ScriptOwner::Dialog {
                dialog: dialog.clone(),
                control,
            },
            events: Vec::new(),
            source: utf16(&b[at..at + len]),
        });
        prev = at + len;
        i = at + len;
    }
    out
}

/// The last run of printable UTF-16 text (3 characters or more) in `b`.
fn last_string(b: &[u8]) -> Option<String> {
    let mut best = None;
    let mut k = 0;
    while k + 1 < b.len() {
        let start = k;
        let mut s = String::new();
        while k + 1 < b.len() && b[k + 1] == 0 && (0x20..0x7F).contains(&b[k]) {
            s.push(b[k] as char);
            k += 2;
        }
        if s.len() >= 3 {
            best = Some(s);
        }
        if k == start {
            k += 1;
        }
    }
    best
}

/// The kind of a dialog box control (the classes of LotusScript's dialog
/// editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlClass {
    CommandButton,
    CheckBox,
    OptionButton,
    TextBox,
    ComboBox,
    ListBox,
    Label,
    Frame,
    Image,
    /// A class not decoded: the first two bytes of its class id.
    Other(u16),
}

impl ControlClass {
    fn from_id(id: u16) -> ControlClass {
        match id {
            0x38a0 => ControlClass::CommandButton,
            0x38a5 => ControlClass::CheckBox,
            0x38aa => ControlClass::OptionButton,
            0x38c8 => ControlClass::TextBox,
            0x38c3 => ControlClass::ComboBox,
            0x38be => ControlClass::ListBox,
            0x38b9 => ControlClass::Label,
            0x38b4 => ControlClass::Frame,
            0x38af => ControlClass::Image,
            n => ControlClass::Other(n),
        }
    }
    /// LotusScript's name for the class (TypeName gives it in capitals).
    pub fn script_name(self) -> &'static str {
        match self {
            ControlClass::CommandButton => "LotusCommandButton",
            ControlClass::CheckBox => "LotusCheckBox",
            ControlClass::OptionButton => "LotusOptionButton",
            ControlClass::TextBox => "LotusTextBox",
            ControlClass::ComboBox => "LotusComboBox",
            ControlClass::ListBox => "LotusListBox",
            ControlClass::Label => "LotusLabel",
            ControlClass::Frame => "LotusFrame",
            ControlClass::Image => "LotusImage",
            ControlClass::Other(_) => "LotusControl",
        }
    }
}

/// A control of a dialog box. Positions are in twips; a control inside
/// a frame is placed relative to the frame, as LotusScript reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct DialogControl {
    pub name: String,
    pub class: ControlClass,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// The caption, or a text box's text.
    pub caption: String,
    pub tab_index: u32,
    pub tab_stop: bool,
    /// A command button pressed by Enter / by Esc.
    pub default: bool,
    pub cancel: bool,
    /// The frame it is inside: an index into the dialog's controls.
    pub frame: Option<usize>,
}

/// A dialog box made with the dialog editor (LotusDialog).
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub name: String,
    pub caption: String,
    /// Its place on the screen and its size, in twips.
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// The controls in file order.
    pub controls: Vec<DialogControl>,
}

impl Dialog {
    /// The controls in tab order (as its Controls collection has them).
    pub fn tab_order(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.controls.len()).collect();
        v.sort_by_key(|&i| self.controls[i].tab_index);
        v
    }
}

const CLASS_TAIL: [u8; 14] = [
    0x13, 0x29, 0xed, 0x2e, 0x69, 0x10, 0xbf, 0x5d, 0x00, 0xdd, 0x01, 0x11, 0x86, 0xb7,
];

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    b.get(i..i + 4)
        .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
}

/// One item of a dialog blob (the dialog or a control): where its header
/// starts, its name, its class id and where its class id is.
struct Item {
    start: usize,
    name: String,
    class: u16,
    at: usize,
}

/// The layout of a dialog box from its blob (docs/format-notes.md,
/// "Dialog box layout"). Each item is: [u32 index, u32 name length, name]
/// (the dialog's name is in the blob's header), a 16-byte class id, u32 12,
/// a u32, the script's source and compiled code (each after its length),
/// u32 n and n more u32s, u32 id, the rectangle (left, top, right,
/// bottom), 7 u32s, the caption, u32 0, u32 tab stop, u32 tab index...
/// A command button's record ends with its Default and Cancel flags; a
/// frame's with the number of controls after it that are inside it.
pub fn dialog_layout(b: &[u8]) -> Option<Dialog> {
    if u32_at(b, 0)? != 8 {
        return None;
    }
    let n = u32_at(b, 12)? as usize;
    let dname = utf16(b.get(16..16 + 2 * n.saturating_sub(1))?);
    if dname.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    let mut i = 0;
    while let Some(off) = b
        .get(i..)
        .and_then(|r| r.windows(CLASS_TAIL.len()).position(|w| w == CLASS_TAIL))
    {
        let g = i + off - 2;
        i = i + off + 1;
        if u32_at(b, g + 16) != Some(12) {
            continue;
        }
        let class = u16::from_le_bytes([b[g], b[g + 1]]);
        if items.is_empty() && class == 0x3415 {
            items.push(Item {
                start: g,
                name: dname.clone(),
                class,
                at: g,
            });
            continue;
        }
        // The name before: u32 index, u32 length (with the NUL), UTF-16.
        let found = (2..80usize).find_map(|n| {
            let s = g.checked_sub(2 * n)?;
            (s >= 8 && u32_at(b, s - 4)? as usize == n).then(|| (s - 8, utf16(&b[s..g - 2])))
        });
        if let Some((start, name)) = found {
            items.push(Item {
                start,
                name,
                class,
                at: g,
            });
        }
    }
    let mut dialog = None;
    let mut controls: Vec<DialogControl> = Vec::new();
    let mut frames: Vec<(usize, u32)> = Vec::new();
    for (k, it) in items.iter().enumerate() {
        let end = items.get(k + 1).map_or(b.len(), |n| n.start);
        let mut q = it.at + 24;
        let src = u32_at(b, q)? as usize;
        q += 4 + src;
        let code = u32_at(b, q)? as usize;
        q += 4 + code;
        let extra = u32_at(b, q)? as usize;
        q += 4 + 4 * extra.min(8) + 4;
        let r: Vec<i32> = (0..4)
            .map(|t| u32_at(b, q + 4 * t).map(|x| x as i32))
            .collect::<Option<_>>()?;
        q += 16 + 28;
        let cn = u32_at(b, q)? as usize;
        let caption = utf16(b.get(q + 4..q + 4 + 2 * cn.saturating_sub(1))?);
        q += 4 + 2 * cn;
        let (left, top, width, height) = (r[0], r[1], r[2] - r[0], r[3] - r[1]);
        if k == 0 {
            if it.class != 0x3415 {
                return None;
            }
            dialog = Some(Dialog {
                name: it.name.clone(),
                caption,
                left,
                top,
                width,
                height,
                controls: Vec::new(),
            });
            continue;
        }
        let class = ControlClass::from_id(it.class);
        let flag16 = |back: usize| {
            end.checked_sub(back)
                .and_then(|p| b.get(p..p + 2))
                .is_some_and(|x| x != [0, 0])
        };
        let (default, cancel) = if class == ControlClass::CommandButton {
            (flag16(8), flag16(6))
        } else {
            (false, false)
        };
        let idx = controls.len();
        // The innermost open frame that still has room holds it.
        let frame = loop {
            match frames.last_mut() {
                Some((_, 0)) => {
                    frames.pop();
                }
                Some((f, left)) => {
                    *left -= 1;
                    break Some(*f);
                }
                None => break None,
            }
        };
        if class == ControlClass::Frame {
            let count = end.checked_sub(4).and_then(|p| u32_at(b, p)).unwrap_or(0);
            frames.push((idx, count.min(64)));
        }
        controls.push(DialogControl {
            name: it.name.clone(),
            class,
            left,
            top,
            width,
            height,
            caption,
            tab_stop: u32_at(b, q + 4).is_some_and(|x| x != 0),
            tab_index: u32_at(b, q + 8).unwrap_or(0),
            default,
            cancel,
            frame,
        });
    }
    let mut d = dialog?;
    d.controls = controls;
    Some(d)
}
