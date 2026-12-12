//! 1-2-3 Classic: the slash menu (`/` or `<` in READY mode), driven by a
//! macro's keystrokes, e.g. `/REA1..B5~` (Range Erase) or `/C~D1~` (Copy).
//!
//! The menus and their order are 1-2-3 Release 9.8's own, from the menu
//! text in classen.dll (type-303 string tables 3-16); prompts use its
//! wording. A menu item is chosen by its first character, or by moving the
//! highlight ({RIGHT}, {LEFT}, {HOME}, {END}) and pressing ENTER (`~`).
//! {ESC} backs out one level.
//!
//! Range prompts work as in 1-2-3: commands that act on a range start
//! with the cell pointer anchored (ENTER takes the current cell, arrow
//! keys stretch the range); "TO" prompts start unanchored (arrow keys move
//! the pointer; `.` anchors). Typed text (an address, range or range name)
//! replaces the highlighted range. When the command ends, the cell pointer
//! goes back to where it was.
//!
//! Commands that only change the screen (Titles, Window, Status, Recalc,
//! Zero, Group, global protection) are accepted and do nothing. /Print
//! is in [`crate::print`]. The rest of File, Graph, System and the rest
//! of Data are not supported yet and stop the macro with a message naming
//! the command.

use super::{ErrorKind, Mode, Runner};
use crate::Host;
use lotus_calc::commands::{self, SortKey};
use lotus_calc::Value;
use lotus_file::{Address, Block, Cell, LabelPrefix, NumberFormat};

