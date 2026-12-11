//! The international date and time settings, which 1-2-3 takes from the
//! operating system (Windows' regional settings). They decide how the
//! international date and time formats show (Long and Short International,
//! International Date 1-5 and Time 1-5, Date & Time), what @DATESTRING
//! gives, and how typed dates and times and @DATEVALUE and @TIMEVALUE text
//! are read.
//!
//! What 1-2-3 9.8 does, from probes under Wine with different regional
//! settings (analysis/scripts/probes/locale):
//! - the date order (month/day/year, day/month/year or year/month/day) and
//!   separator are Windows'; day, month and hour always have two digits,
//!   whatever the Windows pattern (`d/M/yy` shows 04/07/99);
//! - the year has four digits when Windows' short date does (`yyyy`) or
//!   1-2-3's own Display4DigitYear option is on (off by default);
//! - Short International dates drop the year: 14.01, 01-14;
//! - the international times follow Windows' 12- or 24-hour clock, its
//!   separator and its AM and PM words (06:00:00 nm); the Release 2 D8
//!   and D9 times stay 24-hour but take the separator;
//! - typed dates and @DATEVALUE read day, month and year in Windows' order
//!   (`14/01/99` is 14 January under day/month/year, `1/14/1999` ERR);
//!   typed times and @TIMEVALUE take its AM and PM words.
//!
//! - numbers show Windows' decimal and thousands separators in every
//!   number format (1.234.567,89, 1'234.50, 1,23E+006), and in cell
//!   contents and @STRING; typed numbers and @VALUE read them (`1.234,5`
//!   is 1234.5 with a decimal comma, `1.5` a label);
//! - formulas show Windows' list separator between arguments
//!   (`@SUM(1;2,5)`); typed formulas take `;` always, and `,` only when it
//!   is the list separator and not the decimal (probes num-*.out).
//!
//! - typed 2-digit years fall in the 80/20 window around this year, or in
//!   1900-1999 with 1-2-3's sliding window option off (probes years.out).
//!
//! A program sets the settings once with [`set`] (the app and `l456`,
//! from the computer's own locale, [`system`]); without that they are
//! 1-2-3's US defaults, 12/31/96 and 11:59:59 PM. [`scoped`] changes them
//! for one thread only.

use std::cell::RefCell;
use std::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    Mdy,
    Dmy,
    Ymd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intl {
    pub order: DateOrder,
    pub date_sep: char,
    /// The operating system's short date has a four-digit year.
    pub century: bool,
    /// 1-2-3's own "display 4-digit years" option.
    pub four_digit_years: bool,
    /// 1-2-3's option for typed 2-digit years: true (its default) reads
    /// them in the 80/20 window around this year, false as 1900-1999.
    pub sliding_years: bool,
    pub time_sep: char,
    pub twelve_hour: bool,
    pub am: String,
    pub pm: String,
    /// Windows' decimal separator (sDecimal).
    pub decimal: char,
    /// Its thousands separator (sThousand).
    pub thousands: char,
    /// Its list separator (sList): 1-2-3 puts it between arguments.
    pub list: char,
}

impl Default for Intl {
    /// 1-2-3's US defaults (Windows' M/d/yy and h:mm:ss tt).
    fn default() -> Self {
        Intl {
            order: DateOrder::Mdy,
            date_sep: '/',
            century: false,
            four_digit_years: false,
            sliding_years: true,
            time_sep: ':',
            twelve_hour: true,
            am: "AM".into(),
            pm: "PM".into(),
            decimal: '.',
            thousands: ',',
            list: ',',
        }
    }
}

static GLOBAL: RwLock<Option<Intl>> = RwLock::new(None);

thread_local! {
    static LOCAL: RefCell<Option<Intl>> = const { RefCell::new(None) };
}

/// The settings in force.
pub fn current() -> Intl {
    if let Some(i) = LOCAL.with(|l| l.borrow().clone()) {
        return i;
    }
    GLOBAL
        .read()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or_default()
}

/// Set the settings for the whole program.
pub fn set(intl: Intl) {
    if let Ok(mut g) = GLOBAL.write() {
        *g = Some(intl);
    }
}

/// Change the settings in force, where [`current`] finds them (a
/// script setting 1-2-3's Display4DigitYear).
pub fn update(f: impl FnOnce(&mut Intl)) {
    let mut i = current();
    f(&mut i);
    let local = LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        l.as_mut().map(|x| *x = i.clone()).is_some()
    });
    if !local {
        set(i);
    }
}

