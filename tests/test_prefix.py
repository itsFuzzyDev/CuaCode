"""What was sent before is sent again byte for byte, or a provider reads the whole chat anew.

It keeps the start of a request that is the same as last time, up to the first byte that is not.
"""
import copy
import datetime as real
import json
import os
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="prefix-check-")

from handler import environment
from handler.agent import main as loop
from handler.agent.providers.base import Delta
from handler.session.main import Session
from handler.worker import Worker

SENT = []


class FakeIPC:
    terminal_info = {"cwd": str(ROOT), "term_program": "test"}

    def __init__(self): self.sent, self.background = [], threading.Event()
    def send(self, type_, data=None, id_=None): self.sent.append((type_, data))
    def reply(self, env, type_, data=None): self.sent.append((type_, data))
    def begin_run(self): pass
    def end_run(self): pass
    def cancelled(self): return False
    def take_steer(self): return []


class Later(real.datetime):
    """A clock that is hours further on every time it is read."""
    hours = 0

    @classmethod
    def now(cls, tz=None):
        cls.hours += 7
        return real.datetime.now(tz) + real.timedelta(hours=cls.hours)


def test_a_message_later_adds_to_the_end():
    def fake(p, provider, model, messages, tools, system, params):
        # The one that names the chat has a prompt of its own.
        if "<environment>" in str(system): SENT.append(copy.deepcopy({"system": system, "tools": tools, "messages": messages}))
        return iter([]), Delta(content="All right.")

    loop._open, environment.datetime = fake, Later
    w = Worker(FakeIPC(), detached=True)
    w._on_screen = lambda: "\n<drawings>a circle</drawings>"
    events = [e for text in ("The first message", "The second", "The third") for e in w.turn(text, voice="in Safari" if text == "The second" else False)]
    assert len(SENT) == 3, (len(SENT), events[-3:])
    for before, after in zip(SENT, SENT[1:]):
        assert before["system"] == after["system"], difference(str(before["system"]), str(after["system"]))
        assert before["tools"] == after["tools"], "the tools changed"
        n = len(before["messages"])
        assert before["messages"] == after["messages"][:n], difference(json.dumps(before["messages"]), json.dumps(after["messages"][:n]))
    said = SENT[-1]["messages"][-1]["content"]
    assert "The third" in str(said) and "<time>" in str(said), "the model still knows the time"
    spoken = [m for m in SENT[-1]["messages"] if "The second" in str(m.get("content"))]
    assert len(spoken) == 1 and "[voice, in Safari] The second" in str(spoken[0]["content"]), "the model is told what was said out loud"
    assert "[voice" not in str(said) and "<drawings>" in str(said), "what is still on the screen is said"
    assert "<computer_use>" not in str(SENT[-1]), "nobody said it"
    # Naming computer use tells the model so, beside the words, and says it on the screen.
    events = list(w.turn("Try computer use for this"))
    assert "<computer_use>" in str(SENT.pop()["messages"][-1]["content"])
    assert any(d.get("state") == "notice" and d["token"].startswith("Computer use mentioned\n") for t, d in events if t == "token"), events
    # The same after the chat was closed and opened again.
    again =Session.open(w.sess.id).messages()
    sent = [m for m in SENT[-1]["messages"] if m.get("role") != "system"]
    assert again[:len(sent)] == sent, difference(json.dumps(sent), json.dumps(again[:len(sent)]))


def difference(a: str, b: str) -> str:
    at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    return f"from character {at} of {len(a)}: {a[max(at - 60, 0):at + 60]!r} is now {b[max(at - 60, 0):at + 60]!r}"


if __name__ == "__main__":
    test_a_message_later_adds_to_the_end()
    print("ok test_a_message_later_adds_to_the_end")
