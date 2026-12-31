"""What a reopened chat and the menus are told, off the records on disk.

    python3 tests/test_reopen.py
"""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="reopen-")

from handler import commands, context, usage
from handler.agent import inline
from handler.session.main import Session

# The file tool finds its own helpers by its folder, the way the loader runs it.
sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "tools", "file"))
import _diff


def at(n): return f"2026-01-01T00:00:{n:02d}+00:00"


DAY = 1767225600  # at(0), in seconds since 1970


def replayed(records):
    sess = Session("s", {"provider": "ollama"}, records)
    out = []
    ipc = SimpleNamespace(reply=lambda env, kind, data: out.append(data))
    commands.replay(SimpleNamespace(sess=sess, ipc=ipc), None)
    return out


TURN = [{"t": "user", "ts": at(0), "text": "hi"},
        {"t": "assistant", "ts": at(4), "content": "a", "thinking": "hm", "u": {"out": 30, "think_secs": 1.5}},
        {"t": "assistant", "ts": at(9), "content": "b", "u": {"out": 12}}]


def test_a_turn_ends_with_what_it_cost():
    got = replayed(TURN + [{"t": "end", "ts": at(10), "how": "stopped"}])
    assert got[-1] == {"state": "turn_end", "how": "stopped", "secs": 10.0, "at": DAY + 10, "tokens": 42}, got[-1]
    assert [d["secs"] for d in got if d["state"] == "thinking"] == [1.5]
    assert sum(d["state"] == "turn_end" for d in got) == 1


def test_a_step_keeps_its_name():
    sess = Session("named", {"provider": "ollama"}, TURN)
    sess.name_step("hm", "lost: there is no such chat on disk")
    assert not sess.dir.exists(), "a name made a chat that was not there"
    sess.dir.mkdir(parents=True)
    sess.name_step(" hm\n", "Reading the router")
    sess.name_step("something else", "Running the suite")
    out = []
    commands.replay(SimpleNamespace(sess=sess, ipc=SimpleNamespace(reply=lambda env, kind, data: out.append(data))), None)
    assert [d.get("name") for d in out if d["state"] == "thinking"] == ["Reading the router"]
    assert "name" not in next(d for d in replayed(TURN) if d["state"] == "thinking")


def test_a_chat_from_before_endings_were_written():
    got = replayed(TURN + [{"t": "user", "ts": at(20), "text": "more"}])
    ends = [d for d in got if d["state"] == "turn_end"]
    assert ends == [{"state": "turn_end", "how": "", "secs": 9.0, "at": DAY + 9, "tokens": 42}], ends
    assert got[-1]["state"] == "user", "a turn with no answer was given an ending"
    old = [{k: v for k, v in r.items() if k != "ts"} for r in TURN]
    assert not {"secs", "at"} & set(replayed(old)[-1]), "a time was made up for records without one"


def test_what_was_typed_mid_turn_is_the_readers():
    note = {"t": "user", "ts": at(5), "note": True, "text": "[for the model] go left",
            "said": [{"text": "go left", "images": ["x.png"]}], "show": "a job finished"}
    got = replayed(TURN[:2] + [note] + TURN[2:])
    mid = [d for d in got if d.get("mid")]
    assert mid == [{"state": "user", "token": "go left", "mid": True, "images": [{"name": "x.png"}]}], mid
    assert {"state": "notice", "token": "a job finished"} in got
    assert not any("[for the model]" in str(d.get("token")) for d in got)
    assert got[-1]["tokens"] == 42, "a message in the middle split the turn"


def test_an_ending_never_reaches_a_model():
    end = {"t": "end", "ts": at(10), "how": "done"}
    plain, ended = (Session("s", {"provider": "ollama"}, r).messages() for r in (TURN, TURN + [end]))
    assert plain == ended


