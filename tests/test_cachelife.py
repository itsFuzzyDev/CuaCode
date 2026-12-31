"""How long a prompt stays cached, from the replies that came after a pause."""
import json
import os
import sys
import tempfile
import threading
from datetime import datetime, timedelta, timezone

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="cache-check-")

from handler import cachelife as cache
from handler.session import store

START = datetime(2026, 1, 1, tzinfo=timezone.utc)


def reply(at, sent, cached=None, model="m", secs=0):
    u = {"provider": "p", "model": model, "in": sent, "out": 10, "secs": secs, **({} if cached is None else {"cache": cached})}
    return {"t": "assistant", "ts": (START + timedelta(seconds=at)).isoformat(), "u": u}


def test_what_a_pause_says():
    a, b = reply(0, 50_000, 40_000), reply(310, 60_000, 50_000, secs=10)
    assert [p[1:] for p in cache.pairs([a, b])] == [("p m", 300, 1.0)], "the pause is until the next one was sent"
    # No figure is nothing found, for a model that gives one.
    assert cache.pairs([a, reply(300, 60_000)])[0][3] == 0
    assert cache.pairs([reply(0, 50_000), reply(300, 60_000)]) == [], "this one never says"
    assert len(cache.pairs([reply(0, 50_000), reply(300, 60_000)], known=["p m"])) == 1
    for other in (reply(30, 60_000, 0), reply(300, 60_000, 0, model="n"), reply(300, 20_000, 0)):
        assert cache.pairs([a, other]) == [], other
    assert cache.pairs([a, {"t": "compact", "ts": a["ts"]}, b]) == []
    said = {"t": "user", "ts": b["ts"], "text": "go on"}
    assert cache.pairs([a, said, b]) == [], "the time was in the system prompt then"
    assert len(cache.pairs([a, {**said, "clock": "<time>"}, b])) == len(cache.pairs([a, {**said, "note": True}, b])) == 1
    assert cache.pairs([a, b], since=b["ts"]) and not cache.pairs([a, b], since="2027")


def test_when_it_is_usually_gone():
    kept, gone = [[60 + n, 1.0] for n in range(30)], [[300 + 10 * n, 0.0] for n in range(30)]
    assert cache.fit(kept + gone) == 300
    assert cache.fit(kept) is None and cache.fit(gone[:5]) is None
    # Some are lost early whatever the pause.
    assert cache.fit(kept + [[61, 0.0], [70, 0.1]] + gone) == 300
    # It is still there after an hour, so what happened at five minutes was something else.
    assert cache.fit(kept + gone + [[3600 + n, 1.0] for n in range(40)]) is None


def test_what_is_said_of_a_chat():
    store.write_json(cache._path(), {"read": True, "seen": {"p m": [[60 + n, 1.0] for n in range(30)] + [[300 + n, 0.0] for n in range(30)]}})
    now = cache.standing([reply(0, 200_000)], "p", "m")
    at = round(START.timestamp())
    assert now == {"replied": at, "ends": at + 300, "used": 200_010, "learned": True}
    assert "probably lasts another 4 minutes" in cache.said(now, now["ends"] - 240)
    assert "ran out 2 hours ago" in cache.said(now, now["ends"] + 7200) and "all 200k tokens again" in cache.said(now, now["ends"] + 60)
    assert cache.standing([reply(0, 50_000)], "p", "m") == {}, "a small one"
    other = cache.standing([reply(0, 200_000)], "q", "n")
    assert (other["replied"], other["ends"], cache.said(other)) == (at, 0, ""), "the model was changed"
    assert cache.standing([reply(0, 200_000), {"t": "compact"}], "p", "m") == {}
    # As a compaction writes it: its record first, then the replies it kept, which are older.
    folded = [{"t": "compact", "ts": reply(60, 0)["ts"]}, reply(0, 200_000)]
    assert cache.standing(folded, "p", "m") == {}, "that was the longer chat"
    assert cache.standing([*folded, reply(90, 150_000)], "p", "m")["used"] == 150_010
    assert cache.life("p", "new") == (300, True), "as the others there"
    assert cache.life("q", "x", "api.anthropic.com") == (300, False) and cache.life("q", "x", "host") is None


def test_the_older_chats_are_read_once():
    os.remove(cache._path())
    cache.learn([reply(0, 50_000, 1), reply(300, 60_000, 0)], "")
    assert not cache._path().exists(), "not before the older ones"
    d = store.sessions_root() / "s1"
    store.write_jsonl(d / "messages.jsonl", [reply(0, 50_000, 40_000), reply(300, 60_000, 0)])
    # The same reply is in the archive too, and counts once.
    (d / "archive").mkdir()
    store.write_jsonl(d / "archive" / "1.jsonl", [reply(0, 50_000, 40_000)])
    done = threading.Event()
    cache.prepare(done.set)
    assert done.wait(5) and json.loads(cache._path().read_text()) == {"read": True, "seen": {"p m": [[300, 0.0]]}}
    later = [reply(300, 60_000, 0), reply(900, 70_000, 60_000)]
    cache.learn(later, later[1]["ts"])
    assert cache._seen()["seen"]["p m"] == [[300, 0.0], [600, 1.0]]


if __name__ == "__main__":
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            test()
            print("ok", name)
