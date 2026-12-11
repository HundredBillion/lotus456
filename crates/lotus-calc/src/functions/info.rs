//! @INFO, @ISFILE, the add-in tests, @DATECONVERT, and @SOLVER, @DARWIN,
//! @DQUERY and @DATALINK without what they work with.
//!
//! The answers follow what 1-2-3 9.8 gave under Wine
//! (`tools/wine/calc-probe.sh`): labels in capitals ("NO", "AUTOMATIC",
//! "RANGE"), release "9.80.00", system "pcdos" (as 1-2-3 reports even on
//! Windows, so macros that test for it keep working).

use super::Call;
use crate::Value;
use lotus_file::address::letters;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "INFO" => info(c, &tri!(c.text(0)).to_ascii_lowercase()),
        // Without the Solver running or the Darwin add-in, 1-2-3 9.8
        // gives NA for any arguments (calc-probe).
        "SOLVER" | "DARWIN" => Value::Na,
        // Outside a Data Query's external database, 1-2-3 gives the first
        // argument back (@DQUERY("SUM";1) = "SUM", @DQUERY(5;1) = 5).
        "DQUERY" => c.value(0),
        // A DDE link: ERR when no program answers it, as in 1-2-3; Lotus
        // 456 has no DDE.
        "DATALINK" => Value::Err,
        // Lotus 456 has no add-ins.
        "ISAPP" | "ISAAF" | "ISMACRO" => {
            tri!(c.text(0));
            Value::Number(0.0)
        }
        "ISFILE" => {
            let Value::Text(name) = c.value(0) else {
                return Value::Err;
            };
            let on_disk = tri!(c.num_or(1, 0.0)) != 0.0;
            // Without an extension 1-2-3 looks for a .123 file.
            let has_ext = name
                .rsplit(['\\', '/'])
                .next()
                .is_some_and(|f| f.contains('.'));
            let name = if has_ext { name } else { format!("{name}.123") };
            Value::bool(if on_disk {
                std::path::Path::new(&name).is_file()
            } else {
                // In memory: 1-2-3 matches the file's full path.
                c.eng
                    .session()
                    .path
                    .as_ref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&name))
            })
        }
        // Works only in the Hebrew and Farsi editions (help); 1-2-3 9.8 in
        // English gives ERR for every date and type.
        "DATECONVERT" => Value::Err,
        _ => super::NOT_MINE,
    }
}

fn info(c: &Call, attribute: &str) -> Value {
    let s = c.eng.session();
    let text = |t: &str| Value::Text(t.to_string());
    match attribute {
        "release" => text("9.80.00"),
        "system" => text("pcdos"),
        "recalc" => text(if s.manual_recalc {
            "MANUAL"
        } else {
            "AUTOMATIC"
        }),
        "macro-step" | "macro-trace" => text("NO"),
        "selection-type" => text("RANGE"),
        "mode" => Value::Number(s.mode as f64),
        "numfile" => Value::Number(s.files as f64),
        "worksheet-number" => Value::Number(c.eng.wb.sheets.len().max(1) as f64),
        // What 1-2-3 9.8 reports on a modern machine.
        "memavail" | "totmem" => Value::Number(2147483647.0),
        "editing-time" => Value::Number(0.0),
        "origin" => {
            let o = s
                .origin
                .unwrap_or_else(|| lotus_file::Address::new(c.home.sheet, 0, 0));
            Value::Text(format!(
                "${}:${}${}",
                letters(o.sheet),
                letters(o.col),
                o.row as u32 + 1
            ))
        }
        "selection" => {
            let p = c.eng.pointer().unwrap_or(c.home);
            Value::Text(format!("{}{}", letters(p.col), p.row as u32 + 1))
        }
        "directory" => match std::env::current_dir() {
            Ok(d) => {
                let mut d = d.display().to_string();
                if !d.ends_with(std::path::MAIN_SEPARATOR) {
                    d.push(std::path::MAIN_SEPARATOR);
                }
                Value::Text(d)
            }
            Err(_) => Value::Na,
        },
        "windir" => match std::env::var("WINDIR") {
            Ok(d) => Value::Text(format!("{}\\", d.trim_end_matches('\\'))),
            Err(_) => Value::Na,
        },
        "setup-user-name" => std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .map_or(Value::Na, Value::Text),
        "screen-width" | "screen-height" => match s.screen {
            Some((w, h)) => Value::Number(if attribute == "screen-width" { w } else { h } as f64),
            None => Value::Na,
        },
        // The document properties of the file are not read yet.
        "author" | "last-revision-by" | "creation-date" | "last-revision-date"
        | "worksheet-size" => Value::Na,
        // dbreturncode, dbdrivermessage, dbrecordcount, osreturncode,
        // osversion, selection-part and anything else: ERR, as in 1-2-3.
        _ => Value::Err,
    }
}

