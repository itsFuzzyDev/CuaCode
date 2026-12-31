"""What the step namer is given, and what the todo note's row says.

Both are pure strings, so this runs the functions rather than a model: a name is
only as good as the call it was handed, and the failure that mattered was `shell`
arriving with no command on it at all.
"""
import json
import os
import sys
import queue
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from handler.agent import stepname


def test_heads_keeps_the_object_of_a_call():
    # A long command used to be dropped for being long, which left a bare `shell`.
    cmd = "cd /Users/x/work/thing && cargo check -p cuacode-quik 2>&1 | tail -20"
    assert stepname.heads([{"name": "shell", "args": {"command": cmd, "timeout": 30}}]) == (
        "shell(command=cargo check -p cuacode-quik 2>&1 | tail -20)")

    # The action is the verb, not the object: `file(read)` named nothing.
    got = stepname.heads([{"name": "file",
                           "args": {"action": "edit", "path": "/a/b/src/view.rs", "edits": "x" * 400}}])
    assert got == "file(path=src/view.rs, action=edit)", got
    assert "xxxx" not in got, "a body is not what the step was for"

    assert stepname.heads([{"name": "app_list", "args": {}}]) == "app_list"
    assert stepname.heads([{"name": "memory", "args": {
        "action": "write", "name": "quik-polish", "body": "y" * 900,
        "description": "the shimmer rules"}}]) == (
        "memory(name=quik-polish, description=the shimmer rules, action=write)")


def test_excerpt_keeps_the_decision_at_the_end():
    thought = "Let me look at the loader. " + ("filler " * 400) + "so the fix is the wrap guard."
    got = stepname.excerpt(thought)
    assert got.startswith("Let me look at the loader.")
    assert got.endswith("so the fix is the wrap guard."), got[-40:]
    assert "[...]" in got
    assert len(got) < len(thought) / 2


def test_clean_is_one_head_line():
    assert stepname.clean('  "Tracing the router."  ') == "Tracing the router"
    long = stepname.clean("Sizing the three frontends against the same wrap " + "x" * 40)
    assert long.endswith("\u2026") and len(long) <= stepname.MAX_NAME


class Namer:
    """The small model, answering when it is told to."""

    def __enter__(self):
        from handler.agent import ephemeral
        self.asked, self.sent, self.answers = [], [], queue.Queue()
        self.was = ephemeral.run, stepname.config.steps_helper
        ephemeral.run = lambda spec, prompt: self.asked.append(prompt) or {"output": {"name": self.answers.get(timeout=5)}}
        stepname.config.steps_helper = lambda cfg=None: ("small", "one")
        return self

    def __exit__(self, *_):
        from handler.agent import ephemeral
        ephemeral.run, stepname.config.steps_helper = self.was

    def send(self, kind, data): self.sent.append(data["token"])

    def answer(self, name):
        n = len(self.sent)
        self.answers.put(name)
        until(lambda: len(self.sent) > n)


def until(true):
    end = time.monotonic() + 5
    while not true():
        assert time.monotonic() < end, "nothing happened"
        time.sleep(0.005)


def test_a_long_thought_is_named_as_it_goes():
    with Namer() as small:
        live = stepname.Live(small.send, "fix it")
        live.feed("a " * 1000, now=0)
        assert not small.asked, "named before it had gone on for any time"
        live.feed("b ", now=5)
        until(lambda: small.asked)
        assert "still thinking" in small.asked[0]
        live.feed("c " * 2000, now=20)
        small.answer("Reading the queue")
        until(lambda: not stepname._busy)
        assert len(small.asked) == 1, "asked again while the namer was busy"
        live.feed("d ", now=20.1)
        until(lambda: len(small.asked) == 2)
        assert "called this so far:\nReading the queue" in small.asked[1]
        # It ends while that is on its way, and its own name waits for it.
        whole, kept = "a " * 1000 + "b " + "c " * 2000 + "d ", []
        assert stepname.maybe_name(small.send, whole, [], "fix it", keep=kept.append, called=live.over())
        assert not stepname.maybe_name(small.send, "a short thought about something", [], "fix it")
        small.answer("Weighing two locks")
        small.answer("Choosing a lock")
        until(lambda: not stepname._busy)
        assert small.sent == ["Reading the queue", "Weighing two locks", "Choosing a lock"]
        assert kept == ["Choosing a lock"] and live.called == ""


def test_a_short_thought_costs_one_name():
    with Namer() as small:
        live = stepname.Live(small.send)
        for n in range(20): live.feed("a few words ", now=n)
        assert not small.asked


def test_the_todo_note_is_a_short_single_line():
    from handler.agent.main import _todo_note
    d = tempfile.mkdtemp()
    list_ = {"items": [
        {"id": 1, "text": "read the loader", "state": "done"},
        {"id": 2, "text": "Improve the namer's input (arg choice, thought head+tail, recent names)",
         "state": "in_progress"},
        {"id": 3, "text": "verify", "state": "pending"},
    ], "next_id": 4, "updated": ""}
    with open(os.path.join(d, "todo.json"), "w") as f:
        json.dump(list_, f)
    note = _todo_note({"session_dir": d})
    head, block = note.split("\n\n", 1)
    assert head == "To-do list: 1 of 3 done, in progress: Improve the namer's input (arg choice\u2026", head
    assert len(head) <= 80, "the head is a row, not a paragraph"
    assert "<todo_status>" in block and "</todo_status>" in block


if __name__ == "__main__":
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
