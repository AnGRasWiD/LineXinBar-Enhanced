#!/usr/bin/env bash
#
# Photograph the nested shell, driving it there with a script of key presses.
#
# The picture is taken by the shell itself — `--debug-actions …:screenshot`
# goes through the compositor's own screencopy — because on a development
# machine there may be no way to grab an X window from outside: ImageMagick is
# routinely built without its X11 delegate, and neither `xwininfo` nor
# `xdotool` is a given either. The shell can always photograph itself.
#
# The whole session runs against a scratch HOME on a private bus, so nothing it
# does — the notification daemon taking a bus name, the screenshot landing in
# Pictures, the settings it writes — can touch the desktop this is run from.
#
# Usage:
#   scripts/nested-shot.sh OUT_DIR "4:guide,5.2:up,6:right,7:launch,9:screenshot"
#   scripts/nested-shot.sh OUT_DIR "…" 'notify-send hello there'
#
# The third argument, if given, is a command run inside the nested session a
# few seconds after it starts — for putting something on the screen that has
# to come from outside the shell. It runs against the nested session's own
# Wayland socket and with no X display at all, so a toolkit cannot fall back to
# X11 and open its window on the desktop this was started from; and it runs in
# the background, so a client that never exits on its own does not hold the run
# open past its lifetime.
#
# There is no Wayland terminal on every machine — this one has neither `foot`
# nor `weston-terminal`, and its GTK 3 is built without the Wayland backend — so
# the client to reach for when any window will do is mpv, which needs no file:
#
#   'WAYLAND_DEBUG=1 mpv --no-config --no-audio --vo=gpu --length=30 \
#        av://lavfi:testsrc=size=640x480'
#
# With WAYLAND_DEBUG that also prints every configure and preferred scale the
# compositor sent it into the log, which is how anything about a window's size
# is checked rather than guessed at.

set -euo pipefail

out="${1:?usage: nested-shot.sh OUT_DIR ACTIONS [COMMAND]}"
actions="${2:?usage: nested-shot.sh OUT_DIR ACTIONS [COMMAND]}"
inside="${3:-}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# A scratch HOME is built here and then deleted from, so the path it is built
# under must never be empty or a system directory. `set -u` alone is not
# enough: this file has been rewritten by tooling before, and the rewrite
# dropped the assignment above, leaving "$out" empty and "$out/home" as
# "/home". Everything below therefore re-checks at the point of use.
out="$(realpath -m -- "${out:?OUT_DIR is empty}")"
case "$out" in
    /|/home|/root|/usr|/etc|/var|/boot|/bin|/lib*|/opt|/srv|/sys|/proc|/dev)
        echo "refusing to use $out as OUT_DIR" >&2; exit 1 ;;
esac
if [[ "$out" == "$HOME" ]]; then
    echo "refusing to use \$HOME as OUT_DIR" >&2; exit 1
fi

# How long the whole run lasts, which has to outlast the last action in the
# script. Taken from the script itself rather than guessed at: a run that ends
# before its own screenshot is a run that proves nothing.
#
# The action's own second, rounded up — one at 9.5 has to be outlasted past
# 13.5 — and then the four the shell takes to come down after it. In the
# shell's own arithmetic rather than through `bc`, whose `13.5` this `printf`
# refuses as not a number at all.
last=$(printf '%s\n' "$actions" | tr ',' '\n' | cut -d: -f1 | sort -g | tail -1)
last=${last%.*}
lifetime=$((last + 5))

scratch_home="$out/home"
mkdir -p "$scratch_home/.config/lxb"
rm -rf -- "${scratch_home:?scratch home unset}/Pictures"

# Anything the run needs on the scratch disk before the shell comes up:
# `LXB_SHOT_SEED` names a directory whose contents are laid over the scratch
# home, and nothing is laid over it from an unset or empty one.
#
# For the states the shell reads off the *disk* rather than off its own
# command line: a Steam that looks set up (`~/.steam/steam/steamapps`), a
# groups file for an account, a saved sign-in. A fixture can invent a library
# but not a machine, and a session whose Steam looks like a first run offers
# to install it instead of showing the column the fixture was for. Laid down
# before this script writes the session's own config, so that the config here
# is the one the shell reads.
#
# A seed may carry `~/.config/lxb/shell.toml` as well, and a run that wants
# the bar rather than the first run's question should: a session with no
# settings file at all asks which interface it wants before anything else —
# see `settings::first_run`. One line is enough (`ui-variant = "enhanced"`),
# because a file that says anything is a file.
if [[ -n "${LXB_SHOT_SEED:-}" ]]; then
    cp -a -- "${LXB_SHOT_SEED:?LXB_SHOT_SEED is empty}/." "$scratch_home/"
fi

