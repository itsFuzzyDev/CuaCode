#!/usr/bin/env python3
"""The dependency tripwire checks the same Python the worker runs.

The bug this pins: run.sh asked the system python3 whether openai was installed
while pick_python would run the checkout's venv. After an update touched
requirements.txt the check failed on a Python the worker never uses and ran the
whole installer for nothing.

    python3 tests/test_run_tripwire.py
"""
import os
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FAILS = []


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


def writes(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


base = Path(tempfile.mkdtemp(prefix="cuacode-tripwire-"))
try:
    shutil.copy2(ROOT / "run.sh", base / "run.sh")
    (base / "requirements.txt").write_text("openai\n")

    # The checkout's venv has what the worker needs; the python3 on PATH does not.
    writes(base / "venv/bin/python3", '#!/bin/sh\necho "$@" >> "$RUN_LOG"\nexit 0\n')
    fakebin = base / "fakebin"
    fakebin.mkdir()
    writes(fakebin / "python3", "#!/bin/sh\nexit 1\n")
    install_marker = base / "installer-ran"
    writes(base / "install.sh", f'#!/bin/sh\ntouch "{install_marker}"\nexit 1\n')

    log = base / "python.log"
    env = {k: v for k, v in os.environ.items() if k != "CUACODE_PYTHON"}
    env["PATH"] = f"{fakebin}{os.pathsep}{env.get('PATH', '')}"
    env["RUN_LOG"] = str(log)
    env["CUACODE_HOME"] = str(base / "home")
    got = subprocess.run([str(base / "run.sh"), "schedule"], cwd=base, env=env,
                         capture_output=True, text=True, timeout=10)
    calls = log.read_text().splitlines() if log.exists() else []
    check("the launcher ran", got.returncode == 0, (got.returncode, got.stderr))
    check("the tripwire asked the venv's python", any(c == "-c import openai" for c in calls), calls)
    check("the installer was not run", not install_marker.exists())
    check("and the sentinel was written", (base / "bin/.deps-ok").exists())
finally:
    shutil.rmtree(base, ignore_errors=True)

if FAILS:
    print(f"\n{len(FAILS)} check(s) failed: " + ", ".join(FAILS))
    sys.exit(1)
print("\nall tripwire checks passed")
