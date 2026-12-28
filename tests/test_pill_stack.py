#!/usr/bin/env python3
"""Pill layout and the small registry that lets separate helpers stack instead of overlap.

    python3 tests/test_pill_stack.py
"""
import platform
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main():
    if platform.system() != "Darwin" or not shutil.which("xcrun"):
        print("skip: the pill is a macOS helper")
        return
    with tempfile.TemporaryDirectory(prefix="pill-stack-test-") as tmp:
        binary = Path(tmp) / "pill-stack-test"
        arch = platform.machine()
        build = subprocess.run([
            "xcrun", "swiftc", "-swift-version", "5", "-target", f"{arch}-apple-macos14.0",
            str(ROOT / "native" / "mac" / "PillStack.swift"), str(ROOT / "tests" / "pill_stack_test.swift"),
            "-o", str(binary),
        ], capture_output=True, text=True)
        if build.returncode:
            print(build.stderr)
            raise SystemExit(build.returncode)
        raise SystemExit(subprocess.run([str(binary)]).returncode)


if __name__ == "__main__":
    main()
