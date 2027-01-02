#!/usr/bin/env python3
"""Old chats keep their input and final answers, and nothing else.

Runs against a scratch CUACODE_HOME. The end also starts a real worker and flips the
opt-in setting over its wire.
"""
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
HOME = tempfile.mkdtemp(prefix="retention-check-")
os.environ["CUACODE_HOME"] = HOME

from handler import config, retention, usage
from handler.session import blobs, store
from handler.session.main import Session

NOW = "2026-12-31T19:00:00+00:00"
OLD = "2026-11-29T10:00:00+00:00"


def check(name, cond, detail=""):
    if not cond: raise AssertionError(f"{name}: {detail}")
    print("ok  ", name)


def write_session(sid, updated, records, meta_add=None, blobs_dir=None):
    d = store.sessions_root() / sid
    d.mkdir(parents=True)
    meta = {"id": sid, "created": "2026-11-01T09:00:00+00:00", "updated": updated,
            "provider": "ollama", "origin": "ollama", "model": "m", "effort": "high",
            "title": "An old chat", "title_source": "user", "title_attempts": 0, "cwd": "/tmp/x",
            "records": len(records), "turns": sum(1 for r in records if r.get("t") == "assistant"),
            "usage": {"in": 120, "out": 50, "rounds": 2}, "read_files": ["a.txt"], **(meta_add or {})}
    store.write_json(d / "meta.json", meta)
    store.write_jsonl(d / "messages.jsonl", records)
    return d


def junk(d, name, size=2000):
    p = d / name
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(b"x" * size)
    return p


def full_chat(sid, updated, b64a="aW5wdXQtaW1hZ2U=", b64b="dG9vbC1pbWFnZQ==", extra_meta=None):
    d = store.sessions_root() / sid
    d.mkdir(parents=True)
    input_ref = blobs.put(d / "blobs", b64a)
    tool_ref = blobs.put(d / "blobs", b64b)
    blobs.put(d / "blobs", "dW51c2VkLWJsb2I=")
    records = [
        {"t": "user", "ts": OLD, "text": "What is in this picture?", "clock": "10:00", "images": [{"name": "cat.png", "b64": input_ref}]},
        {"t": "recall", "ts": OLD, "text": "Relevant memories: private pointer"},
        {"t": "assistant", "ts": OLD, "p": "ollama", "thinking": "SECRET THOUGHT", "content": "I will look.",
         "calls": [{"name": "shell", "args": {"command": "echo SECRET_TOOL_ARG"}}], "u": {"in": 100, "out": 10}},
        {"t": "tool", "ts": OLD, "name": "shell", "result": {"stdout": "SECRET_TOOL_OUTPUT", "images": [tool_ref]}},
        {"t": "user", "ts": OLD, "note": True, "text": "<todo_status>runtime reminder</todo_status>"},
        {"t": "peer", "ts": OLD, "from": "x", "from_name": "Other", "from_cwd": "/tmp", "text": "peer secret"},
        {"t": "assistant", "ts": OLD, "p": "ollama", "thinking": "SECRET FINAL THOUGHT", "content": "The picture shows a cat.",
         "calls": [], "u": {"in": 120, "out": 40}},
        {"t": "usage", "ts": OLD, "u": {"in": 5, "out": 5}},
        {"t": "end", "ts": OLD, "how": "done"},
        {"t": "goal", "ts": OLD, "text": "finish the task", "tone": "info"},
        {"t": "user", "ts": OLD, "text": "Thanks. One more thing?"},
        {"t": "assistant", "ts": OLD, "p": "ollama", "content": "No, that was all."},
    ]
    meta = {"id": sid, "created": "2026-11-20T09:00:00+00:00", "updated": updated,
            "provider": "ollama", "origin": "ollama", "model": "m", "effort": "high",
            "title": "Cat picture", "title_source": "user", "title_attempts": 0, "cwd": "/tmp/x",
            "records": len(records), "turns": 3, "usage": {"in": 999, "out": 111, "rounds": 9},
            "read_files": ["/tmp/x/a.txt"], "goal": {"text": "finish the task"},
            "compactions": [{"ts": OLD, "n": 1, "archive": "archive/01.jsonl"}], **(extra_meta or {})}
    store.write_json(d / "meta.json", meta)
    store.write_jsonl(d / "messages.jsonl", records)
    store.write_jsonl(d / "archive" / "01.jsonl", records)
    store.write_jsonl(d / "folds" / "00.jsonl", records)
    junk(d, "screenshots/tool.png", 5000)
    junk(d, "file_undo/a.txt", 3000)
    junk(d, "notebook/deep/work.bin", 70000)
    junk(d, "names.jsonl", 20)
    junk(d, "todo.json", 20)
    junk(d, "sections.json", 20)
    junk(d, "children.json", 20)
    junk(d, "children.lock", 0)
    junk(d, "peers.jsonl", 20)
    junk(d, "records.jsonl", 20)
    junk(d, "worker.pid", 0)
    junk(d, "unknown-sidecar.bin", 700)
    return d, input_ref, tool_ref


