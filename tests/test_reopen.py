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
    assert got[-1] == {"state": "turn_end", "how": "stopped", "secs": 10.0, "tokens": 42}, got[-1]
    assert [d["secs"] for d in got if d["state"] == "thinking"] == [1.5]
    assert sum(d["state"] == "turn_end" for d in got) == 1


def test_a_chat_from_before_endings_were_written():
    got = replayed(TURN + [{"t": "user", "ts": at(20), "text": "more"}])
    ends = [d for d in got if d["state"] == "turn_end"]
    assert ends == [{"state": "turn_end", "how": "", "secs": 9.0, "tokens": 42}], ends
    assert got[-1]["state"] == "user", "a turn with no answer was given an ending"
    old = [{k: v for k, v in r.items() if k != "ts"} for r in TURN]
    assert "secs" not in replayed(old)[-1], "a time was made up for records without one"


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
    said = commands.last_measured
    rounds = [{"t": "assistant", "ts": at(4), "u": {"in": 900, "out": 30}}, {"t": "assistant", "ts": at(9), "u": {"in": 1000, "out": 12}}]
    assert said(rounds) == {"input": 1000, "output": 12}
    assert said([{"t": "compact", "ts": at(5)}, *rounds]) == {"input": 1000, "output": 12}
    assert said([{"t": "compact", "ts": at(10)}, *rounds]) == {}, "a size from before the compaction"
    assert said([{"t": "user", "ts": at(1), "text": "hi"}]) == {}


def test_the_file_menu_lists_what_git_would():
    root = Path(tempfile.mkdtemp(prefix="find-"))
    for name in ("top.py", "src/deep/a.rs", "out/built", "new file"):
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text("x")
    (root / ".gitignore").write_text("out/\n")
    assert "out/built" in commands.find_paths(str(root)), "no git, so nothing says to leave it out"
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    got = commands.find_paths(str(root))
    assert "out/built" not in got and {"top.py", "new file", "src/", "src/deep/", "src/deep/a.rs"} <= set(got), got
    assert got.index("top.py") < got.index("src/deep/a.rs"), "the nearest is not first"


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
