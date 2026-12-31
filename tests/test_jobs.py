"""A command in the background tells the agent when it is done, with whole workers and a model
that does what it is told (`tests/fake_model.py`).
"""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_children import Screen, fake_model  # it also makes a home for this and starts the model


def turns(s): return sum(e["type"] == "token" and e["data"].get("state") == "done" for e in s.heard)


def news(s): return [n for n in s.notices() if "<background_jobs>" in n]


def results(s, name="shell"):
    return [e["data"]["result"] for e in s.heard if e["data"].get("state") == "tool_output" and e["data"].get("token") == name]


def test_one_that_ends_after_the_turn_starts_another():
    s = Screen(mode="off")
    s.ask("DO: BG sleep 2 && echo built it && exit 3 ; SAY it is building")
    assert turns(s) == 1 and not news(s)
    s.until(lambda e: e["data"].get("state") == "notice" and "<background_jobs>" in e["data"]["token"])
    s.until(lambda e: e["data"].get("state") == "done" and "heard" in e["data"]["result"]["text"])
    note, = news(s)
    assert note.startswith("Finished in the background: sleep 2 && echo built it") and "exit code 3" in note and "built it" in note, note
    asked = next(m for r in fake_model.REQUESTS for m in r["messages"] if "running in the background and has no result" in str(m.get("content")))
    assert "end your turn" in str(asked["content"]), asked
    time.sleep(1)
    assert turns(s) == 2, "it says it once"
    # It is no message of the person's, also in a chat that is opened again.
    s.ask("DO: SAY two")
    assert turns(s) == 3 and len(news(s)) == 1
    s.close()


def test_one_that_ends_during_the_turn_starts_none():
    s = Screen(mode="off")
    s.ask("DO: BG echo quick ; SHELL sleep 1 ; SHELL true ; SAY that was it")
    note, = news(s)
    assert "exit code 0" in note and "1 background job finished" in note, note
    time.sleep(1)
    assert turns(s) == 1
    # Read before anybody told of it, it is not told at all.
    s.ask('DO: BG echo again ; JOB {"action": "wait", "job": "bg_2"} ; SAY done')
    time.sleep(1)
    assert turns(s) == 2 and len(news(s)) == 1, news(s)
    s.close()


def test_sleeping_to_check_is_refused_with_what_to_do():
    s = Screen(mode="off")
    s.ask("DO: SHELL sleep 30; gh run view 5 ; SAY ok")
    said = s.refusals()[-1]
    assert "do not sleep and then check" in said and "gh run watch" in said and "starts a new turn" in said, said
    s.close()
    # Nobody is there for a second turn of a program, so it is told to wait.
    s = Screen(shows=False, mode="off")
    s.ask("DO: SHELL sleep 30; gh run view 5 ; BG echo hi ; SAY ok")
    assert 'background(action="wait")' in s.refusals()[-1], s.refusals()
    time.sleep(1)
    assert turns(s) == 1
    asked = [str(m.get("content")) for r in fake_model.REQUESTS for m in r["messages"]]
    assert any("Do not end your turn before you have the result" in m for m in asked)
    s.close()


def test_a_chat_that_is_not_open_hears_of_it_when_it_is():
    s = Screen(mode="off")
    s.ask("DO: BG sleep 2 && echo for the first ; SAY ok")
    sid = s.id
    s.cmd("session.new")
    s.ask("DO: SAY another chat")
    time.sleep(3)
    assert not news(s)
    s.cmd("session.load", id=sid)
    s.until(lambda e: e["data"].get("state") == "notice" and "for the first" in e["data"]["token"])
    s.close()


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_") and (len(sys.argv) < 2 or sys.argv[1] in name):
            began = time.monotonic()
            fn()
            print(f"ok   {name} ({time.monotonic() - began:.1f}s)")
