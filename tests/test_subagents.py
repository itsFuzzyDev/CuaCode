#!/usr/bin/env python3
"""What the person sets about subagents, and that the agent hears of it once.

Run: python3 tests/test_subagents.py
"""
import json
import os
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="cuacode-subagents-")

from handler import subagents


def test_they_are_named_where_clovi_lights_them_up():
    for text, marked in json.loads((ROOT / "rust/fixtures/subagents.json").read_text()):
        assert [m.group() for m in subagents._NAMED.finditer(text)] == marked, text
    assert subagents.mentioned("use subagents") and not subagents.mentioned("> use subagents\n\nwhat is this?")


def test_a_chat_is_told_once_and_again_after_a_change_or_a_compaction():
    chat = [{"role": "user", "content": "hello"}]
    assert subagents.changed(chat) == "", "the instructions say what is so at first"
    subagents.step("maximum")
    note = subagents.changed(chat)
    assert "more than 6 running" in note
    chat.append({"role": "user", "content": [{"type": "text", "text": "go on\n\n" + note}]})
    chat.append({"role": "assistant", "content": "ok"})
    assert subagents.changed(chat) == ""
    subagents.step("use")
    assert "Use them often" in subagents.changed(chat)
    assert "Use them often" in subagents.changed([{"role": "user", "content": "a summary"}])
    # Back where it began, a chat that was told something else has to hear it.
    for key, choices in subagents.CHOICES.items():
        while subagents.read()[key] != choices[0]: subagents.step(key)
    assert subagents.changed(chat) and not subagents.changed(chat[:1])


def test_a_setting_nobody_knows_is_as_it_was_at_first():
    path = Path(os.environ["CUACODE_HOME"]) / "config.json"
    for kept in ("many", {"maximum": 99, "use": ["x"]}, {"count": 6}, None):
        path.write_text(json.dumps({**json.loads(path.read_text()), "subagents": kept}))
        assert subagents.read() == {"maximum": 4, "use": "balanced"}, kept


if __name__ == "__main__":
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            test()
            print("ok", name)
