# 1-2-3 file format notes

Where each fact came from:

- **[LO]**: LibreOffice `sc/source/filter/lotus/` (MPL-2.0), read as a reference
- **[R98]**: 1-2-3 Release 9.8's own binaries, resource files and help text.
  Addresses are given so a fact can be checked again in Ghidra.
- **[Test]**: confirmed by reading the files that ship with 1-2-3 9.8
- **[1-2-3]**: confirmed by 1-2-3 9.8 itself, run under Wine
- **[Calc]**: confirmed by the calculation engine reproducing the values
  1-2-3 saved in those files

## Records

A file is a sequence of records. Each record is a u16 opcode, a u16 payload
length, then the payload, all little-endian. The first record is BOF
(opcode 0). Reading stops at the first EOF (opcode 1). [LO] [Test]

BOF payload starts with a u16 version: [LO] [Test]

| Version | Format |
|---|---|
| `0x0404` | .wks (Release 1A) |
| `0x0406` | .wk1 (Release 2.x) |
| `0x1000` | .wk3 |
| `0x1002` | .wk4 |
| `0x1003` | .123 (1-2-3 97) |
| `0x1005` | .123 (Millennium / 9.x), and .12m SmartMaster templates |

`budget.12m` looked as if it had an embedded picture whose length is not
in any record header: it is a chart saved in the middle of a record (see
"The .123 container" below). Read through the container, every record
reads.

### .wks / .wk1 records [LO]

Cell records start with: u8 format, u16 column, u16 row.

| Op | Content |
|---|---|
| `0x07` | WINDOW1: cursor (4 bytes), default format, unused, u16 default column width |
| `0x08` | COLW1: u16 column, u8 width |
| `0x0B` | NAME: 16-byte name, u16 start column, start row, end column, end row |
| `0x0C` | BLANK: formatted empty cell |
| `0x0D` | INTEGER: i16 |
| `0x0E` | NUMBER: f64 |
| `0x0F` | LABEL: prefix char + text |
| `0x10` | FORMULA: f64 value, u16 token length, tokens |
| `0x33` | STRING: text result of the formula just before it |

The format byte: bit 7 = protected, bits 4-6 = Fixed, Sci, Currency,
Percent, Comma, -, -, Special; bits 0-3 = decimals, or for Special: +/-,
General, D1-D3, Text, Hidden, D6-D7 (time), D4-D5, D8-D9, -, -, Default.
[LO], matching the Release 2 documentation.

No .wk1 file is on the 9.8 disc, so .wk1 support is tested with
hand-built files only.

### .wk3 / .wk4 records

Cell records start with: u16 row, u8 sheet, u8 column. [LO] [Test]

| Op | Content after address |
|---|---|
| `0x07` | column widths: u8 sheet, u8 window, 2 bytes, then (u8 column, u8 width) pairs [LO] [Test] |
| `0x09` | named range (see below) |
| `0x14` | ERR cell |
| `0x15` | NA cell |
| `0x16` | label: prefix char + NUL-terminated text |
| `0x17` | number: 10-byte x87 extended float |
| `0x18` | number: 16-bit packed "small number" |
| `0x19` | formula: 10-byte cached value, then formula tokens |
| `0x1B` | extended: u16 subtype; 14000 = sheet name (u16 sheet, name) |

### .123 records [LO] [Test]

| Op | Content after address |
|---|---|
| `0x09` | named range (see below) |
| `0x16` | label: prefix char + text |
| `0x1A` | text result of the string formula just before it [Test] [Calc] |
| `0x23` | sheet name: 2 unknown bytes, u16 sheet, NUL-terminated name |
| `0x25` | number: 32-bit packed (bits 6.. integer, 0-3 power of ten, bit 4 divide, bit 5 sign) |
| `0x26` | note (not read yet) |
| `0x27` | number: 8-byte IEEE double |
| `0x28` | formula: 8-byte cached value, then formula tokens. A formula whose value is ERR saves the NaN `FFFF C000 0000 0000`, NA saves `FFFF D000 0000 0000` [1-2-3]; 1-2-3 shows the saved value on opening without recalculating, so a writer must keep these |

### Named ranges (.wk3, .wk4, .123)

Record `0x09`: u16 type, 16-byte name (NUL-terminated; bytes after the NUL
are leftovers from earlier names), start address, end address. [LO] [Test]
[Calc]: formulas that use names reproduce their saved values.

## Formatting

### Number format byte [LO] [R98]

Every generation keeps Release 2's format byte: bit 7 = protected, bits
4-6 = kind (Fixed, Scientific, Currency, Percent, Comma; 5 and 6 unused;
7 = special), bits 0-3 = decimal places, or for kind 7 which special
format. The order of the special formats is 1-2-3's own list of
`@CELL("format")` codes in `cellen.dll` (`F S C P , B G D1 D2 D3 T H D6 D7
D4 D5 D8 D9 L A D`, the 5 kinds then the 16 specials):

| Special | Code | Format |
|---|---|---|
| 0 | `B` (+/-) | bar of + or - signs |
| 1 | `G` | General |
| 2-4 | `D1`-`D3` | 31-Dec-92, 31-Dec, Dec-92 |
| 5 | `T` | Text (9.x: "Formula"), shows the formula |
| 6 | `H` | Hidden |
| 7, 8 | `D6`, `D7` | 11:59:59 AM, 11:59 AM |
| 9, 10 | `D4`, `D5` | long / short international date (US: 12/31/92, 12/31) |
| 11, 12 | `D8`, `D9` | long / short international time (US: 23:59:59, 23:59) |
| 13 | `L` | Label |
| 14 | `A` | Automatic |
| 15 | `D` | the sheet default |

LibreOffice treats 13 and 14 as "default". [Test]: the SmartMaster
templates use 13 on text-entry cells and 14 on number inputs such as
"Base Year of Loan" (1996).

### Extended formats (.123) [R98] [Test]

1-2-3 9 adds formats the byte cannot hold (43 currencies and their ISO
codes, 40 date and time styles). They are numbered by the format list in
`udfen.dll` (string table 2 of resource type 303): id N is entry N - 1,
so 1 = General, 54 = US Dollar, 111 = Date Long International, 151 = Label.
Table 3 holds 1-2-3's layout for each currency, in `^NNN` octal escapes:
`0x3D n <n bytes of LMBCS>` is literal text, `0x80` the number
(`^75^1$^200` = `$` before the number; the euro is `^24^40^254`, LMBCS group
0x14 = U+20AC). `tools/gen_formats.py` extracts both.

The decimal places still come from the format byte: `82 00 36 80` is
US Dollar with 2 decimals. Every sample's money cells use id 54 and its
date cells 111 or 112, and the help's currency table
(`$1,234.56`, `1,234.56 BF`, `USD 1,234.56`...) is reproduced exactly.

1-2-3 97 (BOF 0x1003) has no euro in its list: `sc8en.123` formats
amounts as 53, which is US Dollar there and Thai Baht in 9.x. The reader
adds 1 to 97 ids from 22 (Euro) and again from 72 (ISO Euro). **Inferred**
from that one file.

### .123 layers

Formatting is stored as layers, each a run-length tree over sheet ×
column × row. A layer starts with a marker record, then a header (0x29A or
0x299), then the tree [LO] [Test]:

- `0x804` starts a tree. `0x106` opens a level and `0x107` closes it.
  The levels are sheets, then columns, then rows.
- `0x800` declares the next run at the current level: u32 count (u16 in
  1-2-3 97).
- `0x801` gives the value for the current runs. Runs with no `0x801`
  take the default.

| Marker | Tree | `0x801` value |
|---|---|---|
| `0x293` | sheet, column, row | number format: u8 format byte, u8 flags, u16 extended id with bit 15 set (`ff 00 00 00` = default) |
| `0x284` | sheet, column, row | u16 style id (record 0x1B subtype 4050) |
| `0x294` | sheet, column, row | borders: see "Colours, fills and borders" |
| `0x295` | sheet, column | column width: u32 at offset 4, in twips (1/256 point in 1-2-3 97) |
| `0x296` | sheet, row | row height: u32 at offset 4, in twips (240 = 12pt) (not read yet) |
| `0x292` | sheet | sheet settings (not decoded) |

Column widths in 9.x are all multiples of 120 twips, and the default
9-character column is 1080, so 1-2-3 9's "character" is 120 twips. The
reader keeps the exact twips (1-2-3 9 lays text out in proportional fonts).

The format flags byte: 0x10 is "align across columns" [1-2-3]. A label
at the left of a run of flagged cells is aligned (by its style's
alignment) over the whole run; every SmartMaster centres its titles this
way. **Open:** 0x20, set on some headings. 1-2-3's `@CELL("format")` adds
`()` for Parentheses and `-` for colour negatives, so those two options
are probably here.

### .123 styles: record 0x1B [R98] [LO] [Test]

Subtype records start with u16 subtype, u8 index, u8 type, u32 use count.
The field widths of each subtype are in 1-2-3's own byte-order table
(`lgln12.dll` file offset 0x18B40: subtype, payload size, pointer to
(width, offset) pairs). The sizes match every sample: 4001 = 18 bytes, 4011 = 8,
4020 = 5, 4041 = 25, 4050 = 27, 4060 = 36, 4070 = 2.

- **4060, typeface:** id = the type byte; the name is at data offset 2
  (`Arial`, `Times New Roman`).
- **4050, cell style:** id = type << 8 | index (`0x50xx`, the value in
  the `0x284` tree). Data: +1 u8 typeface id, +2 u16 size, +4 u16 text
  colour, +8 u16 attributes (bit 0 bold, 1 italic, 2 underline [LO]),
  +10 u16 the attribute bits the style leaves unset (0xFFFC sets bold
  and italic; bit 15 of +8 does not change the drawing) [1-2-3],
  +12 horizontal alignment (1 left, 2 right, 3 centre, 4 general,
  6 evenly spaced [LO]), +13 vertical (1 top, 2 middle, 4 bottom [LO]),
  +16 u16 pattern colour, +18 u16 background colour, +20 u8 fill
  pattern [1-2-3].
  0xFF / 0xFFFF = not set. Font sizes in the samples are all close to
  points × 26.5 (265 = 10pt, 318 = 12pt, 956 = 36pt). **Open:** the exact unit.