/// Run `f` with `intl` in force on this thread (for tests).
pub fn scoped<T>(intl: Intl, f: impl FnOnce() -> T) -> T {
    let old = LOCAL.with(|l| l.borrow_mut().replace(intl));
    struct Restore(Option<Intl>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let old = self.0.take();
            LOCAL.with(|l| *l.borrow_mut() = old);
        }
    }
    let _r = Restore(old);
    f()
}

impl Intl {
    /// Whether years show with four digits.
    pub fn long_year(&self) -> bool {
        self.century || self.four_digit_years
    }

    /// The long international date: 01/14/99, 14.01.1999, 99-01-14.
    pub fn date(&self, y: i64, m: i64, d: i64) -> String {
        let s = self.date_sep;
        let y = if self.long_year() {
            format!("{y}")
        } else {
            format!("{:02}", y.rem_euclid(100))
        };
        match self.order {
            DateOrder::Mdy => format!("{m:02}{s}{d:02}{s}{y}"),
            DateOrder::Dmy => format!("{d:02}{s}{m:02}{s}{y}"),
            DateOrder::Ymd => format!("{y}{s}{m:02}{s}{d:02}"),
        }
    }

    /// The short international date: 01/14, 14.01, 01-14.
    pub fn short_date(&self, m: i64, d: i64) -> String {
        let s = self.date_sep;
        match self.order {
            DateOrder::Dmy => format!("{d:02}{s}{m:02}"),
            DateOrder::Mdy | DateOrder::Ymd => format!("{m:02}{s}{d:02}"),
        }
    }

    /// An international time of `secs` seconds after midnight, on the
    /// system's clock: 06:00:00 PM, 18:00:00, 18.00.
    pub fn time(&self, secs: i64, seconds: bool) -> String {
        let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        let sep = self.time_sep;
        let tail = if seconds {
            format!("{sep}{mi:02}{sep}{s:02}")
        } else {
            format!("{sep}{mi:02}")
        };
        if self.twelve_hour {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            let word = if h < 12 { &self.am } else { &self.pm };
            format!("{h12:02}{tail} {word}")
        } else {
            format!("{h:02}{tail}")
        }
    }

    /// A Release 2 international time (D8, D9): 24-hour, with the
    /// system's separator.
    pub fn time24(&self, secs: i64, seconds: bool) -> String {
        let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        let sep = self.time_sep;
        if seconds {
            format!("{h:02}{sep}{mi:02}{sep}{s:02}")
        } else {
            format!("{h:02}{sep}{mi:02}")
        }
    }

    /// Year, month and day of numeric date text in the system's order
    /// (`[a, b, c]` as typed).
    pub fn ymd_of<T>(&self, parts: [T; 3]) -> (T, T, T) {
        let [a, b, c] = parts;
        match self.order {
            DateOrder::Mdy => (c, a, b),
            DateOrder::Dmy => (c, b, a),
            DateOrder::Ymd => (a, b, c),
        }
    }

    /// Settings from C-library patterns (`nl_langinfo`'s D_FMT and T_FMT,
    /// AM_STR and PM_STR): `%m/%d/%Y`, `%d.%m.%y`, `%r`, `%H:%M:%S`...
    /// The year a typed 2-digit year `yy` stands for (in @DATEVALUE and
    /// typed dates): with the sliding window, the one from 80 years before
    /// `this_year` to 19 after (in 2026, 46 is 1946 and 45 is 2045, as
    /// 1-2-3 9.8 gives); without it, 19yy.
    pub fn full_year(&self, yy: i64, this_year: i64) -> i64 {
        if !self.sliding_years {
            return 1900 + yy;
        }
        let first = this_year - 80;
        let y = first - first.rem_euclid(100) + yy;
        if y < first {
            y + 100
        } else {
            y
        }
    }

    /// The C library's decimal point and thousands separator (none in the
    /// C locale: the US ones). Linux has no list separator; it is `;` with
    /// a decimal comma, as in Windows' own settings for such countries,
    /// and `,` otherwise.
    pub fn set_numbers(&mut self, decimal: Option<char>, thousands: Option<char>) {
        self.decimal = decimal.unwrap_or('.');
        self.thousands = thousands
            .filter(|&t| t != self.decimal)
            .unwrap_or(if self.decimal == ',' { '.' } else { ',' });
        self.list = if self.decimal == ',' { ';' } else { ',' };
    }

    /// True when numbers are written as in the US (1,234.5 and `,`
    /// between arguments).
    fn us_numbers(&self) -> bool {
        self.decimal == '.' && self.thousands == ',' && self.list == ','
    }

