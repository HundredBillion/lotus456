#!/bin/sh
# calc-probe.sh FORMULAS.txt - have real 1-2-3 9.8 calculate formulas.
# Writes C:\probe\calcsrc.123 (a macro that types each line into column A, via the
# calcprobe example), opens it in 1-2-3 on the nested display, presses
# Ctrl+A (the macro types the formulas) and Ctrl+S, then prints 1-2-3's saved value next to
# Lotus 456's for every line. Needs the nested Hyprland running.
set -e
D=$(cd "$(dirname "$0")" && pwd)
P=$HOME/lotus123-reference/wine/drive_c/probe
EX="$D/../../target/debug/examples/calcprobe"
"$EX" "$P/calcsrc.123" "$1"
N=$(hyprctl instances | awk '/^instance/ {i=$2} /wl socket: wayland-2/ {print i}' | tr -d ':')
d() { hyprctl -i "$N" dispatch "$1" >/dev/null; }
ctrl() {
  d 'hl.dsp.send_key_state({ mods = "", key = "Control_L", state = "down" })'
  d "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"$1\", state = \"down\" })"
  d "hl.dsp.send_key_state({ mods = \"CTRL\", key = \"$1\", state = \"up\" })"
  d 'hl.dsp.send_key_state({ mods = "", key = "Control_L", state = "up" })'
}
("$D/run123.sh" 'C:\probe\calcsrc.123' 90 >/dev/null 2>&1 &)
sleep 28
ctrl a
sleep 6
ctrl s
sleep 6
DISPLAY=:1 magick x:root "$D/last.png"
WINEPREFIX=$HOME/lotus123-reference/wine wineserver -k 2>/dev/null || true
sleep 2
"$EX" --read "$P/calcsrc.123" "$1"
