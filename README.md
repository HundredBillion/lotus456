# Lotus 456

An open-source, 64-bit successor to Lotus 1-2-3 for Linux, Windows and macOS,
written in Rust. The goal is for Lotus 456 to open 1-2-3 worksheets and run what is
in them: formulas, keystroke macros, LotusScript and whole 1-2-3 applications.
Existing tools such as LibreOffice can import the data, but they do not
run macros or scripts.

Lotus 456 is kept alive in honour of the Lotus and IBM developers who built 1-2-3.

> **Status: early.** The file reader, the calculation engine, most of
> the keystroke-macro engine and the LotusScript language work; the
> desktop app is partly built, and 1-2-3's objects for scripts are not.

## What works today

`lotus-file` reads 1-2-3 worksheet files:

| Format | Versions | Read |
|---|---|---|
| `.wks`, `.wk1` | Release 1A, 2.x | values, labels, formulas, named ranges, column widths, cell formats |
| `.wk3` | Release 3.x | values, labels, formulas, sheet names, named ranges, column widths, number formats |
| `.wk4` | Release 4, 5 | values, labels, formulas, sheet names, named ranges, column widths, number formats |
| `.123`, `.12m` | 1-2-3 97, Millennium Edition, 9.x, SmartMasters | values, labels, formulas and their text results, sheet names, named ranges, column widths, number formats (including currencies and the 9.x date and time styles), cell styles (typeface, size, bold/italic/underline, alignment) |

Formulas are decoded into an expression tree and printed in 1-2-3 syntax
(`@SUM(B4..C4)*2`). All 351 @functions of Release 9.8 are known by name and
argument rules, taken from 1-2-3's own tables. Text is decoded from
1-2-3's character sets (LMBCS, and LICS for `.wk1`).

`lotus-calc` recalculates workbooks. It calculates all 351 @functions,
including the Version Manager ones on a file's versions and version
groups (Range > Version Manager makes, shows, comments on and deletes
versions and groups, as scripts' NewVersion, MakeCurrent, DeleteVersion,
NewVersionGroup and AddVersion do; @SCENARIOLAST names the group last
shown);
@SOLVER, @DARWIN, @DQUERY and @DATALINK give what 1-2-3 gives without a
running Solver, the Darwin add-in, an external database or a DDE link.
International dates and times (Long and Short International, @DATESTRING,
typed dates) and the decimal and thousands separators (in every number
format, typed numbers and formulas, @STRING and @VALUE) follow the
computer's regional settings, as 1-2-3 follows Windows'. The app's
File > User Setup > 1-2-3 Preferences keeps 1-2-3's date options between
runs: always showing 4-digit years, and reading typed 2-digit years in
1-2-3's 80/20 window around this year or as 1900-1999. In the 42 distinct worksheet files that ship with 1-2-3 9.8,
every one of the 1,770 formulas with a saved result recalculates to
exactly the value 1-2-3 saved, and the examples in 1-2-3's own @function
help (about 300 of them) are reproduced as tests. About 680 more results
come from 1-2-3 9.8 itself, run under Wine (`crates/lotus-calc/tests/
data/wine-results.tsv`): @CONVERT, the Thai and Japanese spelled-out
numbers and dates, @RADIX, the distributions, bonds and day counts, and
the database @functions, including joins over several tables. Where
the help and the program disagree, Lotus 456 does what the program does
(see `docs/format-notes.md`, "Where 1-2-3 9.8 differs from its help").

`lotus-macro` runs keystroke macros: typing into cells (`Sales~{DOWN}`),
the pointer-movement keys, `{GOTO}`, `{EDIT}`, and the flow-control and data
commands (`{BRANCH}`, subroutine calls with `{DEFINE}`, `{IF}`, `{FOR}`,
`{RETURN}`, `{ONERROR}`, `{DISPATCH}`, `{LET}`, `{PUT}`, `{BLANK}`,
`{CONTENTS}`, `{APPENDBELOW}`, `{GET-LABEL}`, `{GET-NUMBER}`, `{GET}`, `{?}`,
`{MENUBRANCH}` and more), following the examples in 1-2-3's macro help.
Prompts and menus go through a `Host` that the user interface provides;
`l456 run` answers them on the terminal.

