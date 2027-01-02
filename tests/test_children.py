#!/usr/bin/env python3
"""The agents a chat starts, with whole workers: a parent, its children, and a model that does what
the message says (`fake_model.py`).

    python3 tests/test_children.py [part of a test's name]
"""
import json, os, signal, subprocess, sys, tempfile, threading, time
from datetime import datetime, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT), str(ROOT / "tests")]
HOME = tempfile.mkdtemp(prefix="cuacode-children-")
os.environ["CUACODE_HOME"] = HOME

import fake_model
from handler.session import store

URL = fake_model.serve()
(Path(HOME) / "config.json").write_text(json.dumps({
    "active": "openai", "computer_use": False, "permission": {"mode": "ask"}, "steps": {"provider": ""},
    "providers": {"openai": {"model": "fake-1", "api_key": "x", "vision": False}}}))


class Screen:
    """A frontend that can show children, and the worker it started."""

    def __init__(self, shows=True, mode="ask"):
        self.proc = subprocess.Popen([sys.executable, "main.py"], cwd=ROOT, text=True, bufsize=1,
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                     env={**os.environ, "OPENAI_BASE_URL": URL, "OPENAI_API_KEY": "x"})
        self.heard, self.new, self.n = [], threading.Condition(), 0
        threading.Thread(target=self._read, daemon=True).start()
        self.until(lambda e: e["data"].get("state") == "ready")
        self.send("terminal", {"cwd": HOME, "term_program": "test", "frontmost_app": "Test Terminal"})
        self.cmd("permission.mode", mode=mode)
        if shows: self.cmd("child.list")

    def _read(self):
        for line in self.proc.stdout:
            with self.new:
                self.heard.append(json.loads(line))
                self.new.notify_all()

    def send(self, type_, data, id_=""):
        self.n += 1
        id_ = id_ or f"m{self.n}"
        self.proc.stdin.write(json.dumps({"type": type_, "id": id_, "data": data}) + "\n")
        self.proc.stdin.flush()
        return id_

    def cmd(self, action, **fields): return self.send("cmd", {"action": action, **fields})

    def until(self, wanted, secs=25, since=0):
        """The first event from `since` on that is wanted, or a failure that says what came instead."""
        end = time.monotonic() + secs
        with self.new:
            at = since
            while True:
                for e in self.heard[at:]:
                    if wanted(e): return e
                at = len(self.heard)
                if not self.new.wait(max(0, end - time.monotonic())) and time.monotonic() >= end:
                    raise AssertionError("it never came. The last events:\n  " + "\n  ".join(
                        json.dumps(e)[:400] for e in self.heard[-30:] if e["data"].get("state") not in ("content", "model", "rate", "usage")))

    def ask(self, text):
        """Send a message and wait for the end of the turn it starts."""
        id_ = self.cmd("chat", text=text)
        return self.until(lambda e: e["id"] == id_ and e["data"].get("state") in ("done", "cancelled", "error"))

    def rows(self, wanted, **k):
        """The list of children, once it is as wanted."""
        return self.until(lambda e: e["type"] == "children" and wanted(e["data"]["children"]), **k)["data"]["children"]

    def states(self, *states, **k): return self.rows(lambda rows: [r["state"] for r in rows] == list(states), **k)

    def child(self, wanted, **k):
        """An event of the child that is watched."""
        return self.until(lambda e: e["type"] == "child" and "event" in e["data"] and wanted(e["data"]["event"]), **k)["data"]["event"]

    def watch(self, child_id):
        """Open a child. Returns its chat so far."""
        at = len(self.heard)
        self.cmd("child.watch", child_id=child_id)
        self.until(lambda e: e["type"] == "child" and e["data"].get("ready"), since=at)
        return [e["data"]["event"] for e in self.heard[at:] if e["type"] == "child" and "event" in e["data"]]

    @property
    def id(self): return [e["data"]["session_id"] for e in self.heard if e["data"].get("session_id") and e["type"] == "status"][-1]

    def refusals(self):
        """What the tools said no to."""
        outs = [e["data"]["result"].get("result") for e in self.heard if e["data"].get("state") == "tool_output"]
        return [o["error"] for o in outs if isinstance(o, dict) and o.get("error")]

    def notices(self): return [e["data"]["token"] for e in self.heard if e["type"] == "token" and e["data"].get("state") == "notice"]

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(20)


def said(events, state="content"): return "".join(e["data"]["token"] for e in events if e["type"] == "token" and e["data"].get("state") == state)


def tasks(sid): return json.loads((store.path(sid) / "children.json").read_text())["tasks"]


def workers(sid):
    """The processes that run children of this chat."""
    out = subprocess.run(["pgrep", "-f", f"main.py --child {sid}"], capture_output=True, text=True).stdout
    return [int(p) for p in out.split()]


