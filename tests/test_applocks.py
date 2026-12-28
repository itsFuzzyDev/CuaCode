#!/usr/bin/env python3
"""Two workers cannot be in the same app, and a worker that dies lets go of it.

    python3 tests/test_applocks.py
"""
import os, signal, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="cuacode-locks-")

if sys.platform == "win32":
    print("skipped: apps are only locked on a Mac")
    sys.exit(0)

from handler import applocks

HOLD = "import sys, time; from handler import applocks; applocks.hold('com.apple.Safari', 'Safari', sys.argv[1]); print('held', flush=True); time.sleep(60)"


def other(who: str):
    return subprocess.Popen([sys.executable, "-c", HOLD, who], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def refusal() -> str:
    try: applocks.hold("com.apple.Safari", "Safari", "Check prices")
    except RuntimeError as e: return str(e)
    return ""


applocks.hold("com.apple.Safari", "Safari", "Export invoices")
applocks.hold("com.apple.Safari", "Safari", "Export invoices")      # its own is no obstacle
applocks.hold("com.apple.Notes", "Notes", "Export invoices")        # nor is another app
second = other("Check prices")
_, said = second.communicate(timeout=20)
assert second.returncode and "Safari is being used by Export invoices" in said, said

applocks.release()
third = other("A much longer name than the one before")
assert third.stdout.readline().strip() == "held"
assert "used by A much longer name than the one before" in refusal(), refusal()
third.send_signal(signal.SIGKILL)
third.wait()
assert refusal() == "", "a worker that was killed kept its app"
applocks.release()
print("all app lock checks passed")
