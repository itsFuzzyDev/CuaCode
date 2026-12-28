"""A turn with a /goal goes on until another model says that it is met.

It is one turn for all of it, so what ends one, Esc or a budget, ends this too, and nothing may keep
it going by accident: no answer about the goal is never taken for "not met".

    python3 tests/test_goal.py
"""
import copy
import os
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="goal-check-")

from handler import commands
from handler.agent import goal
from handler.agent import main as loop
from handler.agent.providers.base import Delta
from handler.protocol import IPC, Envelope
from handler.session.main import Session
from handler.worker import Worker
from tools._parser.FromProvider import ToolCall

SENT, CHECKS = [], []


class FakeIPC:
    terminal_info = {"cwd": str(ROOT), "term_program": "test"}

    def __init__(self):
        self.sent, self.background, self.stopped, self.goals = [], threading.Event(), False, []
    def send(self, type_, data=None, id_=None): self.sent.append((type_, data))
    def reply(self, env, type_, data=None): self.sent.append((type_, data))
    def begin_run(self): self.stopped = False
    def end_run(self): pass
    def cancelled(self): return self.stopped
    def take_steer(self): return []
    def take_goals(self):
        got, self.goals = self.goals, []
        return [{"text": t, "images": []} for t in got]


def start(verdicts, tools=True):
    """A worker whose model uses a tool and then stops, over and over, and whose checks come out
    like this, one after another. One that is a function is called."""
    SENT.clear(), CHECKS.clear()
    left = list(verdicts)

    def fake(p, provider, model, messages, offered, system, params):
        if "You check whether" in str(system):
            CHECKS.append(str(messages[-1]["content"]))
            got = left.pop(0)
            if callable(got): got = got()
            if isinstance(got, Exception): raise got
            return iter([]), Delta(tool_calls=p.native_calls([{"name": "submit_result", "args": {"verdict": got[0], "reason": got[1]}}]))
        if "<environment>" not in str(system): return iter([]), Delta(content="A name")
        SENT.append(copy.deepcopy(messages))
        if tools and messages[-1]["role"] == "user":
            return iter([]), Delta(tool_calls=p.native_calls([{"name": "nosuchtool", "args": {"n": len(SENT)}}]))
        return iter([]), Delta(content=f"Done, says round {len(SENT)}.")

    loop._open = fake
    w = Worker(FakeIPC(), detached=True)
    w._on_screen = lambda: ""
    return w


def run(w, text, **more):
    events = list(w.turn(text, **more))
    tokens = [d for kind, d in events if kind == "token"]
    ends = [d["state"] for d in tokens if d.get("state") in ("done", "cancelled", "error")]
    # Without what is found for any message: related chats, and docs nobody has read.
    return events, ends, [d["token"] for d in tokens if d.get("state") == "notice" and "\n<recall" not in d["token"] and "\n<project_docs>" not in d["token"]]


def test_it_goes_on_until_it_is_met():
    w = start([("not_met", "two tests fail"), ("not_met", "one test fails"), ("met", "the last run shows 40 passed")])
    events, ends, notices = run(w, "/goal all tests pass")
    assert ends == ["done"] and len(CHECKS) == 3, (ends, len(CHECKS))
    assert notices[0].startswith("Goal set\n") and notices[-1] == "Goal met: the last run shows 40 passed", notices
    assert [n.split("\n")[0] for n in notices[1:-1]] == ["Goal not met yet: two tests fail", "Goal not met yet: one test fails"]
    assert w.sess.goal == {}, "it is over"
    # The model has the goal, and after a check what is missing.
    assert "/goal all tests pass" in str(SENT[0]) and "<goal>" in str(SENT[0])
    assert "two tests fail" in str(SENT[2][-1]) and "all tests pass" in str(SENT[2][-1])
    # Who checks sees what was done and said, and how long it has been.
    assert "all tests pass" in CHECKS[0] and "nosuchtool" in CHECKS[0] and "Done, says round 2." in CHECKS[0]
    assert "Checked 2 times" in CHECKS[2]
    # A screen is told of all of it: set, checked, gone.
    said = [d["goal"] for kind, d in events if kind == "status" and "goal" in d]
    assert said[0]["text"] == "all tests pass" and any(g.get("checking") for g in said) and said[-1] == {}
    # Opened again it is the same conversation, with how it came out.
    again = Session.open(w.sess.id)
    now = [m for m in w.messages if m.get("role") != "system"]
    assert [m["role"] for m in again.messages()] == [m["role"] for m in now]
    w.ipc.sent.clear()
    commands.replay(w, Envelope("cmd", "1", {}))
    back = [d["token"].split("\n")[0] for kind, d in w.ipc.sent
            if d.get("state") == "notice" and "\n<recall" not in d["token"] and "\n<project_docs>" not in d["token"]]
    assert back == [n.split("\n")[0] for n in notices], back


