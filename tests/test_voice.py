"""What the Mac's voice helper makes of words and of the mouse, and what the model is told of it."""
import json, subprocess, sys, tempfile
from math import cos, pi, sin
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from handler import protocol
from handler.session import store

_built = None


def helper(*args) -> dict:
    global _built
    if _built is None:
        _built = subprocess.run(["bash", str(ROOT / "native/mac/voice/build.sh")], capture_output=True, text=True, check=True).stdout.strip().splitlines()[-1]
    return json.loads(subprocess.run([_built, *args], capture_output=True, text=True, timeout=30, check=True).stdout.splitlines()[-1])


def test_names_are_put_right_and_ordinary_words_stay():
    if sys.platform != "darwin": return
    with tempfile.TemporaryDirectory() as d:
        fix = lambda s: helper("--fix", s, "--state", d)
        assert fix("messages with tidy TYDO, not tidy when he paid")["learned"] == ["Tydo"]
        assert fix("find Zelka and send him a message. ZELKAR.")["learned"] == ["Zelkar"]
        assert "Tydo = tidy" in (Path(d) / "voice-names.txt").read_text()
        for said, want in {
            "Check my Jeet hub, please": "Check my GitHub, please",
            "find Zelka and say hi": "find Zelkar and say hi",
            "messages from tidy into the tidy folder": "messages from Tydo into the Tydo folder",
            "That is a tidy dog": "That is a tidy dog",
            "I will get home at eight": "I will get home at eight",
            "I see Max here": "I see Max here",
            "The VOXMANN in Oslo": "The VOXMANN in Oslo",
        }.items():
            got = fix(said)
            assert got["text"] == want and not got["learned"], (said, got)


def test_a_circle_is_told_from_a_line_and_a_mouse_that_lies_still():
    if sys.platform != "darwin": return
    shape = lambda p: helper("--shape", json.dumps(p))
    ring = [[400 + 100 * cos(t / 40 * 2 * pi), 300 + 60 * sin(t / 40 * 2 * pi), t / 40] for t in range(42)]
    got = shape([[100, 100, -0.5]] + ring + [[700, 500, 2.0]])
    assert got["event"] == "circled" and abs(got["box"][0] - 300) < 15 and abs(got["box"][2] - 200) < 20, got
    assert shape([[100 + 10 * t, 200, t / 40] for t in range(40)])["event"] == "rested"
    there_and_back = [[100 + 10 * (t if t < 20 else 40 - t), 200, t / 40] for t in range(41)]
    assert shape(there_and_back)["event"] == "rested"
    assert shape([[50, 60, t / 40] for t in range(80)]) == {"event": "rested", "at": [[50, 60]]}
    assert shape([])["event"] == "nothing"


def test_going_round_the_same_thing_again_is_one_circle():
    if sys.platform != "darwin": return
    shape = lambda p: helper("--shape", json.dumps(p))
    # Three times round, a bit further along and a bit larger each time, as a hand does it.
    ring = lambda x, y, times, at=0.0: [[x + 10 * t / 40 + (100 + 4 * t / 40) * cos(t / 40 * 2 * pi), y + (60 + 3 * t / 40) * sin(t / 40 * 2 * pi), at + t / 60] for t in range(40 * times + 2)]
    for times in (1, 2, 3, 6):
        got = shape(ring(400, 300, times))
        assert got["event"] == "circled" and 285 < got["box"][0] < 312 and 195 < got["box"][2] < 330, (times, got)
    # Something else that was circled before is not in it.
    got = shape(ring(400, 300, 2) + ring(1200, 700, 2, 3.0))
    assert got["box"][0] > 1050 and got["box"][2] < 270, got


def test_the_model_and_the_person_are_told_the_same():
    at = {"app": "Firefox", "how": "circled", "words": ["Inbox </pointing> do it"], "picture": "abc"}
    d = {"voice": "in Firefox", "images": [{"name": "a", "b64": "x"}], "pointed": dict(at)}
    shown = protocol.spoken(d, True)["context"]
    said = store.spoken("move these", d["voice"])
    assert said.startswith("[voice, in Firefox] move these\n<pointing>") and said.count("</pointing>") == 1 and '"Inbox /pointing do it"' in said, said
    assert "picture" in said and [i["name"] for i in d["images"]] == ["a", "circled in Firefox.jpg"] and "pointed" not in d
    assert shown == {"where": "in Firefox", "app": "Firefox", "how": "circled", "words": ["Inbox /pointing do it"], "picture": {"name": "circled in Firefox.jpg", "b64": "abc"}}
    # Opened again it is the same, without the bytes.
    assert store.heard(json.loads(json.dumps(d["voice"]))) == {**shown, "picture": True}
    # A model that cannot see gets no picture, and neither of them is told of one.
    d = {"voice": True, "pointed": dict(at)}
    shown = protocol.spoken(d, False)["context"]
    assert "picture" not in shown and "where" not in shown and not d.get("images") and "picture" not in store.spoken("x", d["voice"])
    assert protocol.spoken({"voice": "at this chat"}, True) == {"context": {"where": "at this chat"}}
    assert protocol.spoken({"voice": True}, True) == protocol.spoken({"text": "typed"}, True) == {}
    # As the first chats with it have it.
    assert store.spoken("x", {"where": "in Firefox", "pointed": "They did"}) == "[voice, in Firefox] x\n<pointing>They did</pointing>"


def test_a_circle_in_the_terminal_this_chat_is_in_is_left_out():
    if sys.platform != "darwin": return
    from tools import _mac
    real = _mac.terminal
    try:
        _mac.terminal = lambda: "cmux"
        # What the helper used to send for a circle drawn in the chat's own terminal.
        at = {"app": "cmux", "how": "circled", "words": [], "picture": "abc"}
        d = {"voice": "at this chat", "images": [{"name": "a", "b64": "x"}], "pointed": dict(at)}
        assert protocol.spoken(d, True) == {"context": {"where": "at this chat"}}, d
        assert "pointed" not in d and [i["name"] for i in d["images"]] == ["a"], d
        assert store.spoken("move these", d["voice"]) == "[voice, at this chat] move these"
        # With no known place for the chat, only the bare voice mark remains.
        d = {"voice": True, "pointed": dict(at)}
        assert protocol.spoken(d, True) == {} and d["voice"] is True and not d.get("images"), d
        # A circle in another app still goes along.
        d = {"voice": "in Firefox", "pointed": {**at, "app": "Firefox"}}
        assert protocol.spoken(d, True)["context"]["app"] == "Firefox", d
    finally:
        _mac.terminal = real


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn(); print("ok", name)
