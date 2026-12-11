//! Version Manager versions in .123 files: for a named range, sets of
//! different contents (versions), each with a name, who made and last
//! changed it and when, a comment, and whether it is hidden or protected;
//! and version groups. @VERSIONCURRENT, @VERSIONDATA, @VERSIONINFO and
//! @SCENARIOINFO read them.
//!
//! The records, from files 1-2-3 9.8 saved after a script made versions
//! (analysis/scripts/probes/versions, v1-v3; docs/format-notes.md,
//! "Version Manager"). Each starts with a u32 (3, or 4 for 0x0A03);
//! positions are cell addresses (u16 row, u8 sheet, u8 column); text is
//! NUL-terminated LMBCS.
//! - 0x0A0E a user, one record each: u32 their number (history records
//!   refer to it), u8 1, the name and a second text (probes v9: a file
//!   with a user from Lotus 456 saved again by 1-2-3 has two).
//! - 0x0A03 a versioned range: its first cell, u16 rows, u16 columns,
//!   u16 sheets, u8 1, the range's name, u8 1, the current version's name,
//!   u16 the current version's place among the range's versions (from 1,
//!   in file order), u8 0.
//! - 0x0A04 a version: u8 styles kept, u8 1, u8 hidden, u8 protected,
//!   u8 1, u8 1, the name, u8 1, u8 1, the range's name. Its cells follow:
//!   0x0A06 a number (position, 10-byte float), 0x0A07 + 0x0A08 a formula
//!   (0x0A08: position, u16 length, the formula's tokens), 0x0A09 a label
//!   (position, text), 0x0A0C a blank cell: every cell of the range,
//!   column by column. With styles kept each cell record has 37 bytes of
//!   style after the position (after the number of a 0x0A06).
//! - 0x0A0F a version group: u16 0, u16 how many versions it has, u8 1,
//!   the name.
//! - 0x0A11 a version in a group (one record each, after the group's
//!   history): u8 3, u8 1, the group's name, u8 2, u8 1, the version's
//!   name, its creator, a second text, u8 1, u8 1, the range's name
//!   (probes/versions/v4: groups Plan and Other in vers4.123).
//! - 0x0A10 history: u16 what (high byte 8: made, 9: changed), the time
//!   (10-byte float date number), u32 the user's number, u32, then what it
//!   is about: u8 3, u8 kind (0 the file, 2 a version, 3 a group) and its
//!   names. It follows the version or group it is about.
//! - 0x0A02 a comment: u8 3, u8 kind, the names, u8 0, the comment.

use crate::formula::{self, Expr, FormulaDialect, FormulaError};
use crate::number::f80_to_f64;
use crate::text::{self, Charset};
use crate::Address;

/// The versions of a workbook.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Versions {
    pub ranges: Vec<VersionedRange>,
    pub groups: Vec<VersionGroup>,
    /// The version group last shown in this session (for @SCENARIOLAST);
    /// not saved, as 1-2-3 does not save it.
    pub shown: Option<String>,
    /// The people who made or changed versions (0x0A0E), by number.
    pub users: Vec<User>,
    /// The file's own history records (0x0A10 about the file), as read.
    pub file_history: Vec<Vec<u8>>,
}

/// Someone who made or changed a version or group: their number in the
/// file, their name, and a second text 1-2-3 keeps with it (its own files
/// have `indows 95` there).
#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: u8,
    pub name: String,
    pub second: String,
}

/// Who is doing something to versions, and when (a date number).
#[derive(Debug, Clone, Copy)]
pub struct Stamp<'a> {
    pub who: &'a str,
    pub when: f64,
}

/// Whoever runs Lotus 456 (USERNAME, else USER, as
/// @INFO("setup-user-name")) and the date number now: who makes or
/// changes a version.
pub fn user_now() -> (String, f64) {
    let who = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    // 1 January 1970 is date number 25569.
    (who, 25569.0 + secs / 86400.0)
}

/// A named range with versions.
#[derive(Debug, Clone, PartialEq)]
pub struct VersionedRange {
    pub name: String,
    pub start: Address,
    pub end: Address,
    /// The version shown on the sheet (the sheet's cells are its contents).
    pub current: Option<String>,
    pub versions: Vec<Version>,
}