def compacted_chat():
    """A chat that was compacted twice by the code that does it, with a message typed during a turn."""
    s = Session.create(provider="ollama", model="m")
    def turn(n):
        s.add_user(f"prompt {n}")
        s.add_assistant("SECRET THOUGHT", "Looking.", [{"name": "shell", "args": {"command": "echo hello world"}}], usage={"in": 100, "out": 10, "cache": 40, "model": "m", "provider": "ollama"})
        s.add_tool("shell", {"stdout": "hello world"})
        s.add_user("<steer>", note=True, said=[{"text": f"typed during {n}", "images": []}])
        s.add_user("<todo_status>runtime reminder</todo_status>", note=True)
        s.add_assistant("", f"answer {n}", [], usage={"in": 200, "out": 20, "model": "m", "provider": "ollama"})
        s.commit()
    for n in (1, 2, 3):
        if n > 1: s.rewrite([{"t": "compact", "ts": OLD, "text": f"summary {n}"}, *s.records()[-1:]], {})
        turn(n)
    return s


def age(d):
    store.write_json(d / "meta.json", {**store.read_json(d / "meta.json"), "updated": OLD})


def spent(u):
    return {k: u.get(k) for k in ("in", "out", "cache", "rounds", "peak", "models", "days")}


def compacted():
    s = compacted_chat()
    d, was = s.dir, store.read_json(s.dir / "meta.json")
    check("the chat is a compacted one", len(list((d / "archive").iterdir())) == 2 and was["usage"]["in"] == 900 and was["turns"] == 6, was)
    check("a compacted chat is cleaned", retention.sweep(30, now="2027-03-01T00:00:00+00:00", exclude=[p.name for p in store.sessions_root().iterdir() if p != d])["sessions"] == 1)
    raw = store.read_jsonl(d / "messages.jsonl")
    words = [r["said"][0]["text"] if r.get("said") else r.get("text") or r.get("content") for r in raw]
    check("every prompt and answer from before a compaction is kept, once and in order",
          words == [w for n in (1, 2, 3) for w in (f"prompt {n}", f"typed during {n}", f"answer {n}")], words)
    check("what it ran is not", not (d / "archive").exists() and not any(w in (d / "messages.jsonl").read_text() for w in ("hello world", "SECRET", "summary", "runtime reminder")))
    meta = store.read_json(d / "meta.json")
    check("its tokens and turns are what they were", spent(meta["usage"]) == spent(was["usage"]) and meta["turns"] == 6, meta)
    check("the usage page counts them", spent(usage.rollup(metas=[meta])["total"])["in"] == 900)
    # Used again, it goes on from what it had.
    again = Session.open(s.id)
    again.add_user("one more")
    again.add_assistant("", "answer 4", [], usage={"in": 50, "out": 5, "model": "m", "provider": "ollama"})
    again.commit()
    meta = store.read_json(d / "meta.json")
    check("a cleaned chat that is used again adds to its tokens", meta["usage"]["in"] == 950 and meta["usage"]["rounds"] == 7 and meta["turns"] == 7, meta)
    age(d)
    retention.sweep(30, now=NOW)
    meta = store.read_json(d / "meta.json")
    check("and keeps them when it is cleaned again", meta["usage"]["in"] == 950 and meta["turns"] == 7 and len(store.read_jsonl(d / "messages.jsonl")) == 11, meta)
    # Cleaned before the totals were kept under `past`, which the next sweep puts right.
    old = {k: v for k, v in meta.items() if k != "past"}
    store.write_json(d / "meta.json", {**old, "turns": 4})
    pruned = meta["pruned"]
    retention.sweep(30, now=NOW)
    meta = store.read_json(d / "meta.json")
    check("a chat that was cleaned without them gets its totals back", meta["past"]["usage"]["in"] == 950 and meta["turns"] == 7 and meta["pruned"] == pruned, meta)
    check("which is done once", retention.sweep(30, now=NOW)["sessions"] == 0)
    # A compaction can keep an older message and take out the ones around it.
    said = [{"t": "user", "ts": f"2026-11-20T10:00:0{n}+00:00", "text": f"m{n}"} for n in range(5)]
    d = write_session("20261120-100000-order", OLD, [{"t": "compact", "ts": OLD, "text": "summary"}, said[1], said[4]])
    store.write_jsonl(d / "archive" / "01.jsonl", said[:4])
    retention.sweep(30, now=NOW)
    check("they are in the order they were said", [r["text"] for r in store.read_jsonl(d / "messages.jsonl")] == ["m0", "m1", "m2", "m3", "m4"])
    # Killed after the words were written and before the archives went.
    s = compacted_chat()
    d, was = s.dir, store.read_json(s.dir / "meta.json")
    live = store.read_jsonl(d / "messages.jsonl")
    store.write_jsonl(d / "messages.jsonl", retention._once(retention.kept(store.archived(d, live) + live)))
    age(d)
    retention.sweep(30, now=NOW)
    meta = store.read_json(d / "meta.json")
    check("a sweep that was killed halfway is finished by the next one", len(store.read_jsonl(d / "messages.jsonl")) == 9 and meta["usage"]["in"] == was["usage"]["in"] and meta["turns"] == 6, meta)


