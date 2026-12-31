#!/usr/bin/env python3
"""What the worker does around a compaction: the one asked for by hand, stopping it, and
what a turn records when one happens inside it.

The loop's own half is in test_compact.py. This is the real Worker over a session on a
temp disk, with the model calls stood in for.

    python3 tests/test_compact_worker.py
"""
import os
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="compact-worker-")
# A frontend that stays. With stdin closed the worker takes it to be gone, and stops.
sys.stdin = os.fdopen(os.pipe()[0])

from handler import commands, protocol, worker
from handler.agent import compact
from handler.agent import main as loop
from handler.session import store


def summarize(records, ctx=None): return {"long": "l", "short": "s", "topic": "t", "use_when": "w"}
def note(previous, asked, records, ctx=None, who=None): return {"state": "THE NOTE"}


SENT = []


def a_worker(rounds=60):
    ipc = protocol.IPC()
    ipc.send = lambda kind, data=None, id_=None: SENT.append((kind, data or {}))
    w = worker.Worker(ipc)
    w.sess.add_user("build the page")
    for _ in range(rounds):
        w.sess.add_assistant("", "work " * 400, [{"function": {"name": "shell", "arguments": {}}}])
        w.sess.add_tool("shell", {"result": "ok"})
    w.sess.commit()
    w.messages = w.sess.messages()
    SENT.clear()
    compact.summarize, compact.note = summarize, note
    return w


def test_what_it_still_knows_is_said():
    """The model and the person get the same lists, also when the chat is opened again."""
    w = a_worker(rounds=0)
    home = w.ctx.get("cwd") or str(Path.home())
    def did(name, args, result):
        w.sess.add_assistant("", "work " * 400, [{"function": {"name": name, "arguments": args}}])
        w.sess.add_tool(name, {"result": result})
    did("file", {"action": "edit", "path": f"{home}/src/a.py"}, {"edited": 1})
    did("file", {"action": "read", "path": f"{home}/src/b.py"}, {"content": "b"})
    did("skill", {"name": "how"}, {"name": "how", "dir": "/s/how", "instructions": "be brief"})
    for _ in range(60): did("shell", {}, "ok")
    w.sess.commit()
    w.messages = w.sess.messages()
    SENT.clear()
    assert w.fold_now() == ""
    said = next(d["compacted"] for _, d in SENT if d.get("compacted"))
    assert (said["changed"], said["read"], said["skills"]) == (["src/a.py"], ["src/b.py"], [{"name": "how", "whole": True}]), said
    record = store.read_jsonl(w.sess.dir / "messages.jsonl")[0]
    assert record["shown"]["read"] == ["src/b.py"], "for a chat that is opened again"
    first = str(w.messages[0]["content"])
    assert "src/a.py" in first and "src/b.py" in first and "be brief" in first


def test_subagents_and_apps_outlast_it():
    """A chat that asked for subagents went from nine of them to none over four compactions."""
    from handler import config, subagents
    w = a_worker(rounds=0)
    w.shows_children = True
    config.save({**config.load(), "subagents": {"use": "often", "maximum": 4}})
    def did(name, args, result={"result": "ok"}):
        w.sess.add_assistant("", "work " * 400, [{"function": {"name": name, "arguments": args}}])
        w.sess.add_tool(name, result)
    task = lambda child, title, state, **more: {"task_id": "t" + title, "child_id": child, "title": title, "state": state, **more}
    store.write_json(w.sess.dir / "children.json", {"tasks": [
        task("a", "Old name", "done"), task("b", "Prices", "running"), task("m", "Mine", "done", priority=True), task("a", "Check installer", "done")]})
    try:
        w.sess.add_user("look at the video\nlets do this work with subagents, it is a cool idea\n> no subagents, he said")
        did("app_open", {"app": "/Applications/Safari.app"}, {"result": {}}); did("look", {"app": "Notes"}, {"result": {}}); did("look", {"app": "Mail"}, {"error": "blocked"})
        for _ in range(60): did("shell", {})
        w.sess.commit()
        for again in range(2):
            w.messages = w.sess.messages()
            SENT.clear()
            assert w.fold_now() == ""
            shown = next(d["compacted"] for _, d in SENT if d.get("compacted"))
            assert (shown["subagents"], shown["apps"]) == (["Check installer", "Prices"], ["Notes", "Safari"]), (again, shown)
            first = str(w.messages[0]["content"])
            assert 'about subagents: "lets do this work with subagents, it is a cool idea"' in first, first[:3000]
            assert "- Check installer, child_id a, finished" in first and "- Prices, child_id b, not finished yet" in first and "Mine" not in first and "Old name" not in first
            # The settings are there at once, and the next message does not say them again.
            assert "Use them often" in first and subagents.changed(w.messages) == ""
            for _ in range(60): did("shell", {})
            w.sess.commit()
        # A newer word on it that is still in the chat has its own note, and wins.
        w.sess.add_user("no more subagents please")
        w.sess.commit()
        w.messages = w.sess.messages()
        assert w.fold_now() == "" and "The last thing the user said about subagents" not in str(w.messages[0]["content"])
    finally: config.save({k: v for k, v in config.load().items() if k != "subagents"})
    # A chat that never had any of it says nothing of it.
    w = a_worker()
    w.fold_now()
    assert "# Subagents" not in str(w.messages[0]["content"]) and "# Computer use" not in str(w.messages[0]["content"])


