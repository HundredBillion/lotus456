//! Saving and reading files from macros: Classic File Save, Retrieve and
//! Xtract, and {FILE-SAVE}, {FILE-RETRIEVE} and {FILE-EXTRACT}.
//!
//! Files are saved in the format their extension names: .123 (1-2-3 9's
//! own), .wk4, .wk3 or .wk1 (see lotus_file::writer). A name with no
//! extension gets .123, as in 1-2-3 9.

use super::{ErrorKind, Runner};
use crate::Host;
use lotus_calc::commands::{store_values_for_file, value_cell};
use lotus_calc::Engine;
#[cfg(test)]
use lotus_calc::Value;
use lotus_file::edit::{copied, formula_cell};
use lotus_file::{Address, Block, Cell, SaveFormat, Workbook};

/// Resolve a keystroke macro's filename relative to its workbook directory.
pub fn macro_path(directory: &std::path::Path, name: &str) -> std::path::PathBuf {
    directory.join(name.replace('\\', "/"))
}

#[test]
fn dos_relative_path_uses_native_components() {
    let root = std::path::Path::new("workbooks");
    assert_eq!(
        macro_path(root, r"sub\file.wk1"),
        root.join("sub").join("file.wk1")
    );
}

/// What to do when the file being saved exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Existing {
    Cancel,
    Replace,
    Backup,
}

/// A name as saved: with .123 added when it has no extension.
pub(crate) fn save_name(name: &str) -> String {
    let n = name.trim();
    let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
    if base.contains('.') {
        n.to_string()
    } else {
        format!("{n}.123")
    }
}

fn format_for(name: &str, command: &str) -> Result<SaveFormat, ErrorKind> {
    SaveFormat::for_path(name)
        .ok_or_else(|| ErrorKind::cmd(command, format!("{name}: cannot save in this format")))
}

/// The part of `wb` in `b`, moved to start at A:A1. Formulas move like a
/// copy; with `values`, formulas become their values.
fn extract(wb: &Workbook, b: Block, values: bool) -> Workbook {
    let eng = Engine::new(wb);
    let mut out = Workbook::default();
    let (ds, dc, dr) = (
        -(b.start.sheet as i32),
        -(b.start.col as i32),
        -(b.start.row as i32),
    );
    for a in b.addresses() {
        let to = Address::new(
            a.sheet - b.start.sheet,
            a.col - b.start.col,
            a.row - b.start.row,
        );
        let cell = match wb.get(a) {
            None => None,
            Some(Cell::Formula { .. }) if values => value_cell(&eng.value(a)),
            Some(Cell::Formula { expr: Ok(e), .. }) => Some(formula_cell(copied(e, ds, dc, dr))),
            Some(c) => Some(c.clone()),
        };
        if let Some(c) = cell {
            out.set(to, c);
        }
        if let Some(f) = wb
            .sheets
            .get(a.sheet as usize)
            .and_then(|s| s.formats.get(a.row, a.col))
        {
            out.set_format(to, *f);
        }
    }
    for s in b.start.sheet..=b.end.sheet {
        if let Some(sheet) = wb.sheets.get(s as usize) {
            let dst = out.sheet_mut(s - b.start.sheet);
            for c in b.start.col..=b.end.col {
                if let Some(&w) = sheet.col_widths.get(&c) {
                    dst.col_widths.insert(c - b.start.col, w);
                }
            }
        }
    }
    out
}