/// Who made and last changed a version or group, when, and its comment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    pub creator: String,
    pub modifier: String,
    pub created: Option<f64>,
    pub modified: Option<f64>,
    pub comment: Option<String>,
    /// `created` and `modified` as the file stores them (10-byte floats,
    /// finer than f64), written back while they still hold.
    pub stored: [Option<[u8; 10]>; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub name: String,
    pub history: History,
    pub hidden: bool,
    pub protected: bool,
    /// Whether the version keeps its cells' styles (StylesRetained).
    pub styles_kept: bool,
    /// Every cell of the range, column by column.
    pub cells: Vec<(Address, VersionCell)>,
    /// With styles kept: each cell's style bytes, as read.
    pub styles: Vec<(Address, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VersionCell {
    Number(f64),
    Label(String),
    Formula(Result<Expr, FormulaError>),
    Blank,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VersionGroup {
    pub name: String,
    pub history: History,
    pub members: Vec<GroupMember>,
}

/// One version in a group: which range, which version, by whom.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupMember {
    pub range: String,
    pub version: String,
    pub creator: String,
}

/// Bytes of style after a cell's position (and number) in a version that
/// keeps styles.
const STYLE_LEN: usize = 37;

/// The NUL-terminated text at `*i`; moves `*i` past it.
fn cstr(p: &[u8], i: &mut usize) -> Option<String> {
    let rest = p.get(*i..)?;
    let n = rest.iter().position(|&b| b == 0)?;
    *i += n + 1;
    Some(text::decode(&rest[..n], Charset::Lmbcs))
}

fn addr(p: &[u8], i: usize) -> Option<Address> {
    Some(Address {
        row: u16::from_le_bytes(p.get(i..i + 2)?.try_into().ok()?),
        sheet: *p.get(i + 2)?,
        col: *p.get(i + 3)?,
    })
}

fn u16_at(p: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(p.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(p: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(p.get(i..i + 4)?.try_into().ok()?))
}

/// What a history or comment record is about.
enum About {
    File,
    Version,
    Group,
}

/// The kind byte of a history or comment record's subject at `i` (after
/// its u8 3), and where its names end.
fn about(p: &[u8], i: usize) -> Option<(About, usize)> {
    let kind = *p.get(i + 1)?;
    let mut k = i + 2;
    match kind {
        2 => {
            k += 1;
            cstr(p, &mut k)?;
            k += 2;
            cstr(p, &mut k)?;
            Some((About::Version, k))
        }
        3 => {
            k += 1;
            cstr(p, &mut k)?;
            Some((About::Group, k))
        }
        _ => Some((About::File, k)),
    }
}

/// The versions in a .123 file's records (`(op, payload)` in file order).
pub(crate) fn read<'a>(records: impl Iterator<Item = (u16, &'a [u8])>) -> Versions {
    let mut out = Versions::default();
    let mut styled = false;
    for (op, p) in records {
        let _ = read_one(op, p, &mut out, &mut styled);
    }
    out
}

fn read_one(op: u16, p: &[u8], out: &mut Versions, styled: &mut bool) -> Option<()> {
    match op {
        0x0A0E => {
            let id = u8::try_from(u32_at(p, 4)?).ok()?;
            let mut i = 9;
            let name = cstr(p, &mut i)?;
            let second = cstr(p, &mut i)?;
            out.users.push(User { id, name, second });
        }
        0x0A03 => {
            let start = addr(p, 4)?;
            let (rows, cols, sheets) = (u16_at(p, 8)?, u16_at(p, 10)?, u16_at(p, 12)?);
            let mut i = 15;
            let name = cstr(p, &mut i)?;
            i += 1;
            let current = cstr(p, &mut i).filter(|s| !s.is_empty());
            let end = Address {
                row: start.row.saturating_add(rows.max(1) - 1),
                col: start.col.saturating_add((cols.max(1) - 1) as u8),
                sheet: start.sheet.saturating_add((sheets.max(1) - 1) as u8),
            };
            out.ranges.push(VersionedRange {
                name,
                start,
                end,
                current,
                versions: Vec::new(),
            });
        }
        0x0A04 => {
            *styled = *p.get(4)? != 0;
            let mut i = 10;
            let name = cstr(p, &mut i)?;
            let range = out.ranges.last_mut()?;
            range.versions.push(Version {
                name,
                history: History::default(),
                hidden: *p.get(6)? != 0,
                protected: *p.get(7)? != 0,
                styles_kept: *styled,
                cells: Vec::new(),
                styles: Vec::new(),
            });
        }
        0x0A0F => {
            let mut i = 9;
            let name = cstr(p, &mut i)?;
            out.groups.push(VersionGroup {
                name,
                history: History::default(),
                members: Vec::new(),
            });
        }
        0x0A11 => {
            let mut i = 6;
            let group = cstr(p, &mut i)?;
            i += 2;
            let version = cstr(p, &mut i)?;
            let creator = cstr(p, &mut i)?;
            cstr(p, &mut i)?;
            i += 2;
            let range = cstr(p, &mut i)?;
            let g = out.groups.iter_mut().rev().find(|g| g.name == group)?;
            g.members.push(GroupMember {
                range,
                version,
                creator,
            });
        }
        0x0A06 => {
            let at = addr(p, 4)?;
            let v = f80_to_f64(p.get(8..18)?.try_into().ok()?);
            let ver = version(out)?;
            ver.cells.push((at, VersionCell::Number(v)));
            keep_style(ver, at, p, 18);
        }
        0x0A07 => keep_style(version(out)?, addr(p, 4)?, p, 9),
        0x0A0C => {
            let at = addr(p, 4)?;
            let ver = version(out)?;
            ver.cells.push((at, VersionCell::Blank));
            keep_style(ver, at, p, 8);
        }
        0x0A08 => {
            let at = addr(p, 4)?;
            let n = u16_at(p, 8)? as usize;
            let tokens = p.get(10..10 + n)?;
            let e = formula::decode(tokens, FormulaDialect::R97, at);
            version(out)?.cells.push((at, VersionCell::Formula(e)));
        }
        0x0A09 => {
            let at = addr(p, 4)?;
            let mut i = if *styled { 8 + STYLE_LEN } else { 8 };
            let t = cstr(p, &mut i)?;
            let ver = version(out)?;
            ver.cells.push((at, VersionCell::Label(t)));
            keep_style(ver, at, p, 8);
        }
        0x0A10 => {
            let made = u16_at(p, 4)? >> 8 == 8;
            let raw: [u8; 10] = p.get(6..16)?.try_into().ok()?;
            let when = f80_to_f64(raw);
            let who = u32_at(p, 16)?;
            let who = out
                .users
                .iter()
                .find(|u| u32::from(u.id) == who)
                .map(|u| u.name.clone())
                .unwrap_or_default();
            let (kind, _) = about(p, 24)?;
            if let About::File = kind {
                out.file_history.push(p.to_vec());
                return Some(());
            }
            let h = history(out, &kind)?;
            h.stored[usize::from(!made)] = Some(raw);
            if made {
                h.created = Some(when);
                h.creator = who.clone();
                if h.modified.is_none() {
                    h.modifier = who;
                }
            } else {
                h.modified = Some(when);
                h.modifier = who;
            }
        }
        0x0A02 => {
            let (kind, end) = about(p, 4)?;
            let mut i = end + 1;
            let comment = cstr(p, &mut i)?;
            history(out, &kind)?.comment = Some(comment);
        }
        _ => {}
    }
    Some(())
}

/// A styled version's cell's style bytes, at `from` in its record.
fn keep_style(v: &mut Version, at: Address, p: &[u8], from: usize) {
    if v.styles_kept {
        if let Some(b) = p.get(from..from + STYLE_LEN) {
            v.styles.push((at, b.to_vec()));
        }
    }
}

/// The version whose cells are being read (the last).
fn version(out: &mut Versions) -> Option<&mut Version> {
    out.ranges.last_mut()?.versions.last_mut()
}

/// The history of the version or group a record is about (the last read).
fn history<'v>(out: &'v mut Versions, kind: &About) -> Option<&'v mut History> {
    match kind {
        About::Version => out
            .ranges
            .last_mut()?
            .versions
            .last_mut()
            .map(|v| &mut v.history),
        About::Group => out.groups.last_mut().map(|g| &mut g.history),
        About::File => None,
    }
}

