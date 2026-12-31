"""Using an app on a Mac: whose window it is, what the chat is told, and what Stop does.

The helper is a stand-in, so this runs anywhere and touches no window.
"""
import os
import platform
import stat
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
TMP = Path(tempfile.mkdtemp(prefix="mac-helper-check-"))
os.environ["CUACODE_HOME"] = str(TMP / "home")

from handler.session import store
from handler import apps, computer, config, looks
from tools import _mac, loader

FAKE = '''#!%s
import json, sys, time
own, halted = False, False
def say(o): print(json.dumps(o), flush=True)
for line in sys.stdin:
    c = json.loads(line)
    op, n = c["op"], c.get("id")
    if op == "status": say({"event": "using", "app": "pill: " + c["text"], "window": "", "w": 1, "h": 1}); continue
    if op == "halt": say({"event": "stop"}); continue
    if op == "where": say({"event": "where", "drawings": [] if own == "clear" else ["circle on Save"]}); continue
    if op == "clear": own = "clear"; continue
    if op == "looks": say({"event": "using", "app": "looks " + c["looks"]["cursor_size"] + (" shown" if c["show"] else ""), "window": "", "w": 1, "h": 1}); continue
    if op == "whose": say({"id": n, "ok": {"theirs": not own or c.get("window") == "Mail to Sam", "app": c["app"], "window": "Mail to Sam", "pid": 7, "wid": 70, **({"choices": [{"wid": 70, "title": "Home"}, {"wid": 71, "title": "Work: Calendar"}], "copies": 2 if c["app"] == "Twins" else 1} if c["app"] in ("Many", "Twins") and not c.get("window") else {}), "id": {"Passwords": "com.apple.Passwords"}.get(c["app"], "org.test." + c["app"].lower()), "own": own, "tabs": c["app"] == "Firefox", "elsewhere": c["app"] == "Far", "watched": c["app"] == "Film", "away": c["app"] == "Away"}}); continue
    if op == "use": own = True; c["wid"] == 70 or say({"event": "using", "app": "picked " + str(c["wid"]), "window": "", "w": 1, "h": 1}); say({"id": n, "ok": {}}); continue
    if op == "give back": own = False; say({"id": n, "ok": {}}); continue
    if op == "release": halted = True; say({"event": "using", "app": "late", "window": "", "w": 1, "h": 1}); continue
    if c.get("app") == "Broken": say({"id": n, "error": "Broken has no window."}); continue
    if c.get("app") == "Slow": say({"event": "using", "app": "Slow"}); line = sys.stdin.readline(); say({"id": n, "ok": {"halted": json.loads(line)["op"]}}); continue
    if op == "show" and c.get("wait"): line = sys.stdin.readline(); say({"id": n, "ok": {"stopped": json.loads(line)["op"]}}); continue
    if op == "show" and not c.get("app"): say({"id": n, "ok": {"showing": c["marks"]}}); continue
    own = True
    say({"event": "using", "app": c["app"], "window": "w", "w": 10, "h": 5})
    say({"id": n, "ok": {"app": c["app"], "op": op, "fresh": c.get("fresh", False), "image": "aGk=", "sent": sorted(c)}})
''' % sys.executable


def helper():
    """A new one for each test, with nothing answered yet."""
    path = TMP / "fake-helper"
    path.write_text(FAKE)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    root = TMP / "native"
    root.mkdir(exist_ok=True)
    (root / "build.sh").write_text(f"#!/bin/sh\necho building\necho '{path}'\n")
    (root / "build.sh").chmod(0o755)
    _mac.ROOT = root
    _mac.HELPER = _mac.Helper()
    _mac._answers.clear(); _mac._lent.clear(); _mac._unasked.clear()
    apps._path().unlink(missing_ok=True)
    computer._fine = computer._asked = False
    computer.missing = lambda ask="": []
    config.set_computer_use(True)


def ctx(answer=None, **more):
    asked, told = [], []
    def ask(question, options, detail="", n=1, of=1, typed=True, about=""):
        asked.append((question, options, detail))
        return {"choice": answer} if answer else {"error": "declined"}
    return {"ask_user": ask, "screen_event": told.append, "session_dir": str(TMP / "chat"), **more}, asked, told


def test_yes_uses_the_window_and_asks_once():
    helper()
    c, asked, _ = ctx(_mac.YES)
    got = _mac.ask(c, "look", app="Firefox")
    assert got["op"] == "look" and not got["fresh"], got
    _mac.ask(c, "act", app="Firefox", steps=[{"key": "a"}])
    assert len(asked) == 1 and asked[0][0] == "Can I use your open Firefox window?" and asked[0][2] == "Mail to Sam", asked


