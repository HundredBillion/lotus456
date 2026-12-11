# Legal notes

## What is and is not in this repository

- No 1-2-3 program files, resource files or sample worksheets are
  included. Tests that use real files read them from a local folder
  (`LOTUS456_SAMPLES`).
- Generated files hold data extracted from the 1-2-3 9.8 disc:
  - `functions_table.rs`: the @function names (the public names in
    1-2-3's manuals), 1-2-3's per-function argument flags, and its
    .wk1 opcode table.
  - `charset_tables.rs`: the LMBCS and LICS character tables, from
    1-2-3's `tablelib.t32` and the KeyView viewer's `lmbcs.xtu`.
  - `format_table.rs`: 1-2-3's number format names, from `udfen.dll`.
  - `skeleton_123.rs`: the records of 1-2-3 9.8's blank workbook
    (`123/shellnew.123`, about 3 KB), which Lotus 456 fills to write
    `.123` files that 1-2-3 accepts.
  - `colors.rs`: the SmartSuite colour palette (the RGB values of
    the `COLOR_` constants in Approach's `cnstnts.inc`) and the 8x8 fill
    pattern tiles, copied pixel by pixel from 1-2-3 9.8's screen.

## Third-party code

None is included. LibreOffice's Lotus filter (`sc/source/filter/lotus/`,
MPL-2.0) was read as a reference for the file format; no code or tables
were copied from it.