/// What a menu item does.
#[derive(Debug, PartialEq)]
pub(crate) enum Node {
    Menu(&'static [Item]),
    Do(Action),
    /// Display-only: accepted, no effect here.
    Ignore,
    /// Not supported yet.
    Unsupported,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Item {
    name: &'static str,
    node: Node,
}

pub(crate) const fn m(name: &'static str, items: &'static [Item]) -> Item {
    Item {
        name,
        node: Node::Menu(items),
    }
}
pub(crate) const fn d(name: &'static str, a: Action) -> Item {
    Item {
        name,
        node: Node::Do(a),
    }
}
pub(crate) const fn ig(name: &'static str) -> Item {
    Item {
        name,
        node: Node::Ignore,
    }
}
pub(crate) const fn un(name: &'static str) -> Item {
    Item {
        name,
        node: Node::Unsupported,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Copy,
    Move,
    /// Range Format / Worksheet Global Format: the Release 2 format code
    /// (None = Reset), and whether it asks for decimal places.
    Format(Option<u8>, bool),
    Label(LabelPrefix),
    Erase,
    NameCreate,
    NameDelete,
    /// Range Name Labels: the direction of the named cell from its label.
    NameLabels(i8, i8),
    NameReset,
    NameTable,
    Protect(bool),
    Value,
    Transpose,
    InsertCols,
    InsertRows,
    /// Worksheet Insert Sheet; true = After.
    InsertSheets(bool),
    DeleteCols,
    DeleteRows,
    DeleteSheets,
    ColWidth,
    ColReset,
    ColHide,
    ColDisplay,
    ColRangeWidth,
    ColRangeReset,
    GlobalColWidth,
    GlobalLabel(LabelPrefix),
    Iteration,
    PageBreak,
    EraseAll,
    Fill,
    SortRange,
    SortKey(usize),
    SortReset,
    SortGo,
    FileRetrieve,
    FileSave,
    /// File Xtract; true = Values.
    FileExtract(bool),
    /// The answer to "the file exists": Cancel, Replace or Backup.
    Existing(crate::files::Existing),
    /// Leave the menu (Quit No, Data Sort Quit, Range Name Table's Quit...).
    Ready,
    QuitSession,
    /// A /Print command.
    Print(crate::print::P),
}

use Action as A;

const DATE: &[Item] = &[
    d("1 (DD-MMM-YY)", A::Format(Some(0x72), false)),
    d("2 (DD-MMM)", A::Format(Some(0x73), false)),
    d("3 (MMM-YY)", A::Format(Some(0x74), false)),
    d("4 (Long Intn'l)", A::Format(Some(0x79), false)),
    d("5 (Short Intn'l)", A::Format(Some(0x7A), false)),
    m(
        "Time",
        &[
            d("1 (HH:MM:SS AM/PM)", A::Format(Some(0x77), false)),
            d("2 (HH:MM AM/PM)", A::Format(Some(0x78), false)),
            d("3 (Long Intn'l)", A::Format(Some(0x7B), false)),
            d("4 (Short Intn'l)", A::Format(Some(0x7C), false)),
        ],
    ),
];

const OTHER_FORMAT: &[Item] = &[
    d("Automatic", A::Format(Some(0x7E), false)),
    // The negative-colour and parentheses flags are not decoded yet.
    m("Color", &[un("Negative"), un("Reset")]),
    d("Label", A::Format(Some(0x7D), false)),
    m("Parentheses", &[un("Yes"), un("No")]),
];

macro_rules! formats {
    ($($extra:expr),*) => {
        &[
            d("Fixed", A::Format(Some(0x00), true)),
            d("Sci", A::Format(Some(0x10), true)),
            d("Currency", A::Format(Some(0x20), true)),
            d(",", A::Format(Some(0x40), true)),
            d("General", A::Format(Some(0x71), false)),
            d("+/-", A::Format(Some(0x70), false)),
            d("Percent", A::Format(Some(0x30), true)),
            m("Date", DATE),
            d("Text", A::Format(Some(0x75), false)),
            d("Hidden", A::Format(Some(0x76), false)),
            m("Other", OTHER_FORMAT),
            $($extra),*
        ]
    };
}

const ALIGN: [(&str, LabelPrefix); 3] = [
    ("Left", LabelPrefix::Left),
    ("Right", LabelPrefix::Right),
    ("Center", LabelPrefix::Center),
];

const GLOBAL: &[Item] = &[
    m("Format", formats!()),
    m(
        "Label",
        &[
            d(ALIGN[0].0, A::GlobalLabel(ALIGN[0].1)),
            d(ALIGN[1].0, A::GlobalLabel(ALIGN[1].1)),
            d(ALIGN[2].0, A::GlobalLabel(ALIGN[2].1)),
        ],
    ),
    d("Col-Width", A::GlobalColWidth),
    m("Prot", &[ig("Enable"), ig("Disable")]),
    m("Zero", &[ig("No"), ig("Yes"), un("Label")]),
    m(
        "Recalc",
        &[
            ig("Natural"),
            ig("Columnwise"),
            ig("Rowwise"),
            ig("Automatic"),
            ig("Manual"),
            d("Iteration", A::Iteration),
        ],
    ),
    un("Default"),
    m("Group", &[ig("Disable"), ig("Enable")]),
];

const WORKSHEET: &[Item] = &[
    m("Global", GLOBAL),
    m(
        "Insert",
        &[
            d("Column", A::InsertCols),
            d("Row", A::InsertRows),
            m(
                "Sheet",
                &[
                    d("Before", A::InsertSheets(false)),
                    d("After", A::InsertSheets(true)),
                ],
            ),
        ],
    ),
    m(
        "Delete",
        &[
            d("Column", A::DeleteCols),
            d("Row", A::DeleteRows),
            d("Sheet", A::DeleteSheets),
            un("File"),
        ],
    ),
    m(
        "Column",
        &[
            d("Set-Width", A::ColWidth),
            d("Reset-Width", A::ColReset),
            d("Hide", A::ColHide),
            d("Display", A::ColDisplay),
            m(
                "Column-Range",
                &[
                    d("Set-Width", A::ColRangeWidth),
                    d("Reset-Width", A::ColRangeReset),
                ],
            ),
        ],
    ),
    m("Erase", &[d("No", A::Ready), d("Yes", A::EraseAll)]),
    m(
        "Titles",
        &[ig("Both"), ig("Horizontal"), ig("Vertical"), ig("Clear")],
    ),
    m(
        "Window",
        &[
            ig("Horizontal"),
            ig("Vertical"),
            ig("Sync"),
            ig("Unsync"),
            ig("Clear"),
            m("Map", &[ig("Enable"), ig("Disable")]),
            ig("Perspective"),
            ig("Graph"),
            m("Display", &[ig("1"), ig("2")]),
        ],
    ),
    ig("Status"),
    d("Page", A::PageBreak),
    m("Hide", &[un("Enable"), un("Disable")]),
    un("Learn"),
    un("Xgrid"),
];

const RANGE: &[Item] = &[
    m("Format", formats!(d("Reset", A::Format(None, false)))),
    m(
        "Label",
        &[
            d(ALIGN[0].0, A::Label(ALIGN[0].1)),
            d(ALIGN[1].0, A::Label(ALIGN[1].1)),
            d(ALIGN[2].0, A::Label(ALIGN[2].1)),
        ],
    ),
    d("Erase", A::Erase),
    m(
        "Name",
        &[
            d("Create", A::NameCreate),
            d("Delete", A::NameDelete),
            m(
                "Labels",
                &[
                    d("Right", A::NameLabels(0, 1)),
                    d("Down", A::NameLabels(1, 0)),
                    d("Left", A::NameLabels(0, -1)),
                    d("Up", A::NameLabels(-1, 0)),
                ],
            ),
            d("Reset", A::NameReset),
            d("Table", A::NameTable),
            un("Note"),
            un("Undefine"),
        ],
    ),
    un("Justify"),
    d("Prot", A::Protect(true)),
    d("Unprot", A::Protect(false)),
    un("Input"),
    d("Value", A::Value),
    d("Trans", A::Transpose),
    un("Search"),
];

const SORT: &[Item] = &[
    d("Data-Range", A::SortRange),
    d("Primary-Key", A::SortKey(0)),
    d("Secondary-Key", A::SortKey(1)),
    un("Extra-Key"),
    d("Reset", A::SortReset),
    d("Go", A::SortGo),
    d("Quit", A::Ready),
];

const DATA: &[Item] = &[
    d("Fill", A::Fill),
    un("Table"),
    m("Sort", SORT),
    un("Query"),
    un("Distribution"),
    un("Matrix"),
    un("Regression"),
    un("Parse"),
    un("External"),
];

const FILE: &[Item] = &[
    d("Retrieve", A::FileRetrieve),
    d("Save", A::FileSave),
    un("Combine"),
    m(
        "Xtract",
        &[
            d("Formulas", A::FileExtract(false)),
            d("Values", A::FileExtract(true)),
        ],
    ),
    un("Erase"),
    un("List"),
    un("Import"),
    un("Dir"),
    un("New"),
    un("Open"),
    un("Admin"),
];

/// Asked when the file being saved exists (classen.dll table 8).
const EXISTING: &[Item] = &[
    d("Cancel", A::Existing(crate::files::Existing::Cancel)),
    d("Replace", A::Existing(crate::files::Existing::Replace)),
    d("Backup", A::Existing(crate::files::Existing::Backup)),
];

pub(crate) const MAIN: &[Item] = &[
    m("Worksheet", WORKSHEET),
    m("Range", RANGE),
    d("Copy", A::Copy),
    d("Move", A::Move),
    m("File", FILE),
    m("Print", crate::print::PRINT),
    un("Graph"),
    m("Data", DATA),
    un("System"),
    m("Quit", &[d("No", A::Ready), d("Yes", A::QuitSession)]),
];

/// Settings 1-2-3 remembers between commands (it saves them in the file).
#[derive(Debug, Clone, Default)]
pub(crate) struct Settings {
    pub(crate) sort_range: Option<Block>,
    /// Sort keys by number (1 = primary): the key column's cell and
    /// whether it sorts ascending.
    pub(crate) sort_keys: std::collections::BTreeMap<u8, (Address, bool)>,
    pub(crate) fill_range: Option<Block>,
    pub(crate) fill: Option<(f64, f64, f64)>,
    /// Worksheet Global Label: the prefix for labels typed without one.
    pub(crate) label_prefix: Option<LabelPrefix>,
    /// /Print's settings and open print file.
    pub(crate) print: crate::print::PrintSettings,
}

#[derive(Debug, Clone, PartialEq)]
enum Input {
    Range(Block),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Prompt {
    Range {
        text: &'static str,
        anchor: Option<Address>,
        typed: String,
        /// A remembered range shown until something is typed or moved.
        default: Option<Block>,
    },
    Text {
        text: &'static str,
        typed: String,
        default: String,
    },
}

/// A menu session, from `/` until the command ends.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Classic {
    /// The menus entered, with the chosen item's name.
    path: Vec<(&'static [Item], &'static str)>,
    items: &'static [Item],
    highlight: usize,
    /// Running a command: what it does, its answers so far, the prompt.
    command: Option<(Action, Vec<Input>, Prompt)>,
    /// Where the cell pointer was when the menu opened.
    pub(crate) origin: Address,
    /// A save waiting for the Cancel/Replace/Backup answer: the file name,
    /// and for File Xtract the range and whether to save values.
    pending_save: Option<(String, Option<(Block, bool)>)>,
    /// A Release 1A /X command: its letter (once typed), the answers so
    /// far and the text being typed.
    x: Option<(Option<char>, Vec<String>, String)>,
}

impl Classic {
    pub(crate) fn new(origin: Address) -> Self {
        Classic {
            path: Vec::new(),
            items: MAIN,
            highlight: 0,
            command: None,
            origin,
            x: None,
            pending_save: None,
        }
    }

    fn command_name(&self, last: &str) -> String {
        let mut s = String::from("/");
        for (_, n) in &self.path {
            s.push_str(n);
            s.push(' ');
        }
        s.push_str(last);
        s
    }
}

/// The keys the menu handles itself.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Key {
    Char(char),
    Enter,
    Esc,
    Backspace,
    /// Highlight movement in a menu: LEFT/RIGHT/HOME/END.
    Left,
    Right,
    First,
    Last,
}

/// What the control panel shows while the Classic menu is open.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuView {
    /// The commands chosen so far, e.g. "/Range Format".
    pub path: String,
    /// The menu's items and the highlighted one (empty while a command
    /// is asking for something).
    pub items: Vec<&'static str>,
    pub highlight: usize,
    /// The command's question and what has been typed (or the default).
    pub prompt: Option<(String, String)>,
    /// The range a range prompt is pointing at.
    pub range: Option<Block>,
}

impl<H: Host> Runner<'_, H> {
    /// The control panel's contents, when the Classic menu is open.
    pub fn menu_view(&self) -> Option<MenuView> {
        let Mode::Menu(c) = &self.mode else {
            return None;
        };
        let mut path = String::from("/");
        path.push_str(&c.path.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(" "));
        let mut v = MenuView {
            path,
            items: Vec::new(),
            highlight: c.highlight,
            prompt: None,
            range: None,
        };
        if let Some((_, _, p)) = &c.command {
            match p {
                Prompt::Range {
                    text,
                    anchor,
                    typed,
                    default,
                } => {
                    let range = match (anchor, default) {
                        (Some(a), _) => Block::new(*a, self.pointer),
                        (None, Some(d)) => *d,
                        (None, None) => Block::new(self.pointer, self.pointer),
                    };
                    let shown = if typed.is_empty() {
                        range_text(range)
                    } else {
                        typed.clone()
                    };
                    v.prompt = Some((text.to_string(), shown));
                    v.range = Some(range);
                }
                Prompt::Text {
                    text,
                    typed,
                    default,
                } => {
                    let shown = if typed.is_empty() { default } else { typed };
                    v.prompt = Some((text.to_string(), shown.clone()));
                }
            }
        } else if let Some((letter, _, typed)) = &c.x {
            v.prompt = Some((
                format!("/X{}", letter.map(String::from).unwrap_or_default()),
                typed.clone(),
            ));
        } else {
            v.items = c.items.iter().map(|i| i.name).collect();
        }
        Some(v)
    }