impl Version {
    /// When it was last changed: when it was made if never since.
    pub fn modified(&self) -> Option<f64> {
        self.history.modified.or(self.history.created)
    }
}

impl Versions {
    /// The range with versions named `name` (any case).
    pub fn range(&self, name: &str) -> Option<&VersionedRange> {
        self.ranges
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
    }

    /// The range with versions covering exactly `start..end`.
    pub fn range_at(&self, start: Address, end: Address) -> Option<&VersionedRange> {
        self.ranges
            .iter()
            .find(|r| r.start == start && r.end == end)
    }

    /// The version group `name` (names are case-sensitive), by `creator`
    /// if given; the latest made if several match.
    pub fn group(&self, name: &str, creator: Option<&str>) -> Option<&VersionGroup> {
        self.group_by(name, creator).map(|k| &self.groups[k])
    }

    /// Where group `name` (the latest made of that name) is in `groups`.
    fn group_index(&self, name: &str) -> Option<usize> {
        self.group_by(name, None)
    }

    fn group_by(&self, name: &str, creator: Option<&str>) -> Option<usize> {
        let made = |k: &usize| self.groups[*k].history.created.unwrap_or(0.0);
        (0..self.groups.len())
            .filter(|&k| self.groups[k].name == name)
            .filter(|&k| creator.is_none_or_eq(&self.groups[k].history.creator))
            .fold(None, |best: Option<usize>, k| match best {
                Some(b) if made(&b) > made(&k) => Some(b),
                _ => Some(k),
            })
    }
}

impl crate::Workbook {
    /// Show version group `name` (case-sensitive), as 1-2-3's Range >
    /// Version > Version Groups > Show and VersionGroup.MakeCurrent do: each
    /// of its versions becomes its range's current version. A range's
    /// current version is what is on the sheet (typing into the range
    /// changes it), so the sheet's cells go back into the version being
    /// replaced and the shown version's cells take their place
    /// (probes/versions/v5). The group is remembered for @SCENARIOLAST.
    pub fn show_version_group(&mut self, name: &str) -> Result<(), String> {
        let group = self
            .versions
            .group(name, None)
            .ok_or_else(|| format!("Version group '{name}' does not exist"))?
            .clone();
        for m in &group.members {
            let k = self.range_index(&m.range)?;
            self.show_version(k, &m.version, Some(&m.creator))?;
        }
        self.versions.shown = Some(group.name);
        Ok(())
    }

    /// Make version `version` of range `range` current (Version.MakeCurrent).
    pub fn show_range_version(&mut self, range: &str, version: &str) -> Result<(), String> {
        let k = self.range_index(range)?;
        self.show_version(k, version, None)
    }

    fn range_index(&self, range: &str) -> Result<usize, String> {
        self.versions
            .ranges
            .iter()
            .position(|r| r.name.eq_ignore_ascii_case(range))
            .ok_or_else(|| format!("{range}: no such range with versions"))
    }

    /// Make version `name` of versioned range `k` its current version.
    fn show_version(&mut self, k: usize, name: &str, creator: Option<&str>) -> Result<(), String> {
        let range = &self.versions.ranges[k];
        let target = range
            .versions
            .iter()
            .position(|v| Some(v) == range.version(name, creator))
            .ok_or_else(|| format!("{}: no version {name}", range.name))?;
        let cells = self.put_back(k, None);
        let range = &mut self.versions.ranges[k];
        range.current = Some(range.versions[target].name.clone());
        let shown = range.versions[target].cells.clone();
        for (at, _) in cells {
            self.clear(at);
        }
        for (at, c) in shown {
            let cell = match c {
                VersionCell::Number(n) => crate::Cell::Number(n),
                VersionCell::Label(text) => crate::Cell::Label {
                    prefix: crate::LabelPrefix::Left,
                    text,
                },
                VersionCell::Formula(expr) => crate::Cell::Formula {
                    expr,
                    cached: None,
                    cached_text: None,
                    raw: Vec::new(),
                },
                VersionCell::Blank => continue,
            };
            self.set(at, cell);
        }
        Ok(())
    }

    /// The sheet's cells of range `k` go back into its current version (as
    /// 1-2-3 does before another version takes the sheet); a version
    /// whose contents change that way is changed by `by`, if given.
    /// Returns the cells.
    fn put_back(&mut self, k: usize, by: Option<Stamp>) -> Vec<(Address, VersionCell)> {
        let range = &self.versions.ranges[k];
        let cells = sheet_cells(self, range.start, range.end);
        let range = &mut self.versions.ranges[k];
        let current = range.current.clone();
        if let Some(v) = current.and_then(|c| range.versions.iter().rposition(|v| v.name == c)) {
            let v = &mut range.versions[v];
            if sorted(&v.cells) != sorted(&cells) {
                v.cells = cells.clone();
                if let Some(by) = by {
                    v.history.touch(by);
                }
            }
        }
        cells
    }