def test_no_gets_a_new_window():
    helper()
    c, asked, _ = ctx(_mac.NO)
    got = _mac.ask(c, "open", app="Firefox", open="https://example.com")
    assert got["op"] == "open" and got["fresh"] is True and "open" in got["sent"], got


def test_a_file_has_its_own_window_and_nobody_is_asked():
    helper()
    c, asked, _ = ctx(_mac.NO)
    assert _mac.ask(c, "open", app="TextEdit", open="/tmp/a.txt")["fresh"] is True and not asked, asked


def test_a_file_that_would_be_a_tab_is_asked_about():
    helper()
    c, asked, _ = ctx(_mac.NO)
    assert _mac.ask(c, "open", app="Firefox", open="/tmp/a.html")["fresh"] is True and len(asked) == 1, asked


def test_a_window_on_another_desktop_is_not_asked_about():
    helper()
    c, asked, _ = ctx(_mac.YES)
    assert _mac.ask(c, "look", app="Far")["fresh"] is True and not asked, asked


def test_after_a_no_their_window_is_refused_and_no_more_are_opened():
    helper()
    c, asked, _ = ctx(_mac.NO)
    _mac.ask(c, "open", app="Firefox")
    try: _mac.ask(c, "look", app="Firefox", window="Mail to Sam")
    except RuntimeError as e: assert "Leave out `window`" in str(e), e
    else: raise AssertionError("their window was looked at")
    assert len(asked) == 1


def test_only_a_plain_answer_is_remembered():
    for said, want in (("Sure!", True), ("nope", False), ("Your own window please", None), ("yes but not that one", None)):
        helper()
        c, _, _ = ctx()
        c["ask_user"] = lambda *a, said=said, **k: {"answer": said}
        try: got = not _mac.ask(c, "look", app="Firefox")["fresh"]
        except RuntimeError as e:
            assert said in str(e), e
            got = None
        assert got is want and bool(_mac._answers) == (want is not None), (said, got)


def asks(*answers):
    """Answers the questions one after the other, and says what they were."""
    left, seen = list(answers), []
    def ask(question, options, detail="", n=1, of=1, typed=True, about=""):
        seen.append((question, options))
        assert typed is (options[0] != "6 hours"), "a time is picked and not typed"
        got = left.pop(0)
        return {"choice": got} if isinstance(got, str) else got
    return ask, seen


def test_for_longer_holds_in_other_chats_until_it_is_over():
    helper()
    ask, seen = asks(_mac.LONGER, "12 hours", _mac.NO)
    c = {"ask_user": ask, "session_dir": str(TMP / "one")}
    assert not _mac.ask(c, "look", app="Firefox")["fresh"]
    assert [o for _, o in seen] == [[_mac.YES, _mac.LONGER, _mac.NO], ["6 hours", "12 hours", "24 hours", "7 days", "Always"]], seen
    assert apps.listed() == [{"id": "org.test.firefox", "name": "Firefox", "left": "12 hours left"}], apps.listed()
    # Another chat, with a helper that knows nothing yet.
    _mac.HELPER = _mac.Helper()
    other = {"ask_user": ask, "session_dir": str(TMP / "two")}
    assert not _mac.ask(other, "look", app="Firefox")["fresh"] and len(seen) == 2
    # Over, or taken back, it is asked again in the chat that is open too.
    real = time.time
    time.time = lambda: real() + 13 * 3600
    try:
        assert apps.listed() == []
        assert _mac.ask(other, "act", app="Firefox", steps=[{"key": "a"}])["fresh"] is True and len(seen) == 3
    finally: time.time = real


def test_always_is_until_it_is_taken_back():
    helper()
    ask, seen = asks(_mac.LONGER, "Always", _mac.YES)
    c = {"ask_user": ask, "session_dir": str(TMP / "one")}
    _mac.ask(c, "look", app="Firefox")
    assert apps.listed()[0]["left"] == "always"
    apps.forget("org.test.firefox")
    assert not _mac.ask(c, "look", app="Firefox")["fresh"] and len(seen) == 3 and apps.listed() == []


def test_longer_is_only_picked_by_hand():
    for first, second in ((({"choice": _mac.LONGER, "voice": True}), None), (_mac.LONGER, {"choice": "Always", "voice": True}), (_mac.LONGER, {"error": "declined"})):
        helper()
        ask, _ = asks(first, second)
        assert not _mac.ask({"ask_user": ask, "session_dir": str(TMP / "one")}, "look", app="Firefox")["fresh"]
        assert apps.listed() == [] and list(_mac._answers.values()) == [True], (first, second)