1-2-3 Classic slash-menu keystrokes run too, with 1-2-3 9.8's own menus
and prompts (`/REA1..B5~`, `/C~{DOWN 2}~`, `/RFC2~~`, `/DSDA1..B9~PA1~A~G`):
Worksheet (Global, Insert, Delete, Column, Erase, Page), Range (Format,
Label, Erase, Name, Prot, Unprot, Value, Trans), Copy, Move, Data Fill,
Data Sort and Quit, plus the Release 1A `/X` commands (`/XI`, `/XG`,
`/XC`, `/XR`, `/XQ`, `/XM`, `/XN`, `/XL`). So do Release 9's long-form
versions: `{SELECT}`, `{EDIT-QUICK-COPY}`, `{EDIT-QUICK-MOVE}`,
`{EDIT-CLEAR}`, `{INSERT-ROWS}` and the other insert and delete commands,
`{RANGE-NAME-CREATE}`, `{RANGE-VALUE}`, `{RANGE-TRANSPOSE}`, `{FILL}`,
`{SORT}`, `{COLUMN-WIDTH}`, `{SHEET-NAME}` and `{STYLE-NUMBER-FORMAT}`.
Copy, move, insert and delete adjust formulas and range names the way
1-2-3 does. File Save, Retrieve and Xtract, `{FILE-SAVE}`,
`{FILE-RETRIEVE}` and `{FILE-EXTRACT}` work, including the Cancel /
Replace / Backup question. Not run yet: the Print and Graph menus, the
rest of the File menu, and the commands that drive windows, charts, DDE
and databases; a macro that uses one stops with a message naming it.

`lotus_file::write` saves workbooks as `.123` (1-2-3 9's own format),
`.wk4` (Release 4/5), `.wk3` (Release 3) or `.wk1` (Release 2): values,
labels, formulas with their current values, number formats, column
widths, range names and sheet names. A `.123` file read and saved again
is saved from the file itself: it keeps its fonts, bold and italic,
colours, fills, alignment, row heights and sheet settings, its charts
and drawn objects, and also what Lotus 456 does not change, such as
document properties, where 1-2-3 put them. Print settings are read
into File > Print's page setup and saved with the file (only the ones
changed, so the rest stay as 1-2-3 saved them). Version Manager
versions and groups are written as 1-2-3 writes them, in any `.123`
file, new ones too. Real 1-2-3 9.8, run under Wine, opens the `.123` files
Lotus 456 writes and shows them as it shows the originals. Formulas are encoded the way 1-2-3 9.8 does it: 5,168 of the 5,231
sample formulas re-encode to exactly the bytes 1-2-3 wrote, and the rest
differ only where 1-2-3 is not consistent with itself. Every sample saves
and reads back unchanged, and LibreOffice shows the `.wk3` copies exactly
as it shows the originals. Not written yet: new drawn objects, notes,
and anything but cells, formats, widths and
names in `.wk3`/`.wk4` files (1-2-3 also refuses `.wk4` files without
their style section, so `.123` is the format to use).

`lotus_file::parse` reads formulas typed in 1-2-3 syntax, with 1-2-3's
own operator precedence; every sample formula prints and parses back
unchanged.

`lotus_calc::display` shows a value the way 1-2-3 does in its number
format (`$165,000.00`, `7.75%`, `31-Dec-96`, `1.23E+003`), checked against
the examples in 1-2-3's help and the templates that ship with it.

Not read yet: cell notes, and the `.wk3`/`.wk4` style section after
the data and their charts (charts and LotusScript are read from `.123`
files). `l456 info` lists the records a file contains that are not read yet, and
`l456 recalc` lists any formula whose result differs from the saved one.

