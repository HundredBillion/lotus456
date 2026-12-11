#!/bin/sh
# chart-probe.sh OUT.123 MACRO-LINE... - make a chart in real 1-2-3 9.8.
# Writes C:\probe\chartsrc.123 (a 4x4 table in A1..E5 and the macro lines
# as \A, via the chartprobe example), opens it in 1-2-3 on the nested
# display, presses Ctrl+A to run the macro, then Ctrl+S, and copies the
# saved file to C:\probe\OUT.123. Needs the nested Hyprland running.
set -e
D=$(cd "$(dirname "$0")" && pwd)
P=$HOME/lotus123-reference/wine/drive_c/probe
OUT=$1; shift
"$D/../../target/debug/examples/chartprobe" "$P/chartsrc.123" "$@"
N=$(hyprctl instances | awk '/^instance/ {i=$2} /wl socket: wayland-2/ {print i}' | tr -d ':')
d() { hyprctl -i "$N" dispatch "$1" >/dev/null; }
# Hyprland's send_shortcut drops modifiers for XWayland; hold the key.
ctrl() {
  d 'hl.dsp.send_key_state({ mods = "", key = "Control_L", state = "down" })'
  d "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"$1\", state = \"down\" })"
  d "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"$1\", state = \"up\" })"
  d 'hl.dsp.send_key_state({ mods = "", key = "Control_L", state = "up" })'
}
("$D/run123.sh" 'C:\probe\chartsrc.123' 120 >/dev/null 2>&1 &)
sleep 28
ctrl a
sleep 10
d 'hl.dsp.send_shortcut({ mods = "", key = "Escape" })'
sleep 1
ctrl s
sleep 6
DISPLAY=:1 magick x:root "$D/last.png"
cp "$P/chartsrc.123" "$P/$OUT"
WINEPREFIX=$HOME/lotus123-reference/wine wineserver -k 2>/dev/null || true
sleep 2
echo "saved $P/$OUT ($(stat -c %s "$P/$OUT") bytes)"