def test_a_no_to_how_long_is_a_no():
    helper()
    ask, _ = asks(_mac.LONGER, {"answer": "No."})
    assert _mac.ask({"ask_user": ask, "session_dir": str(TMP / "one")}, "look", app="Firefox")["fresh"] is True
    helper()
    ask, _ = asks(_mac.LONGER, {"answer": "until I am back"})
    try: _mac.ask({"ask_user": ask, "session_dir": str(TMP / "one")}, "look", app="Firefox")
    except RuntimeError as e: assert "until I am back" in str(e)
    else: raise AssertionError("words were taken for a yes")
    assert not _mac._answers and apps.listed() == []


def test_passwords_are_asked_about_every_time():
    helper()
    ask, seen = asks(_mac.YES)
    _mac.ask({"ask_user": ask, "session_dir": str(TMP / "one")}, "look", app="Passwords")
    assert seen[0][1] == [_mac.YES, _mac.NO], seen
    store.write_json(apps._path(), {"com.apple.Passwords": {"name": "Passwords", "until": None}})
    assert not apps.allowed("com.apple.Passwords"), "not by editing the file either"
    for broken in ('{"a": 1}', "[]", "{", '{"a": {"name": "A"}}', '{"a": {"until": "soon"}}'):
        apps._path().write_text(broken)
        assert apps.listed() == [] and not apps.allowed("a"), broken


def test_a_cancelled_question_is_no_answer():
    helper()
    c, _, _ = ctx()
    c["ask_user"] = lambda *a, **k: {"error": "no answer: cancelled, or the frontend never showed it"}
    try: _mac.ask(c, "look", app="Firefox")
    except RuntimeError: pass
    else: raise AssertionError("a cancel went on")
    assert not _mac._answers


def test_nothing_goes_on_after_the_turn():
    helper()
    over = threading.Event()
    c, _, told = ctx(_mac.YES, turn_over=over)
    _mac.ask(c, "look", app="Firefox")
    over.set(); _mac.release(); time.sleep(0.3)
    assert told[-1] == {"state": "screen", "on": False}, told
    try: _mac.ask(c, "look", app="Firefox")
    except RuntimeError as e: assert "turn" in str(e)
    else: raise AssertionError("a job went on after its turn")


def test_long_waits_have_their_time():
    assert _mac._waits([{"until": "a", "seconds": 60}, {"until_gone": "b"}, {"wait": 2000}, {"click": 1}, {"until": "x", "seconds": "?"}]) == 72


def test_no_never_does_the_steps_in_another_window():
    helper()
    c, _, _ = ctx(_mac.NO)
    got = _mac.ask(c, "act", app="Firefox", steps=[{"key": "delete"}])
    assert got["op"] == "open" and got["did"] == [] and "steps" not in got["sent"] and got["stopped"], got


def test_nobody_to_ask_leaves_theirs_alone():
    helper()
    assert _mac.ask({"session_dir": str(TMP / "chat")}, "look", app="Firefox")["fresh"] is True


def test_the_chat_is_told_and_told_when_it_is_over():
    helper()
    c, _, told = ctx(_mac.YES)
    _mac.ask(c, "look", app="Firefox")
    assert told == [{"state": "screen", "on": True, "app": "Firefox", "window": "w", "w": 10, "h": 5, "file": str(TMP / "chat" / "screen.jpg")}], told
    _mac.release()
    assert told[-1] == {"state": "screen", "on": False}, told


def test_a_model_that_cannot_see_gets_no_picture():
    helper()
    assert _mac.result({"vision": True}, {"image": "aGk="}) == {"image_base64": "aGk="}
    assert _mac.result({"vision": False}, {"image": "aGk=", "app": "x"}) == {"app": "x"}


def test_what_went_wrong_is_said():
    helper()
    c, _, _ = ctx(_mac.YES)
    try: _mac.ask(c, "look", app="Broken")
    except RuntimeError as e: assert str(e) == "Broken has no window."
    else: raise AssertionError("an error came back as an answer")


def test_a_cancel_reaches_the_helper_and_its_stop_reaches_the_turn():
    helper()
    class Token:
        on = False
        def cancelled(self): return self.on
    token, stopped = Token(), threading.Event()
    c, _, _ = ctx(_mac.YES, cancel=token, stop_turn=stopped.set)
    threading.Timer(0.3, lambda: setattr(token, "on", True)).start()
    assert _mac.ask(c, "look", app="Slow") == {"halted": "halt"}
    # The one that is running takes the halt; the next is a press of Stop on the pill.
    token.on = False
    _mac.HELPER._write({"op": "halt"})
    assert stopped.wait(3), "Stop did not end the turn"


