//! Cell addresses and references, displayed the way 1-2-3 writes them.

use std::fmt;

/// A cell position: sheet (0 = A), column (0 = A), row (0 = row 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Address {
    pub sheet: u8,
    pub col: u8,
    pub row: u16,
}

impl Address {
    pub fn new(sheet: u8, col: u8, row: u16) -> Self {
        Self { sheet, col, row }
    }
}

/// 1-2-3 column/sheet letters: 0 -> A, 25 -> Z, 26 -> AA ... 255 -> IV.
pub fn letters(n: u8) -> String {
    let n = n as u32;
    if n < 26 {
        char::from(b'A' + n as u8).to_string()
    } else {
        let hi = char::from(b'A' + (n / 26 - 1) as u8);
        let lo = char::from(b'A' + (n % 26) as u8);
        format!("{hi}{lo}")
    }
}

impl fmt::Display for Address {
    /// Full 1-2-3 address, e.g. `A:B12`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}{}",
            letters(self.sheet),
            letters(self.col),
            self.row as u32 + 1
        )
    }
}

/// Parse `A:B12` or `B12` (sheet A), ignoring case and `$` signs.
impl std::str::FromStr for Address {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("not a cell address: {s:?}");
        let s2 = s.replace('$', "").to_ascii_uppercase();
        let (sheet, cell) = match s2.split_once(':') {
            Some((sh, c)) => (letters_value(sh).ok_or_else(bad)?, c.to_string()),
            None => (0, s2.clone()),
        };
        let split = cell.find(|c: char| c.is_ascii_digit()).ok_or_else(bad)?;
        let col = letters_value(&cell[..split]).ok_or_else(bad)?;
        let row: u32 = cell[split..].parse().map_err(|_| bad())?;
        let row = u16::try_from(row.checked_sub(1).ok_or_else(bad)?).map_err(|_| bad())?;
        Ok(Address::new(sheet, col, row))
    }
}

/// The inverse of [`letters`]: A -> 0, IV -> 255.
fn letters_value(s: &str) -> Option<u8> {
    let b = s.as_bytes();
    let v = match b {
        [a] if a.is_ascii_uppercase() => u32::from(a - b'A'),
        [a, c] if a.is_ascii_uppercase() && c.is_ascii_uppercase() => {
            (u32::from(a - b'A') + 1) * 26 + u32::from(c - b'A')
        }
        _ => return None,
    };
    u8::try_from(v).ok()
}

/// A reference inside a formula. `*_relative` flags only affect display
/// (`$` marks absolute parts) and copy behaviour; the stored address is
/// always the absolute target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRef {
    pub addr: Address,
    pub col_relative: bool,
    pub row_relative: bool,
    pub sheet_relative: bool,
}

impl CellRef {
    /// Render relative to the sheet the formula lives on: the sheet prefix
    /// is shown only when the reference points at another sheet.
    pub fn display_from(&self, home_sheet: u8) -> String {
        let mut s = String::new();
        if self.addr.sheet != home_sheet {
            if !self.sheet_relative {
                s.push('$');
            }
            s.push_str(&letters(self.addr.sheet));
            s.push(':');
        }
        if !self.col_relative {
            s.push('$');
        }
        s.push_str(&letters(self.addr.col));
        if !self.row_relative {
            s.push('$');
        }
        s.push_str(&(self.addr.row as u32 + 1).to_string());
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_letters() {
        assert_eq!(letters(0), "A");
        assert_eq!(letters(25), "Z");
        assert_eq!(letters(26), "AA");
        assert_eq!(letters(255), "IV");
    }

    #[test]
    fn reference_display() {
        let r = CellRef {
            addr: Address::new(1, 2, 9),
            col_relative: true,
            row_relative: false,
            sheet_relative: true,
        };
        assert_eq!(r.display_from(1), "C$10");
        assert_eq!(r.display_from(0), "B:C$10");
        assert_eq!(Address::new(0, 0, 0).to_string(), "A:A1");
        assert_eq!("b:$IV$10".parse(), Ok(Address::new(1, 255, 9)));
        assert_eq!("C3".parse(), Ok(Address::new(0, 2, 2)));
        assert!("A0".parse::<Address>().is_err());
        assert!("IW1".parse::<Address>().is_err());
    }
}