- **4001, 4011, 4020, 4041, 4070:** not decoded. 4070 refers to 4050
  styles, so it is probably named styles.

### Colours, fills and borders (.123) [1-2-3]

Found by writing probe files (`l456` example `probecolors`) and reading
1-2-3 9.8's screen under Wine.

- **Colours** are palette indexes. 0x00-0xEF are the SmartSuite palette,
  in the order of the `COLOR_` constants in Approach's `cnstnts.inc`
  (0 white, 0x5F 25% grey, 0x81 red, 0x98 blue, 0x9F 50% grey, 0xEF
  black). 0xF0 is transparent. 0xF1-0xF5 are drawn in system colours
  (white, grey A6A6A6, black, white, black with Wine's defaults).
- **Fill patterns** (style +20): 1 solid pattern colour, 2 solid
  background (the default style is `ef 00 00 00 02`: white), 3-63 8x8
  two-colour tiles aligned to the window, 64-69 gradients from the
  pattern colour at the top, bottom, left, right, top right and bottom
  left, 70-71 corner blends. 0 draws black and 72 up draw garbage.
- **Borders** (layer `0x294`, 8 bytes): u8 colour and u8 flags for the
  cell's top edge, then the same for its left edge, then 4 zero bytes. A
  cell's bottom and right borders are the top and left of its
  neighbours. The low 4 flag bits are the line: 0 none, 1 thin, 2 double
  (one pixel either side of the edge), 3 thick, 4 short dashes, 5 dots,
  6 long dashes, 7 dash-dot. Bits 6 and 7 (0x40, 0x80) do not change
  the drawing.
- **Writing** [1-2-3]: Lotus 456 adds a style by patching the cell's
  4050 record (or an all-unset one: `ff ff ff ff ff ff ff ff 00 80 ff ff
  00 c0 10 0e ff ff ff ff ff 00 ...`) and appending it with the next free
  index and type 0x50, use count 1. New borders get flag 0x40, or 0x80
  when the line is a range's bottom or right edge. 1-2-3 9.8 opens such
  files with the styles and lines as intended (`l456` example
  `styledemo`, both for a new workbook and on top of ssdn15en's styles).
- **Open:** the grey frame around ssdn15en's table is in none of these;
  it is probably a designer frame stored elsewhere. Under Wine, 1-2-3
  draws bold only from 13pt up (font substitution), so smaller samples
  look regular there.

### .wk3/.wk4 FORMAT: record 0x13 [Test]

LibreOffice skips this record. One record per row: u8 sheet, u8 kind,
u16 row.
- **Kind 0:** entries from column A, each a format byte, 3 bytes, and a
  repeat count byte when bit 7 of the third byte is set.
- **Kind 2:** "same as the row in the last u16".
- **Kind 1:** the sheet default (0x71 = General).

In `employee.wk4` the hire-date column comes out D4 and the name columns
Label. The 3 bytes after the format byte are not decoded.

The `.wk3`/`.wk4` style section after the first EOF (fonts, colours) is
not read yet.

## Formulas

Reverse Polish notation, one opcode byte per token, ending with opcode 3.
[LO] [Test]

| Op | Token |
|---|---|
| 0 | number (.wk3/.wk4: 10-byte float; .123: 8-byte double) |
| 1 | cell ref: u8 flags, then address (flags 1 = col relative, 2 = row, 4 = sheet) |
| 2 | range ref: u8 flags, two addresses (end flags = flags >> 3) |
| 3 | end of formula |
| 4 | parentheses around the top of the stack |
| 5 | small number (.wk3/.wk4: 16-bit packed; .123: 32-bit packed) |
| 6 | string constant (NUL-terminated) |
| 7 / 8 | named range / absolute named range (NUL-terminated name) |
| 9 / 10 / 11 | deleted range / cell / constant (skip 4 / 5 / 10 bytes) |
| 14 | unary minus |
| 15-27, 30 | `+ - * / ^ = <> <= >= < > #AND# #OR#` and `&` |
| 28 | `#NOT#` |
| 29 | unary plus |
| 31-255 | @functions |

### .wk1 formulas [LO] [R98]

Same idea, different numbering: 0 = f64, 1 = cell, 2 = range, 3 = end,
4 = parentheses, 5 = i16, 6 = string, 7 = no-op, then operators 8-24
(the Release 3 operators minus 6), then functions.

A .wk1 reference is u16 column, u16 row. Bit 15 marks a relative part,
stored as an offset from the formula's own cell: 8 bits (signed) for the
column, 13 bits (signed) for the row. Confirmed from 1-2-3 9.8's .wk1
writer (`main123w.dll` 0x3C25E94), which also refuses references to other
sheets.

Function opcodes come from 1-2-3's own internal → .wk1 table (u16 per
opcode at `main123w.dll` file offset 0x296800: low byte = .wk1 opcode,
0x100 = a count byte follows, 0xFF = cannot be saved). Release 2's
@D-functions and @INDEX take exactly 3 arguments (no count byte). [LO]

### @function numbers and names [R98]

`cellen.dll` holds two NUL-separated name tables: 256 names (`NA` …
`NEXTMONTH`) and 95 more (`SETSTRING` … `SUBTOTALX`). A function's
number is 31 + its position in the two joined: 31 (`@NA`) to 381
(`@SUBTOTALX`). Matches LibreOffice at every point it covers.

Three entries display under another name (`main123w.dll` 0x3BFA491):
`NPV2` → `@NPV`, `MIRR2` → `@MIRR`, `YEAR2` → `@YEAR`. They are the forms
with the extra optional argument shown in the help.

### Argument counts [R98]

`main123w.dll` has one flag byte per function number (file offset 0x295E31
is function 0). 1-2-3's own token skipper (VA 0x3C016CE) reads it:

| Bits | Meaning |
|---|---|
| 0x80 | a count byte follows the opcode |
| 0-2 | the fixed argument count, or the minimum when 0x80 is set |
| 0x40 | volatile (`@NOW`, `@RAND`, `@CELLPOINTER`, `@CELL`, `@INFO`…) |
| 0x10 | takes a range or reference (`@ROWS`, `@SHEETS`, `@COUNTIF`…) |
| 0x20 | not known yet (set on `@VALUE`, `@STRING`, `@TODAY`…) |

Checked against the signatures in 1-2-3's @function help (`atfunhlp.txt`):
315 of 330 documented functions agree exactly; the other 15 differ only in
the minimum count of functions that carry a count byte, or are the
`NPV2`-style variants above. Decoding never depends on those minimums.

### Functions past 255 [R98] [Test]

Functions 256-381 do not fit in a one-byte opcode. Files store them as an
add-in call, opcode 122 (`7A`): count byte, u16 length, then two bytes
(`18 01` in every sample) and the name `@<<@123>>ISEMPTY(`. 1-2-3 9.8
writes some smaller functions this way too (e.g. `@DATEINFO`, 240).

In memory 1-2-3 uses another form: `05 <function number>` (a small-number
constant) followed by opcode 166 with one extra argument (encoder at VA
0x3C2780A, decoder at 0x3BD8757). The reader accepts both.

1-2-3 swaps function numbers 288 and 289 (`@SUMPOSITIVE`/`@SUMNEGATIVE`)
for add-in names in .wk3/.wk4 files both when it reads (VA 0x3C277AB) and
when it writes (VA 0x3C27A21), so a .wk4 file names them the other way
round. Lotus 456 does the same in both directions.

## Text encoding [R98] [Test]

**LMBCS** (Lotus Multi-Byte Character Set) is used by .wk3, .wk4 and .123.
Bytes 0x20-0x7F are ASCII. Bytes 0x01-0x1F start a multi-byte character:
the byte names a "group" and the bytes after it are the character. The
width of each lead byte is 1-2-3's "LMBCS Lead Byte Table" (`ltscsn13.dll`
0x175F8): 0x01-0x0F and 0x18-0x1F take 2 bytes, 0x10-0x17 take 3. Bytes
0x80-0xFF with no lead byte are group 1.

