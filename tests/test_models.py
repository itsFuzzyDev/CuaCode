"""The list of models: at once from last time, then as the provider has it now."""
import json
import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="models-check-")

from handler import config, models
from handler.agent import providers
from handler.agent.providers import openai
from handler.session.main import Session

CHAT = ["completion", "tools", "thinking"]
FACTS = {"big": {"window": 1000, "caps": [*CHAT, "vision"]}, "text": {"window": 500, "caps": CHAT},
         "judge": {"window": 10, "caps": ["decision"]}, "plain": {}}


class Host:
    model_scores, default_model, vision, key_env, name = {"big": 9}, "big", True, "", "openai"

    def __init__(self): self.has, self.asked = ["big", "judge", "plain", "text"], []
    def setup(self, key): pass
    def models(self): return self.has
    def facts(self, ids):
        self.asked.append(ids)
        return {m: FACTS[m] for m in ids if m in FACTS}


def start(**entry):
    host = providers.PROVIDERS["host"] = Host()
    providers.new = lambda name: host
    config._ask_caps = lambda *a, **k: None
    config.follow({})
    for name in ("models.json", "config.json"):
        if (config.store.home() / name).exists(): (config.store.home() / name).unlink()
    json.dump({"active": "host", "providers": {"host": {"model": "text", "api_key": "k", **entry}}}, open(config.path(), "w"))
    config._cache.clear()
    return host


def ask():
    early = []
    return early, models.listing("host", early.append)


def test_what_there_is_to_say_about_each():
    host = start()
    early, got = ask()
    assert [len(early), early[0]["info"]["big"]["window"]] == [1, 0], "the names wait for the facts"
    assert got["models"] == ["big", "plain", "text"], "one that cannot chat was offered"
    assert got["info"]["big"] == {"window": 1000, "sees": True, "thinks": True, "tools": True}
    assert got["info"]["plain"] == {"window": 0, "sees": None, "thinks": None, "tools": None}
    assert got["blind"] == ["text"] and got["active"] == got["default"] == "text"
    # Last time's at once, and nobody is asked twice, about the silent one either.
    early, again = ask()
    assert early == [got] and again == got and len(host.asked) == 1
    host.has = ["big", "new", "text"]
    _, got = ask()
    assert host.asked[1:] == [["new"]] and got["models"] == host.has
    host.has = None
    _, got = ask()
    assert got["models"] == ["big", "new", "text"] and got["listed"] and "error" not in got


def test_nothing_to_show_says_why():
    host = start()
    host.has = None
    assert "did not send" in ask()[1]["error"]


def test_the_few_that_come_first():
    start()
    for model in ("plain", "gone"):
        s = Session.create(provider="host", model=model)
        s.add_user("hi")
        s.commit()
    got = ask()[1]
    assert (got["recent"], got["recommended"]) == (["text", "plain"], ["big"]), "in use and used, then what is left of the best"
    # On a model of its own the one every chat is on is still there.
    config.follow({"provider": "host", "model": "big"})
    got = ask()[1]
    assert (got["recent"][:2], got["recommended"]) == (["big", "text"], []) and (got["active"], got["default"]) == ("big", "text")


def test_what_the_person_wrote_wins():
    start(model_params={"text": {"context_window": 123}}, blind_models=["plain"])
    info = ask()[1]["info"]
    assert info["text"]["window"] == 123 and info["plain"]["sees"] is False


def test_a_row_of_a_catalog():
    row = {"id": "m", "context_length": 9, "top_provider": {"context_length": 7}, "supported_parameters": ["tools", "reasoning"],
           "architecture": {"input_modalities": ["text", "image"]}}
    assert openai._window_in(row) == 7 and set(openai._caps_in(row)) == {"completion", "vision", "tools", "thinking"}
    assert openai._window_in({"id": "m"}) == 0 and openai._caps_in({"id": "m"}) is None


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
