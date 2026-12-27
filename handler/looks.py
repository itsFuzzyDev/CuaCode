"""How the agent looks on the person's screen: its cursor, and what it says when it starts.

The person's choices, kept in `looks.json` in the state directory and the same in every chat.
What each one is in points and colours is the Mac helper's to say (`native/mac/Cursor.swift`).
"""
import threading

from handler.session import store

# What there is to choose from, in the order they go round. The first is what a setting is until
# somebody changes it.
CHOICES = {
    "cursor_size": ("medium", "large", "extra large", "small"),
    "cursor_color": ("blue", "purple", "pink", "orange", "green"),
    "announce": ("on", "off"),
}

_lock = threading.Lock()


def _path(): return store.home() / "looks.json"


def read() -> dict:
    """All of them. One that is missing or is not a choice is as it was at first."""
    try: kept = store.read_json(_path())
    except (OSError, ValueError): kept = {}
    if not isinstance(kept, dict): kept = {}
    return {k: kept[k] if kept.get(k) in all_ else all_[0] for k, all_ in CHOICES.items()}


def step(key: str) -> dict:
    """Turn one of them on to its next choice. Returns all of them."""
    if key not in CHOICES: raise ValueError(f"There is no setting called {key!r}.")
    with _lock:
        now, all_ = read(), CHOICES[key]
        now[key] = all_[(all_.index(now[key]) + 1) % len(all_)]
        store.write_json(_path(), now)
    return now