def test_a_child_does_its_task_and_its_result_starts_a_turn():
    s = Screen()
    s.ask("DO: SPAWN Export invoices => SHELL echo hi & SAY all 12 files are there ; SAY it is on its way")
    s.states("done")
    s.until(lambda e: e["type"] == "token" and e["data"].get("state") == "notice" and e["data"]["token"].startswith("Export invoices finished\n"))
    s.until(lambda e: e["type"] == "token" and e["data"].get("state") == "done" and "heard Export invoices" in e["data"]["result"]["text"])
    note = next(n for n in s.notices() if n.startswith("Export invoices finished"))
    assert "<child_update" in note and "all 12 files are there" in note and note.count("<child_update") == 1, note
    # Nothing of the child's own work is in the parent's chat.
    assert not any("echo hi" in json.dumps(e) for e in s.heard if e["type"] == "token" and e["data"].get("state") == "tool_output"), "leaked"
    time.sleep(0.5)
    task = tasks(s.id)[0]
    assert task["delivered"] and task["state"] == "done" and "12 files" in task["result"], task
    meta = store.read_json(store.path(task["child_id"]) / "meta.json")
    assert meta["parent"] == s.id and meta["title"] == "Export invoices" and meta["own"]["model"] == "fake-1", meta
    first = store.read_jsonl(store.path(task["child_id"]) / "messages.jsonl")[0]
    assert first["text"].startswith("DO: ") and first["sender"] == "agent", first
    # What it was told about being a child is in its prompt, and it cannot start others.
    asked = next(r for r in fake_model.REQUESTS if "<parent_message>\nDO: SHELL echo hi" in json.dumps(r["messages"]).replace("\\n", "\n"))
    assert "<child_agent>" in json.dumps(asked["messages"]), "the briefing is missing"
    names = {t["function"]["name"] for t in asked["tools"]}
    assert "shell" in names and not names & {"child", "workflow", "roster"}, names
    s.close()
    assert not workers(s.id)


def test_the_tool_is_only_there_where_children_can_be_shown():
    s = Screen(shows=False)
    s.ask("DO: SAY plain screen")
    asked = next(r for r in reversed(fake_model.REQUESTS) if "plain screen" in json.dumps(r["messages"]))
    assert "child" not in {t["function"]["name"] for t in asked["tools"]}
    assert not [e for e in s.heard if e["type"] == "children"]
    s.close()


def test_four_children_are_each_heard_of_once():
    s = Screen(mode="off")
    s.ask("DO: SPAWN One => SAY a ; SPAWN Two => SAY b ; SPAWN Three => SLOW 25 ; SPAWN Four => SLOW 26 ; SPAWN Five => SAY e ; SAY over")
    s.states("done", "done", "done", "done", "done", secs=40)
    s.until(lambda e: e["data"].get("state") == "done" and "Four" in str((e["data"].get("result") or {}).get("text")), secs=20)
    time.sleep(1)
    text = "\n".join(s.notices())
    for title in ("One", "Two", "Three", "Four", "Five"): assert text.count(f'title="{title}"') == 1, (title, text)
    s.close()


def test_opening_a_child_shows_all_of_it_and_then_what_it_does():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Slow one => SHELL echo first & SLOW 40 & SAY the end ; SAY ok")
    row = s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")[0]
    time.sleep(0.6)
    past = s.watch(row["child_id"])
    user = next(e for e in past if e["data"].get("state") == "user")
    assert user["data"]["token"].startswith("DO: SHELL") and user["data"]["sender"] == "agent" and user["data"]["running"] > 0.3, user
    assert past[0]["data"]["model"] == "fake-1" and [e for e in past if e["data"].get("state") == "tool_output"], past[:3]
    assert not any(e["data"].get("status") for e in past if e["type"] == "token"), "a replay is not taken for a turn that runs"
    before = said(past)
    assert before.startswith("word0 word1 "), before
    assert sum(e["data"].get("state") == "content" for e in past) == 1, "what streamed is one event"
    s.child(lambda e: e["data"].get("state") == "done")
    live = [e["data"]["event"] for e in s.heard if e["type"] == "child" and "event" in e["data"]]
    whole = "".join(f"word{n} " for n in range(40)) + "the end "
    assert said(live) == whole, said(live)
    # And again, when it is finished: from the disk, and the same.
    again = s.watch(row["child_id"])
    assert said(again) == whole, said(again)
    assert [e["data"].get("state") for e in again if e["type"] == "token"][-1] == "turn_end"
    # Nothing comes from one that nobody looks at.
    s.cmd("child.watch")
    at = len(s.heard)
    s.cmd("child.input", child_id=row["child_id"], text="DO: SAY psst")
    s.states("running", since=at); s.states("done", since=at)
    assert not [e for e in s.heard[at:] if e["type"] == "child"]
    s.close()