    /// A new version of named range `range` holding what is on the sheet,
    /// made current, as Range.NewVersion does (probes/versions/v8): named
    /// `name`, or `Version 1`, `Version 2`... The first version of a range
    /// comes with `Original` (styles kept) holding the same. A name the
    /// range already has makes nothing. Returns the version's name.
    pub fn new_version(
        &mut self,
        range: &str,
        name: Option<&str>,
        by: Stamp,
    ) -> Result<String, String> {
        let k = match self.range_index(range) {
            Ok(k) => k,
            Err(_) => {
                let n = self
                    .names
                    .iter()
                    .find(|n| n.name.eq_ignore_ascii_case(range))
                    .ok_or_else(|| format!("Range name '{range}' does not exist"))?;
                self.versions.ranges.push(VersionedRange {
                    name: n.name.clone(),
                    start: n.start,
                    end: n.end,
                    current: None,
                    versions: Vec::new(),
                });
                self.versions.ranges.len() - 1
            }
        };
        let taken = |r: &VersionedRange, n: &str| r.versions.iter().any(|v| v.name == n);
        let r = &self.versions.ranges[k];
        let name = match name {
            Some(n) => n.to_string(),
            None => (1..)
                .map(|i| format!("Version {i}"))
                .find(|n| !taken(r, n))
                .unwrap_or_default(),
        };
        if taken(r, &name) {
            return Ok(name);
        }
        let cells = self.put_back(k, Some(by));
        let made = |name: &str, styles_kept: bool| Version {
            name: name.to_string(),
            history: History {
                creator: by.who.to_string(),
                modifier: by.who.to_string(),
                created: Some(by.when),
                modified: None,
                comment: None,
                stored: [None; 2],
            },
            hidden: false,
            protected: false,
            styles_kept,
            cells: cells.clone(),
            styles: if styles_kept {
                cells
                    .iter()
                    .map(|(a, _)| (*a, DEFAULT_STYLE.to_vec()))
                    .collect()
            } else {
                Vec::new()
            },
        };
        let r = &mut self.versions.ranges[k];
        let first = r.versions.is_empty();
        r.versions.push(made(&name, false));
        if first && name != "Original" {
            r.versions.push(made("Original", true));
        }
        r.current = Some(name.clone());
        Ok(name)
    }

    /// Delete version `name` of `range` (Version.DeleteVersion). 1-2-3
    /// leaves the current version alone (probes/versions/v8); groups lose
    /// it.
    pub fn delete_version(&mut self, range: &str, name: &str) -> Result<(), String> {
        let k = self.range_index(range)?;
        let r = &mut self.versions.ranges[k];
        if r.current.as_deref() == Some(name) {
            return Ok(());
        }
        let v = r
            .versions
            .iter()
            .rposition(|v| v.name == name)
            .ok_or_else(|| format!("Version '{name}' does not exist."))?;
        r.versions.remove(v);
        let range = r.name.clone();
        for g in &mut self.versions.groups {
            g.members
                .retain(|m| !(m.range.eq_ignore_ascii_case(&range) && m.version == name));
        }
        Ok(())
    }

    /// Version `name` of `range`, to change (its comment, sharing, styles
    /// kept); the caller marks it changed ([`History::touch`]).
    pub fn version_mut(&mut self, range: &str, name: &str) -> Option<&mut Version> {
        let k = self.range_index(range).ok()?;
        self.versions.ranges[k]
            .versions
            .iter_mut()
            .rev()
            .find(|v| v.name == name)
    }

    /// A new, empty version group (Document.NewVersionGroup): named `name`
    /// or `VersionGroup 1`, `VersionGroup 2`... 1-2-3 allows two groups of
    /// one name (probes/versions/v8). Returns its name.
    pub fn new_version_group(&mut self, name: Option<&str>, by: Stamp) -> String {
        let g = &self.versions.groups;
        let name = match name {
            Some(n) => n.to_string(),
            None => (1..)
                .map(|i| format!("VersionGroup {i}"))
                .find(|n| !g.iter().any(|g| &g.name == n))
                .unwrap_or_default(),
        };
        self.versions.groups.push(VersionGroup {
            name: name.clone(),
            history: History {
                creator: by.who.to_string(),
                modifier: by.who.to_string(),
                created: Some(by.when),
                modified: None,
                comment: None,
                stored: [None; 2],
            },
            members: Vec::new(),
        });
        name
    }

    /// Version group `name` (the latest made of that name), to change.
    pub fn version_group_mut(&mut self, name: &str) -> Option<&mut VersionGroup> {
        let k = self.versions.group_index(name)?;
        self.versions.groups.get_mut(k)
    }

    /// Put version `version` of `range` (by `creator`, if given) in group
    /// `group` (VersionGroup.AddVersion), in place of any other version of
    /// that range: a group holds one version of each range (probes v8).
    pub fn add_to_version_group(
        &mut self,
        group: &str,
        range: &str,
        version: &str,
        creator: Option<&str>,
        by: Stamp,
    ) -> Result<(), String> {
        let missing = || format!("Version '{version}' does not exist.");
        let k = self.range_index(range).map_err(|_| missing())?;
        let r = &self.versions.ranges[k];
        let v = r.version(version, creator).ok_or_else(missing)?;
        let member = GroupMember {
            range: r.name.clone(),
            version: v.name.clone(),
            creator: v.history.creator.clone(),
        };
        let g = self
            .version_group_mut(group)
            .ok_or_else(|| format!("Version group '{group}' does not exist."))?;
        match g
            .members
            .iter()
            .position(|m| m.range.eq_ignore_ascii_case(&member.range))
        {
            Some(i) => g.members[i] = member,
            None => g.members.push(member),
        }
        g.history.touch(by);
        Ok(())
    }

