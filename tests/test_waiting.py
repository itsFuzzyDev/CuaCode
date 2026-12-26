#!/usr/bin/env python3
"""What is sent during a turn waits, and says what became of it.

Words go to the model at its next round. A /command used to go with them, so
`/compact` typed during a reply reached the model as a sentence. It now waits for the
turn to end and runs like any other, and anything still waiting can be taken back.

    python3 tests/test_waiting.py
"""
import json
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from handler.protocol import IPC

read, write = os.pipe()
sys.stdin = os.fdopen(read)
ipc = IPC()
said = []
ipc.send = lambda type_, data, id_=None: said.append((id_, data))


def put(id_, action, **data):
    os.write(write, (json.dumps({"type": "cmd", "id": id_, "data": {"action": action, **data}}) + "\n").encode())


def until(cond):
    end = time.time() + 5
    while time.time() < end:
        if cond(): return True
        time.sleep(0.005)
    return False


def told(id_): return [d for i, d in said if i == id_]


ipc.begin_run()
put("a", "chat", text="and the tests")
put("b", "chat", text="/compact")
put("c", "chat", text="see /model docs")
put("d", "chat", text="/usage then carry on")
put("e", "chat", text="never mind")
assert until(lambda: told("e")), said
held = {i: told(i)[0] for i in "abcde"}
assert all(d["type"] == "chat_queued" for d in held.values()), held
assert {i for i, d in held.items() if d["command"]} == {"b", "d"}, held

put("x", "chat.recall", id="e")
assert until(lambda: len(told("e")) == 2), said
assert told("e")[1] == {"type": "chat_recalled"}

assert [m["text"] for m in ipc.take_steer()] == ["and the tests", "see /model docs"]
assert told("a")[1] == told("c")[1] == {"type": "chat_read"}
assert not told("b")[1:], "a command is not read into the turn"
assert ipc.take_steer() == []

# Too late to have it back, which is not answered: `chat_read` already said so.
put("y", "chat.recall", id="a")
put("f", "chat", text="one more")
assert until(lambda: told("f")), said
assert len(told("a")) == 2 and not told("y")

# What is left runs after the turn, in the order it was sent.
ipc.end_run()
assert [ipc.inbox.get(timeout=1).id for _ in range(3)] == ["b", "d", "f"]
assert ipc.inbox.empty()
print("waiting: ok")