def test_a_message_reaches_a_working_child_and_only_that_one():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Left => SLOW 15 & SHELL true & SAY left ; SPAWN Right => SLOW 30 & SAY right ; SAY ok")
    left = s.rows(lambda r: len(r) == 2 and all(x.get("doing", {}).get("what") == "writing" for x in r))[0]
    s.watch(left["child_id"])
    id_ = s.cmd("child.input", child_id=left["child_id"], text="DO: SAY as the user said")
    s.child(lambda e: e["id"] == id_ and e["data"].get("type") == "chat_queued")
    s.child(lambda e: e["id"] == id_ and e["data"].get("type") == "chat_read")
    # The screen drew that line when it was typed, so it does not come back.
    s.states("done", "done")
    assert not [e for e in s.heard if e["type"] == "child" and (e["data"].get("event") or {}).get("id") == id_ and e["data"]["event"]["data"].get("state") == "user"]
    results = {t["title"]: t["result"].strip() for t in tasks(s.id)}
    assert results == {"Left": "as the user said", "Right": "right"}, results
    assert len(tasks(s.id)) == 2, "it joined the task that was running"
    asked = next(r for r in fake_model.REQUESTS if "as the user said" in json.dumps(r["messages"]))
    assert "<user_message>\\nDO: SAY as the user said" in json.dumps(asked["messages"]), "whose words they are"
    # To one that is finished it is the next task of the same chat, and nobody but the user asked for it.
    turns = sum(e["data"].get("state") == "done" and e["type"] == "token" for e in s.heard)
    at = len(s.heard)
    s.cmd("child.input", child_id=left["child_id"], text="DO: SAY and more")
    s.child(lambda e: e["data"].get("state") == "done", since=at)
    s.states("done", "done", since=at)
    time.sleep(1)
    task = tasks(s.id)[-1]
    assert (task["child_id"], task["title"], task["asked_by"]) == (left["child_id"], "Left", "user"), task
    kept = store.read_jsonl(store.path(left["child_id"]) / "messages.jsonl")
    assert [r["text"][:9] for r in kept if r["t"] == "user" and not r.get("note")] == ["DO: SLOW ", "DO: SAY a"], "it is one chat"
    # The parent hears of that with the next message.
    s.ask("DO: SAY thanks")
    assert sum("DO: SAY and more" in n for n in s.notices()) == 1, s.notices()
    s.close()


def test_stopping_one_leaves_the_others():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Left => SLOW 100 ; SPAWN Right => SLOW 40 ; SAY ok")
    left = s.rows(lambda r: len(r) == 2 and all(x.get("doing", {}).get("what") == "writing" for x in r))[0]
    at = time.monotonic()
    s.cmd("child.cancel", child_id=left["child_id"])
    s.states("cancelled", "running")
    assert time.monotonic() - at < 3
    s.states("cancelled", "done")
    s.until(lambda e: e["data"].get("state") == "notice" and "The user stopped this" in e["data"]["token"])
    s.close()


def test_stopping_one_at_any_moment_stops_it():
    s = Screen(mode="off")
    for n, wait in enumerate((0, 0.3, 0.6, 0.9, 1.2)):
        at = len(s.heard)
        s.cmd("child.new", text="DO: SLOW 200")
        row = s.rows(lambda r: len(r) == n + 1, since=at)[-1]
        time.sleep(wait)
        began = time.monotonic()
        s.cmd("child.cancel", child_id=row["child_id"])
        s.rows(lambda r: len(r) == n + 1 and r[-1]["state"] == "cancelled", since=at)
        assert time.monotonic() - began < 4, wait
    s.close()


def test_a_cancel_of_the_parent_leaves_its_children_working():
    s = Screen(mode="off")
    id_ = s.cmd("chat", text="DO: SPAWN Its own => SLOW 60 & SAY all of it ; SLOW 200")
    s.rows(lambda r: len(r) == 1 and r[0].get("doing", {}).get("what") == "writing")
    s.cmd("cancel")
    s.until(lambda e: e["id"] == id_ and e["data"].get("state") == "cancelled")
    # The person writes while it works. The agent is told that it still does.
    s.ask("DO: SAY go on")
    assert any("<interrupted>" in n and "still at work: Its own." in n for n in s.notices()), s.notices()
    assert s.states("running")
    # And its result starts a turn, as it does after any other.
    s.states("done")
    s.until(lambda e: e["type"] == "token" and e["data"].get("state") == "done" and "heard Its own" in e["data"]["result"]["text"])
    assert "all of it" in tasks(s.id)[0]["result"] and not any("was stopped\n" in n for n in s.notices()), s.notices()
    s.close()


def test_a_child_that_ends_after_a_cancel_wakes_the_parent():
    s = Screen(mode="off")
    id_ = s.cmd("chat", text="DO: SPAWNWAIT Its own => SLOW 30 & SAY all of it ; SAY ok")
    s.rows(lambda r: len(r) == 1 and r[0].get("doing", {}).get("what") == "writing")
    s.cmd("cancel")
    s.until(lambda e: e["id"] == id_ and e["data"].get("state") == "cancelled")
    s.until(lambda e: e["type"] == "token" and e["data"].get("state") == "done" and "heard Its own" in e["data"]["result"]["text"])
    s.close()


def test_the_agent_cannot_sleep_until_a_child_is_done():
    s = Screen(mode="off")
    at = time.monotonic()
    s.ask("DO: SPAWN Its own => SLOW 40 ; SHELL sleep 30; echo waited ; SAY it is on its way")
    assert time.monotonic() - at < 15
    assert any("do not sleep while subagents work (Its own)" in r for r in s.refusals()), s.refusals()
    s.states("done")
    s.close()


