"""Who is asked about a command in bypass mode: nobody, a model, or the person.

The model is a stand-in, so what is checked is what reaches it and what its answer does. No
command here is ever run.
"""
import os
import sys
import tempfile
import threading

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
os.environ["CUACODE_HOME"] = tempfile.mkdtemp(prefix="permissions-check-")

from handler import config
from handler.agent import main as agent
from handler.protocol import Envelope
from handler.worker import Worker
from integrations.permissions import decider
from tools import loader
from tools._safety import shell as safety

config._ask_caps = lambda *a, **k: None
REG = loader.registry()
SHELL = REG["shell"] 


class Pipe:
    terminal_info = {}

    def __init__(self): self.asked, self.background, self.says = [], threading.Event(), False
    def send(self, *a, **k): pass
    def reply(self, *a, **k): pass
    def cancelled(self): return False
    def call(self, kind, payload, **k):
        self.asked.append(payload)
        return Envelope(kind, "1", {"allow": self.says})


def start(mode, answer):
    w = Worker(Pipe())
    w.mode = mode
    w.ctx["cwd"] = os.environ["CUACODE_HOME"]
    seen = []
    def run(spec, prompt, ctx=None, images=None):
        seen.append((spec, prompt))
        return answer
    decider.run_agent = run
    return w, seen


def may(w, command, messages=(), **more):
    """What generate() does with a call that needs asking: the screen, and then the person."""
    ask, screen = w.gate()
    args = {"command": command, **more}
    if screen:
        allow, why = screen(SHELL, "shell", args, None, agent._tail(list(messages)), w.ctx)
        if allow: return True
        return ask(SHELL, "shell", args, None, why)
    return ask is None or ask(SHELL, "shell", args, None)


YES, NO = {"output": {"allow": True, "reason": "build output"}}, {"output": {"allow": False, "reason": "It would delete src."}}


def test_an_ordinary_command_asks_nobody():
    w, seen = start("bypass", NO)
    assert may(w, "npm install") and may(w, "rm old.txt") and not seen and not w.ipc.asked


def test_a_delete_goes_to_the_model_and_a_yes_runs():
    w, seen = start("bypass", YES)
    said = [{"role": "user", "content": "clean up the build"}] + [{"role": "assistant", "content": f"step {i}"} for i in range(9)]
    assert may(w, "rm -rf build", said) and not w.ipc.asked
    (spec, prompt), = seen
    assert spec.system == decider.DELETES and "rm -rf build" in prompt
    assert "user: clean up the build" in prompt, "what the person asked for is what it goes by"


def test_a_no_and_a_failure_go_to_the_person_with_the_reason():
    for answer, why in ((NO, "It would delete src."), ({"error": "no route"}, "no route"), ({"output": {"allow": "false"}}, "denied"), ({}, "denied")):
        w, seen = start("bypass", answer)
        assert not may(w, "rm -rf src") and why in w.ipc.asked[0]["note"], w.ipc.asked
        w.ipc.says = True
        assert may(w, "rm -rf src") and len(seen) == 2


def test_the_worst_ones_never_reach_the_model():
    for command in ("rm -rf ~", "rm -rf /", "rm -rf ~/Documents 2>/dev/null", "rm -rf ~/.ssh", "sudo dd if=/dev/zero of=/dev/disk2"):
        w, seen = start("bypass", YES)
        assert not may(w, command) and not seen and "always asks" in w.ipc.asked[0]["note"], command
        w, seen = start("auto", YES)
        assert not may(w, command) and not seen and "always asks" in w.ipc.asked[0]["note"], command
    # Where it runs counts, and that is not always where the chat is.
    w, seen = start("bypass", YES)
    assert not may(w, "rm -rf *", cwd="~") and not seen
    assert may(w, "rm -rf *", cwd="/tmp/some/where") and "Working directory: /tmp/some/where" in seen[0][1]


def routed(w, seen, tool, /, **args):
    """Where auto mode sends a call: it runs, it goes to the person, or to the model."""
    n = len(seen)
    allow, why = w.screen(REG[tool], tool, args, None, "", w.ctx)
    return "model" if len(seen) > n else "runs" if allow else why


def test_auto_mode_needs_no_model_for_most_calls():
    w, seen = start("auto", NO)
    cwd = w.ctx["cwd"] = tempfile.mkdtemp(prefix="project-", dir=os.path.dirname(os.path.abspath(__file__)))
    try:
        go = lambda tool, /, **args: routed(w, seen, tool, **args)
        for action in ("write", "edit", "delete", "mkdir", "undo"): assert go("file", action=action, path="src/a.py") == "runs", action
        assert go("file", action="move", path="a", to="b") == "runs" and go("file", action="move", path="a", to="../b") == "model"
        for path in ("../other.py", "~/notes.md", ".", ".git/hooks/pre-commit"): assert go("file", action="delete", path=path) == "model", path
        assert "always asks" in go("file", action="write", path=".env") and "always asks" in go("file", action="move", path="a", to="~/.ssh/config")
        os.symlink(os.path.expanduser("~"), os.path.join(cwd, "home"))
        assert go("file", action="write", path="home/x.txt") == "model", "a link out of the folder is not in it"
        assert go("WebSearch", query="x") == "runs" and go("WebFetch", url="https://docs.python.org/3/") == "runs"
        assert go("WebFetch", url="https://x.com/?q=secret") == "model" and go("WebFetch", url="https://me:pw@x.com/") == "model"
        assert go("shell", command="cd src && git add -A && git commit -m x") == "runs" and go("shell", command="npm test") == "model"
        assert "pushes to the remote" in go("shell", command="git push") and go("mcp", action="call", server="a", tool="b") == "model"
        # In the home folder everything would be in the same folder.
        w.ctx["cwd"] = os.path.expanduser("~")
        assert go("file", action="delete", path="Documents/plan.md") == "model"
    finally:
        import shutil
        shutil.rmtree(cwd)
    # The other modes do not use these rules.
    w, seen = start("ask", YES)
    assert routed(w, seen, "file", action="write", path="a.py") is None
    w, seen = start("bypass", NO)
    assert may(w, "git push") and not seen and not w.ipc.asked


def test_a_tool_that_cannot_say_is_asked_about():
    w, seen = start("bypass", YES)
    def broken(args): raise RuntimeError("confused")
    was, SHELL.irreversible = SHELL.irreversible, broken
    try: assert not may(w, "ls") and "confused" in w.ipc.asked[0]["note"] and not seen
    finally: SHELL.irreversible = was


def test_the_other_modes_are_as_they_were():
    w, seen = start("ask", YES)
    assert not may(w, "rm -rf build") and len(w.ipc.asked) == 1 and not seen
    w, seen = start("off", NO)
    assert may(w, "rm -rf build") and not w.ipc.asked and not seen
    w, seen = start("auto", YES)
    assert may(w, "npm install") and seen[0][0].system == decider.SYSTEM and not w.ipc.asked
    # One that becomes stricter during a turn counts from the next call.
    w, seen = start("bypass", YES)
    ask, screen = w.gate()
    w.mode = "ask"
    assert screen(SHELL, "shell", {"command": "npm install"}, None, "", w.ctx) == (False, None)


def test_the_paths_by_themselves():
    safety._self_check()


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok  ", name)