| Group | Contents | Source |
|---|---|---|
| 1 | cp850, plus typographic marks below 0x80 (`01 2B` = ‘, `01 28` = …) | KeyView `lmbcs.xtu`, checked against `tablelib.t32` |
| 2 | Greek | same |
| 0x14 | one UTF-16 code unit, big-endian (LMBCS spec; not seen in a sample) | lead table gives it 3 bytes |
| 3, 4, 5, 8, 0x0B | Hebrew (cp1255), Arabic (cp1256), Cyrillic (cp1251), Turkish (cp1254), Thai (cp874): one byte after the group byte | LMBCS layout (as in ICU's converter); decoded with `encoding_rs` |
| 0x10-0x13 | Japanese (Shift-JIS), Korean, traditional and simplified Chinese: two bytes after the group byte | same; 1-2-3 9.8 saves @NUMBERSTRING(123;1) as `10 95 53 10 93 F1 10 8F 5C 10 8E 4F` = 百二十三 [1-2-3] |
| 6, 7, 9, 0x0A, 0x0C-0x0F | **open**: shown as U+FFFD | |

English 1-2-3 builds @TNUMBERSTRING's and the other Thai functions' text in
TIS-620 but saves those bytes as group-1 characters (Ë¹Öè§ = หนึ่ง),
so it shows them garbled itself. Lotus 456 returns the Thai.

`tablelib.t32` is 1-2-3's own "Character Table Library" (1994). KeyView's
`lmbcs.xtu` (1999, same disc) agrees with it on every character both define,
and defines a few more (e.g. Ω, Ħ).

Seen in samples: `shell.12m` stores ‘ as `01 2B`; `mexico_a.123` ends a
label with `01 0D 01 0A`, which group 1 maps to ♪◙ (cp850's pictures for
CR and LF). **Open:** whether 1-2-3 showed those as line breaks.

**LICS** (Lotus International Character Set) is used by .wks/.wk1. One byte
per character; the table is `tablelib.t32`'s "Translate to LICS" table
(0x71C2: 256 little-endian u16 Unicode values). Highlights: 0x80-0x84 are
the accents ` ´ ^ ¨ ~, 0xA0 = ƒ, 0xD7 = Œ, 0xF7 = œ.

## Calculation [R98] [Calc]

Sources: 1-2-3's @function help (`atfunhlp.txt`) and the saved values in
the sample files. Rules confirmed by the samples:

- A formula that only points at an empty cell gives 0.
- Weekdays run straight through the phantom 29 February 1900, so day 1
  (1 January 1900) is a Sunday: `@DATEINFO(1;1)` = "Sun" (`expense.12m`).
- `@DATEINFO` attributes 1 / 5 / 6 = short day / short month / long month
  name (`expense.12m`, `loan.12m`, `budget.12m`).

Rules taken from the help's definitions and examples (`crates/lotus-calc/tests/help_examples.rs`
checks every example used):

- `@COUNT` counts a single-cell address even when it is blank
  (`@COUNT(A2..A3;A5)` = 1).
- In database criteria formulas a blank field counts as 0, and text
  compared with a number counts as 0, so `BROKER="Dunbar"` also picks
  records with no broker (the help's 38,200 example). Criteria ranges do
  not have this problem.
- Day-count basis 3 ("actual/365") leaves out 29 February: `@RECEIVED`'s
  example needs 1,658 days for 1 March 1994 to 15 September 1998.
- `@VDB` measures periods from the fractional part of start-period (or
  end-period): an asset in service 0.875 of the first year has periods
  0-0.875, 0.875-1.875, ...; each depreciates factor/life of the book value
  until straight line over the remaining life is larger.
- `@MIRR` type 0 (the default) puts every flow at the end of its period:
  one period later than type 1, and the n-th root instead of the
  (n-1)-th.
- `@DB` uses the exact rate 1 - (salvage/cost)^(1/life), not rounded to
  three places.
- `@NORMAL` takes the absolute value of a negative x (help). 1-2-3's
  inverse normal is approximate (help: within 4.5e-4); its examples differ
  from the exact values used here in the 7th digit.
- `@YIELD2`'s example equals `@YIELD` (semiannual, 30/360), but
  `@PRICE2`'s is the Japanese simple yield, (100 + 100 c t)/(1 + y t) with
  t = days/365. `@ACCRUED2` (government bonds) counts days without 29
  February and cuts to whole units (¥4,339).
- `NPV2`, `MIRR2` and `YEAR2` are `@NPV`, `@MIRR` and `@YEAR` with their
  extra optional argument (`@YEAR(d;1)` = four-digit year).

Result: in the 42 distinct sample files, all 1,769 formulas with a saved
value (numbers and text, excluding 6 volatile and 16 circular) recalculate
to exactly that value, each checked on its own. A full recalculation from
the constants reproduces 1,766 of them; the other 3 depend on the
circular cells.

### Where 1-2-3 9.8 differs from its help [1-2-3]

Found by typing formulas into 1-2-3 9.8 under Wine
(`tools/wine/calc-probe.sh`); Lotus 456 follows the program. All in
`crates/lotus-calc/tests/data/wine-results.tsv`.

- @NORMAL does not make a negative x positive (@NORMAL(-1) = 0.1587). Its
  cdf is Abramowitz & Stegun 26.2.17 with sqrt(2 pi) = 2.50662827465; for
  the inverse see below.
- @POISSON uses a fractional mean as given.
- @RECEIVED's example: 12,949.05, not 12,946.54 (actual/365 counts 29
  February). @YIELD2's example: 0.0562037, not 0.056072 (@YIELD2 is the
  Japanese simple yield over days / 365 without 29 February, like
  @PRICE2).
- @DAYS with basis 2 or 3 counts each whole year as 360 or 365 days and
  the rest in actual days; basis 0 counts a start on the last day of
  February as the 30th. @YEARFRAC with basis 1 is days / 365.
- @PRICE and @YIELD treat bases 2 and 3 as basis 1; @DURATION and
  @MDURATION use (E - A) / E for the first period, with E = 360 or 365 /
  frequency.
- @DAYS, @PRICE, @YIELD, @DURATION, @MDURATION, @ACCRUED, @ACCRUED2,
  @PRICE2 and @YIELD2 give ERR for text dates (their help says date
  numbers); @PRICE2 and @YIELD2 take at most 6 arguments.
- @RADIX: bases 2, 8 and 16 keep the sign in the leftmost digit (see the
  code); a result in base 10 is a number.
- @TNUMBERSTRING and @NUMBERSTRING take the number to 15 significant
  digits first; @TNUMBERSTRING ignores the sign; @NUMBERSTRING of a
  negative number crashes 1-2-3.
- Database @functions: `?` and `*` are not wildcards in a criteria
  formula (`BROKER="H*"` matches only the label H*, so the help's @DMAX
  example is ERR, not 28800); they still are in a criteria range. An
  empty selection is 0 for @DSUM and @DCOUNT, ERR for the others.
- Database @functions over several tables (only outlined in the help,
  "Referring to multiple tables in criteria"): a record is one row from
  each table, every combination taken, and the criteria pick the
  combinations, so a criteria formula can be any condition, not only
  `TABLE1.field=TABLE2.field`. A key listed twice counts twice. 1-2-3
  saves the inputs as plain ranges and `SALES.Item` as one name token
  (`SALES.ITEM`); the table is the input whose range a range name covers
  exactly. ERR: no criteria; a criteria formula naming fields of fewer
  than two of the tables (a criteria range need not); a field offset
  number; a field name two tables share, unless written `TABLE.field`; a
  table that is not an input. A field named like a range name is taken
  as the range when typed. `TABLE.field` works with one table too. The
  89 results are in `crates/lotus-calc/tests/data/database-joins.tsv`.
  Not matched: a criteria formula holding a stray range (`QTY+F1..G4>25`
  is 0 in 1-2-3, ERR here) and a join `#OR#` a constant (ERR in 1-2-3).
- The gamma, beta and binomial family (@GAMMA, @GAMMALN, @BETA, @FACT,
  @FACTLN, @COMBIN, @PERMUT, @BETAI, @GAMMAI, @BINOMIAL, @CRITBINOMIAL,
  @HYPGEOMDIST, @NEGBINOMDIST, @POISSON, @CHIDIST, @TDIST, @FDIST, @ERF,
  @ERFC) is built on Numerical Recipes in C, 1st edition: `gammln` with
  six coefficients (76.18009173 ... at main123w.dll file offset 0x227278,
  so @GAMMA(5) = 23.9999999962168), `gser`/`gcf`/`betacf` with ITMAX 100
  and EPS 3e-7, `bico` = round(exp(factln...)) (so @COMBIN is not exact
  for large n), `erfc` = Q(1/2, x²). The inverse forms (type 1) double
  from 1 to bracket the answer and halve until |f - p| < 1e-10 (address
  0x3d49730), ERR after 100 steps; p = 1 gives 0. `crates/lotus-calc/
  src/functions/nr.rs` copies all of it in 1-2-3's order of operations;
  the results agree to the last bit or so. The @function handlers are
  found through the table at VA 0x3d48788 (entry n at 0x3d48788 + (n -
  175) * 4, n the number in `functions-cellen.txt`; Wine copy of
  main123w.dll, image base 0x3b20000).
- 1-2-3 compares numbers fuzzily (0x3ba43b0), in formulas (`=`, `<`, ...)
  and in its own code: equal when the difference is 2^-52 of the larger
  or less, except across a sign or the 2.0 boundary. `0.1+0.2=0.3` is 1,
  `1+2^-51=1` is 0, `2-2^-51=2` is 0.
- @NORMAL's inverse (also @NORMSINV, @LOGINV, @CONFIDENCE) is not a
  formula refined by Newton steps: p <= 0.5 is folded to 1 - p, then
  [0, 10] is halved until the A&S 26.2.17 CDF is within 1e-10 of p (100
  steps at most), and only if that fails is A&S 26.2.23 used (p = 0.5:
  1.0100667546808495e-7). The fold and the bracket tests in the other
  inverses are "<=" (0x3c06d9d).
- @IRATE (0x3c0d354) solves @FVAL(pmt;r;n;type;-pv) = fv by signs only:
  steps out from the guess by 1e-4 each way (step x10 after tries 25,
  50, 100; the low end kept above -1) until the sign changes, then halves
  until |(hi - lo) / mid| < 1e-10; ERR after 100 tries of either.
- @YIELD (0x3c0ca2f; also @YIELD2 with a basis): one coupon left, a
  closed form; otherwise Newton's method on the price from the guess
  (100c*T - (P - 100)) / (100T + T(P - 100)/2 + (P - 100)/4), T the years
  to maturity (whole years plus days from the settlement anniversary
  over 360, 365 for basis 3, 365/366 for basis 1: this is where bases 1
  and 2 part in the last digits). It returns y before the step that
  falls under 1e-10; ERR after 99 steps.
- Text in other scripts: 1-2-3 9.8 (English) reads LMBCS group 0x14
  (big-endian UTF-16), which Lotus 456 writes for anything outside groups
  1 and 2: Japanese, Thai, Cyrillic, Hebrew, Chinese and the euro sign
  all keep their lengths and read back after 1-2-3 saves them. @CODE and
  @CHAR use LMBCS codes, not Unicode: a one-byte character is its byte
  (é 130, cp850), others the bytes as one number (α 0x2D6, 日 0x1465E5,
  € 0x1420AC); @CHAR(233) is Ú. @CHAR(256) is ERR; @CHAR(1..31) is the
  lone control byte.
- 30/360 coupon periods (bases 0 and 4) in @PRICE and @YIELD are A + DSC,
  each counted: settling 31 Jan 1999 with the previous coupon 28 Feb 1998
  gives A 330, DSC 28 (also @COUPDAYSNC), period 358, though @COUPDAYS
  says 360. @DURATION uses the 360/frequency period.

## Writing files [R98] [Test]

Formula encoding (`lotus_file::encode`), checked by re-encoding all 5,231
sample formulas (5,168 byte for byte, every one to the same formula):

- Functions numbered 166 and up are written as add-in calls (opcode 122,
  count, u16 length, `18 01 @<<@123>>NAME(` and NUL): in memory 1-2-3
  stores them as an extended call (opcode 166), and its file writer (VA
  0x3C279D2) turns every extended call into an add-in call. So `@DATEINFO`
  (240) is an add-in call in files although its number fits in a byte.
- Reference flag byte: 0x01 column relative, 0x02 row relative, 0x04
  sheet relative, stored as typed (`$E$9` appears with and without 0x04);
  the reader now keeps the bit instead of assuming same-sheet references
  are relative. Bit 0x08 appears on 4 references to other sheets; its
  meaning is not known and it is not written.
- Range flag byte: start flags, end flags << 3, and bit 7 when the range
  is in normal order (every sample range typed backwards, such as
  `I107..I11`, has it clear).
- Numbers: 0 is always an 8-byte float; other numbers are mostly packed
  (opcode 5, 32-bit: integer << 6, or n / 10^k with bit 4 and k in bits
  0-3), but 1-2-3 is not consistent (30 appears both as `30` and `3 x 10`,
  34700 both packed and as a float). Lotus 456 packs what fits exactly.
- An ERR reference is opcode 10 with 5 bytes (the one sample).

.wk3/.wk4 files (`lotus_file::writer`) follow employee.wk4, saved by
1-2-3 9.8: BOF (26 bytes: version, 0x0004, first used cell, last used
cell, then 14 bytes copied as is), column widths (0x07), names (0x09),
sheet names (0x1B subtype 14000), FORMAT rows (0x13, attribute bytes
written as the sheet default's `40 04 40`), cells (0x16 label, 0x17
number as 10-byte float, 0x19 formula with its value, 0x14 ERR, 0x15
NA), EOF. Window, print and style records, and the style section after
EOF, are not written. LibreOffice reads .wk3 (BOF 0x1000) but not .wk4
(0x1002); all 18 sample .123 files saved as .wk3 show in LibreOffice
exactly as the originals do. Not yet tried in 1-2-3 itself.

1-2-3 9's extended number formats have no Release 2 code; they are saved
as the nearest one (currencies as Currency, international dates as D4,
and so on: `NumberFormat::release2_code`).

## Writing .123 files [R98] [Test] [1-2-3]

Checked by opening the files in 1-2-3 9.8 itself, run under Wine (see
"Checking against 1-2-3" below).

- A .123 file is a serialised object graph: 0x104 / 0x105 open and close
  an object (payload = class tag, e.g. `00 06 16 01` for a sheet), 0x100
  gives the object an id, and 0x103, 0x10B, 0x205 and 0x285 refer to ids.
  Lotus 456 saves a workbook read from a .123 file by starting from that
  file, and any other from 1-2-3's own blank workbook
  (`123/shellnew.123`, turned into `skeleton_123.rs` by
  `tools/gen_123_skeleton.py`); see "The .123 container" below.
- Cells, range names (0x09) and sheet names (0x23) go in the one cell
  block: the 0x0106/0x0107 pair right after record 0x001C. Cells are in
  sheet, row, column order. A string formula's text (0x1A) follows its
  formula (0x28).
- The cell block starts with a **column index**, record 0x1F, one per
  column holding cells: sheet, column, the number of runs, a flags byte
  (0, 1, 4 or 0x14; meaning unknown), then per 512-row block that holds
  cells its first and last used row (u16 each). 1,432 of the 1,434
  samples' records follow that rule exactly. 1-2-3 opens files without
  the index, but when it is there it finds cells through it: a chart
  over rows that moved, with the index left as it was, draws empty.
  Lotus 456 writes the index from the cells. Then come range names
  (0x09), range records (0x0A), sheet names (0x23) and the cells.
- The BOF holds the used range (first and last cell, offsets 4-11);
  byte 12 is 4 in the blank workbook and 2 in every file with data.
- Each sheet is one sheet object (`00 06 16 01` to its 0x105). Its 0x0204
  record holds the tab name (u16 length with NUL, LMBCS text) and 0x0640
  the sheet number (offsets 4 and 10). Record 0x0202 lists the sheets'
  main object ids (u16 count, u32 ids). A sheet's charts' frames (0x39A)
  are inside its sheet object. Added sheets are copies of the blank
  workbook's sheet object with fresh object ids.
- After EOF come the file's other streams and its directory, which holds
  absolute file offsets; they must be moved when the records change size,
  or 1-2-3 refuses the file (see "The .123 container").
- Formatting layers: a marker record (0x282, 0x283, 0x284, 0x293-0x296;
  0x292 is a settings record inside layer 0x282, not a marker), a header
  (0x299/0x29A), the 0x804 tree (byte 2 = depth), the marker again. Tree
  levels are sheet, column, row (depth 3), sheet and column or row
  (depth 2) or sheet (depth 1). At every level counts (0x800) cover the
  whole level (256 sheets, 256 columns, 65,536 rows; the border layer
  0x294 counts edges, 257 and 65,537). A count is followed by a deeper
  level (0x106 ... 0x107), a value (0x801), or nothing (a gap); a gap at
  a non-leaf level still has its empty deeper levels.
- Column width values (layer 0x295) are 12 bytes: `00 00 01 00`, the
  width in twips, `00 00 00 00` (1,017 of 1,034 sample values).
- The style table is the run of 0x1B records between 0x010E and 0x2AF6;
  saved as read.

.wk4 files: 1-2-3 9.8 does not open employee.wk4 with its style section
after EOF removed, nor with a cell added, so .wk4 writing would need
that section decoded; .123 is the format Lotus 456 saves in by default.

## Checking against 1-2-3

`tools/wine/calc-probe.sh FORMULAS.txt` has 1-2-3 calculate a list of
formulas: a `\A` macro types each one into column A (formulas loaded from
a file keep their saved values; even `{CALC}` does not recalculate them),
Ctrl+S saves, and the saved values are compared with Lotus 456's. Probe
lists that crash 1-2-3 itself: @NUMBERSTRING of a negative number.

1-2-3 9.8 runs under Wine 11 from the disc's installed tree (`Lotus/`
and the 32-bit DLLs in `System32/` copied into a prefix), with the
`compnent` folder on `WINEPATH` and the registry settings from the MSI's
Registry table imported with the 32-bit `regedit` (installer variables
filled in, `C:\lotus\server\` replaced by `C:\lotus\`). The full
installer does not work under Wine. Windows go to a nested Hyprland on a
hidden workspace; screenshots come from its X server.

## Classic menus and worksheet commands [R98]

- The 1-2-3 Classic menu text is in `classen.dll`, resource type 303,
  tables 3-16 (same layout as udfen.dll's tables: a u32 offset list from
  0x0C, then NUL-terminated strings). Each menu is a run of (item name,
  help line) pairs in menu order; a submenu's help line lists its items,
  e.g. `Global  Insert  Delete  Column  Erase  Titles  Window  Status  Page
  Hide`. The tree itself lives in l14class.dll's code; lotus-macro's
  `classic.rs` re-creates it from the pair order. Prompts are in table 16
  (`Enter range to erase:`, `Start:`, `Step:`, `Stop:`, ...) and table 12
  (`Primary sort key:`, `Sort order (A or D):`).
- Table 65 has `Invalid /X command in macro.`, so 1-2-3 9 still runs the
  Release 1A `/X` macro commands.
- Menu format items map to the Release 2 format byte: Fixed 0x0n, Sci
  0x1n, Currency 0x2n, Percent 0x3n, `,` 0x4n, `+/-` 0x70, General 0x71,
  Date 1-3 0x72-0x74, Text 0x75, Hidden 0x76, Time 1-2 0x77-0x78, Date
  4-5 0x79-0x7A, Time 3-4 0x7B-0x7C, Label 0x7D, Automatic 0x7E. Bit 7
  (protection) is kept when a format changes.
- From the macro help: `{RANGE-VALUE destination;[origin]}`, but its
  example `{RANGE-VALUE TOTALS;JUNE_TOTALS}` is described as copying from
  TOTALS to JUNE_TOTALS. Lotus 456 follows the syntax line.
- From the main help: 1-2-3 9 sorts by country rules with two options,
  "Sort numbers before words" and "Sort blank cells to bottom".

Not confirmed against the running program yet (choices made from memory
of 1-2-3 Release 2-3 behaviour, to be checked under Wine):

- Data Sort's first-time sort order offered is D; Data Fill's defaults
  are Start 0, Step 1, Stop 8191.
- Ascending sort order is blanks, labels (ignoring case), numbers, then
  ERR/NA; descending is the reverse. Sorted rows move like a copy
  (relative references keep their distance).
- Copy writes blank source cells over the destination.
- Copying a relative reference past the sheet edge wraps round
  (`+A1` copied from B2 to A1 becomes `+IV65536`).
- Moving one corner of a range stretches the range; references to cells a
  Move writes over become ERR.
- Range Name Table writes full addresses (`A:B1..A:B5`).

## Print settings (.123) [R98] [1-2-3]

From probes/print ps1 and ps2: a script set each CurrentPrintSettings
property in turn and saved after each, and the files were compared.

- **Where:** an object `00 0a 42 01` holding two `00 08 42 01` objects,
  each with a record 0x0400 and six 0x0401s. The first is the defaults;
  the last is the document's current settings. It sits after the end of
  object `00 02 3e 01`, before the 0x107 ahead of 0x10C. 1-2-3's own
  blank workbook (shellnew.123) has none; 1-2-3 adds them when it saves.
- **Record 0x0400** (offsets in bytes):
  - 0: top, bottom, left and right margins, u32 twips each (720 = half an inch, the default).
  - 16: paper height and width, u32 twips: 15840 and 12240 for Letter in the samples. They are 0 when 1-2-3 has no printer, as under Wine; setting PaperSizeName then fails with error 3039.
  - 24: nine u16s, all 2 in the current settings and 0 in the defaults (fonts).
  - 42: five u32 object ids, 0 for none:
    - what is printed: the selection's object, the sheet's `00 02 1a 01`, or the sheet object for all sheets;
    - the print range, twice;
    - the column titles (ColumnTitleRange);
    - the row titles (RowTitleRange).
    The ranges are range objects (`00 06 1a 01` with the range as text in a 0x643), next to the charts' ones. These ids count in 1-2-3's numbering: they are where some objects first appear.
  - 62: u16 flags. The default is 0x131. 0x01 all pages (AllPagesPrint); 0x02 centered top to bottom; 0x04 centered left to right; 0x08 grid lines; 0x40 frame; 0x100 sheet data; 0x200 formulas; 0x800 PrintRangeSaved.
  - 64: u16, 7 in new files and 4 or 0 in the samples (unknown).
  - 68: u16 first and last page printed (1 and 9999 for all), then the number of the first page (PrintPagesStart).
  - 74: u16 scale percent (ScalePercent).
  - 78: u8 fit: 0 none, 1 rows and columns, 2 rows, 3 columns, 4 custom (the scale).
  - 82: u8 1 for landscape.
  - 84: u8 what is printed: 0 the selection, 1 the sheet, 2 all sheets, 3 none.
  - Then "Default", a 0, and the header and footer heights (u32 675 twips; 750 in the samples).
- **Setting PrintRange** when nothing was chosen to print makes 1-2-3 print the selection, with the range in the selection's slot too. When all sheets are being printed, it stays so.
- **Record 0x0401:** u8 which text, then u16 length, the text and a 0. The six texts are header left, centre and right, then footer left, centre and right. An empty text is seven bytes, all 0 but the first. The codes are `@` date, `+` time, `#` page, `%` pages, `^` file name.
- **What Lotus 456 does:** File > Print's page setup comes from the current settings when a `.123` file is opened (or retrieved by a macro). When saving, Lotus 456 changes only the settings that differ, so the rest (centering, fit to rows, page ranges, fonts) stay as they were.
  - A changed range goes into the range object the setting already had, or into a new one.
  - Removing a range sets its slot to 0.
  - A file without print settings gets the whole object, with the defaults record as 1-2-3 writes it.
  - 1-2-3 opened files saved this way three ways: a new workbook, its blank file with settings added, and ps20 with its ranges changed and its row titles removed. It read every setting back as written (probes/print pr.lss).

## Known oddities

- `ssdn16en.123` (a SmartMaster template) has `F4: @SUM(A4..F4)`, a
  circular reference. Its saved values are exact multiples of the row
  sum (182 = 13 × 14), which shows 1-2-3 added the row into the cell once
  per recalculation.

## Charts (.123)

Found by making a chart in 1-2-3 9.8 under Wine (`{CHART-NEW}` in a
macro run with Ctrl+A, then Ctrl+S) and walking the saved file.

- A chart is a **stream of its own** in the file's container (see "The
  .123 container"): `00 02 04 00 .cht` (what looks like a record `0x200`
  with a 4-byte payload), a u16 name length, the name (`Lotus Chart`), a
  u32 (0), a u32 length and the chart's records. 1-2-3 places it in the
  middle of the worksheet's records, usually between two records, but in
  `budget.12m` inside one. (Real `0x200` records, with a 10-byte payload,
  also appear.)
