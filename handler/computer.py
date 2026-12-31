"""Whether the agent may use the apps on this computer, and what it is told when a message names it.

It is on when the person has not turned it off and, on a Mac, when macOS allows all it needs. With
part of that missing it is off, and turning it on asks macOS for what is missing.
"""
import json
import platform
import re
import subprocess
import sys
from pathlib import Path

from handler import config, faults, mentions

# What macOS has to allow: what `native/mac/allowed.py` calls it, the name in System Settings, and
# the page it is on there.
NEEDS = {"control": ("Accessibility", "Privacy_Accessibility"),
         "screen": ("Screen & System Audio Recording", "Privacy_ScreenCapture")}
_PROBE = Path(__file__).resolve().parent.parent / "native" / "mac" / "allowed.py"

_fine = False       # macOS allowed all of it once, and the helper says so itself when that ends
_asked = False      # macOS was asked for it because the agent tried


def missing(ask: str = "") -> list:
    """What macOS does not allow yet, of `NEEDS`. With `ask` macOS puts that one to the person."""
    if platform.system() != "Darwin": return []
    try:
        said = subprocess.run([sys.executable, "-I", str(_PROBE), *([ask] if ask else [])], stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, timeout=10, check=True).stdout
        now = json.loads(said)
    except (OSError, ValueError, subprocess.SubprocessError) as e:
        faults.note("asking macOS what it allows", e, "computer use is taken to be allowed, and says so itself if it is not")
        return []
    return [n for n in NEEDS if not now.get(n)]


def state() -> dict:
    """For a settings list: whether it is on, and what macOS has to allow first, for which program."""
    from tools import _mac
    lacks = missing()
    out = {"on": config.computer_use() and not lacks, "missing": [NEEDS[n][0] for n in lacks]}
    return {**out, "who": _mac.terminal()} if lacks else out


def turn(on: bool):
    """On or off, from the settings. Where macOS is in the way it stays off until that is allowed,
    and the person gets the page to do it on, one at a time."""
    config.set_computer_use(on)
    lacks = missing() if on else []
    if lacks:
        missing(ask=lacks[0])
        subprocess.run(["open", f"x-apple.systempreferences:com.apple.preference.security?{NEEDS[lacks[0]][1]}"], capture_output=True, timeout=10)


def refusal(somebody: bool) -> str:
    """Why the agent cannot use an app now, for it to pass on, or "" when it can. The first time,
    and with somebody there to see it, macOS asks the person too."""
    global _fine, _asked
    if not config.computer_use():
        return "The person has turned computer use off, so no app was used. They can turn it on in /settings, Computer use. Files and the shell still work."
    if _fine: return ""
    lacks = missing()
    if not lacks:
        _fine = True
        return ""
    if somebody and not _asked:
        _asked = True
        missing(ask=lacks[0])
    from tools import _mac
    who, pages = _mac.terminal(), " and ".join(NEEDS[n][0] for n in lacks)
    again = f", then open {who} again" if "screen" in lacks else ""
    return (f"Computer use is off, because macOS does not allow it for {who} yet. The person has to allow {who} in System Settings > Privacy & Security > "
            f"{pages}{again}. Tell them; trying again before that changes nothing. Files and the shell still work.")

# Matches "computer use" and requests such as "use my computer". Does not match inside a longer word or
# a path, or where the next word changes the meaning ("use computer vision"). `composer::named` in
# clovi lights up the same words. The tests of both read `rust/fixtures/computer_use.json`.
_NAMED = re.compile(r"""(?<![\w\-/\\])
    (?: computer[ -]use
      | (?:use|using|control|controlling|operate|operating|take[ ]over|take[ ]control[ ]of) [ ]+
        (?: (?:(?:my|the|this|your)[ ]+)? computer | (?:my|this|your)[ ]+ (?:macbook|mac|laptop|pc) )
        (?![ ]+(?:use|vision|science|graphics|algebra|architecture|engineering|networks?|networking|programs?|systems?|names?|models?|games?|address)\b) )
    (?![\w\-/\\]|\.\w|['\u2019]\w)""", re.I | re.X)

HEAD = "Computer use mentioned"
_DO = """which means that you open apps on their computer, look at
their windows and do steps in them. If part of the request is in an app or can be checked in one, use
the app, even if a command would give the same answer. If they ask you not to use apps, do not. If they
only ask a question about computer use, or no app is needed, answer normally."""
_NOTE = f"""{HEAD}

<computer_use>
The user's message mentions computer use, {_DO}
</computer_use>"""
_BEFORE = f"""{HEAD} in the last message

<computer_use>
This message has the task. The user's last message mentions computer use, {_DO}
</computer_use>"""


def mentioned(text: str) -> str:
    """The note for this message, or "" when it does not say it. Words they quote are not theirs."""
    own = "\n".join(line for line in (text or "").splitlines() if not line.startswith(">"))
    return _NOTE if _NAMED.search(own) else ""


def note(text: str, records: list[dict]) -> str:
    """The same for a message that starts a turn, which can be the task for the one before it."""
    return mentioned(text) or (_BEFORE if mentions.waits(records, HEAD) else "")


# How many apps a compaction lists.
KEPT_MOST = 10


def kept(spoken: list[str], still: list[str], calls) -> tuple[str, list[str]]:
    """What a chat still knows about computer use once it is compacted, and the apps it used, newest
    first. `calls` has each call with its result."""
    parts, apps = [], {}
    if said := mentions.carried(spoken, still, _NAMED, "computer use"): parts.append(said)
    for call, result in calls:
        name = str((call.get("args") or {}).get("app") or "")
        if call.get("name") not in ("app_open", "look", "act") or not name or "error" in result: continue
        name = Path(name).name.removesuffix(".app")
        apps.pop(name.lower(), None)
        apps[name.lower()] = name
    names = list(reversed(apps.values()))[:KEPT_MOST]
    if names: parts.append(f"Apps you used, newest first: {', '.join(names)}. Look at one again before you do steps in it.")
    return "\n\n".join(parts), names