def test_background_jobs_outlast_it():
    import threading
    from handler.agent.background import JOBS
    w, go = a_worker(), threading.Event()
    ran = lambda: {"result": {"exit_code": 1, "stdout": "two tests failed", "stderr": ""}}
    try:
        over = JOBS.start("shell", {"command": "make test"}, ran, None, w.sess.id, True)
        JOBS.start("shell", {"command": "another chat's"}, ran, None, "other", True).call.thread.join(5)
        over.call.thread.join(5)
        on = JOBS.start("shell", {"command": "gh run watch 5 --exit-status"}, lambda: go.wait(20) and ran(), None, w.sess.id, True)
        SENT.clear()
        assert w.fold_now() == ""
        shown = next(d["compacted"] for _, d in SENT if d.get("compacted"))
        assert shown["jobs"] == ["gh run watch 5 --exit-status"], shown
        first = str(w.messages[0]["content"])
        assert f"- {on.id}, running for 0s, `gh run watch 5 --exit-status`\n" in first and f"- {over.id}, `make test`, exit code 1, 0s" in first, first[:2500]
        assert "another chat" not in first
        # Written down is not told: both are still news.
        go.set()
        on.call.thread.join(5)
        news = JOBS.news(w.sess.id)
        assert on.id in news and over.id in news and "two tests failed" in news, news
    finally: go.set()
    # A chat without any says nothing of it.
    w = a_worker()
    w.fold_now()
    assert "# Background jobs" not in str(w.messages[0]["content"])


def test_one_asked_for_by_hand():
    w = a_worker()
    before = len(w.messages)
    assert w.fold_now() == "", "it is said on the notice, once"
    stages = [d for kind, d in SENT if d.get("state") == "compacting"]
    assert [stages[0]["stage"], stages[1]["stage"], stages[-1]["stage"]] == ["start", "step", "done"], stages
    assert stages[-1]["step"] == stages[-1]["steps"] > 0, "a done that did it says so"
    assert not any("context_used" in s for s in stages[:-1])
    told = [d for _, d in SENT if d.get("compacted")]
    assert len(told) == 1 and told[0]["compacted"]["note"] == "THE NOTE" and told[0]["compacted"]["said"] == 1, told
    # What the context went from and to, in the chat and on the record it reopens from. The
    # prompt and the tools are still sent, so what is left is more than its messages.
    did = told[0]["compacted"]
    assert did["used"] > did["now"] > compact.tokens(w.messages), did
    kept = store.read_jsonl(w.sess.dir / "messages.jsonl")[0]["shown"]
    assert (kept["used"], kept["now"]) == (did["used"], did["now"])
    # The screen has the new size at once, and again when the chat is opened later.
    assert (stages[-1]["context_used"], stages[-1]["context_guess"]) == (did["now"], True), stages[-1]
    again = commands._session_fields(w)
    assert (again["context_used"], again["context_guess"]) == (did["now"], True), again
    assert len(w.messages) < before and "THE NOTE" in str(w.messages[0]["content"])
    assert store.read_jsonl(w.sess.dir / "messages.jsonl")[0]["t"] == "compact"