    /// A number as Lotus 456 writes it (`-1,234.5`, `1.2E+003`) with these
    /// separators instead.
    pub fn number_to_local(&self, s: &str) -> String {
        if self.decimal == '.' && self.thousands == ',' {
            return s.to_string();
        }
        s.chars()
            .map(|c| match c {
                '.' => self.decimal,
                ',' => self.thousands,
                c => c,
            })
            .collect()
    }

    /// A number typed with these separators, written as Lotus 456 reads
    /// it: the decimal becomes `.`, the thousands separator `,`, and a `.`
    /// or `,` that is neither makes it no number (`1.5` with a decimal
    /// comma is a label in 1-2-3).
    pub fn number_from_local(&self, s: &str) -> String {
        if self.decimal == '.' && self.thousands == ',' {
            return s.to_string();
        }
        let spaced = self.thousands.is_whitespace();
        s.chars()
            .map(|c| match c {
                c if c == self.decimal => '.',
                c if c == self.thousands || spaced && c == ' ' => ',',
                '.' | ',' => '\u{1}',
                c => c,
            })
            .collect()
    }

    /// A formula as Lotus 456 writes it (`@SUM(1,2.5)`), as 1-2-3 shows it
    /// with these settings: the list separator between arguments, the
    /// decimal separator in numbers (`@SUM(1;2,5)`). Strings and file
    /// names are left alone.
    pub fn formula_to_local(&self, s: &str) -> String {
        if self.us_numbers() {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len());
        for (k, c, code) in formula_chars(s) {
            out.push(match c {
                ',' if code => self.list,
                '.' if code && number_point(s, k) => self.decimal,
                c => c,
            });
        }
        out
    }

    /// A formula typed with these settings, written as Lotus 456's parser
    /// reads it; None when 1-2-3 would not take it ("Invalid expression"):
    /// a `.` decimal point with a decimal comma, a `,` that is neither the
    /// decimal nor the list separator.
    pub fn formula_from_local(&self, s: &str) -> Option<String> {
        if self.us_numbers() {
            return Some(s.to_string());
        }
        let mut out = String::with_capacity(s.len());
        for (k, c, code) in formula_chars(s) {
            if !code {
                out.push(c);
                continue;
            }
            out.push(match c {
                c if c == self.decimal && c != '.' => '.',
                '.' if self.decimal != '.' && number_point(s, k) => return None,
                c if c == self.list && c != ',' && c != ';' => ';',
                ',' if self.list != ',' => return None,
                ',' => ';',
                c => c,
            });
        }
        Some(out)
    }

    pub fn from_c_patterns(d_fmt: &str, t_fmt: &str, am: &str, pm: &str) -> Intl {
        let mut out = Intl::default();
        let d_fmt = expand(d_fmt);
        let fields: Vec<char> = conversions(&d_fmt)
            .filter(|c| matches!(c, 'd' | 'e' | 'm' | 'y' | 'Y'))
            .collect();
        let pos = |set: &[char]| fields.iter().position(|c| set.contains(c));
        if let (Some(d), Some(m), Some(y)) = (pos(&['d', 'e']), pos(&['m']), pos(&['y', 'Y'])) {
            out.order = if y < m && m < d {
                DateOrder::Ymd
            } else if d < m {
                DateOrder::Dmy
            } else {
                DateOrder::Mdy
            };
            out.century = fields.contains(&'Y');
            if let Some(sep) = separator(&d_fmt) {
                out.date_sep = sep;
            }
        }
        let t_fmt = expand(t_fmt);
        if conversions(&t_fmt).any(|c| matches!(c, 'H' | 'I' | 'k' | 'l')) {
            out.twelve_hour = conversions(&t_fmt).any(|c| matches!(c, 'I' | 'l' | 'p'));
            if let Some(sep) = separator(&t_fmt) {
                out.time_sep = sep;
            }
        }
        if !am.is_empty() && !pm.is_empty() {
            out.am = am.into();
            out.pm = pm.into();
        } else {
            out.twelve_hour = false;
        }
        out
    }
}