def test_each_system_gets_its_own_tools_and_prompt():
    real = platform.system
    try:
        for name, has, lacks in (("Darwin", {"look", "act", "show"}, {"click", "screenshot", "scroll", "key", "type_text", "mouse_move", "wait"}),
                                 ("Linux", {"click", "screenshot", "scroll", "key", "type_text", "mouse_move", "wait"}, {"look", "act", "show"})):
            platform.system = lambda name=name: name
            tools = set(loader.load_tools(ROOT / "tools"))
            assert has <= tools and not lacks & tools, (name, tools)
            prompt = store.system_prompt()
            assert prompt == store.system_prompt() and ' os="' not in prompt
            for section in ("screen_model", "clicking", "verification", "batching", "text_entry"):
                assert prompt.count(f"<{section}>") == prompt.count(f"</{section}>") == 1, (name, section)
            assert ("screenshot with region" in prompt) == (name == "Linux")
    finally: platform.system = real


def test_the_pill_is_told_what_is_thought_only_while_it_is_up():
    from handler.worker import _first_words
    helper()
    _mac.status("nobody sees this")
    c, _, told = ctx(_mac.YES)
    _mac.ask(c, "look", app="Firefox")
    _mac.status("Comparing two flights")
    end = time.monotonic() + 3
    while told[-1]["app"] != "pill: Comparing two flights" and time.monotonic() < end: time.sleep(0.02)
    assert [t["app"] for t in told] == ["Firefox", "pill: Comparing two flights"], told
    _mac.release()
    _mac.status("too late")
    for said, words in (("Let me check the flights. Then I will compare.", "Let me check the flights"), ("## Plan\n- a", "Plan"), ("", ""), ("x" * 200, ""), ("Done: all good", "Done")):
        assert _first_words(said) == words, (said, _first_words(said))


def test_bypass_asks_nothing_but_about_passwords():
    for mode, app, asks in (("bypass", "Firefox", 0), ("bypass", "Many", 0), ("off", "Passwords", 0), ("bypass", "Passwords", 1), ("ask", "Firefox", 1), ("auto", "Firefox", 1)):
        helper()
        c, asked, _ = ctx(_mac.YES, permissions=mode)
        got = _mac.ask(c, "look", app=app)
        assert not got["fresh"] and len(asked) == asks, (mode, app, asked)
        assert asks or not _mac._answers, "another mode asks again"


def test_bypass_can_be_set_to_ask_about_apps():
    helper()
    apps._path().unlink(missing_ok=True)
    assert apps.bypass() == "all"
    c, asked, _ = ctx(_mac.YES, permissions="bypass")
    _mac.ask(c, "look", app="Firefox")
    assert not asked
    # It counts in a chat where it was let in already, and an app that is allowed is still that.
    apps.set_bypass("ask")
    _mac.ask(c, "look", app="Firefox")
    assert len(asked) == 1, asked
    apps.allow("org.mozilla.firefox", "Firefox", "Always")
    c, asked, _ = ctx(_mac.YES, permissions="bypass")
    _mac.ask(c, "look", app="Firefox")
    assert not asked and apps.bypass() == "ask" and [a["name"] for a in apps.listed()] == ["Firefox"], asked
    apps.forget("org.mozilla.firefox")
    assert apps.bypass() == "ask" and not apps.listed()
    # The mode that never asks still does not.
    c, asked, _ = ctx(_mac.YES, permissions="off")
    _mac.ask(c, "look", app="Firefox")
    assert not asked
    apps.set_bypass("all")
    assert apps.bypass() == "all"
    apps._path().write_text("{")
    assert apps.bypass() == "ask" and not apps.listed(), "one that cannot be read allows nothing"
    apps._path().unlink()
    try: apps.set_bypass("some")
    except ValueError: pass
    else: raise AssertionError("there is no such choice")


