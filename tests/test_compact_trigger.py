#!/usr/bin/env python3
"""Where a conversation folds when one model's window is not like the others.

`compact` is the global default; `model_params[<model>].compact` is that model's own
answer, so a 300k model behind a bridge that publishes no window need not fold at the
180k default meant for a smaller one.

    python3 tests/test_compact_trigger.py
"""

import os
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="compact-check-")

from handler import compaction, config
from handler.agent import compact

FAILS = []
MODEL = "deepseek-v4.1-flash-free"
SETTINGS = {"provider": "opencode", "model": MODEL}


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


cfg = {
    "compact": 180000.0,
    "providers": {"opencode": {"model_params": {
        MODEL: {"context_window": 300000, "compact": 295000}}}},
}
check("the model's own count wins", compact.trigger(SETTINGS, cfg) == 295000,
      compact.trigger(SETTINGS, cfg))
check("another model keeps the global count",
      compact.trigger({"provider": "openai", "model": "gpt-x"}, cfg) == 180000)
check("the model's own window is reported",
      config.context_window("opencode", MODEL, cfg) == 300000)
check("neither local key is ever bound for the wire",
      "compact" not in config.params_for("opencode", MODEL, cfg)
      and "context_window" not in config.params_for("opencode", MODEL, cfg))

# A window with no count still folds at the ratio that window deserves. The expected
# figure is written out rather than computed from `compact.ratio()`: an assertion
# built out of the code under test passes when the rule itself is wrong, and this
# one is a number a person can check against /context (300k * 0.6822).
window_only = {"providers": {"opencode": {"model_params": {MODEL: {"context_window": 300000}}}}}
check("no count falls back to the window's ratio",
      compact.trigger(SETTINGS, window_only) == 204677,
      compact.trigger(SETTINGS, window_only))

# Zero means never, and a per-model zero must not be read as "unset".
off = {"compact": 180000.0, "providers": {"opencode": {"model_params": {MODEL: {"compact": 0}}}}}
check("a per-model zero turns folding off", compact.trigger(SETTINGS, off) == 0)

# An unset model resolves through the provider, so a per-model count still applies.
resolved = {"providers": {"opencode": {
    "model": MODEL, "model_params": {MODEL: {"compact": 295000}}}}}
check("an unset model still finds its own count",
      compact.trigger({"provider": "opencode"}, resolved) == 295000)

# After the first time a chat starts again from what was kept, so it can have a later limit.
BIG = {"provider": "opencode", "model": "big"}
twice = {"compact": 400000, "compact_again": 475000, "providers": {"opencode": {"model_params": {
    MODEL: {"context_window": 300000, "compact": 295000}, "big": {"context_window": 1000000}}}}}
at = lambda settings, cfg: (compact.trigger(settings, cfg), compact.trigger(settings, cfg, again=True))
check("the times after the first have their own limit", at(BIG, twice) == (400000, 475000), at(BIG, twice))
check("a model with its own count keeps it every time", at(SETTINGS, twice) == (295000, 295000), at(SETTINGS, twice))
check("without one it is the same every time", at(BIG, {**twice, "compact_again": None}) == (400000, 400000))
check("a later limit works over the automatic first one", at(BIG, {**twice, "compact": None}) == (400000, 475000))
check("only the first time", at(BIG, {**twice, "compact_again": 0}) == (400000, 0))
check("off is off, whatever is set for later", at(BIG, {**twice, "compact": 0}) == (0, 0))

# How much of the recent end stays, which never fills what the chat is compacted to.
check("what is kept is what was asked for", compact.kept(400000, 50000) == 50000, compact.kept(400000, 50000))
check("and no more than fits", compact.kept(400000, 1e9) == 144000, compact.kept(400000, 1e9))
talk = [{"t": "user", "text": "word " * 200} for _ in range(400)]
size = compact.tokens(talk)
ends = [compact.plan(talk, size, size - 1, keep)["end"] for keep in (5000, 20000)]
check("keeping more leaves more as it was", ends[1] < ends[0] < len(talk), ends)

# As a menu sets and reads them.
config.save({**config.load(), "providers": twice["providers"]})
rows = lambda again=False: {r["key"]: r for r in compaction.listed(BIG, again)["rows"]}
check("nothing is set at first", [r["value"] for r in rows().values()] == ["auto", "same", "auto"], rows())
check("nothing over the model's window is offered",
      all(compaction.size(c) < 300000 for r in compaction.listed(SETTINGS, False)["rows"] for c in r["choices"]))
compaction.put("first", "400k"); compaction.put("again", "475K"); compaction.put("keep", "50k")
got = rows(True)
check("each is what was typed", [(r["value"], r["at"]) for r in got.values()]
      == [("400k", 400000), ("475k", 475000), ("50k", 50000)], got)
check("a size that is not in the list is in it once it is set", "475k" in got["again"]["choices"], got["again"])
for key, bad in (("first", "banana"), ("first", "4k"), ("again", "2%"), ("first", "inf"), ("keep", "40%"), ("keep", "1k"), ("nope", "400k")):
    try: compaction.put(key, bad)
    except ValueError: refused = True
    else: refused = False
    check(f"{key} refuses {bad}", refused)
check("a refused one changes nothing", rows(True) == got)
compaction.put("first", "off")
check("with no first time there is none after it", "again" not in rows(), rows())
compaction.put("first", "auto"); compaction.put("again", "same"); compaction.put("keep", "auto")
check("all of them can be given back", [r["value"] for r in rows().values()] == ["auto", "same", "auto"], rows())

print()
print("failed:", len(FAILS))
raise SystemExit(1 if FAILS else 0)