#[cfg(test)]
mod tests {
    use crate::{Engine, Session, Value};
    use lotus_file::{Address, Workbook};

    fn calc(eng: &Engine, f: &str) -> Value {
        eng.evaluate(f, Address::new(0, 0, 0)).unwrap()
    }

    #[test]
    fn info_as_1_2_3_reports_it() {
        let wb = Workbook::default();
        let eng = Engine::new(&wb).with_pointer(Address::new(0, 0, 31));
        let t = |s: &str| Value::Text(s.into());
        assert_eq!(calc(&eng, "@INFO(\"release\")"), t("9.80.00"));
        assert_eq!(calc(&eng, "@INFO(\"RELEASE\")"), t("9.80.00"));
        assert_eq!(calc(&eng, "@INFO(\"system\")"), t("pcdos"));
        assert_eq!(calc(&eng, "@INFO(\"recalc\")"), t("AUTOMATIC"));
        assert_eq!(calc(&eng, "@INFO(\"macro-step\")"), t("NO"));
        assert_eq!(calc(&eng, "@INFO(\"selection\")"), t("A32"));
        assert_eq!(calc(&eng, "@INFO(\"selection-type\")"), t("RANGE"));
        assert_eq!(calc(&eng, "@INFO(\"origin\")"), t("$A:$A$1"));
        assert_eq!(calc(&eng, "@INFO(\"mode\")"), Value::Number(1.0));
        assert_eq!(calc(&eng, "@INFO(\"numfile\")"), Value::Number(1.0));
        for a in ["dbreturncode", "osversion", "selection-part", "nonsense"] {
            assert_eq!(calc(&eng, &format!("@INFO(\"{a}\")")), Value::Err, "{a}");
        }
        let eng = Engine::new(&wb).with_session(Session {
            mode: 4,
            origin: Some(Address::new(0, 0, 24)),
            ..Session::default()
        });
        assert_eq!(calc(&eng, "@INFO(\"mode\")"), Value::Number(4.0));
        assert_eq!(calc(&eng, "@INFO(\"origin\")"), t("$A:$A$25"));
    }

    #[test]
    fn add_ins_files_and_calendars() {
        let wb = Workbook::default();
        let eng = Engine::new(&wb).with_session(Session {
            path: Some("C:\\probe\\calcsrc.123".into()),
            ..Session::default()
        });
        assert_eq!(calc(&eng, "@ISAPP(\"x\")"), Value::Number(0.0));
        assert_eq!(calc(&eng, "@ISMACRO(\"x\")"), Value::Number(0.0));
        assert_eq!(calc(&eng, "@ISFILE(1)"), Value::Err);
        assert_eq!(calc(&eng, "@ISFILE(\"calcsrc\")"), Value::Number(0.0));
        assert_eq!(
            calc(&eng, "@ISFILE(\"C:\\probe\\CALCSRC\")"),
            Value::Number(1.0)
        );
        let here = env!("CARGO_MANIFEST_DIR");
        let f = format!("@ISFILE(\"{here}/Cargo.toml\";1)");
        assert_eq!(calc(&eng, &f), Value::Number(1.0));
        let f = format!("@ISFILE(\"{here}/Cargo\";1)");
        assert_eq!(calc(&eng, &f), Value::Number(0.0));
        assert_eq!(calc(&eng, "@DATECONVERT(45000;1;0)"), Value::Err);
    }
}