    /// Take `range`'s version out of `group` (VersionGroup.RemoveVersion).
    pub fn remove_from_version_group(&mut self, group: &str, range: &str, by: Stamp) {
        if let Some(g) = self.version_group_mut(group) {
            let n = g.members.len();
            g.members.retain(|m| !m.range.eq_ignore_ascii_case(range));
            if g.members.len() != n {
                g.history.touch(by);
            }
        }
    }

    /// Delete version group `name` (the latest made of that name).
    pub fn delete_version_group(&mut self, name: &str) {
        if let Some(k) = self.versions.group_index(name) {
            self.versions.groups.remove(k);
        }
    }
}

impl History {
    /// Changed now by `by`.
    pub fn touch(&mut self, by: Stamp) {
        self.modified = Some(by.when);
        self.modifier = by.who.to_string();
    }
}

/// The style 1-2-3 keeps for a cell in the default style (probes v8: the
/// Original version of an unstyled range).
const DEFAULT_STYLE: [u8; STYLE_LEN] = [
    0x01, 0x71, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x50, 0, 0, 0xef, 0, 0xef, 0, 0, 0, 0, 0, 0xef, 0, 0xef,
    0, 0, 0, 0, 0, 0xef, 0, 0xef, 0, 0, 0, 0, 0,
];

/// The cells of `start..end` on the sheet as a version's contents, column
/// by column as 1-2-3 stores them, blank ones too.
fn sheet_cells(wb: &crate::Workbook, start: Address, end: Address) -> Vec<(Address, VersionCell)> {
    let mut cells = Vec::new();
    for sheet in start.sheet..=end.sheet {
        for col in start.col..=end.col {
            for row in start.row..=end.row {
                let at = Address { sheet, row, col };
                let c = match wb.get(at) {
                    Some(crate::Cell::Number(n)) => VersionCell::Number(*n),
                    Some(crate::Cell::Label { text, .. }) => VersionCell::Label(text.clone()),
                    Some(crate::Cell::Formula { expr, .. }) => VersionCell::Formula(expr.clone()),
                    _ => VersionCell::Blank,
                };
                cells.push((at, c));
            }
        }
    }
    cells
}

/// A version's cells in 1-2-3's order (sheet, column, row), to compare.
fn sorted(cells: &[(Address, VersionCell)]) -> Vec<(Address, VersionCell)> {
    let mut v = cells.to_vec();
    v.sort_by_key(|(a, _)| (a.sheet, a.col, a.row));
    v
}

/// The workbook's versions as saving writes them: each range's current
/// version holds what is on the sheet (1-2-3 saves it so: Best held 11
/// when 11 was typed while it was current).
fn as_saved(wb: &crate::Workbook) -> Versions {
    let mut v = wb.versions.clone();
    v.shown = None;
    for r in &mut v.ranges {
        let cells = sheet_cells(wb, r.start, r.end);
        if let Some(k) = r
            .current
            .as_ref()
            .and_then(|c| r.versions.iter().rposition(|v| &v.name == c))
        {
            if sorted(&r.versions[k].cells) != sorted(&cells) {
                r.versions[k].cells = cells;
            }
        }
    }
    v
}

/// Records as (op, payload).
type Records = Vec<(u16, Vec<u8>)>;

/// The version records saving writes in place of `recs` (the file's
/// version records, 0x0A00-0x0A1F in file order, none if it had none):
/// None when the versions are as read (the records are kept as they are),
/// else all of them written again from the workbook's (a group shown, a
/// version made or deleted, cells typed into a range with versions...).
pub(crate) fn rewrite(wb: &crate::Workbook, recs: &[(u16, &[u8])]) -> Option<Records> {
    let now = as_saved(wb);
    if recs.is_empty() {
        let empty = now.ranges.is_empty() && now.groups.is_empty();
        return (!empty).then(|| encode(&now));
    }
    let new = encode(&now);
    let old = encode(&read(recs.iter().copied()));
    (new != old).then_some(new)
}

/// LMBCS text and its NUL.
fn z(out: &mut Vec<u8>, s: &str) {
    out.extend(text::encode_lmbcs(s));
    out.push(0);
}

/// A record's payload: u32 3, then `body`.
fn rec(op: u16, body: impl FnOnce(&mut Vec<u8>)) -> (u16, Vec<u8>) {
    let mut p = vec![3, 0, 0, 0];
    body(&mut p);
    (op, p)
}

