#!/bin/sh
# Run the Windows build under Wine in a throwaway prefix and a private
# Xvfb (never the user's own Wine prefix or display): start a game against
# the computer, play 1. e4, and keep the last frame as a PNG.
#
#   sh tests/wine.sh NIRUCHESS.EXE DISPLAY_NUMBER OUT_DIR
set -eu
exe=$(readlink -f "$1")
num=${2:-96}
out=${3:-/tmp/niruchess-wine}
mkdir -p "$out"
tmp=$(mktemp -d)
cleanup() {
  WINEPREFIX="$tmp/prefix" wineserver -k 2>/dev/null || true
  kill "$xvfb" 2>/dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT
Xvfb ":$num" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
xvfb=$!
sleep 1
export DISPLAY=":$num" WINEPREFIX="$tmp/prefix" WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml=" NIRUCHESS_NO_AUDIO=1
unset WAYLAND_DISPLAY
wineboot -i >/dev/null 2>&1 || true
wine "$exe" --windowed --exit-after 16 --dump-frame "Z:$out/frame.png" >"$tmp/log" 2>&1 &
game=$!
win=$(xdotool search --sync --name NIRUCHESS | head -1)
sleep 2
# Without a window manager Wine takes the focus on a click; the click
# also leaves the title screen.
xdotool mousemove --window "$win" 200 200 click 1
sleep 0.5
xdotool windowfocus "$win" 2>/dev/null || true
key() { for k in "$@"; do xdotool key "$k"; sleep 0.3; done; }
key Return Down Down Down Return
sleep 1
key Return Up Up Return
sleep 6
wait $game || true
cat "$tmp/log"
test -s "$out/frame.png"
appdata="$WINEPREFIX/drive_c/users/$(id -un)/AppData/Roaming/niruchess"
ls -R "$appdata" || true
grep -q "1. e4 [a-zA-Z]" "$appdata/current.pgn" || { echo "wine: no game with 1. e4 and an answer" >&2; exit 1; }
echo "wine: ok, frame in $out/frame.png"
