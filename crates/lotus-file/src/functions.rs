//! The 1-2-3 @function table: function number -> name and argument rules.
//!
//! Both come from 1-2-3 Release 9.8 itself (see `tools/gen_functions.py`).
//! Functions 31-255 are stored in formulas as a one-byte opcode. Functions
//! 256-381 do not fit in a byte; files store them as an add-in call named
//! `@<<@123>>NAME(` (see [`crate::formula`]).

use crate::functions_table::{FUNCTIONS, WK1_FUNCTIONS};

/// Function number of the add-in call opcode (`-SPLFUNCS` in 1-2-3's table).
pub const ADDIN_CALL: u16 = 122;
/// Function number 1-2-3 uses in memory for "the function whose number is
/// the last argument" (functions past 255).
pub const EXTENDED_CALL: u16 = 166;
/// Highest function number in Release 9.8 (`@SUBTOTALX`).
pub const LAST: u16 = 381;

/// How many arguments a function takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    /// Always exactly this many arguments; no count byte in the file.
    Fixed(u8),
    /// A count byte follows the opcode; at least `min` arguments.
    Variable { min: u8 },
}

/// A 1-2-3 @function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    /// Function number: 31 + position in 1-2-3's name table.
    pub number: u16,
    /// Name without the leading `@`, as 1-2-3 spells it (e.g. `SUM`).
    /// Internal entries start with `-` (e.g. `-CALL`).
    pub name: &'static str,
    /// 1-2-3's flag byte for the function.
    pub flags: u8,
}

impl Function {
    pub fn arity(&self) -> Arity {
        let n = self.flags & 0x07;
        if self.flags & 0x80 != 0 {
            Arity::Variable { min: n }
        } else {
            Arity::Fixed(n)
        }
    }

    /// Recalculated on every recalc (`@NOW`, `@RAND`, `@CELLPOINTER`…).
    pub fn is_volatile(&self) -> bool {
        self.flags & 0x40 != 0
    }

    /// Takes a range or reference as an argument rather than its values
    /// (`@ROWS`, `@SHEETS`, `@CELL`…).
    pub fn takes_reference(&self) -> bool {
        self.flags & 0x10 != 0
    }

    /// The name 1-2-3 shows in a formula. Three functions are variants that
    /// take an extra optional argument and display under the base name
    /// (main123w.dll's name lookup maps NPV2, MIRR2 and YEAR2 this way).
    pub fn display_name(&self) -> &'static str {
        match self.number {
            290 => "NPV",
            291 => "MIRR",
            293 => "YEAR",
            _ => self.name,
        }
    }

    /// An internal entry, not a function users can type.
    pub fn is_internal(&self) -> bool {
        self.name.starts_with('-') || self.name.starts_with('?')
    }
}

fn row(&(number, name, flags): &(u16, &'static str, u8)) -> Function {
    Function {
        number,
        name,
        flags,
    }
}

/// Look up a function by number (31..=381).
pub fn by_number(number: u16) -> Option<Function> {
    let i = number.checked_sub(31)? as usize;
    FUNCTIONS.get(i).map(row)
}

/// Look up a function by name, with or without the leading `@`, any case.
pub fn by_name(name: &str) -> Option<Function> {
    let name = name.strip_prefix('@').unwrap_or(name);
    FUNCTIONS
        .iter()
        .find(|(_, n, _)| n.eq_ignore_ascii_case(name))
        .map(row)
}

/// The function a .wk1 opcode stands for, and whether a count byte follows.
/// From 1-2-3 9.8's own internal -> .wk1 opcode table.
pub fn wk1_function(opcode: u8) -> Option<(u16, bool)> {
    WK1_FUNCTIONS
        .iter()
        .find(|(op, _, _)| *op == opcode)
        .map(|&(_, number, counted)| (number, counted))
}

/// The .wk1 opcode for function `number`, and whether a count byte
/// follows it.
pub fn wk1_opcode(number: u16) -> Option<(u8, bool)> {
    WK1_FUNCTIONS
        .iter()
        .find(|(_, n, _)| *n == number)
        .map(|&(op, _, counted)| (op, counted))
}

/// Argument count of a .wk1 function stored without a count byte.
/// Release 2's @D-functions and @INDEX took exactly 3 arguments; later
/// releases made them variable (LibreOffice and the Release 2 manuals agree).
pub(crate) fn wk1_fixed_args(f: Function) -> u8 {
    match f.number {
        91..=98 => 3,
        _ => f.flags & 0x07,
    }
}

/// Every function in 1-2-3 Release 9.8, internal entries included.
pub fn all() -> impl Iterator<Item = Function> {
    FUNCTIONS.iter().map(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_contiguous() {
        for (i, f) in all().enumerate() {
            assert_eq!(f.number as usize, 31 + i);
        }
        assert_eq!(by_number(LAST).unwrap().name, "SUBTOTALX");
        assert!(by_number(LAST + 1).is_none());
        assert!(by_number(30).is_none());
    }

    #[test]
    fn numbers_match_the_known_anchor_points() {
        assert_eq!(by_number(31).unwrap().name, "NA");
        assert_eq!(by_number(79).unwrap().name, "CELLPOINTER");
        assert_eq!(by_number(80).unwrap().name, "SUM");
        assert_eq!(by_number(147).unwrap().name, "HEX");
        assert_eq!(by_number(281).unwrap().name, "ISEMPTY");
    }

    #[test]
    fn arity_comes_from_the_flag_byte() {
        assert_eq!(by_name("SUM").unwrap().arity(), Arity::Variable { min: 1 });
        assert_eq!(by_name("IF").unwrap().arity(), Arity::Fixed(3));
        assert_eq!(by_name("PI").unwrap().arity(), Arity::Fixed(0));
        assert_eq!(
            by_name("SUMIF").unwrap().arity(),
            Arity::Variable { min: 2 }
        );
        assert_eq!(
            by_name("PRICEMAT").unwrap().arity(),
            Arity::Variable { min: 5 }
        );
        assert!(by_name("NOW").unwrap().is_volatile());
        assert!(!by_name("SUM").unwrap().is_volatile());
        assert!(by_name("ROWS").unwrap().takes_reference());
    }

    #[test]
    fn name_lookup_ignores_at_sign_and_case() {
        assert_eq!(by_name("@vlookup").unwrap().number, 85);
        assert_eq!(by_name("networkdays").unwrap().number, 285);
    }
}
