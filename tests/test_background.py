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

# Stopping one stops the command, and not only the job that stands for it.
from handler.agent import interrupt
from tools.shell import main as shell

mark = tempfile.mktemp(prefix="cuacode-job-")
token = interrupt.Token()
ctx = {"cwd": tempfile.gettempdir(), "cancel": token}
job = reg.start("shell", {"command": "x"}, lambda: {"result": shell.run({"command": f"sleep 2; touch {mark}"}, ctx)}, token, "chat", True)
time.sleep(0.5)
check("it is what the chat waits for", reg.owed("chat") == ["x"] and not reg.owed("other"), reg.owed("chat"))
reg.kill(job.id)
job.call.thread.join(5)
time.sleep(2)
check("a killed command has ended", job.call.done and not os.path.exists(mark), job.full())
check("one that was stopped starts no turn", not reg.wakes("chat"))
check("and it is still told", "was stopped" in reg.news("chat") and reg.news("chat") == "")

# Only the chat that started it hears of it, with how the command ended and the end of what it said.
job = reg.start("shell", {"command": "make all"}, lambda: {"result": {"exit_code": 2, "stdout": "a" * 5000 + "the end", "stderr": ""}}, None, "chat", True)
job.call.thread.join(5)
check("another chat does not hear of it", not reg.wakes("other") and reg.newly_finished("other") == [] and reg.wakes("chat"))
news = reg.news("chat")
check("the news has all that matters", news.startswith("Finished in the background: make all\n") and "exit code 2" in news and "the end" in news and len(news) < 3000, news)

# The time a command has goes by whether somebody waits for it, also when that changes.
token = interrupt.Token()
limit = shell._limit(0, token)
check("in front of somebody it is short", limit() == shell.DEFAULT_TIMEOUT and shell._limit(9999, token)() == shell.MAX_TIMEOUT)
token.background = True
check("moved to the background it has an hour", limit() == 3600 and shell._limit(9999, token)() == 9999)

for command in ("sleep 30; gh run view 5", "cd x && sleep 15 && gh run list", "for i in $(seq 1 45); do gh run view 5; sleep 10; done", "sleep 60",
                "while true; do\n x\n sleep 1m\ndone"):
    check(f"this checks again and again: {command!r}", shell._polls(command))
for command in ("sleep 5; ls", "for i in 1 2 3; do curl localhost && break; sleep 1; done", "npm start & sleep 3; curl localhost",
                "cat > a.sh <<'E'\nsleep 60; ls\nE", "grep 'sleep 30' x", "echo sleep 30"):
    check(f"this does not: {command!r}", not shell._polls(command))

if FAILS:
    print(f"\n{len(FAILS)} check(s) failed: " + ", ".join(FAILS))
    sys.exit(1)
print("\nall background checks passed")
