# Checking files in 1-2-3 itself

These scripts open files in Lotus 1-2-3 9.8 running under Wine, on a
hidden display, to confirm that 1-2-3 accepts what Lotus 456 writes. The
1-2-3 program files are not in this repository; see
`docs/format-notes.md`, "Checking against 1-2-3", for how the Wine prefix
is made from the 1-2-3 9.8 disc.

- `start-nested.sh` / `nested.lua`: a nested Hyprland (X server `:1`)
  started on a hidden special workspace:
  `hyprctl dispatch 'hl.dsp.exec_cmd("[workspace special:lotusprobe silent] /path/to/start-nested.sh")'`
- `run123.sh WINPATH [SECONDS]`: open a file (Windows path, e.g.
  `C:\probe\x.123`) in 1-2-3 and wait.
- `opens.sh WINPATH`: open a file, take a screenshot (`last.png`) and
  report whether a workbook is showing (a grey window means 1-2-3
  refused the file).
- `calc-probe.sh FORMULAS.txt`: have 1-2-3 calculate one formula per
  line (a macro types them into column A) and save; prints 1-2-3's value
  next to Lotus 456's for each, marking any that differ. Lines starting
  with `=` set up the sheet first (`=C1 Item`, `=D2 12`, `=name SALES
  C1..D6`); `CALCPROBE_UNCHECKED=1` lets through formulas Lotus 456
  cannot parse yet. The first run after starting the display sometimes
  misses Ctrl+A (column A stays empty); run it again.
- `script-probe.sh PROBE.lss`: run LotusScript in 1-2-3. The probe (the
  body of a sub, with declarations in `PROBE.decl` if it needs any) is
  pasted into the Script Editor of a blank workbook and run with F5; it
  writes its results with `Print #1, ...`, which the script prints. A
  compile error shows in `last.png`. `collect-probes.py DIR OUT` gathers
  probes and their answers into a test file
  (`crates/lotus-script/tests/data/probes.txt`).
- `xshot.py OUT.png`: a screenshot of the nested display with menus and
  dialogs (each window is grabbed and pasted at its place).
- `wk.py`: record-level helpers for building test files.

The scripts expect the prefix at `~/lotus123-reference/wine`; set
`WINEPREFIX` in `run123.sh` for another place.
