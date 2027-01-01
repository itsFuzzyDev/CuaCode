#!/usr/bin/env python3
"""What `/context` and `/usage` show adds up, whichever provider's shapes it is read from.

    python3 tests/test_pages.py
"""
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from handler import account, context, usage

SUMMARY = "<compacted>\n" + "what happened before " * 40 + "\n</compacted>"
NOTE = "2 related chats found\n\n<recall-sessions>\n" + "- one\n" * 60 + "</recall-sessions>"
ASKED = "please fix the build " * 10

OPENAI = [
    {"role": "user", "content": SUMMARY + "\n\n" + ASKED + "\n\n" + NOTE},
    {"role": "assistant", "content": "On it. " * 20, "reasoning": "hm " * 200,
     "tool_calls": [{"id": "call_0", "function": {"name": "shell", "arguments": '{"command": "npm test"}'}}]},
    {"role": "tool", "tool_call_id": "call_0", "content": "line\n" * 300},
    # Ids are used again every round, and each answers the call before it.
    {"role": "assistant", "content": "", "tool_calls": [
        {"id": "call_0", "function": {"name": "file", "arguments": '{"action": "read"}'}}]},
    {"role": "tool", "tool_call_id": "call_0", "content": "code\n" * 500},
]
ANTHROPIC = [
    {"role": "user", "content": [{"type": "text", "text": SUMMARY + "\n\n" + ASKED + "\n\n" + NOTE}]},
    {"role": "assistant", "content": [{"type": "thinking", "thinking": "hm " * 200}, {"type": "text", "text": "On it. " * 20},
                                      {"type": "tool_use", "id": "a", "name": "shell", "input": {"command": "npm test"}}]},
    {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "line\n" * 300}]},
    {"role": "assistant", "content": [{"type": "tool_use", "id": "b", "name": "file", "input": {"action": "read"}}]},
    {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "b", "content": "code\n" * 500}]},
]
for shape in (OPENAI, ANTHROPIC):
    parts = context.chat_parts(shape)
    assert set(parts) == {"Summary of older messages", "Your messages", "Notes and skills added for it", "Thinking",
                          "Replies", "Commands and edits it wrote", "Command output", "Files it read and changed"}, parts
    assert max(parts, key=parts.get) == "Files it read and changed", parts
    assert parts["Your messages"] < context.tokens(ASKED) + 20, parts

shares = context._shares(context.chat_parts(OPENAI), 10_000)
assert abs(sum(s["tokens"] for s in shares) - 10_000) < 10 and shares == sorted(shares, key=lambda s: -s["tokens"])


said = lambda rows: [r["say"] for r in rows if "say" in r]
rep = {"used": 128_000, "window": 200_000, "calibrated": True, "sections": [],
       "chat": [{"label": k, "tokens": n} for k, n in (("Files it read and changed", 50_000), ("Web pages", 20_000), ("Replies", 6_000),
                                                       ("MCP results", 5_000), ("Your messages", 4_000), ("Results from x", 3_000))],
       "parts": [{"key": "messages", "label": "Messages", "tokens": 88_000, "count": 9}, {"key": "images", "label": "Images", "tokens": 9_000, "count": 6},
                 *({"key": k, "label": k, "tokens": n} for k, n in (("tools", 12_000), ("system", 8_000), ("instructions", 6_000),
                                                                    ("skills", 2_000), ("memory", 1_500), ("mcp", 1_500)))]}
rows = context.page(rep, 160_000)
# The chat and the setup are apart, every token is in one row, and each row is a part of the
# bar in its own colour.
assert [(r["head"], r["value"]) for r in rows if "head" in r] == [("This chat", "97k"), ("Setup", "31k")], rows
parts = [(r["row"], r["value"]) for r in rows if r.get("swatch")]
assert parts == [("Files", "50k"), ("Other tools", "28k"), ("Messages", "10k"), ("Images", "9k"),
                 ("tools", "12k"), ("system", "8k"), ("instructions", "6k"), ("skills", "2k"), ("Other", "3k")], parts
tones = [r["tone"] for r in rows if r.get("swatch")]
assert [tone for _, tone in rows[1]["meter"]] == tones and len(set(tones)) == len(tones), rows
assert abs(sum(n for n, _ in rows[1]["meter"]) - 0.64) < 0.001 and rows[1]["mark"] == 0.8, rows
# What it says follows how close it is to where it compacts, or to the end when it does not.
def mood(used, compact_at, window=200_000):
    rows = context.page({**rep, "used": used, "window": window}, compact_at)
    return rows[0]["say"], rows[0]["tone"], rows[0].get("right", ""), next(t for t in said(rows)[1:] if "unknown" not in t)