def test_a_blocked_app_is_refused_in_every_mode():
    for mode in ("ask", "auto", "bypass", "off"):
        helper()
        c, asked, _ = ctx(_mac.YES, permissions=mode)
        _mac.ask(c, "look", app="Firefox")
        n = len(asked)
        # In a chat that uses it already too, and whatever it was allowed.
        apps.allow("org.test.firefox", "Firefox", "Always")
        apps.block("org.test.Firefox", "Firefox")
        assert apps.listed() == [] and not apps.allowed("org.test.firefox")
        for op in ("open", "look", "act", "show"):
            try: _mac.ask(c, op, app="Firefox")
            except RuntimeError as e: assert "blocked Firefox" in str(e), e
            else: raise AssertionError((mode, op))
        assert len(asked) == n, "nobody is asked about it"
        _mac.ask(c, "look", app="Safari")
        try: apps.allow("org.test.firefox", "Firefox", "Always")
        except ValueError: pass
        else: raise AssertionError("allowing it does not unblock it")
        # Another setting leaves it, and it can be taken back.
        apps.set_bypass("ask"); apps.set_bypass("all"); apps.forget("org.test.safari")
        assert apps.listed_blocked() == [{"id": "org.test.Firefox", "name": "Firefox"}]
        apps.forget("org.test.Firefox")
        assert not apps.blocked() and _mac.ask(c, "look", app="Firefox")


def test_a_blocked_app_is_not_opened_with_another():
    import plistlib
    helper()
    app = TMP / "Some Chat.app"
    (app / "Contents").mkdir(parents=True, exist_ok=True)
    (app / "Contents" / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "org.test.chat"}))
    assert apps.at(app) == "org.test.chat" and apps.at(TMP) == ""
    c, _, _ = ctx(_mac.YES, permissions="off")
    apps.block("org.test.chat", "Some Chat")
    for path in (str(app), f"{app}/", "file://" + str(app).replace(" ", "%20")):
        try: _mac.ask(c, "open", app="Finder", open=path)
        except RuntimeError as e: assert "blocked" in str(e), e
        else: raise AssertionError(path)


def test_no_app_is_used_while_the_blocks_cannot_be_read():
    for broken in ("{", "[]", '{"blocked": ["a"]}'):
        helper()
        apps._path().write_text(broken)
        c, _, _ = ctx(_mac.YES, permissions="off")
        for op, more in (("look", {"app": "Firefox"}), ("screen", {})):
            try: _mac.ask(c, op, **more)
            except RuntimeError as e: assert str(apps._path()) in str(e), e
            else: raise AssertionError((broken, op))
        # A setting does not write over what was in it.
        try: apps.set_bypass("all")
        except ValueError: pass
        else: raise AssertionError(broken)
        assert apps._path().read_text() == broken
    apps._path().unlink()


def test_a_command_that_uses_a_blocked_app_is_found():
    helper()
    apps.block("com.tinyspeck.slackmacgap", "Slack"); apps.block("com.google.Chrome", "Google Chrome"); apps.block("com.apple.Notes", "Notes")
    for command, name in (
        ("open -a Slack", "Slack"), ("open -ga 'slack.app'", "Slack"), ("cd /tmp && open /Applications/Slack.app", "Slack"),
        ("open -b com.tinyspeck.slackmacgap", "Slack"), ("open -a Google\\ Chrome https://a.b", "Google Chrome"),
        ('open -na "Google Chrome" --args --x', "Google Chrome"), ('open -a "/Applications/Google Chrome.app"', "Google Chrome"),
        ("/Applications/Google\\ Chrome.app/Contents/MacOS/Google\\ Chrome --headless", "Google Chrome"),
        ("osascript -e 'tell application \"Notes\" to activate'", "Notes"), ('osascript -e "tell app \\"Notes\\" to quit"', "Notes"),
        ("osascript -l JavaScript -e 'Application(\"Notes\").activate()'", "Notes"), ("osascript <<E\ntell application id \"com.apple.Notes\"\nE", "Notes"),
        ("open notes.md", ""), ("open -a TextEdit notes.txt", ""), ("grep -rn slack src", ""), ("echo 'my app notes'", ""),
        ("open -a Notesy", ""), ("osascript -e 'tell application \"Finder\" to activate'", ""), ("ls /Applications/Slack.app", "")):
        assert apps.in_command(command) == name, (command, apps.in_command(command))


def test_asking_again_after_bypass_asks_about_what_it_let_in():
    for mode in ("bypass", "off"):
        helper()
        c, asked, _ = ctx(_mac.YES, permissions=mode)
        _mac.ask(c, "look", app="Firefox")
        _mac.ask(c, "look", app="Firefox")
        assert not asked
        c["permissions"] = "ask"
        _mac.ask(c, "look", app="Firefox")
        assert len(asked) == 1, (mode, asked)
        _mac.ask(c, "look", app="Firefox")
        assert len(asked) == 1, "and once is enough"


