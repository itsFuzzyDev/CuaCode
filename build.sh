#!/usr/bin/env bash
# Build every frontend into rust/target/release/.
#   ./build.sh                build all
#   ./build.sh clovi          build one frontend
#   ./build.sh --keep-going   build all, report failures at the end instead of
#                             stopping at the first
set -euo pipefail

cd "$(dirname "$0")"

# One output tree for every crate, the one run.sh starts binaries from. `app` is
# outside the workspace and would otherwise build into a directory of its own.
export CARGO_TARGET_DIR="$PWD/rust/target"

# Frontends are the [[bin]] targets of the crates under rust/.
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

mkdir -p bin

# The part that uses apps on a Mac. The frontends do not need it to build.
if [ "$(uname -s)" = Darwin ]; then native/mac/build.sh >/dev/null || echo "did not build: native/mac" >&2; fi

keep_going=0
args=()
for arg in "$@"; do
    if [ "$arg" = "--keep-going" ]; then keep_going=1; else args+=("$arg"); fi
done

targets=("${args[@]+"${args[@]}"}")
if [ ${#targets[@]} -eq 0 ]; then
    # Names, not "dir:bin": the loop below resolves a name back to its crate.
    for pair in $(rust_frontends); do
        targets+=("${pair#*:}")
    done
fi

if [ ${#targets[@]} -eq 0 ]; then
    echo "no frontends declared in rust/Cargo.toml" >&2
    exit 1
fi

exe=""
[ "${OS:-}" = "Windows_NT" ] && exe=".exe"

failed=()
for name in "${targets[@]}"; do
    if [ -n "$(rust_bin_dir "$name")" ]; then
        # Built from inside the crate: cargo walks up to the workspace on its
        # own, so the artifact lands in the one shared target directory and
        # run.sh has a single path to exec. `--bin` from the workspace root
        # would not find it: the binary belongs to a member, not to the root.
        crate="$(rust_bin_dir "$name")"
        if (cd "$crate" && cargo build --release); then
            echo "built: rust/target/release/$name$exe"
        elif [ "$keep_going" -eq 1 ]; then
            failed+=("$name")
        else
            exit 1
        fi
        continue
    fi
    echo "error: no such frontend: $name" >&2
    exit 1
done

# What an older checkout built and nothing builds now. One left behind would still start,
# and would talk to a worker that has moved on.
if [ -x "rust/target/release/clovi$exe" ]; then
    rm -f "rust/target/release/quik$exe" "rust/target/release/fastrs$exe"
fi

if [ ${#failed[@]} -gt 0 ]; then
    echo "did not build: ${failed[*]}" >&2
    exit 1
fi
