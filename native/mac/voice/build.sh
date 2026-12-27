#!/usr/bin/env bash
# Build the voice helper into native/mac/.build/, unless this source has been built already, and
# say where it is. Every version has a file of its own, as in `../build.sh`.
set -euo pipefail
cd "$(dirname "$0")"
[ "$(uname -s)" = Darwin ] && [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 26 ] || { echo "Voice needs a Mac with macOS 26 or later." >&2; exit 1; }
mkdir -p ../.build
dir="$(cd ../.build && pwd)"
out="$dir/cuacode-voice-$(cat ./*.swift | shasum | cut -c1-12)"
if [ ! -x "$out" ]; then
    command -v xcrun >/dev/null && xcrun --find swiftc >/dev/null 2>&1 || { echo "Voice needs Apple's command line tools. Install them with: xcode-select --install" >&2; exit 1; }
    part="$(mktemp "$dir/part.XXXXXX")"
    xcrun swiftc -O -suppress-warnings -swift-version 5 -target "$(uname -m)-apple-macos26.0" ./*.swift -o "$part" >&2 || { rm -f "$part"; exit 1; }
    mv -f "$part" "$out"
    for old in "$dir"/cuacode-voice-*; do
        [ "$old" = "$out" ] || pgrep -f "$old" >/dev/null || rm -f "$old"
    done
fi
echo "$out"
