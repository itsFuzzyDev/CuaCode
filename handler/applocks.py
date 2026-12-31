"""One agent in an app at a time, over every CuaCode on this Mac.

Two agents in the same app would move each other's windows and close each other's menus, so
the first one to touch it keeps it until its turn is over. The lock is an `flock`, which the
system drops by itself when a worker dies. A paused turn is still a turn and keeps its apps.
"""
import fcntl, os, re

from handler.session import store

_held = {}          # the app's identifier -> the open file the lock is on


def hold(app: str, name: str, who: str):
    """Keep this app for the turn. Raises, naming the chat that has it, when it is taken."""
    if app in _held: return
    folder = store.home() / "locks"
    folder.mkdir(parents=True, exist_ok=True)
    f = open(folder / (re.sub(r"[^\w.-]+", "_", app) + ".lock"), "a+", encoding="utf-8")
    try: fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        f.seek(0)
        holder = f.read().strip() or "another chat"
        f.close()
        raise RuntimeError(f"{name} is being used by {holder}, and nothing was done. Do another part first, "
                           "or finish and say that this is left") from None
    f.truncate(0)
    f.write(who)
    f.flush()
    _held[app] = f


def release():
    """Let go of every app. Closing the file is what drops its lock."""
    while _held: _held.popitem()[1].close()