def test_the_agent_cannot_hurry_a_child_that_works():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Its own => SLOW 60 ; SEND SAY wrap up now ; SEND SAY skip Kaveret ; SAY ok")
    assert sum("tells a subagent that is still working to stop short" in r for r in s.refusals()) == 1, s.refusals()
    s.states("done")
    kept = store.read_jsonl(store.path(tasks(s.id)[0]["child_id"]) / "messages.jsonl")
    sent = " ".join(r["text"] for r in kept if r["t"] == "user")
    assert "skip Kaveret" in sent and "wrap up" not in sent, sent
    s.close()


def test_a_child_is_hurried_when_the_user_asked_for_it():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Its own => SLOW 40 ; SENDASKED SAY wrap up now ; SAY ok")
    s.states("done")
    assert not s.refusals(), s.refusals()
    kept = store.read_jsonl(store.path(tasks(s.id)[0]["child_id"]) / "messages.jsonl")
    assert any("wrap up now" in r["text"] for r in kept if r["t"] == "user"), kept
    s.close()


def test_what_hurries_a_child():
    from handler.children import hurries
    for text in ("Time check: wrap up and return your best 6-8 picks now with whatever you have verified.",
                 "Please wrap up now with whatever verified leads you have.", "Return a compact summary now.",
                 "Wrap this up.", "Stop researching and send what you have.", "Finish up please", "Reply immediately with your list"):
        assert hurries(text), text
    for text in ("Taste update: they already follow Alon Eder. Avoid those acts. Still return 2-3 playlists.",
                 "More context: skip those two acts as well.", "Do not wrap up yet, there is more to find.", "Don't hurry.",
                 "Return the full list with sources when you are actually done.", "Reply in Hebrew now that the user asked for it.",
                 "The file is now in ~/out. Return its path too."):
        assert not hurries(text), text


def grown_old(child_id, days=2):
    """Make a finished child one with a long chat whose last reply was days ago."""
    path = store.path(child_id) / "messages.jsonl"
    then = lambda ts: (datetime.fromisoformat(ts) - timedelta(days=days)).isoformat()
    kept, talk = store.read_jsonl(path), []
    for n in range(12):
        talk += [{**kept[0], "text": f"Question {n}. " + "Some more about it. " * 400},
                 {"t": "assistant", "ts": kept[0]["ts"], "content": f"Answer {n}. " + "And what was found. " * 400, "u": {"provider": "openai", "model": "fake-1", "in": 200_000, "out": 10}}]
    kept = [{**r, "ts": then(r["ts"]), **({"u": {**r["u"], "in": 200_000}} if r.get("u") else {})} for r in [*talk, *kept]]
    store.write_jsonl(path, kept)


def compactions(child_id): return len(store.read_json(store.path(child_id) / "meta.json").get("compactions") or [])


def test_the_agent_is_asked_before_an_old_child_works_on():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Its own => SAY first ; SAY ok")
    id_ = s.states("done")[0]["child_id"]
    s.until(lambda e: e["data"].get("state") == "done" and "heard Its own" in str(e["data"].get("result")))
    send = lambda text, **more: "CHILD " + json.dumps({"action": "send", "child_id": id_, "text": f"DO: SAY {text}", **more})
    ends = lambda with_, at: s.rows(lambda r: r[0]["state"] == "done" and r[0]["said"].strip() == with_, since=at)
    # A short one just goes on.
    at = len(s.heard)
    s.ask(f"DO: {send('second')} ; SAY ok")
    ends("second", at)
    assert not s.refusals() and len(tasks(s.id)) == 2, s.refusals()

    grown_old(id_)
    s.ask(f"DO: {send('third')} ; SAY ok")
    assert len(s.refusals()) == 1 and "compact: true" in s.refusals()[0] and "200k tokens" in s.refusals()[0], s.refusals()
    assert len(tasks(s.id)) == 2, "nothing was started"
    at = len(s.heard)
    s.ask(f"DO: {send('third', compact=True)} ; SAY ok")
    ends("third", at)
    task = tasks(s.id)[-1]
    assert (task["result"].strip(), task["text"], len(tasks(s.id))) == ("third", "DO: SAY third", 3), task
    assert compactions(id_) == 1 and len(s.refusals()) == 1
    # What it was asked with is the shorter chat, and the message is not a part of the command.
    asked = next(r for r in reversed(fake_model.REQUESTS) if "DO: SAY third" in json.dumps(r["messages"]) and "<compacted>" in json.dumps(r["messages"]))
    assert "Answer 0. And what" not in json.dumps(asked["messages"]), "that is in the summary"

    # And without, when the details matter.
    grown_old(id_)
    at = len(s.heard)
    s.ask(f"DO: {send('fourth', compact=False)} ; SAY ok")
    ends("fourth", at)
    assert tasks(s.id)[-1]["result"].strip() == "fourth" and compactions(id_) == 1 and len(s.refusals()) == 1
    s.close()


