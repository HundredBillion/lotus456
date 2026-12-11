#!/bin/sh
# run123.sh FILE [SECONDS] - open FILE (a Windows path) in 1-2-3 under Wine on
# the hidden nested display (X :1), wait for it to exit, screenshot if not.
export WINEPREFIX=$HOME/lotus123-reference/wine WINEDLLOVERRIDES="mscoree,mshtml=" WINEDEBUG=-all
export WINEPATH='C:\lotus\compnent' DISPLAY=:1 WAYLAND_DISPLAY=wayland-2
wineserver -k 2>/dev/null; sleep 1
cd $WINEPREFIX/drive_c/lotus/123
timeout ${2:-60} wine 123w.exe "$1" >/dev/null 2>&1
rc=$?
if [ $rc -eq 124 ]; then magick x:root $HOME/lotus123-reference/wine-display/shot.png 2>/dev/null; echo "timed out; screenshot $HOME/lotus123-reference/wine-display/shot.png"; fi
wineserver -k 2>/dev/null
exit $rc