def test_how_full_a_reopened_chat_is():
    said = context.last_measured
    rounds = [{"t": "assistant", "ts": at(4), "u": {"in": 900, "out": 30}}, {"t": "assistant", "ts": at(9), "u": {"in": 1000, "out": 12}}]
    assert said(rounds) == {"input": 1000, "output": 12}
    assert said([{"t": "compact", "ts": at(5)}, *rounds]) == {"input": 1000, "output": 12}
    assert said([{"t": "compact", "ts": at(10)}, *rounds]) == {}, "a size from before the compaction"
    assert said([{"t": "user", "ts": at(1), "text": "hi"}]) == {}


def test_a_compacted_chat_reopens_with_the_size_it_came_to():
    said = context.how_full
    old = {"t": "assistant", "ts": at(4), "u": {"in": 239000, "out": 30}}
    did = {"t": "compact", "ts": at(10), "text": "x", "shown": {"used": 239030, "now": 85000}}
    assert said([did, old]) == {"input": 85000, "output": 0, "guess": True}
    # The next reply has the real one.
    assert said([did, old, {"t": "assistant", "ts": at(12), "u": {"in": 80000, "out": 12}}]) == {"input": 80000, "output": 12}
    # One from before the size was kept has nothing to say, and neither has an empty chat.
    assert said([{"t": "compact", "ts": at(10), "text": "x"}, old]) == {} == said([])


def test_a_compacted_history_claims_nothing_for_the_turn_whose_records_are_gone():
    records = [
        {"t": "user", "ts": at(0), "text": "first"},
        {"t": "assistant", "ts": at(4), "content": "a", "u": {"out": 30}},
        {"t": "compact", "ts": at(12), "text": "State now: the work so far"},
        {"t": "assistant", "ts": at(15), "content": "after", "u": {"out": 5}},
        {"t": "user", "ts": at(20), "text": "second"},
        {"t": "assistant", "ts": at(24), "content": "b", "u": {"out": 12}},
        {"t": "end", "ts": at(25), "how": "done"},
    ]
    got = replayed(records)
    ends = [d for d in got if d["state"] == "turn_end"]
    assert ends == [{"state": "turn_end", "how": "done", "secs": 5.0, "at": DAY + 25, "tokens": 12}], ends
    assert {"state": "notice", "token": "Earlier messages were compacted"} in got
    shown = {"freed": 9000, "said": 4, "note": "the job"}
    got = replayed([{"t": "compact", "ts": at(12), "text": "x", "shown": shown}])
    assert got[0].get("compacted") == shown, "a reopened chat cannot say what its compaction kept"


def test_a_compacted_chat_reopens_as_it_was():
    """Every message, and each compaction where it happened. On disk the record of one is in
    front of the messages it kept."""
    def step(n): return [{"t": "assistant", "ts": at(n), "content": f"c{n}", "calls": [{"name": "shell", "args": {"n": n}}]},
                         {"t": "tool", "ts": at(n), "name": "shell", "result": {"n": n}}]
    def compact(n): return {"t": "compact", "ts": at(n), "text": "a note", "shown": {"note": f"k{n}"}}
    sess = Session.create()
    sess._pending = [{"t": "user", "ts": at(0), "text": "first"}, *step(1), *step(2), *step(3)]
    sess.commit()
    # Twice, each keeping the step before it, and then a step that is not on disk yet.
    sess.rewrite([compact(4), *step(3)])
    sess._pending = step(5) + step(6)
    sess.commit()
    sess.rewrite([compact(7), *step(6)])
    sess._pending = step(8)
    out = []
    commands.replay(SimpleNamespace(sess=sess, ipc=SimpleNamespace(reply=lambda env, kind, data: out.append(data))), None)
    said = [d["token"] if d["state"] == "content" else d["compacted"]["note"] for d in out if d["state"] in ("content", "notice")]
    assert said == ["c1", "c2", "c3", "k4", "c5", "c6", "k7", "c8"], said
    # A step opens on its own call, however long ago it was.
    drawn = [d["index"] for d in out if d["state"] == "tool_output"]
    assert drawn == list(range(6)), drawn
    assert [commands.tool_detail(sess, n)["args"]["n"] for n in drawn] == [1, 2, 3, 5, 6, 8]
    # The model still has only what is left.
    assert [r["t"] for r in sess.records()] == ["compact", "assistant", "tool", "assistant", "tool"]
    # From when the folder had another name.
    (sess.dir / "archive").rename(sess.dir / "folds")
    assert Session.open(sess.id).history() == sess.history()[:-2]


