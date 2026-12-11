#!/bin/sh
# opens.sh WINPATH - 0 if 1-2-3 shows a workbook after opening WINPATH.
D=$(cd "$(dirname "$0")" && pwd)
($D/run123.sh "$1" 45 >/dev/null 2>&1 &)
sleep 30
DISPLAY=:1 timeout 15 magick x:root $D/last.png
px=$(magick $D/last.png -format '%[pixel:p{450,300}]' info:)
sleep 16
echo "$1: $px"
case "$px" in *128,128,128*|*gray50*|*grey50*) exit 1;; esac
exit 0
