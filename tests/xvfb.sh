#!/bin/sh
# End-to-end test of the real window in a private Xvfb (never the user's
# display): start the game, play 1. e4 against the computer with the
# keyboard, wait for its answer, and keep the last frame as a PNG.
#
#   sh tests/xvfb.sh PROGRAM DISPLAY_NUMBER OUT_DIR
set -eu
prog=$1
num=${2:-97}
out=${3:-/tmp/niruchess-xvfb}
mkdir -p "$out"
home=$(mktemp -d)
trap 'kill $xvfb 2>/dev/null || true; rm -rf "$home"' EXIT
Xvfb ":$num" -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
xvfb=$!
sleep 1
export DISPLAY=":$num" HOME="$home" NIRUCHESS_NO_AUDIO=1 NIRUCHESS_DEBUG_KEYS=1
unset XDG_CONFIG_HOME XDG_DATA_HOME WAYLAND_DISPLAY
"$prog" --windowed --exit-after 14 --dump-frame "$out/frame.png" &
game=$!
sleep 2
win=$(xdotool search --sync --name NIRUCHESS | head -1)
# XTEST input to the focused window (synthetic events are ignored).
xdotool windowfocus --sync "$win" 2>/dev/null || xdotool windowfocus "$win"
key() { for k in "$@"; do xdotool key "$k"; sleep 0.25; done; }
key Return            # title -> main menu
key Return            # play the computer
key Down Down Down    # start game
key Return
sleep 1
key Return Up Up Return   # e2-e4
sleep 3                   # the computer answers
xdotool mousemove 300 300
sleep 6
wait $game
test -s "$out/frame.png"
pgn="$home/.local/share/niruchess/current.pgn"
grep -q "1. e4" "$pgn" || { echo "xvfb: no autosave with 1. e4" >&2; cat "$pgn" >&2 || true; exit 1; }
grep -q "^1\. e4 [a-zA-Z]" "$pgn" || { echo "xvfb: the computer did not answer" >&2; cat "$pgn" >&2; exit 1; }
test -s "$home/.config/niruchess/config.toml"
echo "xvfb: ok, frame in $out/frame.png"
cat "$pgn"