    pub(crate) fn classic(&mut self) -> &mut Classic {
        match &mut self.mode {
            Mode::Menu(c) => c,
            _ => unreachable!("not in a menu"),
        }
    }

    /// Whether the menu is showing a range prompt (arrow keys then move the
    /// cell pointer instead of the highlight).
    pub(crate) fn in_range_prompt(&self) -> bool {
        matches!(&self.mode, Mode::Menu(c) if matches!(c.command, Some((_, _, Prompt::Range { .. }))))
    }

    pub(crate) fn in_text_prompt(&self) -> bool {
        matches!(&self.mode, Mode::Menu(c) if matches!(c.command, Some((_, _, Prompt::Text { .. }))))
    }

    /// Any arrow-key movement in a range prompt: a remembered default range
    /// gives way to pointing.
    pub(crate) fn pointer_moved_in_prompt(&mut self) {
        if let Some((_, _, Prompt::Range { default, typed, .. })) = &mut self.classic().command {
            *default = None;
            typed.clear();
        }
    }

    pub(crate) fn menu_key(&mut self, key: Key) -> Result<(), ErrorKind> {
        if self.classic().command.is_some() {
            return self.prompt_key(key);
        }
        if self.classic().x.is_some() {
            return self.x_key(key);
        }
        let c = self.classic();
        if c.path.is_empty() && matches!(key, Key::Char('x' | 'X')) {
            c.x = Some((None, Vec::new(), String::new()));
            return Ok(());
        }
        match key {
            Key::Char(ch) => {
                let ch = ch.to_ascii_lowercase();
                let found = c.items.iter().position(|it| {
                    it.name
                        .chars()
                        .next()
                        .is_some_and(|f| f.to_ascii_lowercase() == ch)
                });
                match found {
                    Some(i) => self.choose(i),
                    None => {
                        // 1-2-3 beeps and stays in the menu.
                        self.host.beep(1);
                        Ok(())
                    }
                }
            }
            Key::Enter => {
                let i = c.highlight;
                self.choose(i)
            }
            Key::Esc | Key::Backspace => {
                match c.path.pop() {
                    Some((items, _)) => {
                        c.items = items;
                        c.highlight = 0;
                    }
                    None => self.mode = Mode::Ready,
                }
                Ok(())
            }
            Key::Left => {
                c.highlight = (c.highlight + c.items.len() - 1) % c.items.len();
                Ok(())
            }
            Key::Right => {
                c.highlight = (c.highlight + 1) % c.items.len();
                Ok(())
            }
            Key::First => {
                c.highlight = 0;
                Ok(())
            }
            Key::Last => {
                c.highlight = c.items.len() - 1;
                Ok(())
            }
        }
    }

