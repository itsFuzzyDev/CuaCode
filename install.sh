#!/usr/bin/env bash
# One command from a fresh clone to something you can run: interpreter, venv,
# dependencies, binaries.
#
#   ./install.sh               everything
#   ./install.sh --no-build    set up Python only, without building the apps
#   ./install.sh --no-venv     install deps into the interpreter as found
set -euo pipefail
cd "$(dirname "$0")"

MIN_PY="3.10"          # `X | None` annotations are evaluated at def time
VENV="venv"
build=1
use_venv=1

for arg in "$@"; do
    case "$arg" in
        --no-build) build=0 ;;
        --no-venv)  use_venv=0 ;;
        -h|--help)
            sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'
            exit 0 ;;
        *) echo "error: unknown option: $arg" >&2; exit 1 ;;
    esac
done

say()  { printf '\033[1m==>\033[0m %s\n' "$1"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$1" >&2; }
die()  { printf '\033[31merror:\033[0m %s\n' "$1" >&2; exit 1; }

# --- python ------------------------------------------------------------------
# Version checked by asking the interpreter, not by parsing `--version`: the
# name says nothing about the version behind it, and `python3` is a different
# build on most machines than the one somebody expects.
py_ok() {
    "$1" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null
}

python=""
for cand in "${CUACODE_PYTHON:-}" python3 python; do
    [ -n "$cand" ] || continue
    command -v "$cand" >/dev/null 2>&1 || continue
    if py_ok "$cand"; then python="$(command -v "$cand")"; break; fi
done
[ -n "$python" ] || die "no python >= $MIN_PY found (looked for python3, python; set CUACODE_PYTHON to override)"
say "python: $python ($("$python" -c 'import platform; print(platform.python_version())'))"

# --- venv --------------------------------------------------------------------
if [ "$use_venv" -eq 1 ]; then
    if [ ! -x "$VENV/bin/python3" ] && [ ! -x "$VENV/bin/python" ]; then
        say "creating venv at ./$VENV"
        "$python" -m venv "$VENV" \
            || die "venv creation failed (on debian/ubuntu: apt install python3-venv)"
    else
        say "venv already at ./$VENV, reusing it"
    fi
    python="$PWD/$VENV/bin/python3"
    [ -x "$python" ] || python="$PWD/$VENV/bin/python"
fi

# --- dependencies ------------------------------------------------------------
# Through `python -m pip` rather than the pip script: the shebang in a copied
# or moved venv points at an interpreter that may not be there any more.
say "installing dependencies"
"$python" -m pip install --upgrade pip >/dev/null 2>&1 || warn "could not upgrade pip, carrying on"
"$python" -m pip install -r requirements.txt \
    || die "pip install failed -- see the output above"

# The worker imports these at boot, and until it can, a frontend shows nothing
# at all. Better to say so here than to leave that for the first launch.
say "checking the worker imports"
"$python" -c 'import openai, anthropic, mss, PIL, yaml, httpx' \
    || die "The dependencies were installed but do not load. Delete ./$VENV and run this again."

# --- frontends ---------------------------------------------------------------
if [ "$build" -eq 1 ]; then
    if command -v cargo >/dev/null 2>&1; then
        say "building frontends"
        # Keep going: the GUI links a large graphics stack and a missing SDK is
        # not a reason to leave somebody with no terminal frontend.
        ./build.sh --keep-going || warn "some frontends did not build (see above)"
    else
        warn "Cargo is not installed, so the CuaCode apps were not built."
        warn "Install it from https://rustup.rs/, then run ./build.sh."
        build=0
    fi
fi

# --- command -----------------------------------------------------------------
# A `cuacode` on PATH that is this checkout, so nobody has to remember where they
# cloned it or write the shim by hand on every new machine. Written rather than
# symlinked: run.sh finds the tree from its own location, and a symlink would make
# that location the bin directory instead.
#
# CUACODE_ROOT overrides the tree. Not CUACODE_HOME: that one is the worker's state
# root (~/.cuacode), so pointing it at a checkout would move every session and key
# into the repo.
BIN_DIR="${CUACODE_BIN:-$HOME/.local/bin}"
if mkdir -p "$BIN_DIR" 2>/dev/null && [ -w "$BIN_DIR" ]; then
    say "installing the cuacode command into $BIN_DIR"
    cat > "$BIN_DIR/cuacode" <<SHIM
#!/usr/bin/env bash
# Written by $(pwd)/install.sh. Launch this checkout's frontends from anywhere.
#   cuacode           the clovi TUI
#   cuacode cuacode   the GUI
#   cuacode schedule  the clock and webhook daemon
#   cuacode --list    the frontends in this tree
#   cuacode doctor    what this build is, and how far behind origin it is
#   cuacode --usage   token usage report
# CUACODE_ROOT overrides the tree.
set -euo pipefail
exec "\${CUACODE_ROOT:-$(pwd)}/run.sh" "\$@"
SHIM
    chmod +x "$BIN_DIR/cuacode"
    case ":$PATH:" in
        *":$BIN_DIR:"*) ;;
        *) warn "$BIN_DIR is not on your PATH. Add it in your shell's startup file, or set CUACODE_BIN to a folder that is on it and run this again." ;;
    esac
else
    warn "Could not write to $BIN_DIR, so the cuacode command was not installed. Set CUACODE_BIN to a folder you can write to and run this again."
fi

# --- done --------------------------------------------------------------------
echo
say "done"
echo "  run it:           cuacode          (or ./run.sh <frontend>)"
echo "  frontends:        cuacode --list"
echo "  api keys/models:  ~/.cuacode/config.json, written on first launch"
[ "$build" -eq 1 ] || echo "  build later:      ./build.sh"