def test_what_was_let_in_without_a_question_goes_back():
    # Bypass asks about passwords, so what was off let it into those is asked about there.
    helper()
    c, asked, _ = ctx(_mac.YES, permissions="off")
    _mac.ask(c, "look", app="Passwords")
    c["permissions"] = "bypass"
    _mac.ask(c, "look", app="Passwords")
    assert len(asked) == 1, asked
    # A stop before it was given back leaves it to be given back the next time.
    helper()
    c, asked, _ = ctx(_mac.YES, permissions="bypass")
    _mac.ask(c, "look", app="Firefox")
    c["permissions"], real, sent = "ask", _mac.HELPER.ask, []
    def cut(ctx_, op, **args):
        sent.append((op, args))
        if op == "give back" and len([s for s in sent if s[0] == op]) == 1: raise RuntimeError("cancelled")
        return real(ctx_, op, **args)
    _mac.HELPER.ask = cut
    try: _mac.ask(c, "look", app="Firefox")
    except RuntimeError as e: assert str(e) == "cancelled"
    _mac.ask(c, "look", app="Firefox")
    assert len(asked) == 1, asked
    # That very copy of the app, and the window they said yes to is the one it goes to.
    assert ("give back", {"app": "pid:7", "keep": []}) in sent and ("use", {"app": "Firefox", "wid": 70}) in sent, sent


def test_no_app_is_used_until_macos_allows_it_and_the_person_has_it_on():
    helper()
    asked, lacks = [], ["control", "screen"]
    computer.missing = lambda ask="": (ask and asked.append(ask)) or list(lacks)
    c, _, _ = ctx(_mac.YES)
    def refused(**more):
        for op, args in (("open", {"app": "Firefox"}), ("look", {}), ("act", {"app": "Firefox", "steps": []}), ("show", {"marks": []})):
            try: _mac.ask({**c, **more}, op, **args)
            except RuntimeError as e: said = str(e)
            else: raise AssertionError(f"{op} was done")
        return said
    # With nobody there, macOS is not made to ask. Otherwise it is once, however often it is tried.
    refused(ask_user=None); assert asked == [], asked
    said = refused(); refused()
    assert asked == ["control"] and all(computer.NEEDS[n][0] in said for n in lacks), (asked, said)
    assert _mac.HELPER._proc is None, "the helper was started for nothing"
    assert not computer.state()["on"] and computer.state()["missing"] == [computer.NEEDS[n][0] for n in lacks]
    lacks.remove("control")
    said = refused(); assert "Accessibility" not in said and computer.NEEDS["screen"][0] in said, said
    lacks.clear()                       # allowed while the chat is open, and nothing is started again
    assert computer.state() == {"on": True, "missing": []}
    assert _mac.ask(c, "look", app="Firefox")["op"] == "look"
    computer.turn(False)
    refused(); assert not computer.state()["on"]
    computer.turn(True)
    assert _mac.ask(c, "look", app="Firefox")["op"] == "look"


def test_turning_it_on_opens_the_page_for_one_thing_at_a_time():
    helper()
    asked, opened, run = [], [], computer.subprocess.run
    computer.missing = lambda ask="": (ask and asked.append(ask)) or ["control", "screen"]
    computer.subprocess.run = lambda args, **k: opened.append(args) if args[0] == "open" else run(args, **k)
    try:
        computer.turn(True); computer.turn(False)
        assert asked == ["control"] and len(opened) == 1 and opened[0][1].endswith(computer.NEEDS["control"][1]), (asked, opened)
    finally: computer.subprocess.run = run


def test_how_it_looks_goes_round_and_reaches_the_helper():
    helper()
    looks._path().unlink(missing_ok=True)
    first = looks.read()
    for key, all_ in looks.CHOICES.items():
        seen = [looks.step(key)[key] for _ in all_]
        assert sorted(seen) == sorted(all_) and looks.read() == first, (key, seen)
    for broken in ("[]", "{", '{"cursor_size": "huge", "cursor_color": 3, "announce": []}'):
        looks._path().write_text(broken)
        assert looks.read() == first, broken
    try: looks.step("volume")
    except ValueError: pass
    else: raise AssertionError("there is no such setting")
    c, _, told = ctx(_mac.YES)
    assert "looks" in _mac.ask(c, "look", app="Firefox")["sent"]
    looks.step("cursor_size"); _mac.look(True)
    until = time.monotonic() + 3
    while not any(t.get("app") == "looks large shown" for t in told) and time.monotonic() < until: time.sleep(0.02)
    assert any(t.get("app") == "looks large shown" for t in told), told
    looks._path().unlink()