assert mood(40_000, 160_000) == ("Plenty of room", "good", "40k of 200k, 20%", "120k until it compacts")
assert mood(128_000, 160_000) == ("Filling up", "strong", "128k of 200k, 64%", "32k until it compacts")
assert mood(150_000, 160_000)[:2] == ("Almost full", "warn")
assert mood(170_000, 160_000)[0::3] == ("Full", "Compacts before the next reply")
assert mood(90_000, 0)[0::3] == ("Plenty of room", "Auto-compact is off")
assert mood(5_000, 0, window=0) == ("5k used", "strong", "", "Auto-compact is off")
bare = context.page({**rep, "window": 0, "calibrated": False}, 0)
assert not any("meter" in r for r in bare) and said(bare)[:2] == ["About 128k used", "Context size unknown"], bare
assert context.page({**rep, "calibrated": False}, 0)[0]["right"] == "about 128k of 200k, 64%"
assert "Cache" in said(context.page(rep, 160_000, "Cache lasts about 4 minutes more"))[-1]
# Every label a chat is counted under has a kind here or is a tool's result.
known = {label for _, labels in context.KINDS.values() for label in labels}
assert set(context.chat_parts(OPENAI)) <= known, set(context.chat_parts(OPENAI)) - known

# The biggest things are by what they were on, asked and answered, and every time counts.
for shape in (OPENAI, ANTHROPIC):
    big = context.biggest(shape, 1000)
    assert [b["label"] for b in big] == ["file", "npm test"] and big[0]["tokens"] > big[1]["tokens"] > 0, big
again = [m for n in range(3) for m in ({"role": "assistant", "tool_calls": [{"id": "c", "function": {"name": "file", "arguments": '{"action": "read", "path": "/a/b/src/draw.rs"}'}}]},
                                       {"role": "tool", "tool_call_id": "c", "content": "code " * 500})]
assert [(b["label"], b["times"]) for b in context.biggest(again, 1000)] == [("src/draw.rs", 3)] and context.biggest([], 0) == []
assert context.biggest(again, 1000)[0]["tokens"] == 1000, "all of the chat is that file"
assert len(context._about("shell", {"command": "x" * 99})) == 40 and context._about("look", "not json") == "look"
rows = context.more({"biggest": context.biggest(again, 1000), "sections": [{"key": "memory", "noun": "memory", "count": 32}, {"key": "mcp", "noun": "server", "count": 1},
                                                                          {"key": "skills", "noun": "skill", "count": 0}]})
assert (rows[1]["row"], rows[1]["value"], rows[1]["note"]) == ("src/draw.rs", "1k", "3 times") and "32 memories, 1 MCP server" in said(rows)[0], rows
assert context.more({"biggest": [], "sections": []}) == []

now = datetime.now(timezone.utc)
day = lambda ago: (now - timedelta(days=ago)).date().isoformat()
# Only what was new counts, and the cached part is not that.
spent = {"in": 1000, "out": 100, "cache": 800, "rounds": 2, "peak": 600, "secs": 4.0}
assert usage.fresh(spent) == 300 and usage.fresh({"in": 5, "out": 1}) == 6
models = {"a m1": spent, "b m1": spent, "a m2": spent, "a m3": spent, "m4": spent}
metas = [{"id": str(n), "title": f"chat {n}", "usage": {**spent, "out": 100 * n, "peak": 900 - n, "models": models, "days": {day(0): spent}}} for n in range(1, 6)]
rep = {**usage.rollup(0, metas=metas), "session": spent}
rows = usage.page(rep)
assert rows[0] == {"stats": [["This chat", "300"], ["Today", "1.5k"], ["7 days", "1.5k"]], "spark": [0, 0, 0, 0, 0, 0, 1]}, rows
assert [(r["row"], r["value"]) for r in rows if "row" in r] == [
    ("m1", "40%"), ("m2", "20%"), ("Others", "40%"), ("chat 5", "700"), ("chat 4", "600"), ("chat 3", "500")], rows
