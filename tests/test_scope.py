"""A setting can be for one chat or for all of them.

What matters is where a choice ends up: one for this chat never reaches the config file,
one for all chats does, and each chat is sent to what its own screen says it is on.
"""
import json
import os
import sys
import tempfile
import threading

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="scope-check-")
for key in ("OPENAI_API_KEY", "ANTHROPIC_API_KEY"): os.environ.pop(key, None)

from handler import commands, config
from handler.agent import ephemeral
from handler.protocol import Envelope
from handler.worker import Worker

# What a model can do is asked of the provider and written down, which is no choice of anyone's.
config._ask_caps = lambda *a, **k: None


class Pipe:
    terminal_info = {}

    def __init__(self):
        self.sent, self.background = [], threading.Event()

    def send(self, kind, data=None, id_=None): self.sent.append((kind, data or {}))
    def reply(self, env, kind, data=None): self.sent.append((kind, data or {}))
    def cancelled(self): return False


def start(detached=False):
    seen = {"model_caps": {"a1": ["vision"], "a2": ["vision"], "blind": []}, "caps_rev": {"a1": 2, "a2": 2, "blind": 2}}
    json.dump({"active": "anthropic", "effort": "low", "permission": {"mode": "ask", "provider": "openai", "model": "judge"},
               "providers": {"anthropic": {"model": "a1", "api_key": "k", **seen},
                             "openai": {"model": "o1", "api_key": "k"}}}, open(config.path(), "w"))
    config._cache.clear()
    return Worker(Pipe(), detached=detached)


def tell(w, action, **data):
    w.ipc.sent.clear()
    commands._answer(w, Envelope("cmd", "1", {"action": action, **data}), commands.TABLE[action].handler)
    return w.ipc.sent


def on_file():
    cfg = config.load()
    return cfg["active"], config.entry(cfg["active"], cfg).get("model"), cfg["effort"], cfg["permission"]["mode"]


def here(w):
    f = w.settings_fields()
    # What is shown is what is sent.
    assert (w.settings["provider"], w.settings["model"]) == (f["provider"], f["model"])
    return f["provider"], f["model"], f["effort"], f["mode"]


def say(w, text): return list(w.turn(text))


def test_yolo_is_another_name_for_off():
    w = start()
    said = tell(w, "permission.mode", mode="yolo", scope="all")
    assert w.mode == "off" and on_file()[3] == "off", "what is stored is what it was always called"
    assert any("Permissions set to yolo" in str(d.get("token", d)) for _, d in said), said
    assert next(d for _, d in said if d.get("state") == "permission")["mode"] == "off"
    tell(w, "permission.mode", mode="off", scope="all")
    assert w.mode == "off"
    json.dump({**config.load(), "permission": {"mode": "yolo"}}, open(config.path(), "w"))
    config._cache.clear()
    assert config.permission_mode() == "off", "a file that says yolo is read too"


FILE = ("anthropic", "a1", "low", "ask")


def test_for_this_chat_only():
    w = start()
    before = open(config.path()).read()
    tell(w, "provider.set", name="anthropic", model="a2", scope="chat")
    assert w.settings_fields()["own"] == ["model"], "the provider is everyone's"
    sent = tell(w, "provider.use", name="openai", scope="chat")
    assert [d["tone"] for _, d in sent if d.get("state") == "notice"] == ["good"], sent
    tell(w, "session.effort", effort="high", scope="chat")
    tell(w, "permission.mode", mode="bypass", scope="chat")
    assert here(w) == ("openai", "o1", "high", "bypass")
    assert w.settings_fields()["own"] == ["provider", "model", "effort", "mode"]
    assert open(config.path()).read() == before, "it was written down for every chat"
    # Something else being written meanwhile does not take it along.
    config.learn_quirk("openai", "o1", ["top_k"])
    config.set_compact(5000)
    assert on_file() == FILE
    # What a chat starts is on what the chat is on.
    got, _, _ = ephemeral._settings(ephemeral.AgentSpec(name="x"), {})
    assert (got["provider"], got["model"], got["effort"]) == ("openai", "o1", "high")
    assert next(r for r in config.listing() if r["active"])["name"] == "openai"
    # The next message still goes there, and a new chat does not.
    say(w, "/version")
    assert here(w) == ("openai", "o1", "high", "bypass")
    tell(w, "session.new")
    assert here(w) == FILE and w.settings_fields()["own"] == []