def test_the_user_compacts_an_old_child_and_that_is_no_task():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Its own => SAY first ; SAY ok")
    id_ = s.states("done")[0]["child_id"]
    s.until(lambda e: e["data"].get("state") == "done" and "heard Its own" in str(e["data"].get("result")))
    assert s.watch(id_)[0]["data"]["replied"] == 0, "nothing to say of a short one"
    grown_old(id_)
    about = s.watch(id_)[0]["data"]
    assert time.time() - about["replied"] > 24 * 3600 and 0 < about["cache_ends"] < time.time() and about["context_used"] > 100_000, about
    at, heard = len(s.heard), len(s.notices())
    s.cmd("child.input", child_id=id_, text="/compact")
    s.states("running", since=at)
    s.child(lambda e: e["data"].get("compacted"), since=at)
    row = s.states("done", since=at)[0]
    assert row["said"].strip() == "first" and compactions(id_) == 1, row
    assert [t["text"] for t in tasks(s.id)] == ["DO: SAY first"], tasks(s.id)
    assert s.watch(id_)[0]["data"]["replied"] == 0, "it is a short one now"
    s.ask("DO: SAY go on")
    assert not any("child_update" in n for n in s.notices()[heard:]), s.notices()[heard:]
    s.close()


def test_what_is_only_a_sleep():
    from tools.shell.main import _idles
    for command, secs in {"sleep 30; echo waited": 30, "sleep 1m && date": 60, "sleep 20\nsleep 20": 40, "Start-Sleep -Seconds 30": 30,
                          "sleep 30; curl localhost": 0, "sleep 30; echo $(cat log)": 0, "make": 0, "echo hi": 0}.items():
        assert _idles(command) == secs, command


def test_two_children_ask_at_once_and_each_gets_its_own_answer():
    s = Screen()
    s.ask("DO: SPAWN Left => SHELL touch left.txt & SAY left ; SPAWN Right => SHELL touch right.txt & SAY right ; SAY ok")
    rows = s.states("waiting_user", "waiting_user")
    assert [r["ask"]["kind"] for r in rows] == ["permission"] * 2 and not any(r["ask"]["parent"] for r in rows), rows
    assert not [e for e in s.heard if e["type"] == "permission"], "it is not asked in the parent's chat"
    left, right = rows
    # The later one first. A request that is open is there when the child is opened.
    past = s.watch(right["child_id"])
    assert past[-1]["type"] == "permission" and past[-1]["data"]["args"]["command"] == "touch right.txt", past[-1]
    s.cmd("child.answer", child_id=right["child_id"], id=right["ask"]["id"], reply={"allow": True})
    s.child(lambda e: e["data"].get("type") == "answered" and e["id"] == right["ask"]["id"])
    s.states("waiting_user", "done")
    assert (Path(HOME) / "right.txt").exists() and not (Path(HOME) / "left.txt").exists()
    s.cmd("child.answer", child_id=left["child_id"], id=left["ask"]["id"], reply={"allow": False})
    s.states("done", "done")
    assert not (Path(HOME) / "left.txt").exists()
    s.close()


def test_a_question_goes_to_the_parent_and_then_to_the_person():
    s = Screen()
    s.ask("DO: SPAWN Painter => ASK which colour & SAY painted ; SAY the ANSWER is known")
    s.until(lambda e: e["data"].get("state") == "notice" and e["data"]["token"].startswith("Painter has a question"))
    s.states("done")
    kept = store.read_jsonl(store.path(tasks(s.id)[0]["child_id"]) / "messages.jsonl")
    assert any("Blue" in json.dumps(r.get("result")) for r in kept if r["t"] == "tool"), kept
    s.close()
    # A parent that reads it and says nothing leaves it to the person.
    s = Screen()
    s.ask("DO: SPAWN Painter => ASK which colour & SAY painted ; SAY hm")
    row = s.rows(lambda r: r and r[0]["state"] == "waiting_user")[0]
    assert row["ask"]["kind"] == "question" and not row["ask"]["parent"], row
    s.cmd("child.answer", child_id=row["child_id"], id=row["ask"]["id"], reply={"choice": "Red"})
    s.states("done")
    s.close()


def test_the_parent_cannot_allow_anything_or_give_more_than_it_has():
    s = Screen()
    s.ask('DO: SPAWN Open @{"mode": "auto"} => SAY no ; SAY ok')
    s.ask('DO: SPAWN Nowhere @{"cwd": "/no/such/folder"} => SAY no ; SAY ok')
    s.ask('DO: SPAWN Who @{"provider": "nobody"} => SAY no ; SAY ok')
    s.ask('DO: SPAWN Tools @{"tools": ["roster"]} => SAY no ; SAY ok')
    for part, said_ in zip(("asks more", "there is no folder", "nobody", "cannot have these tools"), s.refusals(), strict=True):
        assert part in said_, s.refusals()
    s.ask("DO: SPAWN Touch => SHELL touch no.txt ; SAY ok")
    row = s.states("waiting_user")[0]
    s.ask("DO: CHILD " + json.dumps({"action": "answer", "task_id": tasks(s.id)[0]["task_id"], "question_id": row["ask"]["id"], "answer": "yes"}))
    assert "only the user" in s.refusals()[-1]
    s.close()


