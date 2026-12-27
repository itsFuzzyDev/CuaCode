#!/usr/bin/env python3
"""A finished background job says whether the model has been told about it.

A frontend uses `reported` to hold an update back until the model has read the
notice for a finished job, so a brief without it is not enough.

    python3 tests/test_background.py
"""
import os
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
os.environ.setdefault("CUACODE_HOME", tempfile.mkdtemp(prefix="cuacode-bg-"))

from handler import commands
from handler.agent.background import Registry

FAILS = []


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


release = threading.Event()
reg = commands.JOBS = Registry()


def row(): return commands._jobs()[0]


job = reg.start("shell", {"command": "make"}, lambda: (release.wait(2), {"result": "built"})[1])

running = row()
check("a running job carries reported as false", running.get("reported") is False, running)
release.set()
deadline = time.monotonic() + 2
while not job.call.done and time.monotonic() < deadline:
    time.sleep(0.01)

done = row()
check("a finished job nobody has read about says reported false",
      done.get("state") == "done" and done.get("reported") is False, done)
check("the model is not sent it", "reported" not in job.full(), job.full())
check("the other keys stay as they were",
      {"job", "tool", "state", "elapsed", "args"} <= set(done), done)

told = reg.newly_finished()
check("the notice marks the job as reported", [j.id for j in told] == [job.id], told)
check("and the next list says so", row()["reported"] is True, row())
check("it is only announced once", reg.newly_finished() == [])

if FAILS:
    print(f"\n{len(FAILS)} check(s) failed: " + ", ".join(FAILS))
    sys.exit(1)
print("\nall background checks passed")