def test_what_ends_it_without_being_met():
    for verdict, says in ((("blocked", "which account to use"), "The goal needs you: which account to use"),
                          (ConnectionRefusedError("no route"), "It could not be checked")):
        w = start([verdict])
        _, ends, notices = run(w, "/goal deploy it")
        assert ends == ["done"] and notices[-1].startswith(says), (ends, notices)
        assert w.sess.goal["text"] == "deploy it", "it is still set, for the next message"
    # The next message goes on with it.
    w = start([("blocked", "which account"), ("met", "it is up")])
    run(w, "/goal deploy it")
    assert run(w, "the second one")[2][-1] == "Goal met: it is up"
    # An agent that only talks is not asked for ever.
    w = start([("not_met", "nothing was run")] * 9, tools=False)
    _, ends, notices = run(w, "/goal deploy it")
    assert ends == ["done"] and len(CHECKS) == goal.STILL and notices[-1].startswith("Stopped, because"), notices


def test_a_stop_and_a_budget_end_it():
    w = start([])
    def esc():
        w.ipc.stopped = True
        threading.Event().wait(0.3)
        return "met", "too late"
    w = start([esc])
    _, ends, _ = run(w, "/goal deploy it")
    assert ends == ["cancelled"] and w.sess.goal["text"] == "deploy it", ends
    w = start([("not_met", "more")] * 9)
    events, ends, _ = run(w, "/goal deploy it", policy={"max_rounds": 5})
    assert ends == ["done"] and events[-1][1]["result"]["stop"] == "max_rounds" and len(SENT) == 5


def test_it_is_changed_while_it_runs():
    # Cleared while it is checked, the turn ends and nothing is said to be missing.
    w = start([lambda: w.ipc.goals.append("/goal clear") or ("not_met", "more")])
    _, ends, notices = run(w, "/goal deploy it")
    assert ends == ["done"] and w.sess.goal == {} and not any("not met" in n for n in notices), notices
    # Another one takes its place, and the model reads it.
    w = start([lambda: w.ipc.goals.append("/goal roll it back") or ("met", "it is up"), ("met", "it is back")])
    _, ends, notices = run(w, "/goal deploy it")
    assert ends == ["done"] and notices[-1] == "Goal met: it is back", notices
    assert "/goal roll it back" in str(SENT[-1]) and "roll it back" in CHECKS[1]


def test_the_command_alone():
    w = start([])
    ask = lambda text: run(w, text)[2]
    assert ask("/goal")[0].startswith("There is no goal") and ask("/goal clear") == ["There is no goal to clear"]
    w.goal_command("all tests pass")
    assert ask("/goal")[0].startswith("The goal is: all tests pass\nChecked 0 times")
    assert ask("/goal stop") == ["The goal is cleared"] and w.sess.goal == {}
    assert SENT == [] and CHECKS == [], "none of it is for a model"


def test_a_new_chat_has_none_and_an_old_one_keeps_its_own():
    w = start([("blocked", "a key")])
    run(w, "/goal deploy it")
    old = w.sess.id
    w.new_session()
    assert w.sess.goal == {} and w.settings_fields()["goal"] == {}
    w.load_session(old)
    assert w.sess.goal["text"] == "deploy it" and w.sess.goal["checks"] == 0


def test_a_goal_typed_into_a_turn_is_read_in_it():
    ipc = IPC.__new__(IPC)
    ipc._steer_lock, ipc._steer, ipc.sees = threading.Lock(), [], lambda: True
    ipc.send = lambda *a, **k: ""
    said = ["/goal clear", "/model x", "words", "/goal it works"]
    ipc._steer = [Envelope("cmd", str(n), {"action": "chat", "text": t}) for n, t in enumerate(said)]
    assert [m["text"] for m in ipc.take_goals()] == ["/goal clear", "/goal it works"]
    assert [m["text"] for m in ipc.take_steer()] == ["words"]
    assert [e.data["text"] for e in ipc._steer] == ["/model x"], "that one is for after the turn"


def test_the_end_of_the_conversation_is_what_is_read():
    out = {"output": "start " + "x" * 9000 + " 3 failed"}
    records = [{"t": "user", "text": "old " * 9000}, {"t": "assistant", "content": "ran it", "calls": [{"name": "shell", "args": {"command": "npm test"}}]},
               {"t": "tool", "name": "shell", "result": out}, {"t": "usage", "u": {}}, {"t": "assistant", "content": "It is done."}]
    got = goal.tail(records, room=3000)
    assert "3 failed" in got and "npm test" in got and got.endswith("AGENT: It is done.") and "old old" not in got and len(got) < 3200, got


if __name__ == "__main__":
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
