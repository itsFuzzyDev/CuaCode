"""Which apps the agent may use in the window the person has open, and until when, and which it
may never use.

Only what holds for longer than one chat, by the app's own identifier. It is in `apps.json` in the
state directory. What is here says nothing about any other permission, except for what bypass mode
does about the apps that are not in it. A blocked app is refused in every mode.
"""
import json
import plistlib
import re
import threading
import time
from pathlib import Path
from xml.parsers.expat import ExpatError

from handler.session import store

# What a person can pick, in seconds. None is for good.
TIMES = {"6 hours": 6 * 3600, "12 hours": 12 * 3600, "24 hours": 24 * 3600, "7 days": 7 * 86400, "Always": None}

# Asked about in every chat, because of what is in them: passwords, and what the Mac allows.
NEVER = ("com.apple.systempreferences", "com.apple.passwords", "com.apple.keychainaccess", "com.1password.", "com.agilebits.",
         "com.bitwarden.", "com.dashlane.", "com.lastpass.", "org.keepassxc.", "me.proton.pass", "in.sinew.enpass", "com.nordpass.", "com.nordsec.nordpass")

_lock = threading.Lock()


def _path(): return store.home() / "apps.json"


def _load():
    """All of it, or None for one that is there and cannot be read."""
    # Not `store.read_json`, which makes no difference between a broken file and none.
    try: kept = json.loads(_path().read_text())
    except FileNotFoundError: return {}
    except (OSError, ValueError): return None
    return kept if isinstance(kept, dict) and isinstance(kept.get("blocked", {}), dict) else None


def _file() -> dict:
    """All of it. One that cannot be read allows nothing, and has bypass ask."""
    kept = _load()
    return {"bypass": "ask"} if kept is None else kept


def _read() -> dict:
    """What still holds."""
    kept, now = _file(), time.time()
    no = {i.lower() for i in kept.get("blocked", {})}
    return {i: a for i, a in kept.items() if i != "blocked" and i.lower() not in no and longer(i) and isinstance(a, dict) and "until" in a
            and (a["until"] is None or isinstance(a["until"], (int, float)) and a["until"] > now)}


def blocked() -> dict:
    """The apps that are never used: the name of each by its identifier."""
    return {i: (a.get("name") if isinstance(a, dict) else "") or i for i, a in _file().get("blocked", {}).items()}


def refusal(app: str, name: str) -> str:
    """Why this app may not be used at all, for the agent to pass on, or "" when it may be asked about."""
    if _load() is None: return _unreadable()
    if app and app.lower() in {i.lower() for i in blocked()}:
        return (f"The person has blocked {name}, so nothing was done. Do not reach it another way, such as with the shell. "
                "Go on without it, or say that this is left. Only they can unblock it, in /settings, Computer use, Apps it can use.")
    return ""


def _unreadable() -> str: return f"{_path()} cannot be read, so it is not known which apps are blocked, and no app is used. The person has to correct it or delete it."


def in_command(command: str) -> str:
    """The name of the blocked app that a shell command opens or controls, or "".

    It finds the plain ways: `open -a`, `osascript`, and the app's own program. A command written to
    hide the name gets past it, so this keeps an agent from going around a block and is no sandbox."""
    for app, name in blocked().items():
        n, end = re.escape(name).replace("\\ ", r"\\?\s"), r"(?=[\\\"'\s;&|)]|$)"
        ways = (rf"\bopen\b[^|;&\n]*?\s-\w*a\s*[\\\"']*{n}{end}",
                rf"\bopen\b[^|;&\n]*[/\s\"']{n}\.app\b",
                rf"(?:^|[/\s\"']){n}\.app/Contents/MacOS/",
                rf"\b(?:app|application|process)[\s(]+[\\\"']+{n}(?:\.app)?[\\\"']",
                rf"\b(?:open|osascript)\b[\s\S]*(?<![\w.]){re.escape(app)}(?![\w.-])")
        if any(re.search(way, command, re.I) for way in ways): return name
    return ""