def test_the_person_starts_one_beside_an_empty_chat():
    s = Screen(mode="off")
    at = len(s.heard)
    s.cmd("child.new", text="DO: SLOW 10 ; SAY checked the prices")
    row = s.rows(lambda r: r and r[0]["priority"])[0]
    s.states("done")
    time.sleep(1)
    assert not [e for e in s.heard if e["type"] == "token"], "it starts no turn"
    assert store.read_json(store.path(row["child_id"]) / "meta.json")["started_by"] == "user"
    asked = next(r for r in fake_model.REQUESTS if "checked the prices" in json.dumps(r["messages"]))
    assert "The user started you" in json.dumps(asked["messages"]) and "<parent_message>" not in json.dumps(asked["messages"][1:])
    # The chat it belongs to can be found again, and it is not beside it.
    sid = s.id
    s.cmd("session.new")
    s.cmd("session.list")
    listed = s.until(lambda e: e["type"] == "sessions")["data"]["sessions"]
    assert sid in [m["id"] for m in listed] and row["child_id"] not in [m["id"] for m in listed]
    s.close()


def test_the_agent_hears_of_the_persons_own_with_their_next_message():
    s = Screen(mode="off")
    s.ask("DO: SAY hello")
    turns = lambda: sum(e["type"] == "token" and e["data"].get("state") == "done" for e in s.heard)
    news = lambda title: [n for n in s.notices() if f'title="{title}"' in n]
    was = turns()
    s.cmd("child.new", text="DO: SLOW 30 ; SAY install.sh fails\\nand more of it")
    row = s.rows(lambda r: r and r[0]["priority"] and r[0]["untold"] and r[0]["state"] == "running")[0]
    s.ask("DO: SAY one")
    first = news(row["title"])
    assert len(first) == 1 and 'state="running"' in first[0] and 'started_by="user"' in first[0] and "Its task: DO: SLOW 30" in first[0], first
    s.rows(lambda r: r and not r[0]["untold"] and r[0]["state"] == "running")
    s.ask("DO: SAY two")
    assert len(news(row["title"])) == 1, "it hears that once"
    # The end waits for the next message too.
    s.rows(lambda r: r and r[0]["untold"] and r[0]["state"] == "done")
    time.sleep(1)
    assert turns() == was + 2 and len(news(row["title"])) == 1, "it starts no turn"
    at, task = len(s.heard), tasks(s.id)[0]["task_id"]
    s.ask(f'DO: CHILD {json.dumps({"action": "status", "task_id": task})} ; SAY three')
    last = news(row["title"])[-1]
    assert 'state="done"' in last and "install.sh fails\n" in last and "and more of it" not in last, last
    read = next(e["data"]["result"]["result"] for e in s.heard[at:] if e["data"].get("state") == "tool_output")
    assert "and more of it" in json.dumps(fake_model.REQUESTS[-1]["messages"]), read
    s.rows(lambda r: r and not r[0]["untold"], since=at)
    s.ask("DO: SAY four")
    assert len(news(row["title"])) == 2, news(row["title"])
    # Over before the agent heard of it, it is one line. So is more work for it.
    at = len(s.heard)
    s.cmd("child.new", text="DO: SAY quick")
    quick = s.rows(lambda r: len(r) == 2 and r[1]["state"] == "done", since=at)[1]
    s.cmd("child.input", child_id=quick["child_id"], text="DO: SAY and again")
    s.rows(lambda r: len(r) == 2 and r[1]["state"] == "done" and r[1]["said"].strip() == "and again", since=at)
    s.ask("DO: SAY five")
    got = news(quick["title"])
    assert len(got) == 1 and got[0].count("<child_update") == 1 and 'state="done"' in got[0] and "and again" in got[0], got
    s.ask("DO: SAY six")
    assert len(news(quick["title"])) == 1 and turns() == was + 6
    s.close()


def test_an_agent_that_works_hears_of_it_after_its_step():
    s = Screen(mode="off")
    id_ = s.cmd("chat", text="DO: SLOW 25 ; SAY the end")
    s.until(lambda e: e["id"] == id_ and e["data"].get("state") == "content")
    s.cmd("child.new", text="DO: SLOW 30 ; SAY mine")
    s.until(lambda e: e["data"].get("state") == "notice" and 'started_by="user"' in e["data"]["token"])
    s.until(lambda e: e["id"] == id_ and e["data"].get("state") == "done")
    assert s.rows(lambda r: r and not r[0]["untold"])
    s.close()