def test_with_several_windows_the_person_says_which():
    helper()
    ask, seen = asks("Work: Calendar")
    told = []
    c = {"ask_user": ask, "session_dir": str(TMP / "one"), "screen_event": told.append}
    assert not _mac.ask(c, "look", app="Many")["fresh"]
    assert seen == [("Which Many window can I use?", ["Home", "Work: Calendar", _mac.ANY, _mac.NO])], seen
    assert told[0]["app"] == "picked 71" and _mac._answers == {(str(TMP / "one"), "window", 71): True}
    # In words, as they are typed or spoken.
    for said, window in (("calendar", 71), ("Home.", 70), ("yes", 70)):
        helper()
        ask, _ = asks({"answer": said})
        assert not _mac.ask({"ask_user": ask, "session_dir": str(TMP / "one")}, "look", app="Many")["fresh"]
        assert _mac._answers == {(str(TMP / "one"), "window", window): True}, (said, _mac._answers)
    # Two profiles: for longer would be for both.
    helper()
    ask, seen = asks(_mac.NO)
    c = {"ask_user": ask, "session_dir": str(TMP / "one")}
    assert _mac.ask(c, "look", app="Twins")["fresh"] is True and seen[0][1] == ["Home", "Work: Calendar", _mac.NO]


def test_a_step_is_understood_however_it_is_written():
    step = loader.load_tools(ROOT / "tools")["act"].handler.__globals__["_step"]
    for said, means in (({"text": "Hello", "into": "7"}, {"type": "Hello", "into": 7}),
                        ({"type": "text", "text": "Hello", "into": 7}, {"type": "Hello", "into": 7}),
                        ({"type": "type", "value": "Hello"}, {"type": "Hello"}),
                        ({"action": "type", "text": "Hello"}, {"type": "Hello"}),
                        ({"type": "Hello there"}, {"type": "Hello there"}),
                        ({"text": "text"}, {"type": "text"}),
                        ({"type": "text", "text": "12"}, {"type": "12"}),
                        ({"type": "click", "click": 12}, {"click": 12}),
                        ({"type": "click", "target": "[10, 20]"}, {"click": [10, 20]}),
                        ({"type": "double_click", "target": 3}, {"click": 3, "count": 2}),
                        ({"type": "key", "key": "cmd+s"}, {"key": "cmd+s"}),
                        ({"type": "wait", "ms": 300}, {"wait": 300}),
                        ({"scroll": [0, 400]}, {"scroll": [0, 400]})):
        assert step(said) == means, (said, step(said))
    for unclear in ({"type": "text", "into": 7}, {"type": "text"}, {"into": 7}, {}, {"type": "Hello", "key": "return"}, {"click": 3, "text": "Hello"}):
        try: got = step(unclear)
        except ValueError: continue
        raise AssertionError((unclear, got))
    helper()
    c, _, _ = ctx(_mac.YES)
    run = loader.load_tools(ROOT / "tools")["act"].handler
    got = run({"app": "Firefox", "steps": [{"click": 1}, {"type": "text", "into": 2}]}, c)
    assert got["error"].startswith("Step 2 is not clear") and "what to type" in got["error"], got



def test_nothing_is_drawn_on_a_window_they_want_left_alone():
    helper()
    c, asked, _ = ctx(_mac.NO)
    try: _mac.ask(c, "show", app="Firefox", marks=[{"circle": 1}])
    except RuntimeError as e: assert "left alone" in str(e)
    else: raise AssertionError("it was drawn")
    assert len(asked) == 1
    # Not the same as a no, and nobody was asked.
    c, asked, _ = ctx(_mac.YES)
    try: _mac.ask(c, "show", app="Far", marks=[{"circle": 1}])
    except RuntimeError as e: assert "another desktop" in str(e) and not asked, e
    else: raise AssertionError("it was drawn")
    c, asked, _ = ctx(_mac.NO)
    assert _mac.ask(c, "show", marks=[{"note": "hi"}])["showing"] and not asked, "a card is on no window of theirs"


def test_nothing_is_opened_over_what_they_watch_full_screen():
    helper()
    for answer, op in ((_mac.YES, "open"), (_mac.LEAVE, "look")):
        c, asked, _ = ctx(answer, permissions="bypass" if op == "open" else "ask")
        try: _mac.ask(c, op, app="Film", open="https://example.com")
        except RuntimeError as e: assert "full screen" in str(e), e
        else: raise AssertionError((op, "a window came up over it"))
        assert len(asked) == (op == "look")
    c, _, _ = ctx(_mac.YES)
    helper()
    assert _mac.ask(c, "look", app="Film")["op"] == "look", "what they are watching can be asked about"
    assert _mac.ask(c, "open", app="Film")["op"] == "open", "nothing is opened, so nothing comes up"