/// The computer's own settings: on Linux and macOS the C library's for
/// the user's locale (LC_TIME, LC_ALL or LANG), as 1-2-3 takes Windows'.
/// Elsewhere, and when the locale cannot be read, 1-2-3's US defaults.
/// Call it before starting threads (it sets the C library's LC_TIME for a
/// moment).
pub fn system() -> Intl {
    #[cfg(unix)]
    {
        use std::ffi::CStr;
        // SAFETY: setlocale and nl_langinfo are given valid C strings and
        // their results copied before the locale is put back; this runs at
        // start-up, before other threads use the C locale.
        unsafe {
            let old = libc::setlocale(libc::LC_TIME, std::ptr::null());
            let old = (!old.is_null()).then(|| CStr::from_ptr(old).to_owned());
            if libc::setlocale(libc::LC_TIME, c"".as_ptr()).is_null() {
                return Intl::default();
            }
            let get = |item| {
                let p = libc::nl_langinfo(item);
                if p.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            let i = Intl::from_c_patterns(
                &get(libc::D_FMT),
                &get(libc::T_FMT),
                &get(libc::AM_STR),
                &get(libc::PM_STR),
            );
            if let Some(o) = old {
                libc::setlocale(libc::LC_TIME, o.as_ptr());
            }
            let mut i = i;
            let old = libc::setlocale(libc::LC_NUMERIC, std::ptr::null());
            let old = (!old.is_null()).then(|| CStr::from_ptr(old).to_owned());
            if !libc::setlocale(libc::LC_NUMERIC, c"".as_ptr()).is_null() {
                let first = |item| get(item).chars().next();
                i.set_numbers(first(libc::RADIXCHAR), first(libc::THOUSEP));
                if let Some(o) = old {
                    libc::setlocale(libc::LC_NUMERIC, o.as_ptr());
                }
            }
            i
        }
    }
    #[cfg(not(unix))]
    Intl::default()
}

/// The characters of a formula with their byte offsets, and whether each
/// is formula code (not inside a "string" or a <<file>> name).
fn formula_chars(s: &str) -> impl Iterator<Item = (usize, char, bool)> + '_ {
    let (mut quoted, mut file, mut prev) = (false, false, '\0');
    s.char_indices().map(move |(k, c)| {
        let code = if quoted {
            quoted = c != '"';
            false
        } else if file {
            file = !(c == '>' && prev == '>');
            false
        } else if c == '"' {
            quoted = true;
            false
        } else if s[k..].starts_with("<<") {
            file = true;
            false
        } else {
            true
        };
        prev = c;
        (k, c, code)
    })
}

/// True when the `.` at byte `k` of a formula is a number's decimal
/// point: it follows digits that start a token (not a cell address such
/// as A1..B2), or starts a number itself (.5).
fn number_point(s: &str, k: usize) -> bool {
    let before = &s[..k];
    let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let start = &before[..before.len() - digits];
    let after_digit = s[k + 1..].starts_with(|c: char| c.is_ascii_digit());
    let token_start =
        !start.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '$' | '_' | '.' | ':'));
    if digits > 0 {
        token_start && !s[k + 1..].starts_with('.')
    } else {
        after_digit && token_start
    }
}

/// The `%` conversions of a C pattern, in order.
fn conversions(p: &str) -> impl Iterator<Item = char> + '_ {
    let mut it = p.chars();
    std::iter::from_fn(move || loop {
        match it.next()? {
            '%' => {
                // Skip flags and the E/O modifiers.
                let mut c = it.next()?;
                while matches!(c, '-' | '_' | '0' | '^' | '#' | 'E' | 'O') {
                    c = it.next()?;
                }
                return Some(c);
            }
            _ => continue,
        }
    })
}

/// The first character between two conversions that is not a space.
fn separator(p: &str) -> Option<char> {
    let mut seen = false;
    let mut it = p.chars();
    while let Some(c) = it.next() {
        if c == '%' {
            it.next();
            seen = true;
        } else if seen && !c.is_whitespace() {
            return Some(c);
        }
    }
    None
}