- The stream is itself a list of ordinary records: `0x0000`, `0x2AF5`
  (8 bytes), a style table of `0x1B` records (subtypes `0x0FA1`,
  `0x0FAB`, `0x0FB4`, `0x0FDC` with the typeface name, `0x0FC9`,
  `0x0FD2`), then `0x0011` (166 bytes), `0x0012` strings (u16 index,
  then UTF-16 text: index 9 `X-Axis`, 10 `Y-Axis`), and the chart's own
  records `0x2710` (138 bytes), `0x2774`, `0x277E`, `0x2788`, `0x2A30`
  (×2), `0x27D8` (236 bytes ×3, probably the axes), `0x27E2`/`0x27EC`
  pairs (×30), `0x283C`, `0x2850`, `0x2842` (pie "Others" label),
  `0x2856`, `0x2846`, `0x2A9E`, `0x29AA`, ending with `0x2AF6`.
- After the stream, the main records describe the chart's frame on the
  sheet (`0x0201`, `0x0204` with the name `Chart 1`, `0x0640`/`0x0642`).
- **Ranges** are main-stream records `0x0A` (26 bytes) before the
  charts: byte 4 is the owner (`G` = 0x47 for charts; other features use
  `S`, `X`, `D`), byte 5 the role — `0x39`+n data series n (A-F), `0x3F`
  the X range, `0x46`+n the legend cell of series n, `0x52`/`0x53` title
  lines from cells, `0x5B` the whole charted range, which ends each
  chart's set — and bytes 18-25 the range as two addresses (u16 row, u8
  sheet, u8 column). Bytes 8-11 were the same for every chart.
