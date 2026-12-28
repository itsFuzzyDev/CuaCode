#!/usr/bin/env python3
"""Computer use and subagents are not forgotten when they are named before the task, or put off.

Run: python3 tests/test_mentions.py
"""
import os
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="cuacode-mentions-")

from handler import computer, mentions, subagents


def user(text, **more): return {"t": "user", "text": text, **more}
def recall(text): return {"t": "recall", "text": text}
def call(name): return SimpleNamespace(name=name)


SAID, DONE = {"t": "assistant", "content": "Nice.", "calls": []}, {"t": "assistant", "calls": [{"name": "shell"}]}


def test_the_message_after_one_that_only_named_it_has_the_note():
    for about in (computer, subagents):
        named = about.mentioned("computer use and subagents are so cool")
        chat = [user("so cool"), recall(named), SAID, {"t": "end"}, user("find flights")]
        note = about.note("find flights", chat)
        assert note and note != named and note.startswith(about.HEAD)
        # Once, and not when the first message was the task.
        assert not about.note("and hotels", [*chat, recall(note), SAID, user("and hotels")])
        assert not about.note("thanks", [user("do it"), recall(named), DONE, {"t": "tool"}, SAID, user("thanks")])
        assert not about.note("hi", [user("hi")]) and not about.note("hi", [])
        # What this message says itself comes first.
        assert about.note("no computer use, no subagents", chat) == named


def test_what_is_put_off_is_asked_for_again_until_it_is_used():
    for about, used, other in ((subagents, "child", "act"), (computer, "app_open", "child")):
        named = about.mentioned("computer use and subagents")
        for told in (named, [{"type": "text", "text": "go\n\n" + named}]):
            waiting = mentions.Unused(told)
            due = [bool(waiting.after([call("shell"), call(other)])) for _ in range(9)]
            assert due == [False, True] * mentions.REMINDERS + [False] * 3, due
            waiting = mentions.Unused(told)
            assert not any(waiting.after([call(name)]) for name in (used, "shell", "shell", "shell"))
    # Named while it works, from then on.
    waiting = mentions.Unused("find flights")
    assert not any(waiting.after([call("shell")]) for _ in range(4))
    waiting.hear(subagents.mentioned("also subagents"))
    assert [bool(waiting.after([call("shell")])) for _ in range(2)] == [False, True]


if __name__ == "__main__":
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            test()
            print("ok", name)