# **Nothing in here may be heard.** This session has a shell in it that plays
# interface sounds, and a run of this script is somebody watching a picture,
# not listening to one — a nested shell chiming into the speakers of the
# desktop it was started from is a bug report, and was one.
#
# Three doors, because the things in here do not all play the same way.
# `.asoundrc` closes ALSA, which is the shell's own route (rodio -> cpal ->
# ALSA -> the `pulse` plugin). It does *not* close libpulse or libpipewire,
# which is how anything started by the third argument would play — mpv, a GTK
# client — so those are pointed at a server that does not exist, and SDL is
# told to play into nothing.
#
# None of it touches the real session: no sink is moved and no stream is
# rerouted. This session simply has nowhere to play.
cat > "$scratch_home/.asoundrc" <<'ASOUND'
pcm.!default { type null }
ctl.!default { type null }
ASOUND
# Anything else the shell should be started with — a `--debug-*` flag, or the
# `--retroarch-helper` that stands in for an installed integration package.
# One string, appended to the command line as written.
#
# LXB_SHOT_OUTPUTS is how many virtual displays the session comes up with, for
# the pages that are about having more than one screen — Display order, and
# Screens in use, which cannot be opened at all on a session with one. Each is
# its own window on the host, and the shell photographs the one its actions
# were driven on.
cat > "$scratch_home/.config/lxb/config.toml" <<EOF
[general]
shell = "$root/target/release/lxb-desktop --debug-actions $actions ${LXB_SHOT_ARGS:-}"
EOF

# A socket name of this run's own, so a session left over from a previous one
# cannot make this one fail to start.
socket="lxb-shot-$$"

env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET \
    PULSE_SERVER=/nonexistent-lxb-harness \
    PIPEWIRE_REMOTE=nonexistent-lxb-harness \
    SDL_AUDIODRIVER=dummy \
    HOME="$scratch_home" XDG_CONFIG_HOME="$scratch_home/.config" DISPLAY="${LXB_SHOT_DISPLAY:-:1}" \
    dbus-run-session -- bash -c '
        root=$1; socket=$2; lifetime=$3; inside=$4; out=$5
        "$root/target/release/lxb" --backend x11 --outputs "${LXB_SHOT_OUTPUTS:-1}" \
            --window-size "${LXB_SHOT_SIZE:-1280x800}" --socket "$socket" --shell &
        lxb=$!
        if [[ -n "$inside" ]]; then
            # Into the nested session, and only into it. The environment here
            # has no WAYLAND_DISPLAY — the `env -u` above took it, so that
            # nothing in this session talks to the desktop it was started from
            # — and it still has DISPLAY, because the compositor itself needs
            # one to open its window on. A toolkit handed that pair finds X11
            # and opens on the real screen: a window on the desktop this was
            # started from instead of a window in the picture being taken, and
            # one nothing below would ever kill.
            #
            # `LXB_SHOT_X11` is the nested *X* display, read out of the log the
            # compositor is already writing: it is whatever number was free
            # when the private XWayland came up, so a client that wants to be
            # an X11 client in here has to be told rather than guess. An
            # `xmessage` on the wrong display is a window on the desktop this
            # was started from, which is the thing the `env -u` above exists to
            # prevent.
            #
            # In the background, because the interesting clients are the ones
            # that do not exit on their own. Run in the foreground this waited
            # for a video player to end, which is never, and the run sat past
            # its own lifetime with the compositor still up.
            (
                sleep 6
                x11=""
                for _ in $(seq 1 40); do
                    x11=$(grep -m1 "XWayland ready" "$out/nested.log" 2>/dev/null \
                        | grep -oE ":[0-9]+" | tail -1)
                    [[ -n "$x11" ]] && break
                    sleep 0.25
                done
                exec env -u DISPLAY WAYLAND_DISPLAY="$socket" LXB_SHOT_X11="$x11" bash -c "$inside"
            ) &
            client=$!
        fi
        sleep "$lifetime"
        # The client first, so the window goes before the screen it is on. The
        # `exec` above is what makes this pid the command itself rather than a
        # shell holding it, for every simple command — which is every command
        # anybody puts here.
        if [[ -n "${client:-}" ]]; then
            kill $client 2>/dev/null || true
            wait $client 2>/dev/null || true
        fi
        kill $lxb 2>/dev/null || true
        wait $lxb 2>/dev/null || true
        # And the shell the compositor started, which can outlive it: a
        # `kill` of the compositor is not always a kill of the child it
        # spawned, and one was found still running three quarters of an
        # hour after its run. The actions belong to this run alone, so a
        # match on them can only be its shell.
        pkill -f "lxb-desktop --debug-actions $6" 2>/dev/null || true
    ' bash "$root" "$socket" "$lifetime" "$inside" "$out" "$actions" > "$out/nested.log" 2>&1

shots=("$scratch_home"/Pictures/Screenshots/*.png)
if [[ ! -e "${shots[0]}" ]]; then
    echo "the shell took no picture; see $out/nested.log" >&2
    exit 1
fi
printf '%s\n' "${shots[@]}"