def longer(app: str) -> bool:
    """Whether this app can be allowed for more than one chat."""
    return bool(app) and not app.lower().startswith(NEVER)


def bypass() -> str:
    """What bypass mode does about an app that is not allowed here: `all` uses it, and `ask` asks
    about it as every other mode does."""
    return "ask" if _file().get("bypass") == "ask" else "all"


def set_bypass(to: str):
    if to not in ("all", "ask"): raise ValueError("Choose all or ask.")
    with _lock: _write(_read(), to)


def _write(kept: dict, to: str, no: dict = None):
    # Written over, the blocks in it would be gone without a word.
    if _load() is None: raise ValueError(_unreadable())
    no = _file().get("blocked", {}) if no is None else no
    # `all` is left out, since it is what a file without it means.
    store.write_json(_path(), {**({"bypass": to} if to == "ask" else {}), **({"blocked": no} if no else {}), **kept})


def allowed(app: str) -> bool: return longer(app) and app in _read()


def allow(app: str, name: str, time_: str):
    if not longer(app): raise ValueError(f"{name} is asked about in every chat")
    if app.lower() in {i.lower() for i in blocked()}: raise ValueError(f"{name} is blocked. Unblock it first.")
    lasts = TIMES[time_]
    with _lock: _write({**_read(), app: {"name": name, "until": None if lasts is None else time.time() + lasts}}, bypass())


def block(app: str, name: str):
    """Never use this app again, whatever it was allowed before."""
    if not app: raise ValueError("Say which app.")
    with _lock: _write({i: a for i, a in _read().items() if i.lower() != app.lower()}, bypass(), {**_file().get("blocked", {}), app: {"name": name or app}})


def forget(app: str):
    """Keep nothing about this app: it is asked about again, whether it was allowed or blocked."""
    with _lock: _write({i: a for i, a in _read().items() if i != app}, bypass(), {i: a for i, a in _file().get("blocked", {}).items() if i != app})


def _left(until) -> str:
    if until is None: return "always"
    minutes = max(1, round((until - time.time()) / 60))
    for size, word in ((1440, "day"), (60, "hour"), (1, "minute")):
        if minutes >= size:
            n = round(minutes / size)
            return f"{n} {word}{'' if n == 1 else 's'} left"


def listed() -> list:
    rows = [{"id": i, "name": a.get("name") or i, "left": _left(a["until"])} for i, a in _read().items()]
    return sorted(rows, key=lambda r: r["name"].lower())


def listed_blocked() -> list:
    return sorted(({"id": i, "name": n} for i, n in blocked().items()), key=lambda r: r["name"].lower())


def at(path) -> str:
    """The identifier of the app at this path, or "" where there is none."""
    path = Path(path).expanduser()
    # An iPhone app is wrapped in a folder of its own.
    for info in (path / "Contents" / "Info.plist", *path.glob("Wrapper/*.app/Info.plist")):
        try: return str(plistlib.loads(info.read_bytes()).get("CFBundleIdentifier") or "")
        except (OSError, ValueError, AttributeError, plistlib.InvalidFileException, ExpatError): continue
    return ""


def installed() -> list:
    """Every app on this Mac that can be allowed or blocked, by name. `longer` is whether it can be allowed."""
    found = {}
    folders = [Path(d) for d in ("/Applications", "/System/Applications")] + [Path.home() / "Applications"]
    paths = [Path("/System/Library/CoreServices/Finder.app")]
    for folder in folders:
        # In a folder of its own too, such as Utilities.
        for path in (*folder.glob("*.app"), *(p for p in folder.glob("*/*.app") if p.parent.suffix != ".app")): paths.append(path)
    for path in paths:
        if app := at(path): found.setdefault(app, {"id": app, "name": path.stem, "longer": longer(app)})
    return sorted(found.values(), key=lambda r: r["name"].lower())