def test_a_peer_message_reopens_without_the_tag_the_model_reads():
    tagged = ('<peer_message from="agent-a" session="s1" cwd="/work" sent="2026-01-01T00:00:04+00:00">\n'
              'please check the build\nand report back\n</peer_message>')
    records = [
        {"t": "peer", "ts": at(0), "from": "agent-a", "from_name": "builder",
         "from_cwd": "/work", "text": tagged},
        {"t": "peer", "ts": at(1), "from": "agent-b", "from_name": "tester",
         "from_cwd": "/work", "text": "plain words from a mid-turn message"},
    ]
    got = [d for d in replayed(records) if d["state"] == "peer"]
    assert got == [
        {"state": "peer", "token": "Message from builder\nplease check the build\nand report back"},
        {"state": "peer", "token": "Message from tester\nplain words from a mid-turn message"},
    ], got


def test_the_file_menu_lists_what_git_would():
    root = Path(tempfile.mkdtemp(prefix="find-"))
    for name in ("top.py", "src/deep/a.rs", "out/built", "new file"):
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text("x")
    (root / ".gitignore").write_text("out/\n")
    assert "out/built" in commands.find_paths(str(root)), "no git, so nothing says to leave it out"
    assert commands.find_paths(str(root), walk=False) == [], "nobody asked yet, so the folder is not searched"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    got = commands.find_paths(str(root))
    assert commands.find_paths(str(root), walk=False) == got
    assert "out/built" not in got and {"top.py", "new file", "src/", "src/deep/", "src/deep/a.rs"} <= set(got), got
    assert got.index("top.py") < got.index("src/deep/a.rs"), "the nearest is not first"


def test_a_picture_reopens_with_where_it_is():
    from handler.session import blobs
    root = Path(tempfile.mkdtemp(prefix="shot-"))
    ref, out = blobs.put(root, "aGk="), []
    records = [{"t": "user", "text": "look", "images": [{"name": "a.png", "b64": ref}, {"name": "b.png", "b64": {"$blob": "gone"}}]},
               {"t": "user", "text": "x", "said": [{"text": "one"}, {"text": "two", "images": ["c.png"]}], "images": [{"name": "c.png", "b64": ref}]}]
    sess = SimpleNamespace(provider="ollama", history=lambda: records, records=lambda: records, _records=records, blobs_dir=root, meta={}, id="s", step_names=dict)
    for i, r in enumerate(records): r["ts"] = at(i)
    commands.replay(SimpleNamespace(sess=sess, ipc=SimpleNamespace(reply=lambda env, kind, data: out.append(data))), None)
    file = str(root / f"{ref['$blob']}.b64")
    got = [d.get("images") for d in out if d["state"] == "user"]
    assert got == [[{"name": "a.png", "file": file}, {"name": "b.png"}], [], [{"name": "c.png", "file": file}]], got
    assert "aGk=" not in str(out), "the bytes stay where they are"


def test_the_command_menu():
    rows = {r["name"]: r for r in inline.listing()}
    assert rows["compact"]["aliases"] == ["compress"] and "off" in rows["effort"]["choices"]
    assert all(r["description"][0].isupper() for r in rows.values())


def test_the_small_figures():
    assert _diff.counts("a\nb\nc\n", "a\nB\nc\nd\n") == {"added": 2, "removed": 1}
    assert [usage.amount(n) for n in (7, 999, 5_300, 9_999, 123_456, 999_600, 1_250_000)] == \
        ["7", "999", "5.3k", "10k", "123k", "1m", "1.2m"]
    # The count while the answer is written includes the thought before it.
    live = context.rate_fields({"type": "text", "tokens": 40, "thought": 25})
    assert (live["thinking_tokens"], live["reply_tokens"]) == (25, 40), live


if __name__ == "__main__":
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
