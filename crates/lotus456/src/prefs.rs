//! The user's own settings, kept between runs as 1-2-3 keeps its User
//! Setup > 1-2-3 Preferences in the registry. Only the Dates group so
//! far: how typed 2-digit years are read and whether dates show 4-digit
//! years (1-2-3's UseSlidingYear and Display4DigitYear).
//!
//! They live in `$XDG_CONFIG_HOME/lotus456/preferences` (or
//! `~/.config/lotus456/preferences`), one `name = value` per line.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    /// Read 2-digit years in the 80/20 window around this year (1-2-3's
    /// default); false = always 1900-1999.
    pub sliding_years: bool,
    /// Always display 4-digit years in dates (off by default).
    pub four_digit_years: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            sliding_years: true,
            four_digit_years: false,
        }
    }
}

impl Prefs {
    /// The settings in a preferences file's text; unknown lines are
    /// ignored and missing ones keep 1-2-3's defaults.
    pub fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let on = matches!(v.trim(), "true" | "1" | "yes");
            match k.trim() {
                "use_sliding_year" => p.sliding_years = on,
                "display_4_digit_year" => p.four_digit_years = on,
                _ => {}
            }
        }
        p
    }

    pub fn text(&self) -> String {
        format!(
            "# Lotus 456 preferences (File > User Setup > 1-2-3 Preferences)\n\
             use_sliding_year = {}\n\
             display_4_digit_year = {}\n",
            self.sliding_years, self.four_digit_years
        )
    }

    fn path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("lotus456").join("preferences"))
    }

    /// The saved settings, or 1-2-3's defaults.
    pub fn load() -> Prefs {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map_or_else(Prefs::default, |t| Prefs::parse(&t))
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("no home folder to keep preferences in")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, self.text()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Put them in force for the calculations and display.
    pub fn apply(&self) {
        let p = *self;
        lotus_calc::intl::update(|i| {
            i.sliding_years = p.sliding_years;
            i.four_digit_years = p.four_digit_years;
        });
    }

    /// As they are in force now (a script may have changed them).
    pub fn current() -> Prefs {
        let i = lotus_calc::intl::current();
        Prefs {
            sliding_years: i.sliding_years,
            four_digit_years: i.four_digit_years,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let p = Prefs {
            sliding_years: false,
            four_digit_years: true,
        };
        assert_eq!(Prefs::parse(&p.text()), p);
        assert_eq!(Prefs::parse("junk\n"), Prefs::default());
    }
}