`lotus-script` runs LotusScript, the BASIC that 1-2-3 9.8 keeps in its
`.123` files: the whole language of the LotusScript 4 reference
(classes and inheritance, user-defined types, arrays, lists, ForAll,
error handling with Resume, GoSub, file input and output, Format and
the built-in functions). Where the reference is vague, it follows
LotusScript itself, run in 1-2-3 9.8 under Wine: about 260 printed
results from 1-2-3 are reproduced exactly (`tests/data/probes.txt`).
Every script on the 1-2-3 9.8 disc (1-2-3, Approach, Freelance, Word Pro)
parses. Scripts are read out of `.123` files: the workbook's global
script, its event script (Opened, PreClose...), each button's and each
dialog box's (`l456 scripts FILE`). 1-2-3's core objects are there for
scripts (`lotus_macro::script`): CurrentApplication, CurrentDocument,
Selection, `[A1..B4]` and `[NAME]`, and the Application, Document,
Sheets, Sheet, Ranges and Range classes with their main members
(Contents, Value, CellValue, CellDisplay, Name, Cell, Select, Clear,
CreateRangeName...), checked against 1-2-3 the same way;
`l456 script FILE SUB` runs a sub of the global script, the app's
Macro > Run Script menu runs one on its own thread (MessageBox and
InputBox as dialogs, Ctrl+Break stops it), and macros call them as
`{SubName arg;arg}`, as in 1-2-3. Scripts that build a sheet leave the
same cells as in 1-2-3 9.8. Dialog boxes made with the dialog editor
run too (`lotus_macro::dialogs`): their layout is read from the file,
`Dlg.Show` brings them up (in the app as a window laid out as in 1-2-3,
on the command line as a numbered list), and their Load, Click and
Change scripts run, each control's script kept apart with its dialog's
globals, as 1-2-3 does; the sample `scripts.123`'s Modify Range dialog
changes cells as in 1-2-3. Buttons drawn on sheets are drawn in the app
where 1-2-3 put them, and clicking one runs its script (`l456 script FILE
!BUTTON` on the command line). A file's scripts stay loaded while it is
open in the app, as in 1-2-3, so their module variables keep their values
from one run to the next. Closing the file (the window, File New or
Open) raises its PreClose event first and, when that blocks the close,
PostClose, as in 1-2-3: `scripts.123`'s takes its Script menu off the
menu bar, asks about saving (Yes, No or Cancel) and closes the file
itself. Classic File Retrieve raises PreClose only, and when it blocks
the file stays open and nothing is retrieved, as in 1-2-3. Like Opened,
these run only once the user has started one of the file's scripts.
A file's Opened script runs from Macro >
Run Opened Script (`l456 script FILE :Opened`), not by itself, as with an
autoexec macro; the menus a script adds to 1-2-3's menu bar (MenuBar,
Menu, NewMenu, AddItem... checked against 1-2-3) show in the window's
menu bar and run their subs. Scripts' calls to Windows' Open and Save
dialogs (`Declare ... Lib "COMDLG32.DLL"`) bring up the system's file
dialog; a script reads and writes the files chosen there and, by name,
files in the workbook's folder, nothing else. Scripts see the objects
drawn on sheets (Document.DrawnObjects, `[name]`, Bind): they can move,
rename, copy, paste and delete buttons and pictures, and renaming one
raises its NameChange script; saving writes them so that 1-2-3 opens the
file and runs the copied buttons' scripts. All eight of the sample
`scripts.123`'s tools run (File Convert converts, the Auditor reports,
Delimited Text writes its file, Table of Contents builds its table of
Goto buttons, which work in Lotus 456 and in 1-2-3). Pictures show as
outlines for now. Not there yet: the other 60 or so classes, charts as
script objects and sheet display settings (gridlines, frame). A script's poll timers (Document.StartPoll, as Auto Save
uses) raise the file's Poll events in the app while it is idle.

## The desktop app

`lotus456` is the start of the desktop spreadsheet (Linux, Windows and
macOS, built with egui):

```
cargo run --release -p lotus456 -- budget.123
```

