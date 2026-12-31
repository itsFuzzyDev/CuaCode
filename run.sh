#!/usr/bin/env bash
# Run one frontend straight from source.
#   ./run.sh            the clovi TUI
#   ./run.sh cuacode    run the GUI, building it if it is stale
#   ./run.sh --list     the frontends in this tree
#   ./run.sh doctor     what this build is, and whether origin moved
#   ./run.sh <unknown>  anything else is a typo: guessed at, and offered as a menu
set -euo pipefail

launch_dir="$PWD"      # where you ran this from, before either cd below
cd "$(dirname "$0")"
self="$PWD/$(basename "$0")"   # this script, absolute, now that the cd has landed in its directory

# One output tree for every crate. `app` is outside the workspace, so cargo would
# give it a target directory of its own and the paths below would miss it.
export CARGO_TARGET_DIR="$PWD/rust/target"

# The Rust frontends are the [[bin]] targets of the crates under rust/. Read
# from the manifests rather than listed here too, so adding one is a single edit.
rust_frontends() {
    # One "dir:bin" per frontend: the crate directory relative to the repo
    # root, and the binary that crate builds. Read from the manifests rather
    # than listed here, so adding a frontend is a single file.
    local m d b
    for m in rust/Cargo.toml rust/*/Cargo.toml; do
        [ -f "$m" ] || continue
        d="${m%/Cargo.toml}"
        for b in $(awk '/^\[\[bin\]\]/{f=1;next} /^\[/{f=0} f && /^name/{print $3}' "$m" | tr -d '"'); do
            echo "$d:$b"
        done
    done
}

# The crate a frontend belongs to, or nothing.
rust_bin_dir() {
    # No early `exit` in the awk: it would close the pipe while rust_frontends
    # still had a line to write, SIGPIPE on that write, and `pipefail` plus
    # `set -e` would then end the script silently before it runs anything.
    rust_frontends | awk -F: -v want="$1" '$2 == want && !seen { print $1; seen = 1 }'
}

# Every name this door answers to, one "name<TAB>what it is" per line, in the
# order a person should see them. One list for both places it is printed: `--list`
# and the answer to a name that does not exist. The frontends are read from the
# manifests below, so a crate added later is offered without an edit here; the
# ones named above them get a sentence, and anything else is described by the
# crate it came from rather than by a guess.
SAID=$'clovi\tchat in the terminal (the default)\ncuacode\tchat in a window\ndoctor\tshow this version and check for updates\nschedule\trun agents on a schedule or from a webhook\n--usage\tshow how many tokens your chats have used\n--list\tshow this list'

commands() {
    printf '%s\n' "$SAID"
    local entry name
    for entry in $(rust_frontends); do
        name="${entry#*:}"
        # The doctor is offered under its own word, one line up.
        if [ "$name" = cuacode-doctor ]; then continue; fi
        if printf '%s\n' "$SAID" | cut -f1 | grep -qxF -- "$name"; then continue; fi
        printf '%s\t%s\n' "$name" "built from ${entry%:*}"
    done
}

# No argument means the TUI: the command is named after the app, so a bare
# `cuacode` has to land in a conversation rather than print a usage error. The
# list moved to --list, which is a question and exits 0.
[ $# -eq 0 ] && set -- clovi

if [ "$1" = "--list" ] || [ "$1" = "list" ] || [ "$1" = "--help" ] || [ "$1" = "-h" ]; then
    echo "usage: cuacode                   start a chat in the terminal"
    echo "       cuacode <name> [args...]  run one of the commands below"
    echo "       cuacode <name> --resume   continue an earlier chat"
    echo
    commands | awk -F'\t' '{ printf "  %-9s  %s\n", $1, $2 }'
    exit 0
fi

name="$1"
shift

# quik and fastrs are gone, and whoever still asks for one gets Clovi with the same
# arguments. Clovi says so in the chat, because a line printed here is behind its screen.
case "$name" in
    quik|fastrs) export CUACODE_MOVED_FROM="$name"; name=clovi ;;
esac

# The worker's Python, for the commands that are not frontends. The venv is this
# checkout's; CUACODE_PYTHON overrides it.
pick_python() {
    local py="${CUACODE_PYTHON:-}"
    local cand
    for cand in venv/bin/python3 venv/bin/python .venv/bin/python3 .venv/bin/python; do
        [ -n "$py" ] && break
        [ -x "$cand" ] && py="$cand"
    done
    echo "${py:-python3}"
}

# Not a frontend: a question about the app rather than a conversation with it, so it
# never starts a session of its own to answer. usage.py owns this, not the worker.
if [ "$name" = "--usage" ] || [ "$name" = "usage" ]; then
    exec "$(pick_python)" -m handler.usage "$@"
fi

# Frontends locate main.py by walking up from cwd; pin it so the worker is
# always this checkout's, whatever directory you launched from.
if [ -n "${CUACODE_WORKER:-}" ] && [ "${CUACODE_WORKER:-}" != "$PWD/main.py" ]; then
    # An inherited value wins, which is right for a frontend run from a shell
    # that was itself started inside another checkout -- and a silent trap in
    # a tree whose whole point is its own Python side. Say it rather than
    # quietly driving somebody else's worker.
    echo "Warning: CUACODE_WORKER is set, so this runs $CUACODE_WORKER instead of this checkout's own worker." >&2
    echo "Run 'unset CUACODE_WORKER' first to use $PWD/main.py." >&2
fi
export CUACODE_WORKER="${CUACODE_WORKER:-$PWD/main.py}"

# A frontend exec'd from the tree would report the tree as the agent's cwd on
# every dev launch. Report the directory you were actually standing in instead.
export CUACODE_CWD="${CUACODE_CWD:-$launch_dir}"

# Also not a frontend: `doctor` prints what this tree is and exits, so it never
# starts a session to answer. Its small binary lives in the shared crate, which
# is also what Windows' bin\cuacode.cmd runs, so both platforms answer from the
# same implementation without needing the GUI. `cuacode doctor --upgrade` is
# the same command acting on the answer.
if [ "$name" = "doctor" ]; then
    bin="rust/target/release/cuacode-doctor"
    [ "${OS:-}" = "Windows_NT" ] && bin="$bin.exe"
    if [ ! -x "$bin" ] || [ -n "$(find rust/src rust/term/src rust/Cargo.toml -newer "$bin" -print -quit)" ]; then
        (cd rust && cargo build --release --bin cuacode-doctor) >&2
    fi
    exec "$bin" "$@"
fi

# Tripwire for a fresh clone: the worker's dependencies must exist before any
# frontend is started, and a missing install should announce itself at the
# front door instead of as a stack trace from inside the worker. One import
# checks, install.sh is the only thing that fixes it, and the sentinel keeps
# the check off every later launch (touching requirements.txt brings it back).
# Doctor is above this on purpose: it diagnoses a broken worker rather than
# needing one.
sentinel="bin/.deps-ok"
if [ ! -f "$sentinel" ] || [ requirements.txt -nt "$sentinel" ]; then
    if ! "$(pick_python)" -c 'import openai' >/dev/null 2>&1; then
        ./install.sh || exit 1
    fi
    mkdir -p bin && touch "$sentinel"
fi

# Also not a frontend: the clock and the webhook daemon. Below the worker pin
# (each run is this checkout's worker) and below the dependency tripwire (the
# daemon imports the worker's world, and a run must not be the thing that finds
# out it is missing). It prints status when given no subcommand.
if [ "$name" = "schedule" ] || [ "$name" = "scheduler" ]; then
    exec "$(pick_python)" -m handler.schedule "$@"
fi

crate="$(rust_bin_dir "$name")"
if [ -n "$crate" ]; then
    # The part that uses apps on a Mac. Built here and not on its first use, which would be in
    # the middle of a chat. A chat works without it, so a failure is said and not fatal.
    if [ "$(uname -s)" = Darwin ]; then
        native/mac/build.sh >/dev/null || echo "Warning: CuaCode cannot use apps on this Mac until that builds." >&2
    fi
    # Built on demand and exec'd from cargo's own output tree, so there is no
    # second copy in bin/ to go stale. Rebuilt only when the crate or the shared
    # half it links moved past the binary: a cargo run with nothing to do still prints a line, and that
    # line lands on top of a fullscreen UI.
    bin="rust/target/release/$name"
    if [ ! -x "$bin" ] || [ -n "$(find "$crate/src" "$crate/Cargo.toml" rust/src rust/term/src rust/Cargo.toml -newer "$bin" -print -quit)" ]; then
        (cd "$crate" && cargo build --release) >&2
    fi
    exec "$bin" "$@"
fi

# Not a frontend and not a verb: a name this door does not know, which is nearly
# always a typo. It is said plainly, guessed at, and answered with the whole list
# -- as a menu when somebody is there to pick from it. The table goes over in the
# environment rather than being rebuilt over there, so this file stays the only
# thing that knows which frontends exist.
CUACODE_COMMANDS="$(commands)" CUACODE_RUN="$self" exec "$(pick_python)" -m handler.launcher "$name" "$@"