def test_nothing_is_drawn_where_they_cannot_see_it():
    helper()
    c, asked, _ = ctx(_mac.YES)
    try: _mac.ask(c, "show", app="Away", marks=[{"note": "Here"}], wait=30)
    except RuntimeError as e: assert "in words" in str(e), e
    else: raise AssertionError("it waited for a click on a window that is not in view")
    assert not asked, "asked for nothing"


def test_a_wait_for_a_click_ends_when_they_say_something():
    helper()
    c, _, _ = ctx(_mac.YES, message_waits=lambda: True)
    assert _mac.ask(c, "show", app="Firefox", marks=[], wait=30)["stopped"] == "hurry"


def test_a_turn_is_told_what_is_still_drawn():
    helper()
    assert _mac.drawings() == "", "with no helper there is nothing, and none is started to ask"
    c, _, _ = ctx(_mac.YES)
    _mac.ask(c, "look", app="Firefox")
    _mac.release()
    assert "circle on Save" in _mac.drawings()
    _mac.clear()
    assert _mac.drawings() == ""


def test_a_mark_is_understood_however_it_is_written():
    from tools.show.main import _mark
    for said, want in (({"circle": "12", "note": "**Save** it"}, {"circle": 12, "note": "Save it"}),
                       ({"type": "circle", "at": [3, 4]}, {"circle": [3, 4]}),
                       ({"circle": 5, "at": 6}, {"circle": 5}),
                       ({"note": "Here", "at": "7"}, {"note": "Here", "at": 7}),
                       ({"arrow": ["[1, 2]", "9"]}, {"arrow": [[1, 2], 9]}),
                       ({"box": [1, 2, 30, 40], "label": "Worker", "color": "Red", "fill": True}, {"box": [1, 2, 30, 40], "color": "red", "label": "Worker", "fill": True}),
                       ({"arrow": ["Worker", "Helper"]}, {"arrow": ["Worker", "Helper"]})):
        assert _mark(said) == want, (said, _mark(said))
    for bad in ({}, {"circle": 1, "line": [[1, 2], [3, 4]]}, {"note": "x" * 300}, {"type": "star"}, {"circle": 1, "color": "mauve"}, {"circle": 1, "label": "x"}):
        try: got = _mark(bad)
        except ValueError: continue
        raise AssertionError((bad, got))


def test_a_mark_that_is_wrong_is_named_and_the_others_are_drawn():
    from tools.show import main as show
    sent, had = [], show._mac.ask
    def ask(ctx, op, **a): sent.append(a); return {"showing": ["circle"], "failed": ["Mark 3: There is no [99] in the last look at this window."]}
    show._mac.ask = ask
    try:
        got = show.run({"app": "Safari", "marks": [{"circle": 1}, {"circle": 2}, {"circle": 99}, {"type": "star"}]}, {})
        assert [m["n"] for m in sent[0]["marks"]] == [1, 2, 3], sent
        assert [w[:7] for w in got["failed"]] == ["Mark 3:", "Mark 4:"] and got["next"].startswith("2 of the 4 marks are missing"), got
        # Of a list of steps all are there or none.
        got = show.run({"app": "Safari", "in_turn": True, "marks": [{"circle": 1}, {"type": "star"}]}, {})
        assert "Mark 2" in got["error"] and len(sent) == 1, got
    finally: show._mac.ask = had


def test_a_spoken_message_says_where_it_was_said():
    assert store.spoken("hi", True) == "[voice] hi" and store.spoken("hi", "in Safari") == "[voice, in Safari] hi"
    assert store.spoken("hi", False) == store.spoken("hi", None) == "hi" and store.spoken("", "in Safari") == ""


def test_each_chat_has_a_helper_of_its_own():
    d = TMP / "own"; d.mkdir(exist_ok=True)
    shared = d / "cuacode-mac-abc"; shared.write_text("x"); shared.chmod(0o755)
    gone = subprocess.Popen([sys.executable, "-c", ""]); gone.wait()
    (d / f"cuacode-mac-abc-{gone.pid}").write_text("left by a chat that has ended")
    (d / f"cuacode-mac-old-{os.getppid()}").write_text("of a chat that is open")
    mine = _mac._own(shared)
    assert mine != shared and mine.read_text() == "x" and os.access(mine, os.X_OK)
    assert sorted(p.name for p in d.iterdir()) == sorted([shared.name, mine.name, f"cuacode-mac-old-{os.getppid()}"])
    assert _mac._own(shared) == mine                     # started again, in the same chat


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn(); print("ok", name)