/// All of a workbook's version records, as 1-2-3 9.8 writes them
/// (probes/versions: vers1-8.123 read and written again give the same
/// bytes).
pub(crate) fn encode(v: &Versions) -> Records {
    let mut users = v.users.clone();
    let mut user = |name: &str| -> u8 {
        if let Some(u) = users.iter().find(|u| u.name == name) {
            return u.id;
        }
        let id = users.iter().map(|u| u.id).max().unwrap_or(0) + 1;
        users.push(User {
            id,
            name: name.to_string(),
            second: String::new(),
        });
        id
    };
    // Users first, so that all are known for the 0x0A0E record.
    let mut body = Records::new();
    for r in &v.ranges {
        let place = r
            .current
            .as_ref()
            .and_then(|c| r.versions.iter().rposition(|v| &v.name == c))
            .map_or(0, |k| k + 1);
        let n = |a: u16, b: u16| a.saturating_sub(b) + 1;
        body.push((0x0A03, {
            let mut p = vec![4, 0, 0, 0];
            p.extend(pos(r.start));
            p.extend(n(r.end.row, r.start.row).to_le_bytes());
            p.extend(n(r.end.col.into(), r.start.col.into()).to_le_bytes());
            p.extend(n(r.end.sheet.into(), r.start.sheet.into()).to_le_bytes());
            p.push(1);
            z(&mut p, &r.name);
            p.push(1);
            z(&mut p, r.current.as_deref().unwrap_or(""));
            p.extend(u16::try_from(place).unwrap_or(0).to_le_bytes());
            p.push(0);
            p
        }));
        for ver in &r.versions {
            let subject = |p: &mut Vec<u8>| {
                p.extend([3, 2, 1]);
                z(p, &ver.name);
                p.extend([1, 1]);
                z(p, &r.name);
            };
            body.push(rec(0x0A04, |p| {
                p.extend([
                    u8::from(ver.styles_kept),
                    1,
                    u8::from(ver.hidden),
                    u8::from(ver.protected),
                    1,
                    1,
                ]);
                z(p, &ver.name);
                p.extend([1, 1]);
                z(p, &r.name);
            }));
            if let Some(c) = &ver.history.comment {
                body.push(rec(0x0A02, |p| {
                    subject(p);
                    p.push(0);
                    z(p, c);
                }));
            }
            history_records(
                &mut body,
                &ver.history,
                0x89,
                0x9E,
                &ver.name,
                &subject,
                &mut user,
            );
            cell_records(&mut body, ver);
        }
    }
    for g in &v.groups {
        body.push(rec(0x0A0F, |p| {
            p.extend([0, 0]);
            p.extend(u16::try_from(g.members.len()).unwrap_or(0).to_le_bytes());
            p.push(1);
            z(p, &g.name);
            p.extend([0, 3]);
        }));
        let subject = |p: &mut Vec<u8>| {
            p.extend([3, 3, 1]);
            z(p, &g.name);
        };
        if let Some(c) = &g.history.comment {
            body.push(rec(0x0A02, |p| {
                subject(p);
                p.push(0);
                z(p, c);
            }));
        }
        history_records(
            &mut body, &g.history, 0x8A, 0x9F, &g.name, &subject, &mut user,
        );
        for m in &g.members {
            user(&m.creator);
        }
        for m in &g.members {
            let second = users_second(&v.users, &m.creator);
            body.push(rec(0x0A11, |p| {
                p.extend([3, 1]);
                z(p, &g.name);
                p.extend([2, 1]);
                z(p, &m.version);
                z(p, &m.creator);
                z(p, &second);
                p.extend([1, 1]);
                z(p, &m.range);
            }));
        }
    }
    let mut out: Records = vec![(0x0A00, vec![3, 0, 0, 0, 1]), (0x0A01, vec![3, 0, 0, 0, 3])];
    for u in &users {
        out.push(rec(0x0A0E, |p| {
            p.extend(u32::from(u.id).to_le_bytes());
            p.push(1);
            z(p, &u.name);
            z(p, &u.second);
        }));
    }
    out.extend(v.file_history.iter().map(|p| (0x0A10, p.clone())));
    out.extend(body);
    out
}

/// The second text of user `name` (empty for one new to the file).
fn users_second(users: &[User], name: &str) -> String {
    users
        .iter()
        .find(|u| u.name == name)
        .map(|u| u.second.clone())
        .unwrap_or_default()
}

/// A version's or group's two history records: made, then changed (made
/// again when it never was: 1-2-3 writes it so).
fn history_records(
    out: &mut Records,
    h: &History,
    made: u8,
    changed: u8,
    name: &str,
    subject: &dyn Fn(&mut Vec<u8>),
    user: &mut dyn FnMut(&str) -> u8,
) {
    let time = |when: f64, k: usize| match h.stored[k] {
        Some(raw) if f80_to_f64(raw) == when => raw,
        _ => crate::number::f64_to_f80(when),
    };
    let one = |what: u16, when: [u8; 10], who: u8, tail: &str| {
        rec(0x0A10, |p| {
            p.extend(what.to_le_bytes());
            p.extend(when);
            p.extend(u32::from(who).to_le_bytes());
            p.extend([0; 4]);
            subject(p);
            z(p, tail);
        })
    };
    let made_rec = one(
        0x0800 | u16::from(made),
        time(h.created.unwrap_or(0.0), 0),
        user(&h.creator),
        name,
    );
    out.push(made_rec.clone());
    match h.modified {
        Some(when) => out.push(one(
            0x0900 | u16::from(changed),
            time(when, 1),
            user(&h.modifier),
            "",
        )),
        None => out.push(made_rec),
    }
}

/// A cell position as version records store it.
fn pos(a: Address) -> [u8; 4] {
    let r = a.row.to_le_bytes();
    [r[0], r[1], a.sheet, a.col]
}

/// A version's cell records: 0x0A06 number, 0x0A07 + 0x0A08 formula,
/// 0x0A09 label, 0x0A0C blank; with styles kept each has its style bytes.
fn cell_records(out: &mut Records, ver: &Version) {
    let style_for = |a: Address| -> Vec<u8> {
        ver.styles
            .iter()
            .find(|(x, _)| *x == a)
            .map_or_else(|| DEFAULT_STYLE.to_vec(), |(_, s)| s.clone())
    };
    for (a, c) in &ver.cells {
        let a = *a;
        let style = |p: &mut Vec<u8>| {
            if ver.styles_kept {
                p.extend(style_for(a));
            }
        };
        match c {
            VersionCell::Number(n) => out.push(rec(0x0A06, |p| {
                p.extend(pos(a));
                p.extend(crate::number::f64_to_f80(*n));
                style(p);
            })),
            VersionCell::Label(t) => out.push(rec(0x0A09, |p| {
                p.extend(pos(a));
                style(p);
                z(p, t);
            })),
            VersionCell::Formula(Ok(e)) => match crate::encode::encode(e, FormulaDialect::R97, a) {
                Ok(tokens) => {
                    out.push(rec(0x0A07, |p| {
                        p.extend(pos(a));
                        p.push(0x0A);
                        style(p);
                    }));
                    out.push(rec(0x0A08, |p| {
                        p.extend(pos(a));
                        p.extend(u16::try_from(tokens.len()).unwrap_or(0).to_le_bytes());
                        p.extend(&tokens);
                    }));
                }
                Err(_) => out.push(rec(0x0A0C, |p| {
                    p.extend(pos(a));
                    style(p);
                })),
            },
            // A formula Lotus 456 could not read: saved blank.
            VersionCell::Formula(Err(_)) | VersionCell::Blank => out.push(rec(0x0A0C, |p| {
                p.extend(pos(a));
                style(p);
            })),
        }
    }
}

