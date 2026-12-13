#!/usr/bin/env bash
#
# Share the clipboard between this desktop and a nested LineXinBar session.
#
# The nested session is its own world — its own Wayland socket, its own
# private XWayland, its own clipboard — which is what makes trying the shell
# in a window safe. It is also why a password copied on the desktop cannot be
# pasted into the shell, and pasting one is exactly what somebody trying the
# shell wants to do.
#
# Neither compositor offers the wlroots data-control protocol (this desktop's
# does not, so a change cannot be watched; the nested one does not, so the
# clipboard cannot be read without focus). X11 has no such restriction, and
# both sides bridge their X selections to Wayland — so this watches the two X
# selections and carries a change across to the other side.
#
# Usage:
#   scripts/nested-clipboard.sh :N [host-display]
#
# `:N` is the nested session's private XWayland display; `run-nested.sh` reads
# it out of the compositor's log and starts this. The host display defaults to
# $DISPLAY. Only the clipboard is shared — the primary selection (middle-click)
# stays inside each session.
set -euo pipefail

nested="${1:?usage: nested-clipboard.sh :N [host-display]}"
host="${2:-${DISPLAY:-}}"
interval="${LXB_CLIP_INTERVAL:-0.3}"

if ! command -v xsel >/dev/null 2>&1; then
    echo "xsel is not installed; the clipboard stays inside each session" >&2
    exit 1
fi
if [ -z "$host" ]; then
    echo "no host X display to share the clipboard with" >&2
    exit 1
fi

read_host()    { DISPLAY="$host"   xsel --clipboard --output 2>/dev/null || true; }
read_nested()  { DISPLAY="$nested" xsel --clipboard --output 2>/dev/null || true; }
write_host()   { DISPLAY="$host"   xsel --clipboard --input  2>/dev/null || true; }
write_nested() { DISPLAY="$nested" xsel --clipboard --input  2>/dev/null || true; }

# The last thing this script put on each side. A change that came *from* the
# other side must not be carried straight back, or the two would bounce one
# value between them forever.
pushed_to_host=""
pushed_to_nested=""

trap 'exit 0' TERM INT
while :; do
    host_now="$(read_host)"
    if [ -n "$host_now" ] && [ "$host_now" != "$pushed_to_host" ] && [ "$host_now" != "$pushed_to_nested" ]; then
        printf '%s' "$host_now" | write_nested
        pushed_to_nested="$host_now"
    fi
    nested_now="$(read_nested)"
    if [ -n "$nested_now" ] && [ "$nested_now" != "$pushed_to_nested" ] && [ "$nested_now" != "$pushed_to_host" ]; then
        printf '%s' "$nested_now" | write_host
        pushed_to_host="$nested_now"
    fi
    sleep "$interval"
done