impl<H: Host> Runner<'_, H> {
    /// Whether saving as `name` needs the Cancel/Replace/Backup question.
    pub(crate) fn needs_confirm(&mut self, name: &str) -> bool {
        self.host.file_exists(&save_name(name))
    }

    /// Save the workbook (or, with `part`, a range of it: File Xtract) as
    /// `name`. Returns false when cancelled.
    pub(crate) fn save_file(
        &mut self,
        name: &str,
        format: Option<SaveFormat>,
        existing: Existing,
        part: Option<(Block, bool)>,
        command: &str,
    ) -> Result<bool, ErrorKind> {
        let name = save_name(name);
        let format = match format {
            Some(f) => f,
            None => format_for(&name, command)?,
        };
        let exists = self.host.file_exists(&name);
        if exists && existing == Existing::Cancel {
            return Ok(false);
        }
        let bytes = match part {
            Some((b, values)) => {
                let mut wb = extract(self.wb, b, values);
                store_values_for_file(&mut wb, Some(&name));
                lotus_file::write(&wb, format)
            }
            None => {
                store_values_for_file(self.wb, Some(&name));
                let setup = &self.classic_settings.print.setup;
                setup.to_file(&mut self.wb.print, &self.wb.names);
                lotus_file::write(self.wb, format)
            }
        }
        .map_err(|e| ErrorKind::cmd(command, e.to_string()))?;
        if exists && existing == Existing::Backup {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            let backup = format!("{stem}.bak");
            if name.eq_ignore_ascii_case(&backup) {
                return Err(ErrorKind::cmd(command, "backup name matches workbook name"));
            }
            self.host.write_with_backup(&name, &bytes, &backup)
        } else {
            self.host.write_file(&name, &bytes)
        }
        .map_err(|e| ErrorKind::cmd(command, e))?;
        if part.is_none() {
            self.file_name = Some(name);
        }
        Ok(true)
    }

    /// Replace the workbook with a file from disk. The running macro was in
    /// the old file, so it ends; the new file's \0 macro, if any, runs (as
    /// 1-2-3 does with autoexecute macros on).
    pub(crate) fn retrieve_file(&mut self, name: &str, command: &str) -> Result<(), ErrorKind> {
        let name = name.trim();
        if !self.host.may_retrieve(name) {
            return Ok(());
        }
        // 1-2-3 retrieves `blank` as blank.123 (probes/close/fr.sh).
        let name = if std::path::Path::new(name).extension().is_none()
            && !self.host.file_exists(name)
            && self.host.file_exists(&format!("{name}.123"))
        {
            format!("{name}.123")
        } else {
            name.to_string()
        };
        let name = name.as_str();
        let bytes = self
            .host
            .read_file(name)
            .map_err(|e| ErrorKind::cmd(command, e))?;
        let file = lotus_file::read(&bytes)
            .map_err(|e| ErrorKind::cmd(command, format!("{name}: {e}")))?;
        *self.wb = file.workbook;
        self.classic_settings.print.setup =
            lotus_print::PageSetup::from_file(&self.wb.print, &self.wb.names);
        self.file_name = Some(name.to_string());
        self.pointer = Address::new(0, 0, 0);
        self.selected = None;
        self.stack.clear();
        self.pos = None;
        if let Some(n) = self.wb.name("\\0") {
            let start = n.start;
            self.goto(start);
        }
        Ok(())
    }

    /// The R9 file commands. Some(()) = handled.
    pub(crate) fn file_command(
        &mut self,
        key: &str,
        args: &[String],
    ) -> Result<Option<()>, ErrorKind> {
        let text = |i: usize| -> Option<String> {
            args.get(i)
                .map(|s| super::unquote(s).trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let file_type = |i: usize| -> Result<Option<SaveFormat>, ErrorKind> {
            match text(i).map(|t| t.to_ascii_lowercase()).as_deref() {
                None => Ok(None),
                Some("1-2-3") => Ok(Some(SaveFormat::Lotus123)),
                Some("1-2-3 (wk4)") => Ok(Some(SaveFormat::Wk4)),
                Some("1-2-3 (wk3)") => Ok(Some(SaveFormat::Wk3)),
                Some("1-2-3 (wk1)") => Ok(Some(SaveFormat::Wk1)),
                Some(t) => Err(ErrorKind::Unsupported(format!("{{{key}}} as {t:?}"))),
            }
        };
        let existing = |i: usize, me: &mut Self, name: &str| -> Result<Existing, ErrorKind> {
            Ok(match text(i).map(|t| t.to_ascii_lowercase()).as_deref() {
                Some("backup") => Existing::Backup,
                Some("replace") => Existing::Replace,
                Some(t) => {
                    return Err(ErrorKind::cmd(
                        key,
                        format!("{t:?} is not backup or replace"),
                    ))
                }
                // The Backup, Replace, Cancel dialog box.
                None if me.needs_confirm(name) => {
                    let items: Vec<crate::MenuItem> = ["Backup", "Replace", "Cancel"]
                        .iter()
                        .map(|n| crate::MenuItem {
                            name: (*n).into(),
                            description: format!("{} exists", super::files::save_name(name)),
                        })
                        .collect();
                    match me.host.menu(&items) {
                        Some(0) => Existing::Backup,
                        Some(1) => Existing::Replace,
                        _ => Existing::Cancel,
                    }
                }
                None => Existing::Replace,
            })
        };
        match key {
            "FILE-SAVE" => {
                if text(2).is_some() {
                    return Err(ErrorKind::Unsupported("{FILE-SAVE} with a password".into()));
                }
                let Some(name) = text(0).or_else(|| self.file_name.clone()) else {
                    return Err(ErrorKind::cmd(key, "the file has no name yet"));
                };
                let fmt = file_type(1)?;
                let how = existing(3, self, &name)?;
                if !self.save_file(&name, fmt, how, None, key)? {
                    // Cancel in the dialog box ends the macro (help).
                    self.stack.clear();
                    self.pos = None;
                }
            }
            "FILE-EXTRACT" => {
                let Some(name) = text(0) else {
                    return Err(ErrorKind::cmd(key, "the file name is missing"));
                };
                if text(2).is_some() {
                    return Err(ErrorKind::Unsupported(
                        "{FILE-EXTRACT} with a password".into(),
                    ));
                }
                let fmt = file_type(1)?;
                let b = match args.get(4).filter(|s| !s.trim().is_empty()) {
                    Some(r) => {
                        let (s, e) = self.location(&super::unquote(r), key)?;
                        Block::new(s, e)
                    }
                    None => self.selection(),
                };
                let values = match text(5).map(|t| t.to_ascii_lowercase()).as_deref() {
                    None | Some("formulas") => false,
                    Some("values") => true,
                    Some(t) => {
                        return Err(ErrorKind::cmd(
                            key,
                            format!("{t:?} is not formulas or values"),
                        ))
                    }
                };
                let how = existing(3, self, &name)?;
                if !self.save_file(&name, fmt, how, Some((b, values)), key)? {
                    self.stack.clear();
                    self.pos = None;
                }
            }
            "FILE-RETRIEVE" => {
                let Some(name) = text(0) else {
                    return Err(ErrorKind::cmd(key, "the file name is missing"));
                };
                if text(1).is_some() {
                    return Err(ErrorKind::Unsupported(
                        "{FILE-RETRIEVE} with a password".into(),
                    ));
                }
                self.retrieve_file(&name, key)?;
            }
            _ => return Ok(None),
        }
        Ok(Some(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_get_wk4_when_they_have_no_extension() {
        assert_eq!(save_name("budget"), "budget.123");
        assert_eq!(save_name("BUDGET.WK1"), "BUDGET.WK1");
        assert_eq!(save_name("c:\\data.dir\\july"), "c:\\data.dir\\july.123");
    }

    #[test]
    fn extract_moves_the_range_to_a1() {
        let mut wb = Workbook::default();
        let a = |s: &str| s.parse::<Address>().unwrap();
        wb.set(a("A:C3"), Cell::Number(2.0));
        wb.set(
            a("A:D3"),
            formula_cell(lotus_file::parse::parse("C3*10", a("A:D3")).unwrap()),
        );
        let out = extract(&wb, Block::new(a("A:C3"), a("A:D3")), false);
        assert_eq!(Engine::new(&out).value(a("A:B1")), Value::Number(20.0));
        let out = extract(&wb, Block::new(a("A:D3"), a("A:D3")), true);
        assert_eq!(out.get(a("A:A1")), Some(&Cell::Number(20.0)));
    }
}
