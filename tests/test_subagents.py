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

from handler import config, models, subagents
from handler.agent import providers
from tools.child import main as child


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


def test_the_agent_is_told_the_models_the_person_listed():
    chat = [{"role": "user", "content": "hello"}]
    first = {"maximum": 4, "use": "balanced"}
    blank = config.blank()["subagents"]
    assert blank == {**first, "permission": "", "models": [config.NO_MODEL]}
    for models_ in (blank["models"], [], None, "x", ["x"], [{"for": "no model"}]):
        config.save({**config.load(), "subagents": {**first, "models": models_}})
        assert subagents.picks() == [] and subagents.changed(chat) == "", models_
    listed = [{"provider": "ollama", "model": "big", "effort": "high", "for": "hard\ncoding"}, {"model": "small", "effort": "huge"}, *blank["models"]]
    config.save({**config.load(), "subagents": {**first, "models": listed}})
    note = subagents.changed(chat)
    assert "  - provider ollama, model big, effort high: hard coding\n  - model small\n</subagent_settings>" in note, note
    told = [{"role": "user", "content": note}]
    assert subagents.changed(told) == ""
    # Turning another setting on keeps the list.
    subagents.step("maximum")
    assert config.load()["subagents"]["models"] == listed
    # Told again once the list is gone, because the chat still has it.
    config.save({**config.load(), "subagents": blank})
    assert "big" not in subagents.changed(told) != ""


def test_what_they_may_do_is_the_persons_choice_and_never_yolo():
    keep = lambda kept: config.save({**config.load(), "subagents": kept})
    most = lambda: [subagents.mode_under(chats) for chats in config.MODES]
    for kept in (None, {}, {"permission": ""}, {"permission": None}):
        keep(kept)
        assert subagents.mode() == "" and most() == ["ask", "auto", "bypass", "bypass"], kept
    for chosen in ("ask", "auto", "bypass"):
        subagents.set_mode(chosen)
        assert subagents.mode() == chosen and most() == [chosen] * 4
    subagents.step("use")
    subagents.set_pick(None, {"model": "small"})
    assert subagents.mode() == "bypass", "another setting keeps it"
    for no in ("off", "yolo", "x"):
        try: subagents.set_mode(no)
        except ValueError: assert subagents.mode() == "bypass"
        else: raise AssertionError(no)
    # What nobody can read in the file asks.
    for odd in ("off", "yolo", "Bypas", 1, ["bypass"]):
        keep({"permission": odd})
        assert subagents.mode() == "ask", odd
    keep(config.blank()["subagents"])


def test_the_list_is_changed_a_line_at_a_time():
    config.save({**config.load(), "subagents": {"maximum": 6, "use": "often", "models": [config.NO_MODEL]}})
    kept = lambda: config.load()["subagents"]["models"]
    subagents.set_pick(None, {"provider": "ollama", "model": "big"})
    subagents.set_pick(None, {"model": "small", "for": "reading"})
    subagents.set_pick(0, {"effort": "high", "for": "hard coding", "junk": 1})
    big, small = {"provider": "ollama", "model": "big", "effort": "high", "for": "hard coding"}, {**config.NO_MODEL, "model": "small", "for": "reading"}
    assert kept() == [big, small]
    for line, fields in ((2, {"effort": "low"}), (-1, {"effort": "low"}), ("0", {}), (0, {"effort": "huge"}), (0, {"provider": "nobody"}),
                         (0, {"model": ""}), (None, {"for": "no model"})):
        try: subagents.set_pick(line, fields)
        except ValueError: assert kept() == [big, small], (line, fields)
        else: raise AssertionError((line, fields))
    subagents.set_pick(0, {}, remove=True)
    assert kept() == [small]
    subagents.set_pick(0, {}, remove=True)
    assert kept() == [config.NO_MODEL] and subagents.read() == {"maximum": 6, "use": "often"}


class Host:
    key_env, model_scores, has = "", {"top": 9}, ["glm-5.3", "kimi-k3.2-flash", "top"]
    def setup(self, key): pass
    def models(self): return self.has


class Family:
    def __init__(self): self.started = []
    def parent(self): return {"provider": "host"}
    def spawn(self, task, title, **about):
        self.started.append(about)
        return {"task_id": "t", "child_id": "c", "state": "queued"}


def test_a_model_the_provider_does_not_have_is_refused():
    host, new, family = Host(), providers.new, Family()
    providers.PROVIDERS["host"], providers.new = host, lambda name: host
    ctx = {"children": lambda: family}
    start = lambda **about: child.run({"action": "spawn", "task": "x", "title": "X", **about}, ctx)
    try:
        assert start(model="kimi-k3.2-flsh")["error"] == "host has no model called kimi-k3.2-flsh. Did you mean kimi-k3.2-flash?"
        assert start(model="zzzzzz")["error"] == "host has no model called zzzzzz."
        assert "There is no provider called nobody" in start(provider="nobody", model="top")["error"]
        assert not family.started
        assert start(model="kimi-k3.2-flash")["state"] == start()["state"] == "queued"
        # No answer, or only the shortlist that ships with CuaCode, refuses nothing.
        for host.has in (None, [], ["top"]): assert "error" not in start(model="new-one"), host.has
        assert len(family.started) == 5
    finally:
        providers.new = new
        del providers.PROVIDERS["host"]


if __name__ == "__main__":
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            test()
            print("ok", name)