    /// The Release 1A macro commands, still accepted by 1-2-3 9:
    /// /XIcondition~ ({IF}), /XGlocation~ ({BRANCH}), /XClocation~ (a
    /// subroutine call), /XR ({RETURN}), /XQ ({QUIT}), /XMlocation~
    /// ({MENUBRANCH}), /XNmessage~location~ ({GETNUMBER}) and
    /// /XLmessage~location~ ({GETLABEL}).
    fn x_key(&mut self, key: Key) -> Result<(), ErrorKind> {
        let invalid = || ErrorKind::Command {
            command: "/X".into(),
            message: "Invalid /X command in macro".into(),
        };
        let c = self.classic();
        let (op, parts, buf) = c.x.as_mut().expect("in /X");
        let Some(letter) = *op else {
            let Key::Char(ch) = key else {
                return Err(invalid());
            };
            let ch = ch.to_ascii_uppercase();
            if !"ICGRQMNL".contains(ch) {
                return Err(invalid());
            }
            *op = Some(ch);
            return if matches!(ch, 'R' | 'Q') {
                self.run_x(ch, Vec::new())
            } else {
                Ok(())
            };
        };
        match key {
            Key::Char(ch) => buf.push(ch),
            Key::Backspace => {
                buf.pop();
            }
            Key::Esc => buf.clear(),
            Key::Enter => {
                parts.push(std::mem::take(buf));
                let needed = if matches!(letter, 'N' | 'L') { 2 } else { 1 };
                if parts.len() == needed {
                    let parts = std::mem::take(parts);
                    return self.run_x(letter, parts);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn run_x(&mut self, letter: char, parts: Vec<String>) -> Result<(), ErrorKind> {
        // /X commands leave the menu without moving the cell pointer.
        self.mode = Mode::Ready;
        match letter {
            'I' => self.command("IF", &parts),
            'G' => self.command("BRANCH", &parts),
            'C' => self.call_subroutine(&parts[0], Vec::new()),
            'R' => self.command("RETURN", &[]),
            'Q' => self.command("QUIT", &[]),
            'M' => self.command("MENUBRANCH", &parts),
            'N' => self.command("GETNUMBER", &parts),
            _ => self.command("GETLABEL", &parts),
        }
    }

    fn choose(&mut self, i: usize) -> Result<(), ErrorKind> {
        let c = self.classic();
        let item = &c.items[i];
        match &item.node {
            Node::Menu(sub) => {
                c.path.push((c.items, item.name));
                c.items = sub;
                c.highlight = 0;
                Ok(())
            }
            Node::Ignore => {
                self.finish();
                Ok(())
            }
            Node::Unsupported => Err(ErrorKind::Unsupported(format!(
                "the 1-2-3 Classic command {}",
                c.command_name(item.name)
            ))),
            Node::Do(a) => {
                let a = *a;
                let name = item.name;
                c.path.push((c.items, name));
                self.advance(a, Vec::new())
            }
        }
    }

    /// Where /Print goes after a command: into the Printer/File/Encoded
    /// menu after choosing one, out after Quit, back from Options after
    /// Options Quit, else back to the Options or Printer menu it was in.
    fn print_menu_after(&mut self, p: crate::print::P) {
        use crate::print::{OPTIONS, P as Pr, TARGET};
        let is = |items: &[Item], m: &[Item]| std::ptr::eq(items.as_ptr(), m.as_ptr());
        if p == Pr::Quit {
            self.finish();
            return;
        }
        let c = self.classic();
        c.command = None;
        c.highlight = 0;
        if let Pr::Target(_) = p {
            c.items = TARGET;
            return;
        }
        while let Some((items, _)) = c.path.pop() {
            let stop = is(items, TARGET) || (p != Pr::Back && is(items, OPTIONS));
            if stop {
                c.items = items;
                return;
            }
        }
        self.finish();
    }

    /// Leave the menu; the cell pointer returns to where it was.
    fn finish(&mut self) {
        if let Mode::Menu(c) = std::mem::replace(&mut self.mode, Mode::Ready) {
            self.pointer = c.origin;
        }
    }

    /// Ask the next question of `a`, or run it when all are answered.
    fn advance(&mut self, a: Action, inputs: Vec<Input>) -> Result<(), ErrorKind> {
        let origin = self.classic().origin;
        self.pointer = origin;
        match self.next_prompt(a, &inputs) {
            Some(p) => {
                self.classic().command = Some((a, inputs, p));
                Ok(())
            }
            None => {
                let back_to_sort = matches!(a, A::SortRange | A::SortKey(_) | A::SortReset);
                self.perform(a, inputs)?;
                if let A::Print(p) = a {
                    if matches!(self.mode, Mode::Menu(_)) {
                        self.print_menu_after(p);
                        self.pointer = origin;
                    }
                    return Ok(());
                }
                let asking = matches!(&self.mode, Mode::Menu(c) if c.pending_save.is_some());
                if asking {
                    let c = self.classic();
                    c.command = None;
                    c.items = EXISTING;
                    c.highlight = 0;
                    self.pointer = origin;
                } else if back_to_sort && matches!(self.mode, Mode::Menu(_)) {
                    let c = self.classic();
                    c.command = None;
                    c.path.pop(); // the action's own entry
                    c.items = SORT;
                    c.highlight = 0;
                    self.pointer = origin;
                } else {
                    self.finish();
                }
                Ok(())
            }
        }
    }

    fn range_prompt(&self, text: &'static str, anchored: bool, default: Option<Block>) -> Prompt {
        Prompt::Range {
            text,
            anchor: (anchored && default.is_none()).then_some(self.pointer),
            typed: String::new(),
            default,
        }
    }

    fn text_prompt(text: &'static str, default: impl Into<String>) -> Prompt {
        Prompt::Text {
            text,
            typed: String::new(),
            default: default.into(),
        }
    }

    fn next_prompt(&self, a: Action, inputs: &[Input]) -> Option<Prompt> {
        let n = inputs.len();
        let range = |text, anchored| Some(self.range_prompt(text, anchored, None));
        let global = matches!(
            self.mode,
            Mode::Menu(ref c) if c.path.first().is_some_and(|(_, n)| *n == "Worksheet")
        );
        let width = self.column_width(self.pointer).to_string();
        match (a, n) {
            (A::Copy, 0) => range("Enter range to copy FROM:", true),
            (A::Copy, 1) => range("Enter range to copy TO:", false),
            (A::Move, 0) => range("Enter range to move FROM:", true),
            (A::Move, 1) => range("Enter range to move TO:", false),
            (A::Value, 0) => range("Enter range to copy FROM:", true),
            (A::Value, 1) => range("Enter range to copy TO:", false),
            (A::Transpose, 0) => range("Enter FROM range for transpose:", true),
            (A::Transpose, 1) => range("Enter TO range for transpose:", false),
            (A::Format(_, true), 0) => Some(Self::text_prompt(
                "Enter number of decimal places (0..15):",
                "2",
            )),
            (A::Format(_, dec), k) if !global && k == usize::from(dec) => {
                range("Enter range to format:", true)
            }
            (A::Label(_), 0) => range("Enter label range:", true),
            (A::Erase, 0) => range("Enter range to erase:", true),
            (A::FileRetrieve, 0) => Some(Self::text_prompt("Enter name of file to retrieve:", "")),
            (A::FileSave, 0) => Some(Self::text_prompt(
                "Enter name of file to save:",
                self.file_name.clone().unwrap_or_default(),
            )),
            (A::FileExtract(_), 0) => {
                Some(Self::text_prompt("Enter name of file to extract to:", ""))
            }
            (A::FileExtract(_), 1) => range("Enter extract range:", true),
            (A::NameCreate, 0) => Some(Self::text_prompt("Enter name:", "")),
            (A::NameCreate, 1) => {
                let existing = match &inputs[0] {
                    Input::Text(t) => self.wb.name(t).map(|r| Block::new(r.start, r.end)),
                    _ => None,
                };
                Some(self.range_prompt("Enter range:", true, existing))
            }
            (A::NameDelete, 0) => Some(Self::text_prompt("Enter name to delete:", "")),
            (A::NameLabels(..), 0) => range("Enter label range:", true),
            (A::NameTable, 0) => range("Enter range for name table:", false),
            (A::Protect(true), 0) => range("Enter range to protect:", true),
            (A::Protect(false), 0) => range("Enter range to unprotect:", true),
            (A::InsertCols, 0) => range("Enter column insert range:", true),
            (A::InsertRows, 0) => range("Enter row insert range:", true),
            (A::InsertSheets(_), 0) => Some(Self::text_prompt(
                "Enter number of worksheets to insert:",
                "1",
            )),
            (A::DeleteCols, 0) => range("Enter range of columns to delete:", true),
            (A::DeleteRows, 0) => range("Enter range of rows to delete:", true),
            (A::DeleteSheets, 0) => range("Enter range of worksheets to delete:", true),
            (A::ColWidth, 0) => Some(Self::text_prompt("Enter column width (1..240):", width)),
            (A::ColHide, 0) => range("Specify columns to hide:", true),
            (A::ColDisplay, 0) => range("Specify hidden columns to redisplay:", true),
            (A::ColRangeWidth, 0) => range("Enter range for column-width change:", true),
            (A::ColRangeWidth, 1) => Some(Self::text_prompt("Enter column width (1..240):", width)),
            (A::ColRangeReset, 0) => range("Enter range of columns to reset:", true),
            (A::GlobalColWidth, 0) => {
                let w = self
                    .wb
                    .sheets
                    .get(self.pointer.sheet as usize)
                    .and_then(|s| s.default_col_width)
                    .unwrap_or(9);
                Some(Self::text_prompt(
                    "Enter global column width (1..240):",
                    w.to_string(),
                ))
            }
            (A::Iteration, 0) => Some(Self::text_prompt("Enter iteration count (1..50):", "1")),
            (A::Fill, 0) => {
                Some(self.range_prompt("Enter fill range:", true, self.classic_settings.fill_range))
            }
            (A::Fill, 1..=3) => {
                // Release 3's defaults; 1-2-3 9 may differ for Stop.
                let (start, step, stop) = self.classic_settings.fill.unwrap_or((0.0, 1.0, 8191.0));
                let (text, v) = match n {
                    1 => ("Start:", start),
                    2 => ("Step:", step),
                    _ => ("Stop:", stop),
                };
                Some(Self::text_prompt(
                    text,
                    lotus_file::formula::format_number(v),
                ))
            }
            (A::Print(p), n) => {
                let (text, default, range) = self.print_prompt(p, n)?;
                Some(match default {
                    Some(d) => Self::text_prompt(text, d),
                    None => self.range_prompt(text, true, range),
                })
            }
            (A::SortRange, 0) => {
                Some(self.range_prompt("Enter data range:", true, self.classic_settings.sort_range))
            }
            (A::SortKey(k), 0) => Some(
                self.range_prompt(
                    if k == 0 {
                        "Primary sort key:"
                    } else {
                        "Secondary sort key:"
                    },
                    false,
                    self.classic_settings
                        .sort_keys
                        .get(&(k as u8 + 1))
                        .map(|&(a, _)| Block::cell(a)),
                ),
            ),
            (A::SortKey(k), 1) => {
                // 1-2-3 offers D the first time.
                let asc = self
                    .classic_settings
                    .sort_keys
                    .get(&(k as u8 + 1))
                    .is_some_and(|&(_, asc)| asc);
                Some(Self::text_prompt(
                    "Sort order (A or D):",
                    if asc { "A" } else { "D" },
                ))
            }
            _ => None,
        }
    }

    fn prompt_key(&mut self, key: Key) -> Result<(), ErrorKind> {
        let pointer = self.pointer;
        let c = self.classic();
        let Some((a, inputs, prompt)) = c.command.as_mut() else {
            unreachable!()
        };
        match (prompt, key) {
            (Prompt::Range { anchor, typed, .. }, Key::Char('.')) if typed.is_empty() => {
                if anchor.is_none() {
                    *anchor = Some(pointer);
                }
                Ok(())
            }
            (
                Prompt::Range {
                    anchor,
                    typed,
                    default,
                    ..
                },
                Key::Char(ch),
            ) => {
                *anchor = None;
                *default = None;
                typed.push(ch);
                Ok(())
            }
            (Prompt::Text { typed, .. }, Key::Char(ch)) => {
                typed.push(ch);
                Ok(())
            }
            (
                Prompt::Range {
                    anchor,
                    typed,
                    default,
                    ..
                },
                Key::Esc,
            ) => {
                if !typed.is_empty() || default.is_some() {
                    typed.clear();
                    *default = None;
                } else if let Some(at) = anchor.take() {
                    self.pointer = at;
                } else {
                    self.cancel_command();
                }
                Ok(())
            }
            (Prompt::Text { typed, .. }, Key::Esc) => {
                if typed.is_empty() {
                    self.cancel_command();
                } else {
                    typed.clear();
                }
                Ok(())
            }
            (Prompt::Range { anchor, typed, .. }, Key::Backspace) => {
                if typed.pop().is_none() && anchor.take().is_some() {
                    let origin = self.classic().origin;
                    self.pointer = origin;
                }
                Ok(())
            }
            (Prompt::Text { typed, .. }, Key::Backspace) => {
                typed.pop();
                Ok(())
            }
            (_, Key::Left | Key::Right | Key::First | Key::Last) => Ok(()),
            (prompt, Key::Enter) => {
                let (a, mut inputs) = (*a, std::mem::take(inputs));
                let answer = match prompt.clone() {
                    Prompt::Range {
                        anchor,
                        typed,
                        default,
                        ..
                    } => {
                        let b = if !typed.is_empty() {
                            self.typed_range(&typed)?
                        } else if let Some(b) = default {
                            b
                        } else {
                            Block::new(anchor.unwrap_or(pointer), pointer)
                        };
                        Input::Range(b)
                    }
                    Prompt::Text { typed, default, .. } => {
                        Input::Text(if typed.is_empty() { default } else { typed })
                    }
                };
                inputs.push(answer);
                self.classic().command = None;
                self.advance(a, inputs)
            }
        }
    }

    /// ESC at an empty prompt: back to the menu the command was chosen from.
    fn cancel_command(&mut self) {
        let origin = self.classic().origin;
        let c = self.classic();
        c.command = None;
        if let Some((items, _)) = c.path.pop() {
            c.items = items;
            c.highlight = 0;
        }
        self.pointer = origin;
    }

    /// A range typed at a prompt: an address, a range (`A1..B5`, or 1-2-3's
    /// shorthand `A1.B5`) or a range name.
    fn typed_range(&self, typed: &str) -> Result<Block, ErrorKind> {
        let t = typed.trim();
        let t = if t.contains('.') && !t.contains("..") {
            t.replacen('.', "..", 1)
        } else {
            t.to_string()
        };
        let (s, e) = self.location(&t, "/")?;
        Ok(Block::new(s, e))
    }

    fn number_input(&self, input: &Input, what: &str) -> Result<f64, ErrorKind> {
        let Input::Text(t) = input else {
            unreachable!("a text answer")
        };
        match self.engine().evaluate(t.trim(), self.pointer) {
            Ok(Value::Number(n)) => Ok(n),
            _ => Err(ErrorKind::cmd(what, format!("{t:?} is not a number"))),
        }
    }

    fn perform(&mut self, a: Action, inputs: Vec<Input>) -> Result<(), ErrorKind> {
        let name = self.classic().command_name("");
        let name = name.trim_end().to_string();
        let edit_err = |e: lotus_file::EditError| ErrorKind::cmd(&name, e.to_string());
        let range = |i: usize| match inputs.get(i) {
            Some(Input::Range(b)) => *b,
            _ => unreachable!("a range answer"),
        };
        let text = |i: usize| match inputs.get(i) {
            Some(Input::Text(t)) => t.trim().to_string(),
            _ => unreachable!("a text answer"),
        };
        let sheets = |b: Block| (b.start.sheet, b.end.sheet);
        match a {
            A::FileRetrieve => {
                let n = text(0);
                self.retrieve_file(&n, &name)?;
                self.classic().origin = Address::new(0, 0, 0);
                // The new file's \0 macro (if any) is now running; the
                // menu closes.
                return Ok(());
            }
            A::FileSave | A::FileExtract(_) => {
                let (n, part) = match a {
                    A::FileSave => (text(0), None),
                    A::FileExtract(values) => (text(0), Some((range(1), values))),
                    _ => unreachable!(),
                };
                if n.is_empty() {
                    return Err(ErrorKind::cmd(&name, "enter a file name"));
                }
                if self.needs_confirm(&n) {
                    self.classic().pending_save = Some((n, part));
                } else {
                    self.save_file(&n, None, crate::files::Existing::Replace, part, &name)?;
                }
            }
            A::Existing(how) => {
                let Some((n, part)) = self.classic().pending_save.take() else {
                    unreachable!("asked only for a pending save")
                };
                self.save_file(&n, None, how, part, &name)?;
            }
            A::Ready => {}
            A::Print(p) => self.print_perform(p, &name, &text, &range)?,
            A::QuitSession => {
                self.stack.clear();
                self.pos = None;
            }
            A::Copy => self.wb.copy(range(0), range(1)).map_err(edit_err)?,
            A::Move => self
                .wb
                .move_block(range(0), range(1).start)
                .map_err(edit_err)?,
            A::Value => {
                commands::range_value(self.wb, range(0), range(1).start).map_err(edit_err)?
            }
            A::Transpose => {
                if range(0).sheets() > 1 {
                    return Err(ErrorKind::Unsupported(format!("{name} across worksheets")));
                }
                commands::range_transpose(self.wb, range(0), range(1).start).map_err(edit_err)?
            }
            A::Format(code, decimals) => {
                let dec = if decimals {
                    let d = self.number_input(&inputs[0], &name)?;
                    if !(0.0..=15.0).contains(&d) {
                        return Err(ErrorKind::cmd(&name, "decimal places must be 0 to 15"));
                    }
                    d as u8
                } else {
                    0
                };
                let fmt = code.map(|c| NumberFormat::from_code(c | dec));
                if inputs.len() > usize::from(decimals) {
                    let b = range(usize::from(decimals));
                    // Keep each cell's protection bit.
                    for at in b.addresses().collect::<Vec<_>>() {
                        let prot = self.wb.format_at(at).code & 0x80;
                        match fmt {
                            Some(f) => self
                                .wb
                                .set_format(at, NumberFormat::from_code(f.code | prot)),
                            None if prot != 0 => {
                                self.wb.set_format(at, NumberFormat::from_code(0xFF))
                            }
                            None => self.wb.set_format_range(at, at, None),
                        }
                    }
                } else {
                    let s = self.pointer.sheet;
                    self.wb.sheet_mut(s).default_format = fmt;
                }
            }
            A::Label(prefix) => self.wb.align_labels(range(0), prefix),
            A::GlobalLabel(prefix) => self.classic_settings.label_prefix = Some(prefix),
            A::Erase => self.wb.erase(range(0)),
            A::NameCreate => {
                let n = text(0);
                check_name(&n, &name)?;
                self.wb.set_name(&n, range(1));
            }
            A::NameDelete => {
                let n = text(0);
                if !self.wb.delete_name(&n) {
                    return Err(ErrorKind::cmd(
                        &name,
                        format!("there is no range named {n}"),
                    ));
                }
            }
            A::NameLabels(dr, dc) => {
                for at in range(0).addresses().collect::<Vec<_>>() {
                    let Some(Cell::Label { text, .. }) = self.wb.get(at) else {
                        continue;
                    };
                    let n: String = text.trim().chars().take(15).collect();
                    let target = Address::new(
                        at.sheet,
                        (at.col as i32 + dc as i32).clamp(0, 255) as u8,
                        (at.row as i32 + dr as i32).clamp(0, 65535) as u16,
                    );
                    if !n.is_empty() {
                        self.wb.set_name(&n, Block::cell(target));
                    }
                }
            }
            A::NameReset => self.wb.names.clear(),
            A::NameTable => {
                let mut names = self.wb.names.clone();
                names.sort_by_key(|n| n.name.to_ascii_uppercase());
                let at = range(0).start;
                for (i, n) in names.iter().enumerate() {
                    let row = at.row.saturating_add(i as u16);
                    let place = if n.start == n.end {
                        n.start.to_string()
                    } else {
                        format!("{}..{}", n.start, n.end)
                    };
                    self.wb
                        .set(Address::new(at.sheet, at.col, row), super::label(&n.name));
                    self.wb.set(
                        Address::new(at.sheet, at.col.saturating_add(1), row),
                        super::label(&place),
                    );
                }
            }
            A::Protect(on) => {
                for at in range(0).addresses().collect::<Vec<_>>() {
                    let f = self.wb.format_at(at);
                    let code = if on { f.code | 0x80 } else { f.code & 0x7F };
                    self.wb.set_format(at, NumberFormat { code, ..f });
                }
            }
            A::InsertCols => {
                let b = range(0);
                self.wb
                    .insert_cols(
                        sheets(b),
                        b.start.col,
                        u8::try_from(b.cols())
                            .map_err(|_| edit_err(lotus_file::EditError::OffSheet))?,
                    )
                    .map_err(edit_err)?
            }
            A::InsertRows => {
                let b = range(0);
                self.wb
                    .insert_rows(
                        sheets(b),
                        b.start.row,
                        u16::try_from(b.rows())
                            .map_err(|_| edit_err(lotus_file::EditError::OffSheet))?,
                    )
                    .map_err(edit_err)?
            }
            A::InsertSheets(after) => {
                let n = self.number_input(&inputs[0], &name)?;
                if !(1.0..=255.0).contains(&n) {
                    return Err(ErrorKind::cmd(&name, "enter 1 to 255 worksheets"));
                }
                let at = self
                    .pointer
                    .sheet
                    .checked_add(u8::from(after))
                    .ok_or_else(|| ErrorKind::cmd(&name, "no room for another sheet"))?;
                self.wb.insert_sheets(at, n as u8).map_err(edit_err)?;
                if after {
                    // 1-2-3 moves to the first new sheet.
                    self.classic().origin.sheet = at;
                }
            }
            A::DeleteCols => {
                let b = range(0);
                self.wb.delete_selected_cols(b);
            }
            A::DeleteRows => {
                let b = range(0);
                self.wb.delete_selected_rows(b);
            }
            A::DeleteSheets => {
                let b = range(0);
                self.wb.delete_sheets(b.start.sheet, b.sheets() as u8);
            }
            A::ColWidth | A::ColRangeWidth => {
                let (cols, w) = if a == A::ColWidth {
                    (Block::cell(self.pointer), &inputs[0])
                } else {
                    (range(0), &inputs[1])
                };
                let w = self.number_input(w, &name)?;
                if !(1.0..=240.0).contains(&w) {
                    return Err(ErrorKind::cmd(&name, "the width must be 1 to 240"));
                }
                self.set_column_widths(cols, Some(w as u8));
            }
            A::ColReset => self.set_column_widths(Block::cell(self.pointer), None),
            A::ColRangeReset | A::ColDisplay => self.set_column_widths(range(0), None),
            A::ColHide => self.set_column_widths(range(0), Some(0)),
            A::GlobalColWidth => {
                let w = self.number_input(&inputs[0], &name)?;
                if !(1.0..=240.0).contains(&w) {
                    return Err(ErrorKind::cmd(&name, "the width must be 1 to 240"));
                }
                let s = self.pointer.sheet;
                self.wb.sheet_mut(s).default_col_width = Some(w as u8);
            }
            A::Iteration => {}
            A::PageBreak => {
                let p = self.pointer;
                self.wb
                    .insert_rows((p.sheet, p.sheet), p.row, 1)
                    .map_err(edit_err)?;
                self.wb.set(
                    p,
                    Cell::Label {
                        prefix: LabelPrefix::NonPrinting,
                        text: "::".into(),
                    },
                );
            }
            A::EraseAll => {
                *self.wb = Default::default();
                self.classic().origin = Address::new(0, 0, 0);
                self.classic_settings = Settings::default();
            }
            A::Fill => {
                let start = self.number_input(&inputs[1], &name)?;
                let step = self.number_input(&inputs[2], &name)?;
                let stop = self.number_input(&inputs[3], &name)?;
                self.classic_settings.fill_range = Some(range(0));
                self.classic_settings.fill = Some((start, step, stop));
                commands::data_fill(self.wb, range(0), start, step, stop);
            }
            A::SortRange => self.classic_settings.sort_range = Some(range(0)),
            A::SortKey(k) => {
                let asc = match text(1).to_ascii_uppercase().as_str() {
                    "A" => true,
                    "D" => false,
                    t => {
                        return Err(ErrorKind::cmd(
                            &name,
                            format!("the sort order must be A or D, not {t:?}"),
                        ))
                    }
                };
                self.classic_settings
                    .sort_keys
                    .insert(k as u8 + 1, (range(0).start, asc));
            }
            A::SortReset => {
                self.classic_settings.sort_range = None;
                self.classic_settings.sort_keys.clear();
            }
            A::SortGo => {
                let Some(b) = self.classic_settings.sort_range else {
                    return Err(ErrorKind::cmd(&name, "no data range is set"));
                };
                let keys: Vec<SortKey> = self
                    .classic_settings
                    .sort_keys
                    .values()
                    .map(|&(at, ascending)| SortKey {
                        col: at.col,
                        ascending,
                    })
                    .collect();
                if keys.is_empty() {
                    return Err(ErrorKind::cmd(&name, "no primary key is set"));
                }
                commands::data_sort(self.wb, b, &keys);
            }
        }
        Ok(())
    }

    /// Set (or with None reset) the widths of the columns `b` spans.
    pub(crate) fn set_column_widths(&mut self, b: Block, width: Option<u8>) {
        for s in b.start.sheet..=b.end.sheet {
            let sheet = self.wb.sheet_mut(s);
            for c in b.start.col..=b.end.col {
                sheet.col_widths_twips.remove(&c);
                match width {
                    Some(w) => sheet.col_widths.insert(c, w),
                    None => sheet.col_widths.remove(&c),
                };
            }
        }
    }
}

/// 1-2-3 range names: up to 15 characters, not an address.
fn check_name(n: &str, command: &str) -> Result<(), ErrorKind> {
    let looks_like_address = n.parse::<Address>().is_ok();
    if n.is_empty() || n.chars().count() > 15 || looks_like_address {
        return Err(ErrorKind::cmd(
            command,
            format!("{n:?} is not a valid range name"),
        ));
    }
    Ok(())
}

/// A range as 1-2-3 shows it in a prompt: `A:B2..A:D7`, or `A:B2`.
fn range_text(b: Block) -> String {
    if b.start == b.end {
        b.start.to_string()
    } else {
        format!("{}..{}", b.start, b.end)
    }
}
