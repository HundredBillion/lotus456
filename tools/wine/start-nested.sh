#!/bin/sh
export HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_CRASHREPORTER=1
exec Hyprland -c "$(dirname "$0")/nested.lua" > /tmp/lotus456-nested.out 2>&1