It opens `.123`, `.12m`, `.wk4`, `.wk3` and `.wk1` files and shows them
with their sheets, column widths, row heights, number formats, fonts
(Arial and Times New Roman, or the Liberation fonts in their place),
sizes, bold and italic, text colours, fills (solid, patterned and
graded), borders, label alignment and alignment across columns; values
are calculated live.
You can type entries (labels, numbers, formulas, with 1-2-3's own rules),
edit with F2, move with the arrow keys, Page Up/Down, Tab, Home and End,
select with Shift or the mouse, clear with Del, use Go To (F5), Undo and
Redo, change number formats and label alignment, insert and delete rows,
columns and sheets, cut, copy and paste (Ctrl+X/C/V; references adjust
as in 1-2-3, and text from other programs is entered cell by cell), set
bold, italic, underline, font size, text and fill colours from 1-2-3's
palette, alignment and borders (Style menu, Ctrl+B/I/U), and save as
`.123`, `.wk4`, `.wk3` or `.wk1`. Styles and borders are kept in `.123`
files and open in 1-2-3 9.8 as set.

The 1-2-3 Classic menu opens with `/` (or `<`), as in 1-2-3: the
control panel shows 1-2-3 9.8's own menus and prompts, items are chosen
by first letter or with the arrow keys and ENTER, and range prompts
point and anchor (`.`) on the grid. Commands that change the sheet are
one Undo step.

Macros run from the Macro menu, or with Alt+letter for `\A`-`\Z` as in
1-2-3; a run is one Undo step. Macros run on their own thread: the
sheet shows their changes, and questions ({GET-LABEL}, {GET-NUMBER},
{GET}, {?}, {MENUBRANCH}, {ALERT}) come up as dialogs. Ctrl+Break, or
the Stop button in the status bar, stops a running macro. A file's `\0`
autoexec macro is not run on opening; the app says it is there.

File > Print (Ctrl+P) shows the pages beside the page setup: range (the
selection, or the sheet's used area), paper, orientation, margins,
actual size or fit to the page, headers and footers with 1-2-3's codes
(`|`, `#`, `@`), print titles, grid lines and the row-and-column frame.
Save as PDF writes the pages with the cells' fonts embedded; Print sends
them to the default printer (`lp` on Linux and macOS; on Windows the PDF
opens in its viewer to print). The Classic `/Print` menu shares these
settings, in macros too: `/PPR A1..H40~G Q` prints, `/PF` writes the
range as text the way 1-2-3 did, and `/PE` writes a PDF file.

Charts in `.123` files are shown where 1-2-3 put them, drawn from the
sheet's current values: bar, line, area, mixed, pie, XY and HLCO, with
titles, legends and axis titles, and printed with their cells. Saving
the file keeps them, and they move with their cells when rows, columns
or sheets are inserted or deleted. Chart > New Chart of Selection makes
a bar, line, area, mixed, pie, XY or HLCO chart of the selected cells,
as 1-2-3's Create > Chart does; click a chart to select it, double-click
it (or Chart > Chart Properties) to change its type, range and titles,
and press Delete to delete it. 1-2-3 9.8 opens the charts Lotus 456
makes. Saving as `.wk4`, `.wk3` or `.wk1`
(which have no room for them), or a rare file whose layout Lotus 456
does not understand (a Data Query sample), asks first.

Not there yet: designer frames, typefaces other than the file's own,
manual page breaks, chart options beyond type, range and
titles (colours, axes, labels), and the rest
of 1-2-3's menus.

## Try it

```sh
cargo build --release
target/release/l456 info  budget.123          # format, sheets, counts
target/release/l456 cells budget.123          # every cell, formulas in 1-2-3 syntax
target/release/l456 csv   budget.123 Sales    # one sheet as CSV
target/release/l456 view  budget.123 Sales    # one sheet laid out with widths and formats
target/release/l456 recalc budget.123         # recalculate; compare with saved values
target/release/l456 run   budget.123 '\0'      # run a macro (here the autoexecute one)
target/release/l456 scripts budget.123          # list the LotusScript in the file
target/release/l456 script budget.123 MySub     # run a sub of its global script
target/release/l456 script budget.123 '!Button 1' # click a button on a sheet
target/release/l456 script budget.123 :Opened     # run the file's Opened script
target/release/l456 convert budget.123 copy.123    # save as .123, .wk4, .wk3 or .wk1
target/release/l456 pdf budget.123 budget.pdf A1..H40   # print a range to PDF
```

## Layout

| Path | What |
|---|---|
| `crates/lotus-file` | File reader: records, numbers, formulas, text, workbook model |
| `crates/lotus-calc` | Calculation engine |
| `crates/lotus-macro` | Keystroke macro interpreter |
| `crates/lotus-print` | Page layout and PDF output |
| `crates/lotus-script` | LotusScript interpreter |
| `crates/lotus456` | The desktop app |
| `crates/l456` | Command-line tool |
| `tools/gen_functions.py` | Regenerates the @function table from 1-2-3's `cellen.dll` and `main123w.dll` |
| `tools/gen_charsets.py` | Regenerates the LMBCS and LICS tables from the 1-2-3 disc |
| `tools/gen_formats.py` | Regenerates the extended number-format list from 1-2-3's `udfen.dll` |
| `docs/format-notes.md` | What is known about the file format, and where it came from |

## Roadmap

1. **Files**: reading and writing `.123` (with styles), `.wk4`, `.wk3`
   and `.wk1` is done; 1-2-3 9.8 opens the `.123` files. A `.123` file is
   saved from itself, so its charts and everything else not read yet are
   kept. Charts are read, made, changed and deleted (type, ranges,
   titles, position). Drawn objects are kept, renamed, moved and
   deleted. Print settings are read and saved. Still to do: the other
   chart options, new drawn objects, notes.
2. **Calculation engine**: all 351 @functions. Cells are calculated
   after the cells they depend on, however long the chain. Database
   @functions join several tables. Still to do: checking more results
   against the real program running under Wine.
3. **Macro engine**: keystrokes, flow control, data and prompt commands,
   the Classic Worksheet, Range, Copy, Move and Data Fill/Sort menus, and
   their Release 9 equivalents, and File Save/Retrieve/Xtract are done.
   /Print (Printer, File as text, Encoded as PDF, with its Options) is
   done too. Still to do: Graph, the rest of File, Data
   Query/Table/Parse, the clipboard commands, and the remaining Release 9
   commands.
4. **LotusScript**: the language runs (`crates/lotus-script`), scripts
   are read from `.123` files and run from the app and from macros, with
   1-2-3's core classes, dialog boxes, buttons on sheets, the Opened
   event and script menus. Next: more of 1-2-3's classes.
5. **Desktop app** (`crates/lotus456`): started — the grid, editing,
   sheets, formats, colours, fills, borders, styling, clipboard, undo and
   saving work, the Classic `/` menu and macros run in the window, and
   File > Print previews the pages and saves them as PDF or prints them,
   and charts are shown, printed, kept when saving, and made, changed and
   deleted. Next: the other chart options, and the rest of the menus.
6. **Printing** (`crates/lotus-print`): page setup (paper, orientation,
   margins, fit to page, headers and footers, print titles, grid lines,
   row and column frame), pages broken down then across as 1-2-3 does,
   and PDF with the cells' fonts, colours, fills and borders. A `.123`
   file's print settings are its page setup, and are saved with it.
   Still to do: manual page breaks.

## Testing with real 1-2-3 files

1-2-3's own sample files are not included in this repository. To run the
sample tests, point `LOTUS456_SAMPLES` at a folder of `.wk1`/`.wk3`/`.wk4`/`.123`/`.12m`
files:

```sh
LOTUS456_SAMPLES=~/lotus-samples cargo test
```

## License

Licensed under either of [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT),
at your option. Original code and documentation written by the Lotus 456
contributors are also available under [Zero-Clause BSD](LICENSE-0BSD).
The 0BSD grant covers the contributors’ own work. Third-party dependencies
retain their licenses, and the grant excludes the material extracted from
1-2-3 described in the [legal notes](docs/legal.md).

"Lotus" and "1-2-3" are trademarks of their owners. See
[docs/legal.md](docs/legal.md).

## Desktop updates

Tagged desktop releases check for newer stable GitHub releases at startup and
every six hours. Click **Update Available** to download the desktop executable
for this platform. Lotus 456 checks its length and SHA-256 digest against
GitHub's release metadata before installing it alongside the current version.
For this private GitHub repository, select **Connect private updates** and enter
a fine-grained token with read-only Contents access to the repository. The app
saves it in a private file named
`lotus456/github-token` under their user configuration directory (Linux:
`~/.config` by default, Windows: `%APPDATA%`, macOS:
`~/Library/Application Support`). Protect the file so only your account can
read it. The updater does not use a shared credential embedded in the app.

Choose **Save and restart** to reopen the workbook in the new version, or
**Restart later** to finish this session. The normal shortcut picks up the
update at the next launch. Source builds and the separate `l456` command-line
tool are outside this update channel. Older releases without the updater need
one manual upgrade to enter the channel.
