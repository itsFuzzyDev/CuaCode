#!/usr/bin/env bash
# Build the macOS helper into native/mac/.build/, unless this source has been built already, and
# say where it is.
#
# Every version has a file of its own. An open chat keeps the helper it started with, and with a
# new one put in its place there are two programs with one path. The part of macOS that gives out
# pictures of the screen then goes round in circles, and no program gets any. For the same reason
# each chat runs a copy of its own, which `tools/_mac.py` makes.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p .build
build() {       # name, then the source
    local name="$1" out part old; shift
    out="$PWD/.build/$name-$(cat "$@" | shasum | cut -c1-12)"
    if [ ! -x "$out" ]; then
        command -v xcrun >/dev/null && xcrun --find swiftc >/dev/null 2>&1 || {
            echo "The macOS helper needs Apple's command line tools. Install them with: xcode-select --install" >&2; exit 1; }
        echo "Building $name, which happens once for each version." >&2
        # Under a name of its own first: two chats can get here at the same time.
        part="$(mktemp .build/part.XXXXXX)"
        xcrun swiftc -O -suppress-warnings -swift-version 5 -target "$(uname -m)-apple-macos14.0" "$@" -o "$part" || { rm -f "$part"; exit 1; }
        mv -f "$part" "$out"
        # The ones before it, but for those a chat still has. The folder can be spelled with
        # other capitals there.
        for old in .build/"$name"*; do
            [ "$PWD/$old" = "$out" ] || pgrep -fi "$PWD/$old" >/dev/null || rm -f "$old"
        done
        # Most of a minute, and nobody has to wait for it.
        [ "$name" != cuacode-read ] || (nohup "$out" --prepare >/dev/null 2>&1 &)
    fi
    echo "$out"
}
build cuacode-read read/main.swift >/dev/null
build cuacode-mac ./*.swift