mine = {**spent, "think": 50, "est": True}
rows = usage.more({**rep, "session": mine, "total": {**rep["total"], "srcs": {"explore": spent, "namer": {"in": 10}}}})
told = {r["row"]: r["value"] for r in rows if "row" in r}
assert [told[k] for k in ("Requests", "From cache", "Thinking", "Speed", "Largest context", "Explore", "Chat names", "Today")] == [
    "2", "80%", "~50%", "25", "600", "300", "10", "1.5k"], told
assert sum(1 for r in rows if r.get("bar") == 0) == 6, "a day with nothing in it is still a day"
assert usage.more({**usage.rollup(0, metas=[]), "session": {}}) == []
for build in ({}, {"cache": 0}):
    assert said(usage.page({**usage.rollup(0, metas=[]), "session": build})) == ["No usage yet"]
# Today is said against the days before it, once there are enough of them.
assert usage._mood(10, [100, 0, 100]) == ("", "")
assert usage._mood(10, [100, 0, 100, 100]) == ("Quiet day so far", "usually 100 a day")
assert [usage._mood(n, [100] * 3)[0] for n in (0, 90, 200)] == ["Nothing yet today", "A usual day", "Busy day"]
# ---- the accounts, off each provider's documented answer. Nothing here is asked of anyone.
now = datetime(2026, 12, 26, 10, 0, tzinfo=timezone.utc)
assert account._in("2026-12-26T13:02:00Z", now) == "resets in 3h 02m"
assert account._in("2026-12-28T00:00:00Z", now) == "resets in 1d 14h"
assert account._in("soon", now) == "" and account._in("2026-12-26T09:00:00Z", now) == "resets now"
told = lambda rows: [(r["row"], r["value"], r["tone"]) for r in rows]
assert told(account._ollama({"included": {"session": {"remaining_percent": 96.07, "resets_at": ""}, "weekly": {"remaining_percent": 12}},
                             "purchased": {"balance_usd": 0}})) == [("Session", "4% used", "chat"), ("Weekly", "88% used", "warn")]
assert told(account._ollama({"included": {"balance_usd": 72.5, "allowance_usd": 100}, "purchased": {"balance_usd": 25}})) == [
    ("Included credits", "$72.50 of $100.00 left", "chat"), ("Credits you bought", "$25.00 left", "chat")]
assert told(account._openrouter({"data": {"limit": 100, "limit_remaining": 74.5, "limit_reset": "monthly", "usage_daily": 1.5}})) == [
    ("Limit on this key", "$74.50 of $100.00 left", "chat"), ("Spent today", "$1.50", "chat")]
assert told(account._openrouter({"data": {"limit": None, "usage_daily": 0}})) == [("Spent today", "$0.00", "chat")]
assert told(account._deepseek({"balance_infos": [{"currency": "CNY", "total_balance": "110.00"}]})) == [("Balance", "¥110.00 left", "chat")]
assert told(account._synthetic({"subscription": {"limit": 135, "requests": 27, "renewsAt": ""}})) == [("Requests", "27 of 135 used", "chat")]

asked = []
account._key = lambda name: {"ollama": "k", "deepseek": "secret"}.get(name, "")
def get(url, key):
    asked.append(url)
    if "deepseek" in url: raise OSError(f"no route, and {key} must not be shown")
    return {"included": {"session": {"remaining_percent": 50}}}
account._get = get
assert "Checking" in str(account.standing("deepseek"))
for _ in range(2): rows = account.page("deepseek")
heads = [r["head"] for r in rows if "head" in r]
assert heads == ["DeepSeek", "Ollama"], heads
assert "secret" not in str(rows) and "could not be reached" in str(rows), rows
assert sum("ollama" in u for u in asked) == 1, "asked once a minute at most"
account._key = lambda name: "k" if name == "ollama" else ""
assert account.standing("ollama") is None, "a good answer is not asked for again"
assert "openai" not in str(account.page("openai")), "nothing is said of one that cannot be read"
for left, note in ((100, "plenty left"), (30, None), (10, "running low"), (0, "all used")):
    account._kept.clear()
    account._get = lambda url, key: {"included": {"session": {"remaining_percent": 90}, "weekly": {"remaining_percent": left}}}
    assert account.page("ollama")[0].get("note") == note and account.page("ollama")[0]["tone"] == ("warn" if left < 20 else "strong"), (left, account.page("ollama"))
print("pages: ok")
