#!/usr/bin/env python3
"""What `/context` and `/usage` show adds up, whichever provider's shapes it is read from.

    python3 tests/test_pages.py
"""
import sys
from datetime import datetime, timezone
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


def report(used, window, calibrated=True):
    return {"used": used, "window": window, "calibrated": calibrated, "chat": [{"label": "Thinking", "tokens": used - 100}],
            "parts": [{"key": "messages", "label": "Messages", "tokens": used - 100, "count": 3},
                      {"key": "memory", "label": "Memory list", "tokens": 100}],
            "sections": [{"key": "memory", "count": 180}]}


said = lambda rows: [r["say"] for r in rows if "say" in r]
rows = context.page(report(100_000, 1_000_000), 400_000)
assert said(rows)[:2] == ["100k of 1m tokens used, 10%", "Compacts automatically at 400k, 300k from now."], said(rows)
assert rows[1]["mark"] == 0.4
assert "Memory list, 180 memories" in [r.get("row") for r in rows], rows
assert "Over the 400k" in said(context.page(report(500_000, 1_000_000), 400_000))[1]
assert "is off" in said(context.page(report(500_000, 1_000_000), 0))[1]
# No window is no meter, and an estimate says that it is one.
bare = context.page(report(5_000, 0, calibrated=False), 0)
assert not any("meter" in r for r in bare) and said(bare)[0].startswith("About "), bare

day = datetime.now(timezone.utc).date().isoformat()
spent = {"in": 1000, "out": 100, "rounds": 2, "peak": 600, "secs": 4.0}
rep = usage.rollup(0, metas=[{"id": "x", "title": "fix it", "usage": {**spent, "models": {"m": spent}, "days": {day: spent}}}, {"id": "y"}])
rep["session"] = spent
rows = usage.page(rep)
names = [r.get("head") or r.get("row") for r in rows]
assert names[0] == "This chat" and "Today" in names and "fix it" in names and "m" in names, names
assert sum(1 for r in rows if r.get("bar") == 0) == 13, "a day with nothing in it is still a day"
assert said(rows)[-1] == "1 chat recorded no usage and is not counted."
nothing = usage.page({**usage.rollup(0, metas=[]), "session": {}})
assert said(nothing) == ["Nothing has been counted yet."], nothing
# ---- the accounts, off each provider's documented answer. Nothing here is asked of anyone.
now = datetime(2026, 12, 26, 10, 0, tzinfo=timezone.utc)
assert account._in("2026-12-26T13:02:00Z", now) == "resets in 3h 02m"
assert account._in("2026-12-28T00:00:00Z", now) == "resets in 1d 14h"
assert account._in("soon", now) == "" and account._in("2026-12-26T09:00:00Z", now) == "resets now"
told = lambda rows: [(r["row"], r["value"], r["tone"]) for r in rows]
assert told(account._ollama({"included": {"session": {"remaining_percent": 96.07, "resets_at": ""}, "weekly": {"remaining_percent": 12}},
                             "purchased": {"balance_usd": 0}})) == [("Session limit", "4% used", "chat"), ("Weekly limit", "88% used", "warn")]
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
assert heads == ["Your DeepSeek account", "Your Ollama account"], heads
assert "secret" not in str(rows) and "could not be reached" in str(rows), rows
assert sum("ollama" in u for u in asked) == 1, "asked once a minute at most"
account._key = lambda name: "k" if name == "ollama" else ""
assert account.standing("ollama") is None, "a good answer is not asked for again"
assert "openai has no account figures" in str(account.page("openai"))
print("pages: ok")