def test_for_all_chats():
    w = start()
    tell(w, "provider.use", name="openai", scope="chat")
    tell(w, "session.effort", effort="high", scope="chat")
    # On another provider than everyone, a model for all chats brings that provider along.
    tell(w, "provider.set", name="openai", model="o2", scope="all")
    tell(w, "permission.mode", mode="auto", scope="all")
    assert on_file() == ("openai", "o2", "low", "auto")
    assert here(w) == ("openai", "o2", "high", "auto") and w.settings_fields()["own"] == ["effort"]
    assert config.permission_decider() == ("openai", "judge"), "the mode took who decides with it"
    tell(w, "session.effort", effort="max", scope="all")
    assert on_file()[2] == "max" and w.settings_fields()["own"] == []


def test_a_chat_keeps_its_own_and_follows_the_rest():
    w = start()
    tell(w, "provider.set", name="anthropic", model="a2", scope="chat")
    w.sess.add_user("hello")
    w.sess.commit()
    kept = w.sess.id
    tell(w, "session.new")
    w.sess.add_user("hello")
    w.sess.commit()
    plain = w.sess.id
    # Changed by another window, or by hand.
    cfg = config.load()
    cfg["active"], cfg["effort"] = "openai", "high"
    config.save(cfg)
    sent = say(w, "/version")
    assert here(w) == ("openai", "o1", "high", "ask")
    assert any(d.get("model") == "o1" for kind, d in sent if kind == "status"), "the screen was not told"
    tell(w, "session.load", id=kept)
    assert here(w) == ("anthropic", "a2", "high", "ask")
    tell(w, "session.load", id=plain)
    assert here(w) == ("openai", "o1", "high", "ask")


def test_a_model_that_cannot_see_gets_no_pictures():
    w = start()
    w.sess.add_user("look", images=[{"name": "a.png", "b64": "aGk="}])
    w.sess.commit()
    w.settle()
    w.messages = w.sess.messages()
    assert w.settings["vision"] is True
    tell(w, "provider.set", name="anthropic", model="blind", scope="chat")
    assert w.settings["vision"] is False


def test_typed():
    w = start()
    say(w, "/model a2 -s")
    assert here(w)[1] == "a2" and on_file() == FILE
    say(w, "/effort high")
    assert on_file()[2] == "high"
    say(w, "/model a2")
    assert on_file()[1] == "a2" and w.settings_fields()["own"] == []


def test_side_jobs():
    w = start()
    file = lambda: {h["role"]: h["model"] for h in config.helpers(config.load())}
    sent = tell(w, "helper.use", roles=["steps", "compactor"], name="openai", model="small", scope="chat")
    assert file()["steps"] == "" and config.steps_helper() == ("openai", "small")
    rows = {h["role"]: h["own"] for h in next(d for kind, d in sent if kind == "helpers")["helpers"]}
    assert rows == {"vision": False, "steps": True, "compactor": True, "permission": False, "goal": False}
    # Who decides is not the mode.
    tell(w, "helper.use", role="permission", name="anthropic", model="a1", scope="chat")
    assert config.permission_decider() == ("anthropic", "a1") and w.mode == "ask"
    tell(w, "helper.use", role="steps", name="openai", model="big", scope="all")
    assert file()["steps"] == "big" and config.steps_helper() == ("openai", "big")
    assert config.current()["compactor"]["model"] == "small", "one job took another's along"
    tell(w, "session.new")
    assert config.current()["compactor"]["model"] == ""


def test_what_is_refused_changes_nothing():
    w = start()
    before = open(config.path()).read()
    for action, data in [("provider.use", {"name": "nobody"}), ("session.effort", {"effort": "huge"}),
                         ("permission.mode", {"mode": "sometimes"}), ("provider.set", {"name": "nobody", "model": "x"}),
                         ("helper.use", {"role": "steps", "name": "nobody"})]:
        for scope in ("chat", "all", "everyone"):
            sent = tell(w, action, scope=scope, **data)
            assert any(d.get("state") == "error" for _, d in sent), (action, scope, sent)
    assert here(w) == FILE and w.sess.own == {} and open(config.path()).read() == before


def test_a_program_that_names_no_scope():
    """One that drives the worker sets the mode once, for all it does here, and has never had
    that written into the person's config."""
    w = start()
    tell(w, "permission.mode", mode="off")
    assert w.mode == "off" and on_file() == FILE
    tell(w, "session.new")
    say(w, "/version")
    assert w.mode == "off"
    sent = tell(w, "provider.use", name="openai")
    assert on_file()[0] == "openai" and not any(d.get("state") == "notice" for _, d in sent)


def test_nobody_to_ask():
    w = start(detached=True)
    for scope in ("chat", "all"):
        tell(w, "permission.mode", mode="ask", scope=scope)
        assert w.mode == "off"
    tell(w, "permission.mode", mode="ask")
    assert w.mode == "off" and on_file() == FILE


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
