//! The Version Manager @functions: @VERSIONCURRENT, @VERSIONDATA,
//! @VERSIONINFO, @SCENARIOINFO and @SCENARIOLAST, on the versions read
//! from the file (lotus_file::versions).
//!
//! What 1-2-3 9.8 gives, from probes (analysis/scripts/probes/versions,
//! v1-v3):
//! - version and group names are case-sensitive ("best" is not "Best");
//!   the option is not ("CREATOR" works); an unknown option is ERR;
//! - @VERSIONCURRENT takes the range's name or exactly its address (a cell
//!   inside it is ERR);
//! - @VERSIONINFO "comment" of a version without one is ERR; "protected"
//!   is 1 for a hidden version too (1-2-3 sets both);
//! - @VERSIONDATA "value" of a formula is the cell's value on the sheet
//!   now, whichever version is named; the current version's cells are the
//!   sheet's; a cell outside the range is ERR, a blank one "";
//! - "created" and "modified" are text, not the date number the help
//!   promises: the date and time in the international forms
//!   (`11/30/2026 06:50:43 PM` under Wine's US settings);
//! - @SCENARIOLAST(file) is the version group last shown in that file in
//!   this session, ERR before one is (also after the file is opened
//!   again); the name may leave out .123, and without a folder it is
//!   looked for in the current folder (probes v4, v5).

use super::Call;
use crate::Value;
use lotus_file::formula::Expr;
use lotus_file::versions::{History, Version, VersionCell, VersionedRange};
use lotus_file::{Address, Cell};

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "VERSIONCURRENT" => match range_arg(c, 0).and_then(|r| r.current.clone()) {
            Some(n) => Value::Text(n),
            None => Value::Err,
        },
        "VERSIONINFO" => {
            let option = tri!(c.text(0)).to_ascii_lowercase();
            match version_arg(c, 1, 2, 3) {
                Some((_, v)) => info(&option, &v.history, v.hidden, v.protected),
                None => Value::Err,
            }
        }
        "SCENARIOINFO" => {
            let option = tri!(c.text(0)).to_ascii_lowercase();
            let name = tri!(c.text(1));
            let creator = if c.n() > 2 {
                Some(tri!(c.text(2)))
            } else {
                None
            };
            match c.eng.wb.versions.group(&name, creator.as_deref()) {
                Some(g) => info(&option, &g.history, false, false),
                None => Value::Err,
            }
        }
        "SCENARIOLAST" => {
            let file = tri!(c.text(0));
            let this = c.eng.session().path.as_deref();
            match (&c.eng.wb.versions.shown, this) {
                (Some(g), Some(this)) if same_file(&file, this) => Value::Text(g.clone()),
                _ => Value::Err,
            }
        }
        "VERSIONDATA" => {
            let option = tri!(c.text(0)).to_ascii_lowercase();
            let at = tri!(c.range(1)).start;
            let Some((range, v)) = version_arg(c, 2, 3, 4) else {
                return Value::Err;
            };
            let inside = (range.start.sheet..=range.end.sheet).contains(&at.sheet)
                && (range.start.col..=range.end.col).contains(&at.col)
                && (range.start.row..=range.end.row).contains(&at.row);
            if !inside {
                return Value::Err;
            }
            let current = range.current.as_deref() == Some(v.name.as_str());
            data(c, &option, at, v, current)
        }
        _ => super::NOT_MINE,
    }
}

/// The versioned range argument `i`: a range name, or exactly a range's
/// address.
fn range_arg<'w>(c: &Call<'_, 'w>, i: usize) -> Option<&'w VersionedRange> {
    let versions = &c.eng.wb.versions;
    if let Some(Expr::Name { name, .. }) = c.args.get(i) {
        if let Some(r) = versions.range(name) {
            return Some(r);
        }
    }
    let r = c.range(i).ok()?;
    versions.range_at(r.start, r.end)
}

/// Range argument `r`, version name `n` and optional creator `who`.
fn version_arg<'w>(
    c: &Call<'_, 'w>,
    r: usize,
    n: usize,
    who: usize,
) -> Option<(&'w VersionedRange, &'w Version)> {
    let range = range_arg(c, r)?;
    let name = c.text(n).ok()?;
    let creator = if c.n() > who {
        Some(c.text(who).ok()?)
    } else {
        None
    };
    Some((range, range.version(&name, creator.as_deref())?))
}

fn info(option: &str, h: &History, hidden: bool, protected: bool) -> Value {
    let text = |s: &str| Value::Text(s.to_string());
    let date = |d: Option<f64>| d.and_then(date_time).map_or(Value::Err, Value::Text);
    match option {
        "creator" => text(&h.creator),
        "modifier" => text(&h.modifier),
        "created" => date(h.created),
        "modified" => date(h.modified.or(h.created)),
        "comment" => h.comment.as_deref().map_or(Value::Err, text),
        "hidden" => Value::bool(hidden),
        "protected" => Value::bool(protected || hidden),
        _ => Value::Err,
    }
}

fn data(c: &Call, option: &str, at: Address, v: &Version, current: bool) -> Value {
    // The current version's contents are the sheet's.
    let stored = v.cells.iter().find(|(a, _)| *a == at).map(|(_, x)| x);
    let formula = if current {
        match c.eng.wb.get(at) {
            Some(Cell::Formula { .. }) => Some(crate::entry::typed_contents(c.eng.wb, at)),
            _ => None,
        }
    } else {
        match stored {
            Some(VersionCell::Formula(Ok(e))) => Some(formula_text(e, at)),
            _ => None,
        }
    };
    match option {
        "formula" => formula.map_or(Value::Err, Value::Text),
        "value" if current || formula.is_some() => match c.eng.value(at) {
            Value::Blank => Value::Text(String::new()),
            v => v,
        },
        "value" => match stored {
            Some(VersionCell::Number(n)) => Value::Number(*n),
            Some(VersionCell::Label(t)) => Value::Text(t.clone()),
            Some(VersionCell::Formula(_)) => c.eng.value(at),
            Some(VersionCell::Blank) | None => Value::Text(String::new()),
        },
        _ => Value::Err,
    }
}

/// A date and time as the history functions give it: the long
/// international date and time (crate::intl).
fn date_time(n: f64) -> Option<String> {
    let (y, m, d) = crate::date::ymd(n.floor())?;
    let secs = ((n - n.floor()) * 86_400.0).round() as i64 % 86_400;
    let intl = crate::intl::current();
    Some(format!("{} {}", intl.date(y, m, d), intl.time(secs, true)))
}

/// Whether `name` (as a @SCENARIOLAST argument) is the file at `path`.
fn same_file(name: &str, path: &str) -> bool {
    let mut p = std::path::PathBuf::from(name.trim());
    if p.extension().is_none() {
        p.set_extension("123");
    }
    if p.is_relative() {
        match std::env::current_dir() {
            Ok(d) => p = d.join(p),
            Err(_) => return false,
        }
    }
    let path = std::path::Path::new(path);
    match (p.canonicalize(), path.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => p == path,
    }
}

/// A formula as 1-2-3 shows it: `+A1*2`.
fn formula_text(e: &Expr, at: Address) -> String {
    let t = e.to_lotus(at);
    match t.chars().next() {
        Some(ch) if ch.is_ascii_alphabetic() || ch == '$' || ch == '"' => format!("+{t}"),
        _ => t,
    }
}