impl VersionedRange {
    /// Version `name` (case-sensitive, as in 1-2-3), by `creator` if
    /// given; the latest made if several match.
    pub fn version(&self, name: &str, creator: Option<&str>) -> Option<&Version> {
        latest(
            self.versions
                .iter()
                .filter(|v| v.name == name)
                .filter(|v| creator.is_none_or_eq(&v.history.creator)),
            |v| v.history.created,
        )
    }
}

fn latest<'a, T>(
    it: impl Iterator<Item = &'a T>,
    made: impl Fn(&T) -> Option<f64>,
) -> Option<&'a T> {
    it.fold(None, |best: Option<&T>, x| match best {
        Some(b) if made(b).unwrap_or(0.0) > made(x).unwrap_or(0.0) => Some(b),
        _ => Some(x),
    })
}

trait CreatorFilter {
    fn is_none_or_eq(&self, s: &str) -> bool;
}

impl CreatorFilter for Option<&str> {
    fn is_none_or_eq(&self, s: &str) -> bool {
        match self {
            None => true,
            Some(c) => c.eq_ignore_ascii_case(s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    fn z(s: &str) -> String {
        s.bytes().map(|b| format!("{b:02x} ")).collect::<String>() + "00 "
    }

    /// Records as 1-2-3 9.8 saved them (probes/versions/vers1.123 and
    /// vers3.123, the user renamed): a range with versions Best (made,
    /// then changed), Worst (with a comment, protected) and Original
    /// (hidden, styles kept), and a group.
    #[test]
    fn reads_1_2_3s_records() {
        let when = "7e 73 fe 2b 04 c9 14 b5 0e 40"; // 46356.785...
        let later = "0a 7a ca 0e 53 c9 14 b5 0e 40"; // 46356.786...
        let best = format!("01 {}01 01 {}", z("Best"), z("SALES"));
        let recs: Vec<(u16, Vec<u8>)> = vec![
            (
                0x0A0E,
                hex(&format!(
                    "03 00 00 00 01 00 00 00 01 {}{}",
                    z("someone"),
                    z("x")
                )),
            ),
            (
                0x0A03,
                hex(&format!(
                    "04 00 00 00 04 00 00 02 02 00 02 00 01 00 01 {}01 {}01 00 00",
                    z("SALES"),
                    z("Best")
                )),
            ),
            (
                0x0A04,
                hex(&format!(
                    "03 00 00 00 00 01 00 00 01 01 {}01 01 {}",
                    z("Best"),
                    z("SALES")
                )),
            ),
            (
                0x0A10,
                hex(&format!(
                    "03 00 00 00 89 08 {when} 01 00 00 00 00 00 00 00 03 02 {best}{}",
                    z("Best")
                )),
            ),
            (
                0x0A10,
                hex(&format!(
                    "03 00 00 00 9e 09 {later} 01 00 00 00 00 00 00 00 03 02 {best}00"
                )),
            ),
            (
                0x0A06,
                hex("03 00 00 00 04 00 00 02 00 00 00 00 00 00 00 b0 02 40"),
            ),
            (0x0A07, hex("03 00 00 00 05 00 00 02 0a")),
            (
                0x0A08,
                hex("03 00 00 00 05 00 00 02 0e 00 01 07 04 00 00 02 01 07 04 00 00 03 0f 03"),
            ),
            (0x0A09, hex(&format!("03 00 00 00 05 00 00 03 {}", z("x")))),
            (
                0x0A04,
                hex(&format!(
                    "03 00 00 00 00 01 00 01 01 01 {}01 01 {}",
                    z("Worst"),
                    z("SALES")
                )),
            ),
            (
                0x0A02,
                hex(&format!(
                    "03 00 00 00 03 02 01 {}01 01 {}00 {}",
                    z("Worst"),
                    z("SALES"),
                    z("bad case")
                )),
            ),
            (
                0x0A04,
                hex(&format!(
                    "03 00 00 00 01 01 01 01 01 01 {}01 01 {}",
                    z("Original"),
                    z("SALES")
                )),
            ),
            (
                0x0A09,
                hex(&format!(
                    "03 00 00 00 05 00 00 03 {}{}",
                    "00 ".repeat(37),
                    z("y")
                )),
            ),
            (
                0x0A0F,
                hex(&format!("03 00 00 00 00 00 00 00 01 {}00 03", z("Grp"))),
            ),
            (
                0x0A02,
                hex(&format!(
                    "03 00 00 00 03 03 01 {}00 {}",
                    z("Grp"),
                    z("group comment")
                )),
            ),
            (
                0x0A10,
                hex(&format!(
                    "03 00 00 00 8a 08 {when} 01 00 00 00 00 00 00 00 03 03 01 {}{}",
                    z("Grp"),
                    z("Grp")
                )),
            ),
        ];
        let v = read(recs.iter().map(|(op, p)| (*op, p.as_slice())));
        let r = v.range("sales").unwrap();
        assert_eq!(
            (r.start, r.end),
            (Address::new(0, 2, 4), Address::new(0, 3, 5))
        );
        assert_eq!(r.current.as_deref(), Some("Best"));
        assert!(
            r.version("best", None).is_none(),
            "names are case-sensitive"
        );
        let b = r.version("Best", Some("SOMEONE")).unwrap();
        assert_eq!(b.history.creator, "someone");
        assert!(b.history.modified.unwrap() > b.history.created.unwrap());
        assert_eq!(
            b.cells[0],
            (Address::new(0, 2, 4), VersionCell::Number(11.0))
        );
        let VersionCell::Formula(Ok(e)) = &b.cells[1].1 else {
            panic!("{:?}", b.cells[1]);
        };
        assert_eq!(e.to_lotus(Address::new(0, 2, 5)), "C5+D5");
        assert_eq!(b.cells[2].1, VersionCell::Label("x".into()));
        let w = r.version("Worst", None).unwrap();
        assert_eq!(w.history.comment.as_deref(), Some("bad case"));
        assert!(w.protected && !w.hidden);
        let o = r.version("Original", None).unwrap();
        assert!(o.hidden);
        assert_eq!(o.cells[0].1, VersionCell::Label("y".into()));
        let g = v.group("Grp", None).unwrap();
        assert_eq!(g.history.comment.as_deref(), Some("group comment"));
        assert_eq!(g.history.creator, "someone");
    }

    /// probes/versions/vers4.123: group Plan with SALES Best and COSTS Low.
    #[test]
    fn reads_group_members() {
        let member = |v: &str, r: &str| {
            hex(&format!(
                "03 00 00 00 03 01 {}02 01 {}{}{}01 01 {}",
                z("Plan"),
                z(v),
                z("someone"),
                z("indows 95"),
                z(r)
            ))
        };
        let recs: Vec<(u16, Vec<u8>)> = vec![
            (
                0x0A0F,
                hex(&format!("03 00 00 00 00 00 02 00 01 {}00 03", z("Plan"))),
            ),
            (0x0A11, member("Best", "SALES")),
            (0x0A11, member("Low", "COSTS")),
        ];
        let v = read(recs.iter().map(|(op, p)| (*op, p.as_slice())));
        let g = v.group("Plan", None).unwrap();
        assert_eq!(
            g.members,
            [
                GroupMember {
                    range: "SALES".into(),
                    version: "Best".into(),
                    creator: "someone".into()
                },
                GroupMember {
                    range: "COSTS".into(),
                    version: "Low".into(),
                    creator: "someone".into()
                }
            ]
        );
    }

    /// Showing a group puts its versions' cells on the sheet; what was
    /// typed into the range since goes back into the version it replaces
    /// (probes/versions/v5: 99 typed under Worst comes back with it).
    #[test]
    fn showing_a_group() {
        let a1 = Address::new(0, 0, 0);
        let b1 = Address::new(0, 1, 0);
        let version = |name: &str, cells: Vec<(Address, VersionCell)>| Version {
            name: name.into(),
            history: History::default(),
            hidden: false,
            protected: false,
            styles_kept: false,
            cells,
            styles: Vec::new(),
        };
        let mut wb = crate::Workbook::default();
        wb.set(a1, crate::Cell::Number(99.0));
        wb.versions.ranges.push(VersionedRange {
            name: "SALES".into(),
            start: a1,
            end: b1,
            current: Some("Worst".into()),
            versions: vec![
                version(
                    "Best",
                    vec![
                        (a1, VersionCell::Number(11.0)),
                        (b1, VersionCell::Label("hi".into())),
                    ],
                ),
                version("Worst", vec![(a1, VersionCell::Number(11.0))]),
            ],
        });
        let group = |name: &str, v: &str| VersionGroup {
            name: name.into(),
            history: History::default(),
            members: vec![GroupMember {
                range: "SALES".into(),
                version: v.into(),
                creator: String::new(),
            }],
        };
        wb.versions.groups = vec![group("Plan", "Best"), group("Other", "Worst")];
        assert!(wb.show_version_group("plan").is_err());
        wb.show_version_group("Plan").unwrap();
        assert_eq!(wb.get(a1), Some(&crate::Cell::Number(11.0)));
        assert!(matches!(wb.get(b1), Some(crate::Cell::Label { text, .. }) if text == "hi"));
        assert_eq!(wb.versions.ranges[0].current.as_deref(), Some("Best"));
        assert_eq!(wb.versions.shown.as_deref(), Some("Plan"));
        wb.show_version_group("Other").unwrap();
        assert_eq!(wb.get(a1), Some(&crate::Cell::Number(99.0)));
        assert_eq!(wb.get(b1), None);
        assert_eq!(wb.versions.shown.as_deref(), Some("Other"));
    }
}

/// Files 1-2-3 9.8 saved with versions (probes/versions; they hold the
/// user's name, so they are kept outside the repository, at
/// LOTUS456_PROBES): their version records, read and written again, are
/// the same bytes.
#[cfg(test)]
mod round_trip {
    #[test]
    fn version_records_written_as_1_2_3_does() {
        let Some(root) = std::env::var_os("LOTUS456_PROBES") else {
            return;
        };
        let dir = std::path::Path::new(&root).join("versions");
        for f in [
            "vers1", "vers2", "vers3", "vers4", "vers6", "vers8", "vers10",
        ] {
            let bytes = std::fs::read(dir.join(format!("{f}.123"))).unwrap();
            let mut recs = Vec::new();
            let mut i = 0;
            while i + 4 <= bytes.len() {
                let op = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
                let n = u16::from_le_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
                if (0x0A00..=0x0A1F).contains(&op) {
                    recs.push((op, bytes[i + 4..i + 4 + n].to_vec()));
                }
                i += 4 + n;
            }
            let v = super::read(recs.iter().map(|(o, p)| (*o, p.as_slice())));
            let out = super::encode(&v);
            for (k, (a, b)) in recs.iter().zip(&out).enumerate() {
                assert_eq!(a, b, "{f}: record {k}");
            }
            assert_eq!(recs.len(), out.len(), "{f}");
        }
    }
}
