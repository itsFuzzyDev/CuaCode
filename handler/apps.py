"""Which apps the agent may use in the window the person has open, and until when.

Only the answers that were given for longer than one chat, by the app's own identifier. They are
in `apps.json` in the state directory. What is here says nothing about any other permission,
except for what bypass mode does about the apps that are not in it.
"""
import json
import threading
import time

from handler.session import store

# What a person can pick, in seconds. None is for good.
TIMES = {"6 hours": 6 * 3600, "12 hours": 12 * 3600, "24 hours": 24 * 3600, "7 days": 7 * 86400, "Always": None}

# Asked about in every chat, because of what is in them: passwords, and what the Mac allows.
NEVER = ("com.apple.systempreferences", "com.apple.passwords", "com.apple.keychainaccess", "com.1password.", "com.agilebits.",
         "com.bitwarden.", "com.dashlane.", "com.lastpass.", "org.keepassxc.", "me.proton.pass", "in.sinew.enpass", "com.nordpass.", "com.nordsec.nordpass")

_lock = threading.Lock()


def _path(): return store.home() / "apps.json"


def _file() -> dict:
    """All of it. One that is there and cannot be read allows nothing, and has bypass ask."""
    # Not `store.read_json`, which makes no difference between a broken file and none.
    try: kept = json.loads(_path().read_text())
    except FileNotFoundError: return {}
    except (OSError, ValueError): kept = None
    return kept if isinstance(kept, dict) else {"bypass": "ask"}


def _read() -> dict:
    """What still holds."""
    kept, now = _file(), time.time()
    return {i: a for i, a in kept.items() if longer(i) and isinstance(a, dict) and "until" in a
            and (a["until"] is None or isinstance(a["until"], (int, float)) and a["until"] > now)}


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


def _write(kept: dict, to: str):
    # `all` is left out, since it is what a file without it means.
    store.write_json(_path(), {**({"bypass": to} if to == "ask" else {}), **kept})


def allowed(app: str) -> bool: return longer(app) and app in _read()


def allow(app: str, name: str, time_: str):
    if not longer(app): raise ValueError(f"{name} is asked about in every chat")
    lasts = TIMES[time_]
    with _lock: _write({**_read(), app: {"name": name, "until": None if lasts is None else time.time() + lasts}}, bypass())


def forget(app: str):
    with _lock: _write({i: a for i, a in _read().items() if i != app}, bypass())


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
