"""When a chat is compacted by itself, as the person sets it.

Three settings in config.json, the same in every chat: `compact` for the first time in a chat,
`compact_again` for the times after that, and `compact_keep` for how much of the recent end stays
as it was. What they come to for a model is worked out in `handler/agent/compact.py`.
"""
import math

from handler import config
from handler.agent import compact

# What a frontend calls each of them, and what it is when nobody has set it.
KEYS = {"first": ("compact", "auto"), "again": ("compact_again", "same"), "keep": ("compact_keep", "auto")}

SIZES = (100_000, 150_000, 200_000, 250_000, 300_000, 400_000, 500_000, 600_000, 800_000)
KEEPS = (20_000, 50_000, 100_000, 150_000, 200_000)
# Under this the instructions and the tools fill it on their own, and every reply would compact.
LEAST = 20_000
LEAST_SHARE = 0.10
LEAST_KEPT = 5_000


def size(text: str) -> float:
    """`400k`, `250000`, `40%` as a number. 0 when it is none of those.

    A share comes back under 1 and a count over it, which is how the config tells them apart.
    """
    s = (text or "").strip().lower().replace("_", "").replace(",", "")
    try:
        if s.endswith("%"):
            v = float(s[:-1]) / 100
            return v if 0 < v < 1 else 0
        mult = 1
        if s.endswith("k"): mult, s = 1_000, s[:-1]
        elif s.endswith("m"): mult, s = 1_000_000, s[:-1]
        v = float(s) * mult
        return v if v >= 1 and math.isfinite(v) else 0
    except ValueError:
        return 0


def limit(text: str) -> float:
    """A size that a chat can be compacted at. ValueError says why it is not one."""
    n = size(text)
    if not n: raise ValueError(f"{text} is not a size. Try 400k, 250000 or 40%.")
    if n < LEAST_SHARE or 1 <= n < LEAST:
        raise ValueError(f"{text} is too small, the chat would be compacted at every reply. Use at least 20k or 10%.")
    return n


def spelled(n) -> str:
    """A number out of the config the way somebody would type it."""
    if n <= 0: return "off"
    if n < 1: return f"{n * 100:.10g}%"
    n = int(n)
    if n % 1_000_000 == 0: return f"{n // 1_000_000}m"
    return f"{n // 1_000}k" if n % 1_000 == 0 else str(n)


def put(key: str, value: str) -> None:
    """Set one of them, for every chat."""
    if key not in KEYS: raise ValueError(f"There is no compaction setting called {key!r}.")
    name, unset = KEYS[key]
    value = (value or "").strip().lower()
    if value == unset: n = None
    elif key == "keep":
        n = size(value)
        if n < 1: raise ValueError(f"{value} is not a number of tokens. Try 50k or 100000.")
        if n < LEAST_KEPT: raise ValueError(f"{value} is too small. Keep at least 5k.")
    else: n = 0 if value == "off" else limit(value)
    config.set_compact(n, name)


def listed(settings: dict, again: bool) -> dict:
    """All of them for a menu. `value` is what is set, `at` the tokens that comes to with this
    model, 0 where it comes to nothing, and `choices` what to offer. `again` is whether this chat
    has been compacted before."""
    cfg = config.current()
    window = config.context_window(settings["provider"], settings.get("model") or "", cfg) or 0
    now = compact.trigger(settings, cfg, again)
    most = compact.kept(now, math.inf)
    at = {"first": compact.trigger(settings, cfg), "again": compact.trigger(settings, cfg, True),
          "keep": compact.kept(now, compact.keep(cfg))}
    fits = {"first": [n for n in SIZES if not window or n < window], "keep": [n for n in KEEPS if not most or n <= most]}
    fits["again"] = fits["first"]
    rows = []
    for key, (name, unset) in KEYS.items():
        n = compact.number(cfg.get(name))
        # With no first time there are none after it.
        if key == "again" and not at["first"] and compact.number(cfg.get("compact")) == 0: continue
        counts = sorted({*fits[key], *([int(n)] if n and n >= 1 else [])})
        shares = [spelled(n)] if n and 0 < n < 1 else []
        rows.append({"key": key, "value": unset if n is None else spelled(n), "at": at[key],
                     "choices": [unset, *shares, *map(spelled, counts), *([] if key == "keep" else ["off"])]})
    return {"rows": rows, "window": window}
