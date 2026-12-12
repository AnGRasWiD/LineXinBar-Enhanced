#!/usr/bin/env bash
#
# Record the nested shell, driving it there with a script of key presses.
#
# The same run as `nested-shot.sh` — the same scratch HOME, the same private
# bus, the same `--debug-actions` script — with a video of the whole thing on
# the side. A still frame catches one moment, and the moments worth having are
# usually movements: a card arriving, a board rising, a chord toggling
# something. What a still cannot show is that the second press of a chord put
# the keyboard away again rather than bringing it up.
#
# The recording is of the nested compositor's own window, by its X id, through
# XComposite: the window's contents even where the desktop this was started
# from has something over it, and never any part of that desktop. The host
# pointer is left out of it for the same reason.
#
# Usage:
#   scripts/nested-record.sh OUT_DIR "4:guide,5.2:up,6:right,7:launch,9:screenshot"
#
# The third argument, if given, is passed through to `nested-shot.sh`: a
# command run inside the nested session a few seconds after it starts.
#
# The recording lands at OUT_DIR/nested.mp4, the pictures the shell takes on
# its own in OUT_DIR beside it, and the session's log in OUT_DIR/nested.log.

set -euo pipefail

out="${1:?usage: nested-record.sh OUT_DIR ACTIONS [COMMAND]}"
actions="${2:?usage: nested-record.sh OUT_DIR ACTIONS [COMMAND]}"
inside="${3:-}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
display="${LXB_SHOT_DISPLAY:-:1}"
out="$(realpath -m -- "${out:?OUT_DIR is empty}")"
case "$out" in
    /|/home|/root|/usr|/etc|/var|/boot|/bin|/lib*|/opt|/srv|/sys|/proc|/dev)
        echo "refusing to use $out as OUT_DIR" >&2; exit 1 ;;
esac
mkdir -p "$out"

# The run, in the background: the recorder has to be watching by the time the
# window appears, or the first seconds are lost.
"$root/scripts/nested-shot.sh" "$out" "$actions" "$inside" > "$out/run.out" 2>&1 &
run=$!

# The compositor's window, by the title it gives every virtual output. Waited
# for rather than guessed at: it takes a moment to open, and a session that
# died on the way there has to be told from one that is still starting.
window=""
for _ in $(seq 1 160); do
    window="$(DISPLAY="$display" xwininfo -root -tree 2>/dev/null \
        | grep -m1 'LineXinBar (virtual output' \
        | awk '{print $1}')" || true
    [[ -n "$window" ]] && break
    if ! kill -0 "$run" 2>/dev/null; then
        echo "the nested run ended before its window appeared; see $out/run.out" >&2
        wait "$run" 2>/dev/null || true
        exit 1
    fi
    sleep 0.25
done
if [[ -z "$window" ]]; then
    echo "the nested compositor's window never appeared on $display" >&2
    kill "$run" 2>/dev/null || true
    wait "$run" 2>/dev/null || true
    exit 1
fi

ffmpeg -hide_banner -loglevel error -y \
    -f x11grab -draw_mouse 0 -framerate 30 -window_id "$window" -i "$display" \
    -c:v libx264 -preset veryfast -crf 18 -pix_fmt yuv420p \
    "$out/nested.mp4" &
recorder=$!

# Until the run itself is over, which is what the recording is of.
wait "$run" || true
kill -INT "$recorder" 2>/dev/null || true
wait "$recorder" 2>/dev/null || true

if [[ ! -s "$out/nested.mp4" ]]; then
    echo "nothing was recorded; see $out/run.out" >&2
    exit 1
fi
printf '%s\n' "$out/nested.mp4"