def main():
    blank = config.load()
    check("a fresh config opts out", blank["retention"] == {"days": 0} and config.retention_days() == 0)

    old_sid, boundary_sid, recent_sid = "20261129-100000-old1", "20261201-190000-edge", "20261230-120000-new1"
    d, input_ref, tool_ref = full_chat(old_sid, OLD, extra_meta={"pinned": "2026-12-01T00:00:00+00:00"})
    before_bytes = retention._size(d)
    # Off by default, and an explicit zero, touch nothing.
    check("the setting defaults to off", retention.sweep()["sessions"] == 0 and (d / "notebook/deep/work.bin").exists())
    check("zero days touches nothing", retention.sweep(0, now=NOW)["sessions"] == 0 and (d / "screenshots/tool.png").exists())
    check("the open chat is never cleaned", retention.sweep(30, now=NOW, exclude=[old_sid])["sessions"] == 0)

    recent_raw = [{"t": "user", "ts": NOW, "text": "new question"},
                  {"t": "assistant", "ts": NOW, "thinking": "still thinking", "content": "",
                   "calls": [{"name": "shell", "args": {"command": "ls"}}]},
                  {"t": "tool", "ts": NOW, "name": "shell", "result": {"stdout": "kept"}}]
    recent = write_session(recent_sid, "2026-12-30T12:00:00+00:00", recent_raw)
    recent_file = junk(recent, "notebook/work.bin", 40000)
    recent_before = (recent / "messages.jsonl").read_text()
    edge = write_session(boundary_sid, "2026-12-01T19:00:00+00:00", recent_raw)

    stats = retention.sweep(30, now=NOW)
    check("only the chat older than 30 days is cleaned", stats["sessions"] == 1 and stats["errors"] == 0, stats)
    raw = store.read_jsonl(d / "messages.jsonl")
    check("only the person's input and final answers remain", [r["t"] for r in raw] == ["user", "assistant", "user", "assistant"], raw)
    check("the input is whole, pictures included", raw[0]["text"] == "What is in this picture?" and raw[0]["images"][0]["b64"] == input_ref and raw[0].get("clock") == "10:00")
    check("final answers lose thinking, calls and usage", all(set(r) == {"t", "ts", "content"} for r in raw if r["t"] == "assistant"), raw)
    check("final answer words survive", raw[1]["content"] == "The picture shows a cat." and raw[3]["content"] == "No, that was all.")
    text = (d / "messages.jsonl").read_text()
    for secret in ("SECRET THOUGHT", "SECRET FINAL THOUGHT", "SECRET_TOOL_ARG", "SECRET_TOOL_OUTPUT", "runtime reminder", "peer secret", "private pointer", "finish the task", "echo SECRET"):
        check(f"{secret!r} is gone from the chat", secret not in text)
    check("runtime notes are gone", all(not r.get("note") for r in raw))
    check("tool calls and thinking records are gone", not any(r["t"] in ("tool", "thinking", "recall", "peer", "usage", "end", "goal", "compact") for r in raw))
    for gone in ("screenshots", "file_undo", "notebook", "archive", "folds", "names.jsonl", "todo.json", "sections.json", "children.json", "children.lock", "peers.jsonl", "records.jsonl", "worker.pid", "unknown-sidecar.bin"):
        check(f"{gone} is removed", not (d / gone).exists())
    check("only blobs the kept input needs remain", sorted(p.name for p in (d / "blobs").iterdir()) == [input_ref["$blob"] + ".b64"])
    meta = store.read_json(d / "meta.json")
    check("metadata stays for the listing", meta["title"] == "Cat picture" and meta["created"] == "2026-11-20T09:00:00+00:00" and meta["updated"] == OLD and meta["usage"]["in"] == 999 and meta["pinned"].startswith("2026-12-01") and meta["goal"]["text"] == "finish the task" and meta["read_files"] == ["/tmp/x/a.txt"])
    p = meta["pruned"]
    check("the pruned record says what went", p["days"] == 30 and p["records_before"] == 12 and p["records_after"] == 4 and p["records_removed"] == 8 and p["turns_before"] == 3 and p["at"] == NOW and p["bytes_before"] == before_bytes, p)
    check("records are counted again and turns are not lost", meta["records"] == 4 and meta["turns"] == 3, meta)
    check("reported savings match the folder", stats["freed"] == before_bytes - retention._size(d) and stats["freed"] > 70000, stats)

    check("a recent chat keeps its thinking and tools", (recent / "messages.jsonl").read_text() == recent_before and recent_file.exists())
    edge_raw = store.read_jsonl(edge / "messages.jsonl")
    check("exactly 30 days old is not older than 30 days", any(r.get("thinking") == "still thinking" for r in edge_raw))
    check("running again changes nothing", retention.sweep(30, now=NOW)["sessions"] == 0)
    opened = Session.open(old_sid)
    check("an old chat opens with its kept records", [r["t"] for r in opened.records()] == ["user", "assistant", "user", "assistant"])
    msgs = opened.messages()
    check("the kept records replay for a model", len(msgs) == 4 and msgs[1]["role"] == "assistant" and "cat" in str(msgs[1]["content"]), msgs)
    # If the old chat is used again, what the new work leaves behind is cleaned when it ages too.
    opened.add_tool("shell", {"stdout": "SECRET LATER TOOL"})
    opened.commit()
    again_meta = store.read_json(d / "meta.json")
    again_meta["updated"] = OLD
    store.write_json(d / "meta.json", again_meta)
    check("a cleaned chat that gets new tool records is cleaned again", retention.sweep(30, now=NOW)["sessions"] == 1 and "SECRET LATER TOOL" not in (d / "messages.jsonl").read_text())
    sixty = write_session("20261101-120000-sixty", "2026-11-01T12:00:00+00:00", recent_raw)
    check("3 months keeps a chat that is only 60 days old", retention.sweep(90, now=NOW)["sessions"] == 0 and (sixty / "messages.jsonl").read_text() == recent_before)
    check("30 days cleans that same 60 day old chat", retention.sweep(30, now=NOW)["sessions"] == 1 and "still thinking" not in (sixty / "messages.jsonl").read_text())

    compacted()

    # Opting in and out through the real worker.
    config.set_retention(0)
    old2, _, _ = full_chat("20261101-080000-old2", OLD)
    proc = subprocess.Popen([sys.executable, "main.py"], cwd=str(ROOT), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1,
                            env={**os.environ, "PYTHONPATH": str(ROOT), "CUACODE_HOME": HOME})
    lines = queue.Queue()
    errs = []
    threading.Thread(target=lambda: [lines.put(l) for l in proc.stdout], daemon=True).start()
    threading.Thread(target=lambda: errs.append(proc.stderr.read()), daemon=True).start()

    def until(want, timeout=15.0):
        end = time.monotonic() + timeout
        seen = []
        while time.monotonic() < end:
            try: e = json.loads(lines.get(timeout=0.2))
            except queue.Empty: continue
            seen.append(e)
            if want(e): return e, seen
        raise AssertionError(f"no matching event; saw {seen[-5:]}; stderr {''.join(errs)[-500:]}")

    def send(action, fields=None):
        proc.stdin.write(json.dumps({"type": "cmd", "id": action, "data": {"action": action, **(fields or {})}}) + "\n")
        proc.stdin.flush()

    ready, _ = until(lambda e: e.get("type") == "status" and e.get("data", {}).get("state") == "ready")
    send("retention.list")
    got, _ = until(lambda e: e.get("type") == "retention")
    check("retention.list says it starts off and offers 30 days or 3 months", got["data"] == {"days": 0, "choices": [0, 30, 90]}, got)
    send("retention.set", {"days": 30})
    got, _ = until(lambda e: e.get("type") == "retention")
    check("retention.set turns it on for 30 days", got["data"]["days"] == 30, got)
    check("opting in cleans old chats at once", not (old2 / "notebook").exists() and not (old2 / "messages.jsonl").read_text().count("SECRET_TOOL"))
    check("the choice is written in config.json", json.load(open(Path(HOME) / "config.json"))["retention"] == {"days": 30})
    send("retention.set", {"days": 90})
    got, _ = until(lambda e: e.get("type") == "retention")
    check("3 months is kept as 90 days", got["data"]["days"] == 90 and json.load(open(Path(HOME) / "config.json"))["retention"] == {"days": 90}, got)
    send("retention.set", {"days": 0})
    got, _ = until(lambda e: e.get("type") == "retention")
    check("retention.set turns it off", got["data"]["days"] == 0 and json.load(open(Path(HOME) / "config.json"))["retention"] == {"days": 0}, got)
    send("retention.set", {"days": "lots"})
    got, _ = until(lambda e: e.get("type") == "status" and e.get("data", {}).get("state") == "error")
    check("a value that is not a number of days is refused", "how many days" in got["data"].get("error", ""), got)
    proc.stdin.close()
    try: proc.wait(timeout=10)
    except subprocess.TimeoutExpired: proc.kill()

    # With the setting on, a worker start sweeps by itself in the background.
    config.set_retention(30)
    old3, _, _ = full_chat("20261001-080000-old3", OLD)
    retention._state["ran"] = 0.0
    check("a kick starts when the setting is on", retention.kick() is True)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline and (old3 / "notebook").exists(): time.sleep(0.05)
    check("the background sweep cleans without being asked again", not (old3 / "notebook").exists() and store.read_json(old3 / "meta.json")["pruned"]["days"] == 30)
    check("it does not sweep twice in a row", retention.kick() is False)
    config.set_retention(0)
    print("retention ok")


if __name__ == "__main__":
    main()