def test_the_times_after_the_first_have_a_limit_of_their_own():
    w = a_worker()
    asked, real = [], compact.trigger

    class Asked(Exception): pass

    def trigger(settings, cfg=None, again=False):
        asked.append(again)
        raise Asked

    def round_():
        try: list(loop.generate(ctx=w.ctx, messages=w.messages, settings=w.settings))
        except Asked: pass
    compact.trigger = trigger
    try:
        round_(); w.fold_now(); round_()
    finally: compact.trigger = real
    assert asked == [False, True], asked


def test_a_note_that_fails_changes_nothing():
    w = a_worker()
    disk, compact.note = (w.sess.dir / "messages.jsonl").read_text(), lambda *a, **k: {"error": "no provider"}
    try: said = w.fold_now()
    except worker.Refused as e: said = str(e)
    assert "was not compacted" in said and "no provider" in said, said
    assert (w.sess.dir / "messages.jsonl").read_text() == disk and not (w.sess.dir / "sections.json").exists()
    assert SENT[-1][1]["stage"] == "done" and SENT[-1][1]["step"] == 0, SENT[-1]


def test_escape_stops_it():
    w = a_worker()
    disk = (w.sess.dir / "messages.jsonl").read_text()

    def slow(*a, ctx=None, **k):
        while not ctx["cancelled"](): time.sleep(0.01)
        return {"error": "cancelled"}
    compact.summarize = compact.note = slow
    threading.Timer(0.1, w.ipc._cancel.set).start()
    began = time.monotonic()
    assert w.fold_now().startswith("Stopped"), "it did not say that it stopped"
    assert time.monotonic() - began < 3
    assert (w.sess.dir / "messages.jsonl").read_text() == disk


def turn(w, chunks, **kw):
    """One turn of the worker, over what the loop would have yielded."""
    real, worker.generate = worker.generate, lambda **k: chunks(k["messages"], k["ctx"])
    try: return list(w.turn("go on", **kw))
    finally: worker.generate = real


def test_what_the_screen_is_told_is_not_recorded_as_said():
    w = a_worker(2)

    def chunks(messages, ctx):
        yield {"type": "round"}
        yield {"type": "notice", "local": True, "text": "Compacted the chat", "compacted": {"freed": 1}}
        yield {"type": "done", "messages": messages}
    out = turn(w, chunks)
    assert any(d.get("compacted") == {"freed": 1} for _, d in out), out
    assert not any("Compacted" in (r.get("text") or "") for r in w.sess.records())


def test_what_is_typed_into_a_peers_turn_is_kept():
    w = a_worker(2)

    def chunks(messages, ctx):
        yield {"type": "round"}
        yield {"type": "notice", "text": "<user_message>\nnot blue\n</user_message>", "show": "",
               "said": [{"text": "not blue", "images": []}], "from_user": True}
        yield {"type": "done", "messages": messages}
    turn(w, chunks, peer_tag={"from": "x", "name": "other", "text": "hello", "body": "hello"})
    assert "not blue" in compact.said(w.sess.records()), w.sess.records()[-4:]


def test_an_error_after_one_takes_back_only_its_round():
    w = a_worker()

    def chunks(messages, ctx):
        yield {"type": "round"}
        used = compact.tokens(messages)
        yield from loop.compacting(messages, used, used // 2, ctx=ctx)
        messages.append({"role": "assistant", "content": "HALF", "tool_calls": [{"id": "c"}]})
        yield {"type": "assistant", "content": "HALF", "tool_calls": [{"function": {"name": "shell", "arguments": {}}}]}
        raise RuntimeError("the tool blew up")
    turn(w, chunks)
    assert "THE NOTE" in str(w.messages[0]["content"]), "the compaction itself stands"
    assert "HALF" not in str(w.messages), "a call nothing answered is still in the history"
    assert "HALF" not in (w.sess.dir / "messages.jsonl").read_text()


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