def test_another_chat_pauses_them_and_coming_back_goes_on():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Steps => " + " & ".join(["SLOW 5"] * 12) + " & SAY through ; SAY ok")
    s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
    sid = s.id
    s.cmd("session.new")
    s.until(lambda e: e["type"] == "children" and e["data"]["children"] == [], since=len(s.heard) - 1)
    time.sleep(1.5)             # the step that was running is let through
    asked = len([r for r in fake_model.REQUESTS if "through" in json.dumps(r["messages"])])
    pid = workers(sid)
    time.sleep(1.5)
    assert len([r for r in fake_model.REQUESTS if "through" in json.dumps(r["messages"])]) == asked, "it went on without its parent"
    assert pid and workers(sid) == pid
    at = len(s.heard)
    s.cmd("session.load", id=sid)
    s.states("running", since=at)
    s.states("done", since=at)
    assert workers(sid) in ([], pid) and tasks(sid)[0]["result"].strip() == "through"
    s.close()


def test_closing_ends_them_and_a_message_goes_on_from_there():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Long => SHELL echo found-it & SLOW 300 ; SPAWN Short => SAY short ; SAY ok")
    s.rows(lambda r: len(r) == 2 and r[0].get("doing", {}).get("what") == "writing" and r[1]["state"] == "done")
    sid = s.id
    assert len(workers(sid)) >= 1
    s.close()
    end = time.monotonic() + 10
    while workers(sid) and time.monotonic() < end: time.sleep(0.1)
    assert not workers(sid)
    s = Screen(mode="off")
    s.cmd("session.load", id=sid)
    row = s.states("failed", "done")[0]
    assert "CuaCode closed" in row["said"], row
    assert any(e["data"].get("state") == "tool_output" for e in s.watch(row["child_id"])), "what it had done is there"
    s.cmd("child.input", child_id=row["child_id"], text="DO: SAY going on")
    s.child(lambda e: e["data"].get("state") == "done")
    s.states("done", "done")
    asked = next(r for r in reversed(fake_model.REQUESTS) if "going on" in json.dumps(r["messages"]))
    assert "found-it" in json.dumps(asked["messages"]), "it remembers"
    s.close()


def test_a_parent_that_is_killed_takes_them_along():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Long => SLOW 300 ; SAY ok")
    s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
    s.proc.send_signal(signal.SIGKILL)
    end = time.monotonic() + 10
    while workers(s.id) and time.monotonic() < end: time.sleep(0.1)
    assert not workers(s.id)


def test_a_child_that_dies_is_said_to_have_failed_and_the_others_go_on():
    s = Screen(mode="off")
    s.ask("DO: " + " ; ".join(f"SPAWN N{n} => SLOW 100" for n in range(6)) + " ; SAY ok")
    # None of them waits, however many the person recommends.
    rows = s.states(*["running"] * 6)
    s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
    victim = next(p for p in workers(s.id))
    os.kill(victim, signal.SIGKILL)
    rows = s.rows(lambda r: sorted(x["state"] for x in r) == ["failed"] + ["running"] * 5)
    assert "process ended" in next(r for r in rows if r["state"] == "failed")["said"], rows
    s.close()


def test_a_turn_that_starts_as_the_frontend_leaves_does_not_keep_the_worker():
    from handler.protocol import IPC
    ipc = IPC.__new__(IPC)
    ipc._cancel, ipc._eof, ipc._running, ipc.background = (threading.Event() for _ in range(4))
    ipc._eof.set()
    ipc.begin_run()
    assert ipc.eof() and ipc.cancelled()


def test_a_child_whose_model_refuses_has_failed_with_the_reason():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Broken => FAIL ; SAY ok")
    row = s.states("failed")[0]
    assert "the model said no" in row["said"] or "refused" in row["said"].lower() or row["said"], row
    s.until(lambda e: e["data"].get("state") == "notice" and e["data"]["token"].startswith("Broken failed"))
    s.close()


def test_the_parent_goes_on_with_a_child_and_waits_for_one():
    s = Screen(mode="off")
    s.ask("DO: SPAWNWAIT Quick => SAY it is 42 ; SEND SAY second answer ; SAY ok")
    outs = [e["data"]["result"] for e in s.heard if e["data"].get("state") == "tool_output"]
    assert outs[0]["result"]["state"] == "done" and "result" not in outs[0]["result"], outs
    s.until(lambda e: e["data"].get("state") == "notice" and "second answer" in e["data"]["token"])
    assert not any("it is 42" in n for n in s.notices()), "it was heard as the answer to the call"
    assert len({t["child_id"] for t in tasks(s.id)}) == 1 and len(tasks(s.id)) == 2
    s.close()


def test_a_stricter_mode_holds_for_a_turn_that_is_running():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Later => SLOW 20 & SHELL touch strict.txt ; SAY ok")
    s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
    s.cmd("permission.mode", mode="ask")
    s.states("waiting_user")
    assert not (Path(HOME) / "strict.txt").exists()
    s.close()


