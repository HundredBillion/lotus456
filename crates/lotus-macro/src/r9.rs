//! 1-2-3 9's long-form worksheet commands ({EDIT-QUICK-COPY},
//! {INSERT-ROWS}, {SORT}, {STYLE-NUMBER-FORMAT}, ...), with the argument
//! rules of 1-2-3 9.8's macro help. An omitted range means the current
//! selection: the range of the last {SELECT}, while the cell pointer has
//! not moved since; otherwise the current cell.

use super::{unquote, ErrorKind, Runner};
use crate::Host;
use lotus_calc::commands::{self, SortKey};
use lotus_file::{Address, Block, NumberFormat};

impl<H: Host> Runner<'_, H> {
    /// The current selection.
    pub(crate) fn selection(&self) -> Block {
        match self.selected {
            Some((b, at)) if at == self.pointer => b,
            _ => Block::cell(self.pointer),
        }
    }

    /// Argument `i` as a range, or the selection when it is omitted.
    fn range_arg(&self, args: &[String], i: usize, key: &str) -> Result<Block, ErrorKind> {
        match args.get(i).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(t) => {
                let (s, e) = self.location(&unquote(t), key)?;
                Ok(Block::new(s, e))
            }
            None => Ok(self.selection()),
        }
    }

    /// Argument `i` as lower-case text, if given.
    fn text_arg(args: &[String], i: usize) -> Option<String> {
        args.get(i)
            .map(|s| unquote(s).trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
    }

    fn yes_arg(args: &[String], i: usize, key: &str) -> Result<bool, ErrorKind> {
        match Self::text_arg(args, i).as_deref() {
            None | Some("no") | Some("0") => Ok(false),
            Some("yes") | Some("1") => Ok(true),
            Some(t) => Err(ErrorKind::cmd(key, format!("{t:?} is not yes or no"))),
        }
    }

    fn number_arg(&self, args: &[String], i: usize, key: &str) -> Result<Option<f64>, ErrorKind> {
        match args.get(i).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(t) => self.number(t, key).map(Some),
            None => Ok(None),
        }
    }

    fn order_arg(args: &[String], i: usize, key: &str) -> Result<bool, ErrorKind> {
        match Self::text_arg(args, i).as_deref() {
            Some("ascend" | "ascending" | "a") => Ok(true),
            Some("descend" | "descending" | "d") => Ok(false),
            other => Err(ErrorKind::cmd(
                key,
                format!("the sort order must be \"ascend\" or \"descend\", not {other:?}"),
            )),
        }
    }

    /// Run `key` if it is one of the commands here. Some(()) = handled.
    pub(crate) fn r9_command(
        &mut self,
        key: &str,
        args: &[String],
    ) -> Result<Option<()>, ErrorKind> {
        let edit_err = |e: lotus_file::EditError| ErrorKind::cmd(key, e.to_string());
        let sheets = |b: Block| (b.start.sheet, b.end.sheet);
        match key {
            "SELECT" | "EDIT-GOTO" => {
                if Self::text_arg(args, 2).is_some_and(|t| t != "range") {
                    return Err(ErrorKind::Unsupported(format!(
                        "{{{key}}} of charts, drawings and query tables"
                    )));
                }
                let b = self.range_arg(args, 0, key)?;
                let cell = match args.get(1).filter(|s| !s.trim().is_empty()) {
                    Some(p) => self.location(&unquote(p), key)?.0,
                    None => b.start,
                };
                self.commit_entry()?;
                self.pointer = cell;
                self.selected = Some((b, cell));
            }
            "EDIT-CLEAR" => {
                let b = self.range_arg(args, 0, key)?;
                let what = Self::text_arg(args, 1).unwrap_or_else(|| "contents".into());
                if matches!(what.as_str(), "contents" | "both") {
                    self.wb.erase(b);
                }
                if matches!(what.as_str(), "styles" | "both") {
                    self.wb.set_format_range(b.start, b.end, None);
                    for s in b.start.sheet..=b.end.sheet {
                        let sheet = self.wb.sheet_mut(s);
                        for c in b.start.col..=b.end.col {
                            sheet.styles.assign(c, b.start.row, b.end.row, None);
                        }
                    }
                } else if what != "contents" {
                    return Err(ErrorKind::cmd(key, format!("unknown property {what:?}")));
                }
            }
            "EDIT-QUICK-COPY" | "EDIT-QUICK-MOVE" => {
                let to = self.range_arg(args, 0, key)?;
                let from = self.range_arg(args, 1, key)?;
                if key == "EDIT-QUICK-COPY" {
                    self.wb.copy(from, to).map_err(edit_err)?;
                } else {
                    self.wb.move_block(from, to.start).map_err(edit_err)?;
                }
            }
            "RANGE-VALUE" => {
                // The help's example ({RANGE-VALUE TOTALS;JUNE_TOTALS},
                // "from TOTALS to JUNE_TOTALS") contradicts its own syntax
                // line; the syntax (destination first) is followed here.
                let to = self.range_arg(args, 0, key)?;
                let from = self.range_arg(args, 1, key)?;
                commands::range_value(self.wb, from, to.start).map_err(edit_err)?;
            }
            "RANGE-TRANSPOSE" => {
                let to = self.range_arg(args, 0, key)?;
                let how = Self::text_arg(args, 1).unwrap_or_else(|| "rows-to-columns".into());
                let from = self.range_arg(args, 2, key)?;
                if how != "rows-to-columns" || from.sheets() > 1 {
                    return Err(ErrorKind::Unsupported(format!("{{{key}}} across sheets")));
                }
                commands::range_transpose(self.wb, from, to.start).map_err(edit_err)?;
            }
            "INSERT-ROWS" | "INSERT-COLUMNS" => {
                let b = self.range_arg(args, 0, key)?;
                if Self::yes_arg(args, 2, key)? {
                    return Err(ErrorKind::Unsupported(format!(
                        "{{{key}}} of part of a {}",
                        if key == "INSERT-ROWS" {
                            "row"
                        } else {
                            "column"
                        }
                    )));
                }
                if key == "INSERT-ROWS" {
                    let n = self
                        .number_arg(args, 1, key)?
                        .map_or(b.rows(), |n| n as u32);
                    self.wb
                        .insert_rows(
                            sheets(b),
                            b.start.row,
                            u16::try_from(n)
                                .map_err(|_| edit_err(lotus_file::EditError::OffSheet))?,
                        )
                        .map_err(edit_err)?;
                } else {
                    let n = self
                        .number_arg(args, 1, key)?
                        .map_or(b.cols(), |n| n as u32);
                    self.wb
                        .insert_cols(
                            sheets(b),
                            b.start.col,
                            u8::try_from(n)
                                .map_err(|_| edit_err(lotus_file::EditError::OffSheet))?,
                        )
                        .map_err(edit_err)?;
                }
            }
            "DELETE-ROWS" | "DELETE-COLUMNS" => {
                let b = self.range_arg(args, 0, key)?;
                if Self::yes_arg(args, 1, key)? {
                    return Err(ErrorKind::Unsupported(format!(
                        "{{{key}}} of part of a {}",
                        if key == "DELETE-ROWS" {
                            "row"
                        } else {
                            "column"
                        }
                    )));
                }
                if key == "DELETE-ROWS" {
                    self.wb.delete_selected_rows(b);
                } else {
                    self.wb.delete_selected_cols(b);
                }
            }
            "INSERT-SHEETS" => {
                let after = match Self::text_arg(args, 0).as_deref() {
                    None | Some("after") => true,
                    Some("before") => false,
                    Some(t) => {
                        return Err(ErrorKind::cmd(key, format!("{t:?} is not before or after")))
                    }
                };
                let n = self.number_arg(args, 1, key)?.unwrap_or(1.0);
                if !(1.0..=255.0).contains(&n) {
                    return Err(ErrorKind::cmd(key, "the number of sheets must be 1 to 255"));
                }
                let b = self.range_arg(args, 2, key)?;
                let at = b.start.sheet.saturating_add(u8::from(after));
                self.wb.insert_sheets(at, n as u8).map_err(edit_err)?;
            }
            "DELETE-SHEETS" => {
                let b = self.range_arg(args, 0, key)?;
                self.wb.delete_sheets(b.start.sheet, b.sheets() as u8);
            }
            "RANGE-NAME-CREATE" => {
                let name = unquote(args.first().map_or("", |s| s.as_str()))
                    .trim()
                    .to_string();
                if name.is_empty() || name.chars().count() > 15 || name.parse::<Address>().is_ok() {
                    return Err(ErrorKind::cmd(
                        key,
                        format!("{name:?} is not a valid range name"),
                    ));
                }
                let b = self.range_arg(args, 1, key)?;
                self.wb.set_name(&name, b);
            }
            "RANGE-NAME-DELETE" => {
                let name = unquote(args.first().map_or("", |s| s.as_str()));
                if !self.wb.delete_name(name.trim()) {
                    return Err(ErrorKind::cmd(
                        key,
                        format!("there is no range named {name}"),
                    ));
                }
            }
            "RANGE-NAME-DELETE-ALL" => self.wb.names.clear(),
            "COLUMN-WIDTH" => {
                let w = self
                    .number_arg(args, 0, key)?
                    .ok_or_else(|| ErrorKind::cmd(key, "the width is missing"))?;
                if !(1.0..=240.0).contains(&w) {
                    return Err(ErrorKind::cmd(key, "the width must be 1 to 240"));
                }
                let b = self.range_arg(args, 1, key)?;
                self.set_column_widths(b, Some(w as u8));
            }
            "COLUMN-WIDTH-RESET" | "SHOW-COLUMNS" => {
                let b = self.range_arg(args, 0, key)?;
                self.set_column_widths(b, None);
            }
            "HIDE-COLUMNS" => {
                let b = self.range_arg(args, 0, key)?;
                self.set_column_widths(b, Some(0));
            }
            "SHEET-NAME" | "SHEET-NAME-DELETE" => {
                let (new, old) = if key == "SHEET-NAME" {
                    let n = unquote(args.first().map_or("", |s| s.as_str()))
                        .trim()
                        .to_string();
                    if n.is_empty() {
                        return Err(ErrorKind::cmd(key, "the new name is missing"));
                    }
                    (Some(n), args.get(1))
                } else {
                    (None, args.first())
                };
                let sheet = match old
                    .map(|s| unquote(s).trim().to_string())
                    .filter(|s| !s.is_empty())
                {
                    None => self.pointer.sheet,
                    Some(o) => self
                        .wb
                        .sheets
                        .iter()
                        .enumerate()
                        .position(|(i, s)| s.display_name(i as u8).eq_ignore_ascii_case(&o))
                        .ok_or_else(|| ErrorKind::cmd(key, format!("there is no sheet {o:?}")))?
                        as u8,
                };
                self.wb.sheet_mut(sheet).name = new;
            }
            "FILL" => {
                let given = args.first().is_some_and(|s| !s.trim().is_empty());
                let sel = self.selection();
                let range = if given {
                    self.range_arg(args, 0, key)?
                } else if sel.start != sel.end {
                    sel
                } else {
                    self.classic_settings
                        .fill_range
                        .ok_or_else(|| ErrorKind::cmd(key, "there is no fill range"))?
                };
                let (s0, st0, sp0) = self.classic_settings.fill.unwrap_or((0.0, 1.0, 8191.0));
                let start = self.number_arg(args, 1, key)?.unwrap_or(s0);
                let step = self.number_arg(args, 2, key)?.unwrap_or(st0);
                let stop = self.number_arg(args, 3, key)?.unwrap_or(sp0);
                let unit = match Self::text_arg(args, 4).as_deref() {
                    None | Some("numeric") | Some("day") => 1.0,
                    Some("week") => 7.0,
                    Some("hour") => 1.0 / 24.0,
                    Some("minute") => 1.0 / 1440.0,
                    Some("second") => 1.0 / 86400.0,
                    Some(u @ ("month" | "quarter" | "year")) => {
                        return Err(ErrorKind::Unsupported(format!("{{FILL}} by {u}")))
                    }
                    Some(u) => return Err(ErrorKind::cmd(key, format!("unknown units {u:?}"))),
                };
                self.classic_settings.fill_range = Some(range);
                self.classic_settings.fill = Some((start, step, stop));
                commands::data_fill(self.wb, range, start, step * unit, stop);
            }
            "SORT-KEY-DEFINE" => {
                let n = self
                    .number_arg(args, 0, key)?
                    .filter(|n| (1.0..=255.0).contains(n))
                    .ok_or_else(|| ErrorKind::cmd(key, "the key number must be 1 to 255"))?;
                let b = self.range_arg(args, 1, key)?;
                let asc = Self::order_arg(args, 2, key)?;
                self.classic_settings
                    .sort_keys
                    .insert(n as u8, (b.start, asc));
            }
            "SORT-RESET" => {
                self.classic_settings.sort_keys.clear();
                self.classic_settings.sort_range = None;
            }
            "SORT" => {
                let range = match args.first().filter(|s| !s.trim().is_empty()) {
                    Some(_) => self.range_arg(args, 0, key)?,
                    None => self
                        .classic_settings
                        .sort_range
                        .filter(|_| self.selected.is_none())
                        .unwrap_or_else(|| self.selection()),
                };
                for k in 0..3usize {
                    let i = 1 + 2 * k;
                    if args.get(i).is_some_and(|s| !s.trim().is_empty()) {
                        let b = self.range_arg(args, i, key)?;
                        let asc = Self::order_arg(args, i + 1, key)?;
                        self.classic_settings
                            .sort_keys
                            .insert(k as u8 + 1, (b.start, asc));
                    }
                }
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
                    return Err(ErrorKind::cmd(key, "no sort key is defined"));
                }
                self.classic_settings.sort_range = Some(range);
                commands::data_sort(self.wb, range, &keys);
            }
            "STYLE-NUMBER-FORMAT" => {
                if Self::text_arg(args, 2).is_some() {
                    return Err(ErrorKind::Unsupported(
                        "{STYLE-NUMBER-FORMAT} parentheses".into(),
                    ));
                }
                if Self::text_arg(args, 4).is_some() {
                    return Err(ErrorKind::Unsupported(
                        "{STYLE-NUMBER-FORMAT} with a currency name".into(),
                    ));
                }
                let b = self.range_arg(args, 3, key)?;
                let Some(name) = Self::text_arg(args, 0) else {
                    return Ok(Some(())); // the format stays as it is
                };
                let dec = match self.number_arg(args, 1, key)? {
                    Some(d) if (0.0..=15.0).contains(&d) => d as u8,
                    Some(_) => return Err(ErrorKind::cmd(key, "decimals must be 0 to 15")),
                    None => 2,
                };
                // Release 9 no longer has +/- and Automatic formats: the
                // help says these have no effect.
                let code = match name.as_str() {
                    "fixed" => dec, // kind 0
                    "scientific" => 0x10 | dec,
                    "currency" => 0x20 | dec,
                    "percent" => 0x30 | dec,
                    "comma" => 0x40 | dec,
                    "general" => 0x71,
                    "dd-mmm-yy" => 0x72,
                    "dd-mmm" => 0x73,
                    "mmm-yy" => 0x74,
                    "text" => 0x75,
                    "hidden" => 0x76,
                    "hh:mm:ss am/pm" => 0x77,
                    "hh:mm am/pm" => 0x78,
                    "date-long-international" => 0x79,
                    "date-short-international" => 0x7A,
                    "time-long-international" => 0x7B,
                    "time-short-international" => 0x7C,
                    "label" => 0x7D,
                    "+/-" | "automatic" => return Ok(Some(())),
                    other => return Err(ErrorKind::cmd(key, format!("unknown format {other:?}"))),
                };
                for at in b.addresses().collect::<Vec<_>>() {
                    let prot = self.wb.format_at(at).code & 0x80;
                    self.wb.set_format(at, NumberFormat::from_code(code | prot));
                }
            }
            "STYLE-NUMBER-FORMAT-RESET" => {
                let b = self.range_arg(args, 0, key)?;
                self.wb.set_format_range(b.start, b.end, None);
            }
            _ => return Ok(None),
        }
        Ok(Some(()))
    }
}
