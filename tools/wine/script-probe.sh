#!/bin/sh
# script-probe.sh PROBE.lss - run LotusScript in real 1-2-3 9.8 and print
# what it wrote.
#
# PROBE.lss is the body of a sub; it writes its results to file #1 with
# `Print #1, ...` (or `Write #1, ...`). An error in a statement writes
# `ERR <number> <message>` there and the probe goes on with the next one.
# Declarations the probe needs (Type, Class, other subs) go in PROBE.decl
# next to it, if there is one.
#
# 1-2-3 runs only the compiled form of a script saved in a file (it keeps
# the source just for the Script Editor), so the probe is typed into the
# Script Editor of a blank workbook instead: 1-2-3 opens on the nested
# display (start-nested.sh), Edit > Scripts & Macros > Show Script Editor
# opens, the sub is pasted in through the clipboard, and F5 runs it.
# Compile errors are shown as a screenshot (tools/wine/last.png).
set -e
D=$(cd "$(dirname "$0")" && pwd)
P=$HOME/lotus123-reference/wine/drive_c/probe
OUT=$P/out.txt
rm -f "$OUT"
TMP=$(mktemp)
DECL=${1%.lss}.decl
{
  printf 'Sub Probe\nOpen "C:\\probe\\out.txt" For Output As #1\nOn Error GoTo ProbeError\n'
  tr -d '\r' < "$1"
  printf '\nClose #1\nExit Sub\nProbeError:\nPrint #1, "ERR"; Err; Error$\nResume Next\nEnd Sub\n'
} > "$TMP"
N=$(hyprctl instances | awk '/^instance/ {i=$2} /wl socket: wayland-2/ {print i}' | tr -d ':')
d() { hyprctl -i "$N" dispatch "$1" >/dev/null; }
# Hyprland's send_shortcut drops modifiers for XWayland; hold the key.
chord() {
  d "hl.dsp.send_key_state({ mods = \"\", key = \"$1_L\", state = \"down\" })"
  d "hl.dsp.send_key_state({ mods = \"$2\", key = \"$3\", state = \"down\" })"
  d "hl.dsp.send_key_state({ mods = \"$2\", key = \"$3\", state = \"up\" })"
  d "hl.dsp.send_key_state({ mods = \"\", key = \"$1_L\", state = \"up\" })"
}
key() { d "hl.dsp.send_shortcut({ mods = \"\", key = \"$1\" })"; }
WINEPREFIX=$HOME/lotus123-reference/wine wineserver -k 2>/dev/null || true
sleep 1
("$D/run123.sh" "${START:-C:\\probe\\blank.123}" 300 >/dev/null 2>&1 &)
sleep 25
key Right
sleep 1
chord Alt ALT e
sleep 1
key m
sleep 1
key s
sleep 4
# Declarations first (the editor stays in (Declarations)), then the sub,
# which the editor moves to a script of its own and shows, for F5.
if [ -f "$DECL" ]; then
  tr -d '\r' < "$DECL" | timeout 5 env WAYLAND_DISPLAY=wayland-2 wl-copy
  chord Control CTRL v
  sleep 2
  key Return
fi
timeout 5 env WAYLAND_DISPLAY=wayland-2 wl-copy < "$TMP"
rm -f "$TMP"
chord Control CTRL v
sleep 2
key F5
for _ in 1 2 3 4 5 6 7 8 9 10; do
  sleep 1
  [ -f "$OUT" ] && break
done
sleep 2
python3 "$D/xshot.py" "$D/last.png" 2>/dev/null || true
WINEPREFIX=$HOME/lotus123-reference/wine wineserver -k 2>/dev/null || true
if [ ! -f "$OUT" ]; then
  echo "the probe wrote nothing; see $D/last.png" >&2
  exit 1
fi
tr -d '\r' < "$OUT"