def test_a_child_has_the_mode_the_person_set_for_subagents():
    s = Screen(mode="off")
    try:
        # A chat on yolo gives its children bypass, and the agent cannot give them more.
        s.ask('DO: SPAWN Open @{"mode": "off"} => SAY no ; SAY ok')
        s.until(lambda e: "must be one of ask, auto, bypass" in str((e["data"].get("result") or {}).get("error")))
        s.cmd("subagents.list")
        told = s.until(lambda e: e["data"].get("state") == "subagents")["data"]
        assert (told["permission"], told["default"]) == ("", "bypass"), told
        # One that is at work gets a stricter mode at once, and the chat keeps its own.
        s.ask("DO: SPAWN Later => SLOW 20 & SHELL touch chosen.txt ; SAY ok")
        s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
        s.watch(tasks(s.id)[0]["child_id"])
        s.until(lambda e: e["type"] == "child" and '"mode": "bypass"' in json.dumps(e))
        s.cmd("subagents.mode", mode="ask")
        row = s.states("waiting_user")[0]
        assert not (Path(HOME) / "chosen.txt").exists()
        s.ask("DO: SHELL touch own.txt ; SAY ok")
        assert (Path(HOME) / "own.txt").exists()
        s.cmd("child.answer", child_id=row["child_id"], id=row["ask"]["id"], reply={"allow": True})
        s.states("done")
        s.close()
        # More than the chat has, because the person chose it.
        s = Screen(mode="ask")
        s.cmd("subagents.mode", mode="bypass")
        s.ask("DO: SPAWN Free => SHELL touch free.txt & SAY ok ; SAY ok")
        s.states("done")
        assert (Path(HOME) / "free.txt").exists()
        s.cmd("subagents.mode", mode="off")
        s.until(lambda e: "cannot have the permission mode off" in str(e["data"].get("error")))
    finally:
        # The config is shared with the tests after this one.
        at = len(s.heard)
        s.cmd("subagents.mode", mode="")
        s.until(lambda e: e["data"].get("state") == "subagents" and e["data"]["permission"] == "", since=at)
        s.close()


def test_the_same_chat_in_two_windows_has_one_that_runs_them():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Long => SLOW 60 & SAY fine ; SAY ok")
    s.rows(lambda r: r and r[0].get("doing", {}).get("what") == "writing")
    other = Screen(mode="off")
    other.cmd("session.load", id=s.id)
    other.until(lambda e: e["type"] == "children" and e["data"]["children"])
    other.cmd("child.new", text="DO: SAY no")
    other.until(lambda e: "open in another window" in str(e["data"].get("error")))
    other.close()
    s.states("done")
    s.close()


def test_a_child_cannot_be_opened_as_a_chat_and_goes_with_its_parent():
    s = Screen(mode="off")
    s.ask("DO: SPAWN One => SAY a ; SAY ok")
    s.states("done")
    sid, child = s.id, tasks(s.id)[0]["child_id"]
    s.cmd("session.load", id=child)
    s.until(lambda e: "belongs to another one" in str(e["data"].get("error")))
    s.until(lambda e: e["data"].get("state") == "done" and "heard One" in str((e["data"].get("result") or {}).get("text")))
    s.cmd("session.new")
    s.cmd("session.delete", id=sid)
    s.until(lambda e: e["data"].get("state") == "deleted")
    assert not store.path(sid).exists() and not store.path(child).exists()
    s.close()


def test_what_was_saved_by_the_first_version_opens():
    s = Screen(mode="off")
    s.ask("DO: SPAWN Old => SAY from before ; SAY ok")
    s.states("done")
    s.close()
    sid = s.id
    task = tasks(sid)[0]
    old = {"task_id": task["task_id"], "child_id": task["child_id"], "title": "Old", "origin": "parent", "provider": "openai",
           "model": "fake-1", "effort": "", "mode": "off", "tools": None, "apps": [], "cwd": HOME, "policy": {"max_rounds": 0},
           "state": "done", "paused": False, "stop": "done", "started": task["started"], "ended": task["ended"], "active_seconds": 4.5,
           "result": "from before", "notices": [], "delivered": True, "delivered_at": "", "parent_text": "x"}
    (store.path(sid) / "children.json").write_text(json.dumps({"tasks": [old], "pending_questions": []}))
    chat = store.path(task["child_id"]) / "messages.jsonl"
    lines = chat.read_text().splitlines()
    first = json.loads(lines[0])
    first["text"] = "<child_agent>\nYou are a child agent.\n</child_agent>\n\n" + first["text"]
    chat.write_text("\n".join([json.dumps(first), *lines[1:]]) + "\n")
    s = Screen(mode="off")
    s.cmd("session.load", id=sid)
    row = s.states("done")[0]
    assert row["secs"] == 4.5 and row["said"] == "from before", row
    past = s.watch(row["child_id"])
    assert next(e for e in past if e["data"].get("state") == "user")["data"]["token"] == "DO: SAY from before"
    s.cmd("child.input", child_id=row["child_id"], text="DO: SAY still works")
    s.child(lambda e: e["data"].get("state") == "done")
    s.close()


if __name__ == "__main__":
    only, failed = (sys.argv[1:] or [""])[0], 0
    for name, fn in list(globals().items()):
        if not name.startswith("test_") or only not in name: continue
        began = time.monotonic()
        try: fn(); print(f"ok   {name} ({time.monotonic() - began:.1f}s)", flush=True)
        except Exception as e:
            failed += 1
            print(f"FAIL {name}: {type(e).__name__} {e}", flush=True)
    sys.exit(1 if failed else 0)