/// The pattern with its composite conversions written out.
fn expand(p: &str) -> String {
    p.replace("%D", "%m/%d/%y")
        .replace("%F", "%Y-%m-%d")
        .replace("%x", "%m/%d/%y")
        .replace("%r", "%I:%M:%S %p")
        .replace("%T", "%H:%M:%S")
        .replace("%R", "%H:%M")
        .replace("%X", "%H:%M:%S")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_1_2_3_shows_them() {
        // probes/locale: us.out, de-2digit.out, ymd.out, dmy12.out.
        let us = Intl {
            century: true,
            ..Intl::default()
        };
        assert_eq!(us.date(1999, 1, 14), "01/14/1999");
        let de = Intl {
            order: DateOrder::Dmy,
            date_sep: '.',
            twelve_hour: false,
            ..Intl::default()
        };
        assert_eq!(de.date(1999, 1, 14), "14.01.99");
        assert_eq!(de.short_date(1, 14), "14.01");
        assert_eq!(de.time(18 * 3600, true), "18:00:00");
        let ymd = Intl {
            order: DateOrder::Ymd,
            date_sep: '-',
            time_sep: '.',
            twelve_hour: false,
            ..Intl::default()
        };
        assert_eq!(ymd.date(1999, 1, 1), "99-01-01");
        assert_eq!(ymd.short_date(1, 14), "01-14");
        assert_eq!(ymd.time(5400, true), "01.30.00");
        assert_eq!(ymd.time24(5400, false), "01.30");
        let nl = Intl {
            order: DateOrder::Dmy,
            century: true,
            am: "vm".into(),
            pm: "nm".into(),
            ..Intl::default()
        };
        assert_eq!(nl.time(18 * 3600, true), "06:00:00 nm");
        assert_eq!(nl.time(5400, false), "01:30 vm");
        assert_eq!(nl.time24(18 * 3600, true), "18:00:00");
        // 1-2-3's own option gives four digits whatever the system says.
        let de4 = Intl {
            four_digit_years: true,
            ..de
        };
        assert_eq!(de4.date(1999, 1, 14), "14.01.1999");
    }

    #[test]
    fn numbers_from_c_locales() {
        // de_DE: "," and "."; fr_FR: "," and a narrow space; C: none.
        let mut i = Intl::default();
        i.set_numbers(Some(','), Some('.'));
        assert_eq!((i.decimal, i.thousands, i.list), (',', '.', ';'));
        i.set_numbers(Some(','), Some('\u{202f}'));
        assert_eq!(i.number_from_local("1 234,5"), "1,234.5");
        assert_eq!(i.number_to_local("1,234.5"), "1\u{202f}234,5");
        i.set_numbers(Some('.'), None);
        assert_eq!((i.decimal, i.thousands, i.list), ('.', ',', ','));
        // Strings, file names and addresses keep their dots and commas.
        let de = Intl {
            decimal: ',',
            thousands: '.',
            list: ';',
            ..Intl::default()
        };
        assert_eq!(
            de.formula_to_local("@IF(A1..B2>1.5,\"a,b.c\",+<<x.123>>A1*.5)"),
            "@IF(A1..B2>1,5;\"a,b.c\";+<<x.123>>A1*,5)"
        );
        assert_eq!(
            de.formula_from_local("@IF(A1..B2>1,5;\"a,b.c\";<<x.123>>A1)")
                .as_deref(),
            Some("@IF(A1..B2>1.5;\"a,b.c\";<<x.123>>A1)")
        );
    }

    /// probes/locale/years.out: 1-2-3 9.8 in 2026.
    #[test]
    fn two_digit_years() {
        let i = Intl::default();
        assert_eq!(i.full_year(44, 2026), 2044);
        assert_eq!(i.full_year(45, 2026), 2045);
        assert_eq!(i.full_year(46, 2026), 1946);
        assert_eq!(i.full_year(5, 2026), 2005);
        assert_eq!(i.full_year(99, 2026), 1999);
        assert_eq!(i.full_year(0, 2000), 2000);
        assert_eq!(i.full_year(20, 2000), 1920);
        let old = Intl {
            sliding_years: false,
            ..Intl::default()
        };
        assert_eq!(old.full_year(5, 2026), 1905);
    }

    #[test]
    fn settings_from_c_locales() {
        // glibc's en_US, de_DE, en_GB, sv_SE and C locales.
        let us = Intl::from_c_patterns("%m/%d/%Y", "%r", "AM", "PM");
        assert_eq!(
            (us.order, us.date_sep, us.century),
            (DateOrder::Mdy, '/', true)
        );
        assert!(us.twelve_hour);
        let de = Intl::from_c_patterns("%d.%m.%Y", "%T", "", "");
        assert_eq!(
            (de.order, de.date_sep, de.century),
            (DateOrder::Dmy, '.', true)
        );
        assert!(!de.twelve_hour);
        let gb = Intl::from_c_patterns("%d/%m/%y", "%T", "am", "pm");
        assert_eq!(
            (gb.order, gb.century, gb.twelve_hour),
            (DateOrder::Dmy, false, false)
        );
        let se = Intl::from_c_patterns("%Y-%m-%d", "%H.%M.%S", "", "");
        assert_eq!(
            (se.order, se.date_sep, se.time_sep),
            (DateOrder::Ymd, '-', '.')
        );
        let c = Intl::from_c_patterns("%m/%d/%y", "%H:%M:%S", "AM", "PM");
        assert_eq!(
            (c.order, c.century, c.twelve_hour),
            (DateOrder::Mdy, false, false)
        );
    }
}
