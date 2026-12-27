#!/usr/bin/env python3
"""What the launcher says when a name is wrong, checked on the names people get wrong.

The bug this pins: `cuacode schulder` printed `no such frontend` and stopped. That
says the name was wrong and nothing about what was right, and the command it meant
was four edits away letter for letter -- a guess by edit distance alone would have
missed the one misspelling that started this. The threshold is the other half: a name
that shares letters with nothing (`zzz`) has to come back with no guess at all, or the
suggestion is noise on every typo.

    python3 tests/test_launcher.py
"""

import io, sys
from contextlib import redirect_stderr
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from handler import launcher as l

FAILS = []


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


# The table run.sh hands over, in the order it writes it.
CMDS = ("clovi\tchat in a terminal\nquik\tchat in a smaller one\ncuacode\tchat in a window\nfastrs\tthe older one\n"
        "doctor\twhat this build is\nschedule\tagents on a clock\n--usage\twhat it cost\n--list\tthis list")
NAMES = [n for n, _ in l.table(CMDS)]


def guess(typed):
    return l.nearest(typed, NAMES)


# 1. The table survives the trip through the environment.
rows = l.table(CMDS)
check("every name is read back", [n for n, _ in rows] == NAMES, rows)
check("and what it does comes with it", dict(rows)["schedule"] == "agents on a clock", rows)
check("a blank line is not a command", l.table("\n\nquik\tone\n\n") == [("quik", "one")])

# 2. The misspellings that matter, in the shapes a keyboard actually produces.
check("the one that started this: schulder", guess("schulder") == "schedule", l.distance("schulder", "schedule"))
check("spelled the way it sounds", guess("shecdule") == "schedule")
check("one letter off", guess("docter") == "doctor")
check("two letters the wrong way round", guess("lsit") == "--list", guess("lsit"))
check("the dashes dropped, which nobody types", guess("usag") == "--usage")
check("a half-typed name", guess("sched") == "schedule")
check("and one stopped earlier still names it", guess("doc") == "doctor" and guess("sch") == "schedule",
      (guess("doc"), guess("sch")))
check("the default itself, misspelled", guess("clvoi") == "clovi")
check("and the compact one", guess("qik") == "quik")

# 3. And the names that are not a misspelling of anything get no guess, rather than
#    the least-bad one.
for junk in ("xyz", "zzz", "kwi", "shut", "asdf"):
    check(f"nothing close to {junk}", guess(junk) is None, l.nearest(junk, NAMES))
check("an empty table has nothing to suggest", l.nearest("schulder", []) is None)

# 4. A frame: the cursor's line is the only one marked, and only when colour is on.
rows = l.table(CMDS)
plain = l.paint(rows, 4, 60, color=False)
check("a frame is a line per command", len(plain) == len(rows), plain)
check("with no escapes when colour is off", not any("\x1b" in line for line in plain), plain)
check("and the names line up", plain[0].index("chat") == plain[1].index("chat"), plain[:2])
lit = l.paint(rows, 4, 60, color=True)
check("colour marks one row", sum("\x1b[7m" in line for line in lit) == 1, lit)
check("it marks the cursor's", "\x1b[7m" in lit[4] and "\x1b[7m" not in lit[3], lit[4])
check("a narrow window cuts the line, it does not wrap it",
      all(len(line.replace("\x1b[7m", "").replace("\x1b[0m", "")) <= 20
          for line in l.paint(rows, 0, 20)), l.paint(rows, 0, 20))

# 5. The answer with nobody at the keyboard: the message, the guess, the whole list on
#    stderr, nothing on stdout, and the exit code a usage error gets.
out, err = io.StringIO(), io.StringIO()
import os
saved = os.environ.get("CUACODE_COMMANDS")
os.environ["CUACODE_COMMANDS"] = CMDS
os.environ.pop("CUACODE_RUN", None)     # nothing to exec into: no menu, ever
try:
    with redirect_stderr(err):
        code = l.cli(["schulder"])
finally:
    if saved is None: os.environ.pop("CUACODE_COMMANDS", None)
    else: os.environ["CUACODE_COMMANDS"] = saved
text = err.getvalue()
check("the name that was typed is quoted back", "no command called 'schulder'" in text, text)
check("the guess is offered, with what it does", "Did you mean 'schedule'? agents on a clock" in text, text)
check("every real name is listed", all(n in text for n in NAMES), text)
check("nothing on stdout", not out.getvalue(), out.getvalue())
check("and the exit says nothing ran", code == 2, code)

print()
if FAILS:
    print(f"{len(FAILS)} failed: " + ", ".join(FAILS))
    sys.exit(1)
print("all checks passed")