- The ranges 1-2-3 actually draws from are **range objects**
  (`0x104 00 06 1a 01` ... `0x105`, with records 0x642 and 0x643) whose
  0x643 holds the range as text: `A:B1..A:E1`, `A:A2` or a range name.
  The chart's own object (`00 12 22 01`) points at them by id (records
  0x481). 1-2-3 ignores the 0x0A records when drawing: with them changed
  and the cells not, it draws the old ranges. When rows are inserted
  1-2-3 rewrites the 0x643 texts (and the 0x0A records, and moves the
  frames by the inserted rows' height: 240 twips each); Lotus 456 does
  the same, for rows, columns and sheets. Frames on a deleted sheet go
  with it.
- **Type**: stream record `0x2710` byte 15 — `00` bar, `0A` line, `0B`
  area, `0C` mixed, `0D` pie, `19` HLCO, `1B` XY. `0x0011` byte 44 holds
  the Release 3 graph type (0 line, 1 bar, 2 XY, 4 pie, 5 HLCO, 7
  mixed). Each series' own type is byte 1 of the n-th `0x27E2` record
  (1 line, 2 bar, 4 area, 8 HLCO).
- **Titles** typed in are `0x0012` strings 12 and 13 (index big-endian,
  text UTF-16LE); 9 and 10 are the X and Y axis titles.
- **Frame**: main record `0x39A` has the name at byte 16 (`Chart 1`) and
  the frame's left, top, right and bottom in twips (u32) at bytes 72-87,
  measured from the sheet's corner. These also show that 1-2-3's
  default row is 240 twips.

Lotus 456 reads the charts' streams (`Workbook::embedded`) and keeps
them, where 1-2-3 put them, when it saves a file it read. Chart ranges and
frames move with inserted and deleted rows, columns and sheets, and so do
the formatting layers kept as read (fills, borders, row heights).

## Making a chart (.123)

Found by comparing a file before and after 1-2-3 9.8 made one chart in
it (`{CHART-NEW}` under Wine). Lotus 456 writes the same
(`crates/lotus-file/src/chart_write.rs`):

- **Stream**: class `WCHChart`, named `Chart N` (N one more than any
  chart the file has had; 1-2-3 started at 2). Its bytes are a chart of
  the same type made by 1-2-3 (`chart_templates.rs`, generated by
  `tools/gen_chart_templates.py`) with the 0x12 strings 9, 10, 12, 13
  (axis titles, title lines) replaced. The stream's u32 length covers its
  records up to 0x2AF6; a record 0x2AF4 follows outside it.
- **Range records** 0x0A in the cell block, byte 3 = N: series
  (0x39-0x3E), X (0x3F), legends (0x46-0x4B), the whole range (0x5B).
- **Range objects**, one per range (`0x104 00 06 1a 01`, 0x100 id, 0x642
  `03 00 00 00`, 0x643 text, 0x106 0x304 0x107, 0x10B and 0x285 = the id
  of the range's sheet's `00 02 1a 01` object, 0x105), in the third of
  the three groups after record 0x704 (the second holds a placeholder
  range object with a 0x640 instead of a 0x643, which 1-2-3 takes for
  the first range object it writes), in the reverse of the chart's 0x481
  order.
- **Chart object** in the sheet object, in the sheet's chart container
  (`00 02 22 01`, made before the sheet's `00 02 1a 01` object closes,
  holding `00 06 22 01` which refers to the sheet's `00 04 1a 01`, then
  0x10B, 0x381, 0x385, a group of charts, 0x386): `0x104 00 12 22 01`,
  0x100, 0x10B = the container, 0x106 0x304 0x107, then `00 02 56 01`
  holding `00 04 56 01` (0x103 = the container's `00 06 22 01`), 0x502 =
  (1, N-1, N), 0x480 = the number of 0x481 records, 0x481 = (role, 1 for
  the whole range else 3, range object id) with roles 0xFF whole, 1-6
  series, 0x79-0x7E legends, 0xE9 X, 0xD3 title cell; 0x500 = u32 0, u16
  length, `Chart N`; 0x503; then 0x107, 0x384, 0x105, and the frame
  0x39A: u32 frame number k, 10 bytes, u16 name length, `Chart k` with
  NUL, then (48 bytes on) the four edges in twips, and 18 and 4 bytes
  from its end the ids of the `00 02 56 01` and `00 04 56 01` objects.
- The sheet object's 0x280 gets 1 in bytes 4-7, and its 0x281 the id of
  the container's `00 06 22 01` object in bytes 28-31.
- The stream goes in the middle of the records, right after record
  0x10C (before `0x104 00 02 16 01`), where 1-2-3 keeps every chart; its
  directory objects (name, class, value) go right after the records'
  ones, before the document properties.
- **Object ids** must be numbered 1, 2, 3... in the order they first
  appear in the records, as a definition (0x100) or a reference (0x103,
  0x10B, 0x205, 0x285, 0x200 at 0; 0x481 at 8; 0x281 at 28; the 0x202
  list; 0x39A 18 and 4 bytes from its end). 1-2-3 fills its object table
  in that order; an id far ahead of the next one writes past the table
  and 1-2-3 crashes when it frees it after loading (main123w+0x80626 /
  +0x8067E under Wine). Lotus 456 renumbers so when it adds charts, and
  only to files whose ids already follow the rule as far as these fields
  show (`scripts.123` has ids in records it does not know).
- Deleting a chart drops its chart object and frame, its range records,
  and its stream (with its name) from the directory; its range objects
  stay, unused.
- In the directory, each added stream is a name object, a class object
  (shared) and a value object; the first entry's object count goes up.

## The .123 container

Found by comparing every .123 on the disc and the files 1-2-3 9.8 saved
under Wine (`crates/lotus-file/src/container.rs`).

- A .123 file is a container of streams. It ends with a 24-byte header:
  `a4 43 4d a5 48 64 72 d7` (the letters "CM" and "Hdr"), `01 01 01 00 02 00
  00 00`, and the offset and length (u32) of the directory.
- The directory is 4-byte aligned (`ff` padding before it): `01`, a u32,
  then entries — the first `01 <u32> <u32> <u32 type>`, the rest `02 <u32
  key> <u32 type>` (type `0x13` in every sample) — then objects `01 <u16
  id> <10 bytes>`, then `18` and `ff` padding to a multiple of 4. Each
  entry and object ends with a chain of tagged values: `04` or `0d` with
  4 bytes, `05` or `06` with a u32 file offset and a u32 length. `05` and
  `0d` end the chain. A chain's `05`/`06` values are one stream's pieces,
  in order.
- The streams: the worksheet's records (BOF to EOF; the one stream that
  starts at offset 0, and in pieces when charts were placed in it), one
  per chart, one per document property (the names "123 Property", "Doc
  Info Comments", "Doc Info Object", "Doc Info Revisions Count", "Doc
  Info Last Revisor", "WCHChart" are themselves stored as streams), and
  one covering the whole file (offset 0, the file's length).
- 1-2-3 accepted files whose whole-file length was stale (the first
  writer left it so), but not files whose other offsets were.
- Saving from the source: the records are rewritten as one stream; each
  piece of the old records stream keeps its place among the other
  streams, so a chart stays where it was; everything after the records is
  copied, padded so it stays 4-byte aligned, and every offset in the
  directory is moved.
- `ssdn17en.123` (a Data Query sample) has, inside its records, a query
  object (`0x104 00 02 36 01`) followed by data that are not records,
  including what reads as an EOF record. Lotus 456 does not know how that
  data is framed, so it saves such a file from the blank workbook and the
  app warns first.

## LotusScript in .123 files [R98] [1-2-3]

Found in 1-2-3's sample `Extra/123/Scripts/scripts.123` and checked by
running 1-2-3 9.8 under Wine.

- A script module is a run of records: 0x304 (20 bytes: `01 00 00 00`,
  the source's length in bytes, `01 00 00 00`, the compiled code's
  length, a count), 0x307 (the events the module handles: a u32 count,
  then names), 0x305 (the source length again), the source in 0x10D
  records of up to 2,048 bytes, then the compiled code: 0x305 (a list of
  block header and data lengths), 0x10D records of blocks that start
  `LSOB`, and an end block (0x305 `04 00 00 00`, 0x10D `02 00 00 00`).
  An empty module is 0x304 with all zeros and nothing after it.
- The source is UTF-16LE with LF line ends. The Script Editor splits it
  into sections, each after a line `'++LotusScript Development
  Environment:2:5:(Options):0:74` (kind 5 for (Options), (Forward),
  (Declarations); kind 2 for a sub, kind 1 for a function).
- The workbook's global script and each object's (a button's Click, the
  document's Opened, Poll1...) are separate modules; a dialog box's
  module comes with its layout (0x306 records).
- 1-2-3 runs only the compiled code. Changing the source in the file
  changes nothing when it runs, and a module with source but no compiled
  code makes 1-2-3 say "File is corrupt". So Lotus 456 runs the source,
  and saving keeps the records as they were.
- A macro calls a script's sub as `{SubName}` (only subs of the global
  script; a name is first a macro keyword, then a range name).
- The Script Editor attaches what is typed to its Object, which starts as
  the selected cells: such a module sits inside that range's object
  (`00 06 1a 01`, its 0x643 text `A:B1`), not with the workbook's globals.

## LotusScript behaviour [R98] [1-2-3]

`tools/wine/script-probe.sh` types a probe into 1-2-3's Script Editor and
runs it; the answers are kept in `crates/lotus-script/tests/data/
probes.txt`. Where the language reference is vague or wrong:

- Print writes numbers with a space for the sign (when not negative) and
  a space after (`hello 5  .333333333333333 `); Booleans as `True`/`False`
  (comparisons give Booleans: `TypeName(1 < 2)` is BOOLEAN), Null as
  `Null`. Tab stops (`,`) are at columns 14, 28, 42... counting from 1.
- Numbers as text: 15 significant digits for Double, 7 for Single, no
  leading zero (`.5`), fixed notation from 1E-15 to below 1E+15.
- Types: Double * Currency is Currency; `/` and `^` give Doubles; a
  String used as a number is a Double; `\`, `Mod`, CInt, CLng and Round
  round halves to even, Format rounds them away from zero.
- An Integer or Long result that overflows is error 6 when the operands
  are typed, and becomes Long (or Double) when one is a Variant.
- Constant expressions are evaluated when the script is compiled:
  `1/0`, `Mid("abc", 0, 1)` and `CInt("12")` (a String literal is not
  converted as a Variant is) are compile errors there. Lotus 456 is more
  lenient: scripts that compile in 1-2-3 run the same.
- `Error$(n)` gives the message with its placeholders (`Cannot find
  module: %s`). Erl counts lines from the top of the whole module.
- Input # reads `12` into a Variant as an Integer. Write # writes
  `#TRUE#`, `#NULL#`, strings in quotes (inner quotes not doubled).
- Format: a letter outside quotes in a number pattern is error 5; `ww`
  is the week of the year (weeks from Sunday, the one with 1 January
  first); `!` fills `@` from the left.
- `Name` is a statement keyword: a class member called Name must be
  written `Me.Name` inside the class's methods.
- 1-2-3's objects (checked with probes o1, o2): Range.Contents gives
  the entry as typed (labels with their prefix, `'hello`; 7% as `0.07`)
  and takes only Strings; Range.Value is a Variant array from 1 (rows,
  columns[, sheets]) even for one cell, and takes only arrays of two or
  three dimensions (else error 3000, "Type mismatch." with a second
  paragraph); CellValue of an empty cell is Long 0; Range.Name is the
  name of a named range with the same cells, else the address
  (`A:A1..A:B3`); Document.Name is `<<C:\PROBE\BLANK.123>>`;
  Application.Name is `Lotus123`; CreateRangeName takes a Range object.
- A date typed as 11/30/26 shows as 11/30/2026 in 1-2-3 9.8 under Wine
  (and 1/2/1999 as 01/02/1999): the Long International date follows
  Windows' short date setting (see "International dates and times").
- Range.Cell(row, column) must name a cell inside the range: otherwise
  error 3000, "Invalid cell address" (with a second paragraph).
- An entry that starts with a space is a label (" 1", as Str(1) gives,
  entered through Contents). Document.SaveAs writes the workbook.
- `tests/data/script-workbooks.txt` (lotus-macro): scripts that build a
  sheet, run in 1-2-3 9.8 which saved the result; Lotus 456 must leave
  the same cells.

### Dialog box layout (0x306 blob), first findings

These findings come from the 8 dialogs in the sample `scripts.123` and haven't been checked against 1-2-3 yet. The parsing prototype is `~/lotus123-reference/tools/dlg-layout.py` (not in the repo).

- **Blob header:** u32 8, u32 total length, u32 3, u32 name character count, then the dialog's name in UTF-16.
- **Order of items:** the dialog, then "(Name Globals)", then each control in turn: u32 index, u32 name character count, then the name in UTF-16.
- **Each item** (dialog or control) is laid out as follows:
  - A 16-byte class GUID, `xx xx 13 29 ed 2e 69 10 bf 5d 00 dd 01 11 86 b7`, whose first two bytes give the class:
    - `1534` LotusDialog
    - `a038` CommandButton
    - `be38` ListBox
    - `b938` Label
    - `c838` TextBox
    - `b438` Frame
    - `aa38` OptionButton
    - `a538` CheckBox
    - `af38` Image
    - `c338` ComboBox
  - u32 12, then u32 (-600 for controls; 0x81A for the dialog; 0x81C for a frame; 1 for TextBox/ComboBox).
  - u32 source byte length, then the source (UTF-16); then u32 compiled length, then the LSOB code. Both lengths are 0 when the item has no script.
  - u32 flag: 0, or 1 followed by one extra u32. A dialog with flag 2 has two extra fields before its rectangle.
  - u32 id, then Left, Top, Right, Bottom in twips. The dialog's rectangle is its screen position. A control inside a frame is placed relative to the frame.
  - u32 Visible(?), u32 Enabled(?), u32 (border?), u32 0, u32 BackColor (`c0c0c0`, or `ffffff` for edit and list controls), u32 0, u32 0.
  - u32 caption character count, then the caption (or a TextBox's text) in UTF-16.
  - Class-specific bytes, then the control's persisted OCX properties: sizes in HIMETRIC, then the caption again as a length-prefixed ANSI string.
- **Still to decode:** the Default and Cancel buttons, list and combo items, option and checkbox values, fonts, and tab order.

1-2-3 confirms the layout (probes/dlg/d1.lss, run on scripts.123 with `START='C:\probe\scripts.123'`):
- **Properties only while the dialog is showing:** a dialog's properties can be read only while it is shown (`Dlg.Show 0`); before that, every property is error 13051 "Property may not be used until dialog is displayed".
- **Width and Height** are Right−Left and Bottom−Top.
- **Controls collection:** it lists the controls in TabIndex order.
- **TabIndex** is the u32 two places after the caption.
- **Default and Cancel** are Integers (1/0). A command button's record ends with u16 Default and u16 Cancel at 8 and 6 bytes from its end.
- **Frames:** a frame's record ends with u32 n, and the next n controls are inside it. Their positions are relative to the frame, but their Parent is still the dialog.
- **Fonts:** every control's font is MS Sans Serif 8.25.
- **Starting values:** option and check box Values start at 0; the sample dialogs' Load scripts set them. Every check box and option button in scripts.123 is stored the same way (no value in its record), and 1-2-3 shows the Table of Contents dialog with all five check boxes clear (probes/dlg/d1.out: `C 0 0 0 0 0`), as Lotus 456 does.

### Running dialog boxes

These are the rules Lotus 456 follows. The probe-confirmed ones are marked; the rest follow the Lotus Dialogs help and the sample scripts.
- **Global variable:** a dialog's name is a global variable that holds it (help).
- **Loading the scripts:** each dialog's scripts are loaded apart from the workbook's. A control's script sees, in order, its own names, then its dialog's "(Dlg Globals)", then the workbook's globals. Each dialog globals module in `scripts.123` defines `InitialiseRangeEdit` and `RgEdit`, so these modules can't share one namespace.
- **BindEvents:** each script's `BindEvents` is called with `Dlg` or `Dlg.Control`, and `Bind` returns that object.
- **Show:** `Show [style]` (1 = modal, the default; 0 = modeless) marks the dialog shown and raises Load. A modal Show returns only when the dialog has closed. Close and Hide raise Unload.
- **Clicks:**
  - A click raises Click.
  - A check box toggles its Value (0/1).
  - An option button sets its Value to 1 and the other option buttons of its frame (or of the dialog) to 0.
  - A command button marked Default or Cancel that has no Click script of its own closes the dialog.
  - Esc presses the Cancel button.
  - Enter presses the Default button.
- **Lists:**
  - List and combo boxes start empty. AddItem, RemoveItem, Clear, SelectItem, ListIndex, ListCount and List(i) work on them.
  - Picking an item raises Pick.
  - Setting a text box's or combo box's Text raises Change.
- **Range.Contents (probe o3):** Contents takes a String, a Boolean (entered as the label 'True), or a Variant's number, entered as its text (`c.Contents = c.CellValue + 1`). A typed number, such as a literal `5` or `7.25`, is error 13. The interpreter tells the host when an assigned value came from a Variant (`Host::set_from_variant`).

### Buttons on sheets

- **Object:** a button is a `00 14 22 01` object that holds its script module (0x304 with event Click).
- **Sheet:** the button object sits inside its sheet's `00 02 1a 01` object. These sheet objects come in sheet order.
- **Placement:** right after the button object closes (0x105) come 0x392 and 0x10D. 0x392 is a drawn object: u16 at 14 is the name length, then the name, then 48 bytes (two 1.0 doubles and zeros), then the rectangle as four i32 twips (left, top, right, bottom) from the corner of A1. 0x10D holds the button's text, NUL-terminated.
- **The sample's buttons:** in `scripts.123` each button's text names a range. The shared Click calls `GotoSampleScript(Source)`, which does `Bind(Source.Text).Goto`.
- **Not buttons:** some `00 14 22 01` objects are followed by 0x38E ("OleBmp", a picture) rather than 0x392. Their script is empty.
- **Clicking:** Lotus 456 loads the button's module on its own, calls its BindEvents with the button's name (Bind of that name gives the button), then raises Click with the button as Source.
- **Pictures and other drawings:** the same shape with another properties record: 0x38E for a picture (its image follows in 0x10D records), 0x394 for a frame. A drawn object's records end with 0x395 (not after a frame).
- **Last u16 of 0x392:** the length of the button's text with its NUL.
- **Saving:** a drawn object is its object, its properties record, the 0x10D records and the 0x395. Lotus 456 keeps them and writes them again with the name, text and rectangle changed. A deleted object's records are left out.
- **Copies:** a copy (a new object) goes in its sheet's drawing container `00 02 22 01`, after the objects already there. It gets new object ids, and its 0x10B names the container. A sheet without a container gets one, as for charts, with 0x280 set to 1 and 0x281 naming the container.
- **Checked in 1-2-3:** `scripts.123` saved with a button renamed, retexted and moved, a picture deleted, a button copied on its sheet and a picture copied to another sheet. 1-2-3 opens the file and its DrawnObjects lists exactly those, with the copies' places and text.
- **The script directory (0x301):** after the global script come 0x301 records: `01`, `08`, then one 8-byte record per object with a script, `20 00 00 00` and the object's id (scripts.123: its 21 buttons). A deleted button must leave it: 1-2-3 crashes opening a file whose directory names an object that is gone, or one whose id is now another object's. A copied button joins it after the last entry, with its new id. 1-2-3 then runs the copy's script: a table of contents saved by Lotus 456 has 44 copies of the Goto button and one of ExecuteGoto, and renaming the copy of ExecuteGoto in 1-2-3 ran its NameChange script, which went to the range its new name gave.
- **Object ids:** a file edited in 1-2-3 can number its objects out of order: scripts.123's 21 buttons are 7 to 27, listed by the directory before they appear. Its ids are still 1 to 98 with none unused. When such a file loses objects, Lotus 456 gives the highest ids the unused numbers, so it stays that way. A file whose ids already have gaps keeps them; 1-2-3 opens those as they are.
- **Added sheets:** a new sheet is a copy of the blank workbook's sheet object. Its references to objects shared by all sheets (`0x103` in `00 0a 16 01`, then 0x10B) must be this file's: scripts.123 uses 29 and 28, where the blank uses 7 and 6.
- **Range object version (0x642):** each range object's 0x642 is a version, `03 00 00 00` in the blank workbook and most files, `04 00 00 00` in all 21 of scripts.123's. An added sheet's two range objects and a new chart's must have the file's own: scripts.123 with a sheet from the blank (version 3) crashed 1-2-3 9.8 when opened from the command line (null read in main123w.dll; it opened through a script's OpenDocument). A sheet added by 1-2-3 itself there (Create > Sheet, probe sheets/byhand) has 4, and with 4 Lotus 456's added sheets and charts open.
- **Script members, from probes:** drawn objects' Left, Top, Width and Height are twips from the corner of A1 (probe dr1). Range.RowHeight is 1-2-3's own unit: twips = round(height × 1.16) × 15 (probe rh2: 10 → 180, 14 → 240, 30 → 525, 100 → 1740). ColumnWidth is in characters. TextVerticalAlign 2 is `$AlignMiddle`. `Set sheet.Background = range.Background` is error 13 in 1-2-3 9.8 (probe rh1), so the sample's Table of Contents ends with that error.
- **Empty sheets:** the file has one `00 02 1a 01` object per sheet, empty ones too. Reading sizes the workbook by them, so an empty last sheet (and what is drawn on it) is kept.

### The file's events and the menu bar

The menu behaviour below was checked against 1-2-3 9.8 with probe `menu/m1`.

- **Document events:** the event script (Opened, PreClose, PostClose, Poll1...) is the module with events and no owning object. Lotus 456 loads it on its own, calls its BindEvents with the file's name (Bind of the file's name, or of "", gives the Document), and raises the event with the Document as Source. Opened runs only when asked, like an autoexec macro. Classic /File Retrieve over a file whose scripts have run raises PreClose only: in 1-2-3 9.8, with scripts.123's Opened run (so its PreClose returns $Block), `/FR blank` left scripts.123 open with its Script menu, no message and no PostClose (probes/close/fr.sh; a control run from c_budget_12m.123 retrieved blank.123, so a name without an extension gets .123). A script's MsgBox shows the buttons it asks for (OK, OK/Cancel, Yes/No/Cancel, Yes/No, Abort/Retry/Ignore, Retry/Cancel); ENTER presses the default button (MB_DEFBUTTON2/3 move it) and ESC presses Cancel, or OK in an OK box, and does nothing in Yes/No and Abort/Retry/Ignore boxes, as in Windows.
- **Menu bar:** `CurrentApplication.CurrentMenuBar` starts as File, Edit, View, Create, Range, Sheet, Window, Help. The texts keep their `&`, and each menu has its long prompt.
- **Positions:** `GetMenu(n)`, `GetItemText(n)` and `GetItemType(n)` count from 1. Past the end they give the last entry, and a negative n counts back from the end. 0 is error 3000 "Invalid position specified."
- **Adding:** `AddItem(pos, ...)` and `AddMenu(pos, m)` insert after `pos` entries: 0 means first, -1 means last.
- **References:** a menu in the bar is held by reference. The same menu can be added twice.
- **Reset:** `ResetMenuBar` puts the default bar back, and every reference to the bar sees it.
- **Unexplained:** ReplaceMenu with a menu that is already in the bar also removed that menu, and position 1 then held Edit. Lotus 456 just replaces the entry.
- **Enumerations:** `$Block`, `$Continue`, `$Menu`, `$Item` and `$Separator` print as their names. `TypeName(ThisDocument)` is DOCUMENT.
- **Not kept between events:** each event runs in a fresh interpreter, so a module variable set in Opened (scripts.123's IsMenuSet) is not there for a later event. 1-2-3 keeps it.

### Windows library calls in scripts

- **Registering:** `Declare Function F Lib "lib" Alias "Entry" (...)` registers F. A call goes to `Host::external(lib, entry, args)`, and records pass by reference, so the host can fill them in.
- **GetActiveWindow:** returns 1.
- **GetOpenFileName(A) and GetSaveFileName(A):** read the OPENFILENAME record: lpstrTitle, lpstrFilter (pairs separated by NUL), Flags (OFN_ALLOWMULTISELECT, &h200) and lpstrDefExt. They ask the screen, then return 1 (0 for Cancel) and fill in:
  - **lpstrFile:** the file's path. With several files, the old-style list: the folder, a space, then the names separated by spaces. Then a NUL, padded with spaces to the buffer's length. The sample's parser stops at the NUL or a space, so the NUL must be there.
  - **nFileOffset and nFileExtension:** 0-based.
- **Paths:** a local path shows to the script as `Z:\home\...`, as Wine shows the root, so scripts can split it at backslashes.
- **File access:**
  - The files chosen can be opened and saved. Paths are cut at the first NUL.
  - Other paths go by name to the workbook's folder, in the app as on the command line.
  - CurDir starts at the workbook's folder, and ChDir only changes what CurDir says.
- **Other libraries:** any other library call is error 48 "Error in loading DLL".

### International dates and times

1-2-3 9.8 takes these from Windows' regional settings. Probes under Wine with the settings changed in `HKCU\Control Panel\International` (analysis/scripts/probes/locale: dates.lss and entry.lss on `datefmt.123`, a file with each format below; outputs us, de, de-2digit, us-2digit, ymd, dmy12, entry-dmy12). Lotus 456 follows the same rules with the computer's locale (`lotus_calc::intl`; on Linux and macOS the C library's D_FMT, T_FMT, AM_STR and PM_STR).
- **Which formats:** D4 and D5 (Long and Short International date), the extended Date Long/Short International (111, 112), International Date 1-5 (130-134), Date & Time Long/Short International (126, 127), Time Long/Short International (135, 136) and International Time 1-5 (146-150), and @DATESTRING (the long date). The other date and time formats (31-Dec-96, 23:59:59...) are fixed.
- **Dates:** Windows' order (iDate: month/day/year, day/month/year, year/month/day) and separator (sDate). Day and month always have two digits, whatever the pattern (`yy-M-d` shows 99-01-14). Short dates drop the year: 01/14, 14.01, 01-14 (year/month/day gives month-day).
- **Year:** four digits when Windows' short date has `yyyy` (Application.CenturyLongFormat) or 1-2-3's own Display4DigitYear option is on (`HKCU\Software\Lotus\123\99.0\User Preferences`, off by default). With `dd.MM.yy` and the option off: 14.01.99.
- **Times:** the international times use Windows' clock (iTime: 06:00:00 PM or 18:00:00), separator (sTime) and AM/PM words (s1159, s2359: 06:00:00 nm); the hour always has two digits. D8 and D9 stay 24-hour but take the separator (18.00.00). The format list's sample for Date & Time Long International (`12/31/96 22:59:59`) is not what 1-2-3 shows under US settings (`... 10:59:59 PM`).
- **Typed entries:** a typed date and @DATEVALUE are read in Windows' order (day/month/year: `14/01/99` is 36174, `@DATEVALUE("1/14/1999")` ERR); `14-Jan-99` works everywhere; `3/4` is the formula 3/4. A time typed with Windows' AM/PM words (`6:00 nm`) gets Time Short International; @TIMEVALUE reads the words too.
- **2-digit years:** 1-2-3 reads a typed 2-digit year (typed dates, @DATEVALUE) in an 80/20 window around the computer's year: in 2026, `1/1/45` is 2045 and `1/1/46` is 1946 (probes/locale/years.out). With User Setup > 1-2-3 Preferences > "Interpret entry of 2-digit years as 20th century" (Application.UseSlidingYear = False, registry UseSlidingYear 0) `1/1/05` is 1905; formulas already calculated keep their values until recalculated. @DATE(5;1;1) is always 1905.
- **Preferences:** 1-2-3 keeps the Dates choices (UseSlidingYear, Display4DigitYear) in the registry under Lotus\123\99.0\User Preferences. Lotus 456 keeps them in `~/.config/lotus456/preferences` and sets them in File > User Setup > 1-2-3 Preferences.
- **Script properties:** Application.DateOrder (`$MDY`, `$DMY`, `$YMD`), DateSeparator, CenturyLongFormat, Display4DigitYear and UseSlidingYear (settable), TimeSeparator, TimeCycle (`$TwelveHour`, `$TwentyFourHour`), MorningString, EveningString.
- **Numbers:** every number format shows Windows' decimal (sDecimal) and thousands (sThousand) separators: `1.234.567,89`, `1,23E+006`, `123456789,10%`, `$1'234'567.89`, `SFr 1 234,50`; so do a number cell's contents and @STRING (`1234,50`). Probes num-us/de/ch/fr.out: numbers.lss on numfmt.123 under (decimal, thousands, list) = (. , ,), (, . ;), (. ' ;), (, space ,).
- **Typing:** a typed number takes the local decimal and thousands separators (`1.234,5` = 1234.5 with a decimal comma; `1.5` there is a label, `1,234.5` under `'` thousands too); `12,5%` and `1,5E3` work. @VALUE reads the same (`"1.234,5"` = 1234.5, `"1.5"` ERR).
- **Formulas:** they show Windows' list separator (sList) between arguments (`@SUM(1;2,5)` under German settings, `@SUM(1,2,5)` with a decimal comma and a `,` list) and the local decimal in numbers. Typed formulas take `;` between arguments always and `,` only when it is the list separator and not the decimal; a `.` decimal point with a decimal comma is "Invalid expression" (`+1.5*2`). Lotus 456 takes the decimal and thousands separators from the C library's LC_NUMERIC; Linux has no list separator, so it is `;` with a decimal comma and `,` otherwise, as Windows sets them for those countries.
- **Script properties:** Application.DecimalSeparator and ThousandsSeparator.
- **International Number 1-5, Other Currency 1-5** (probes/locale/intlfmt.lss, 1-2-3 applying each format by name; intlfmt.123): International Number shows General's digits whatever its decimals (0 by default), a negative as `(-1234.5)`; it takes the local decimal separator. Other Currency 1-5, the user's own currencies, are ARS, AUD, ATS, BEF and BRL until set up (`ARS 1,234,568`, `(ARS 1,235)`, 0 decimals by default); ISO Other Currency 1-5 have no symbol and show nothing, or `()` for a negative number. 1-2-3 keeps no Formats settings in the registry until the user changes them.

### Version Manager

Versions are records 0x0A00-0x0A11 inside an object `00 02 62 01` (layout in `crates/lotus-file/src/versions.rs`). Found from files 1-2-3 9.8 saved after a script made versions (analysis/scripts/probes/versions: v1-v3.lss, their outputs, vers1-3.123):
- **Making versions:** Range.NewVersion on a range without versions makes two, "Original" (with the cells' styles kept) and the named one, which becomes current. The current version follows the sheet: cells typed while it is current are its contents (Best holds 11 when 11 was typed after it was made).
- **Times:** 10-byte float date numbers in 0x0A10 records, made (u16 high byte 8) and changed (9); users by number from 0x0A0E.
- **Flags:** 0x0A04 byte 6 hidden, byte 7 protected; a hidden version has both set, and @VERSIONINFO "protected" gives 1 for it.
- **Cells:** absolute positions; formulas as their tokens (no value): @VERSIONDATA "value" of a formula is the cell's value on the sheet now, whichever version is named.
- **The functions** (probe answers in each file's own cells; `crates/lotus-calc/tests/versions.rs` recalculates them with LOTUS456_PROBES set):
  - names of versions and groups are case-sensitive, options are not, and an unknown option is ERR;
  - @VERSIONCURRENT takes the range's name or exactly its address;
  - "comment" without one is ERR;
  - "created" and "modified" are text in the international date and time forms (`11/30/2026 06:50:43 PM`), not the date number the help describes;
  - a cell outside the range is ERR;
  - @SCENARIOLAST(file) is the group last shown in that file in this session: ERR before one is, and again after the file is opened anew (it is not saved). The name may leave out `.123` and its case does not matter in 1-2-3; a name without a folder is looked for in the current folder (`vers4.123` alone gave ERR).
- **Groups** (v4, v5; vers4.123): AddVersion takes the range's name and the version's (`g.AddVersion "SALES", "Best"`; v1's `g.AddVersion [SALES.Best]` added nothing). 0x0A0F is the group (u16 0, u16 how many versions, u8 1, the name); each member is a 0x0A11 after the group's history: u8 3, u8 1, the group, u8 2, u8 1, the version, its creator, a second text, u8 1, u8 1, the range. VersionGroup.MakeCurrent (and Range > Version > Version Groups > Show) makes each member its range's current version: the sheet's cells go back into the version it replaces (99 typed under Worst came back when Worst was shown again) and the member's cells go on the sheet. Document.VersionGroup(name) is case-sensitive (error 3017 "Version group 'plan' does not exist."). Document.LastVersionGroup gave a type mismatch when printed.
- **Current version:** 0x0A03 ends with the current version's name and then its place among the range's versions (u16, from 1, in file order: Best 1, Original 2, Worst 3). 1-2-3 goes by the place: a file with only the name changed opened with the old version current (v6); 1-2-3 itself changes both (v7, vers6.123).
- **Making, changing, deleting** (v8, vers8.123): NewVersion with a name the range already has makes nothing; without a name it is `Version 1` (the first number not taken), and a group `VersionGroup 1`. DeleteVersion of the current version does nothing (no error); of a missing one, `[SALES.Version 3]` itself is error 159. A group holds one version of each range: AddVersion of another version of the same range replaces it; of a missing version, error 3041 "Version 'Nope' does not exist." (with three lines of advice). Two groups may have the same name. RemoveVersion takes the range's name; a deleted version leaves the groups that held it. A version's Share is $Unprotected, $Protected or $Hidden; StylesRetained is True for Original, False for the others unless set. Changing a description, StylesRetained or Share, or the contents of the current version when another is shown, makes a "changed" history record.
- **Every cell is stored:** a version holds every cell of its range, column by column; a blank one is 0x0A0C (position, then the style bytes when styles are kept).
- **Users:** 0x0A0E is one user per record: u32 their number, u8 1, the name, a second text. 1-2-3's own user has `indows 95` there; a user Lotus 456 adds has it empty, and 1-2-3 keeps both (vers10.123, from a Lotus 456 file).
- **History records:** the u16 before the time is 0x0888 / 0x099C for the file (made, changed), 0x0889 / 0x099E for a version and 0x088A / 0x099F for a group. A version or group never changed has its "made" record twice. The "made" record ends with the name again, the "changed" one with an empty text. The file's own records (`<<C:\PROBE\BLANK.123>>`, then the saved name) are kept as read.
- **Order:** 0x0A00 (u32 3, u8 1), 0x0A01 (u32 3, u8 3), the users, the file's history, then each range (0x0A03, then each version: 0x0A04, its comment 0x0A02, its two history records, its cells), then each group (0x0A0F, comment, history, members). 1-2-3's order of a range's versions is not the order they were made (vers3: Original, V2, V1); Lotus 456 puts a new range's first version, then Original, then the rest as made.
- **Where:** a file without versions has an empty 0x106 / 0x107 pair just before the end of object `00 04 32 01`; the object `00 02 62 01` goes between them (blank.123 against vers4.123).
- **In Lotus 456:** Range > Version Manager and the scripts' Version and VersionGroup members make, show, comment on and delete versions and groups; Range > Show Version Group shows a group. Saving writes all the version records again when anything about them changed (else they are kept as read); `lotus-file`'s versions tests read 1-2-3's files vers1-4, 6, 8 and 10 and write the same bytes. 1-2-3 opens a file whose versions Lotus 456 made, with the right versions current, their contents, comments and creators, and can show, add to and delete them (v9 on vers9.123).

### Solver, Darwin, external databases, DDE (calc-probe)

1-2-3 9.8 has no help for @SOLVER, @DARWIN or @DQUERY. Without a running Solver or the Darwin add-in, @SOLVER and @DARWIN give NA for any arguments. Outside a Data Query on an external database, @DQUERY gives back its first argument (`@DQUERY("SUM";1)` = "SUM", `@DQUERY(5;1)` = 5). @DATALINK gives ERR when no program answers the link.
