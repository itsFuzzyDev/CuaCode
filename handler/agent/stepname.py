"""What a step was doing, in a few words.

A compact screen shows one line per stretch of work, and that line wants a name.
The thought's own first sentence is a sentence, not a label, and asking the model
that is holding the conversation would cost a round trip on the clock that
matters. So a small model is asked instead, given only the thought and the calls
that came out of it: never the conversation, never a tool result.

The answer goes back as `token/step_name` carrying the first words of the thought
it names, because the frontend's block ids are its own counter and the worker
cannot address a row with one. Both ends hold the thought, so both ends can meet
on it.

A thought that goes on is named while it goes on, by `Live`, and again as it moves
to something else: two minutes of thinking under one word say nothing. Its last name
is the one it gets when it is over and its calls are known.

One namer at a time. A short step it cannot start for is left unnamed: a queue would
name steps minutes after they scrolled away. A long one is worth the wait, so the
newest of those is kept until the namer is free.
"""
import json
import re
import threading
import time
from collections import deque

from handler import config, faults

# A head line, not a sentence. Long enough for a filename, short enough that a
# step is still one line.
MAX_NAME = 46
# The handle the frontend matches on, and enough of the thought to say what it is.
HINT = 64
# Below this there is nothing to name: "hm" names itself.
MIN_THOUGHT = 24

# A thought this long is worth a name while it is still going on, once it has gone on
# for this many seconds. The one after waits until it has grown by half, or by this many
# characters once it is long, so a minute of thought is a handful of names.
LONG = 1600
SETTLE = 4.0
AGAIN = 6.0
GROWN = 1.5
MORE = 8000

SYSTEM = """You label one step of an AI coding agent's work, for a transcript that
shows the conversation one line per step.

The line sits under the user's request and above the agent's answer, so the
request is already on screen. You are given what the user asked, what the agent
was thinking, what it ran, and the names the last two steps were given.

Return the step's name as JSON.

- Two to five words, forty characters at most. It is a line in a list, not a
  sentence: it gets cut, and a cut name is a bad name.
- Name the action and the thing it acted on: "Tracing match() callers",
  "Compiling the router against tests", "Reading the worker's IPC".
- The calls are what actually happened; the thinking is the intent. When they
  disagree the calls win: a step that ran three greps is about searching,
  whatever the thinking said it was going to do.
- Use the everyday verb: Reading, Finding, Checking, Comparing, Fixing, Writing,
  Testing, Planning, Answering. Not Determining, Analyzing, Evaluating,
  Investigating, Providing or Composing.
- Keep the identifier that makes this step different from the one above it: a
  filename, a command, a function, an error. That is what the reader scans for.
- Sometimes the agent is still thinking and has run nothing yet. Then name what it is
  working out at the end of the thought, not where it began: "Comparing two lock
  designs", "Working out why the test hangs".
- If this step already has a name, answer with that same name, word for word, unless
  the work has moved on to something else.
- The step above this one, if named, is a step that already happened. Say what
  this one did that it did not: "Patching the wrap" under "Reading the wrap",
  not "Reading the wrap" again. If it really is the same work carrying on, name
  what moved on.
- Never count without saying what: "3 files" says nothing, "Measuring the three
  frontends" says what the step was for.
- Never quote the agent's own typography: no "====", no "foo -> bar", no
  backticks in the name. Plain words.
- No trailing period, no quotes, no code fences, no "the agent", no "let me".
- English, whatever language the work is in.

Good: "Adding segment matching to the router", "Checking why the log is in local
time", "Running the suite after the write".
Bad: "Reasoning about stuff", "Requoting ==== after interpolation", "3 files",
"Doing a read of the file", "Let me check the tests"."""

SCHEMA = {"properties": {
    "name": {"type": "string", "description": "The step's name, five words or fewer."}},
    "required": ["name"]}

# A thought, from both ends rather than only the top. A long reasoning trace opens
# by restating the request and closes on the decision it is about to act on, and the
# middle is where it worked that out. Cutting the head only kept the restatement and
# threw away the decision, which is the half that says what the step is for.
THOUGHT_HEAD = 300
THOUGHT_TAIL = 650
# How much of one argument, and how many calls, fit in a prompt that has to come
# back before the row it names is scrolled off.
ARG_WIDTH = 72
CALLS = 8

# The arguments that say what a call was pointed at, in the order they are worth
# saying. `action` last: it is the verb, and a verb without its object is exactly
# what made every file call read as "file(read)".
SAYS = ("path", "file", "command", "cmd", "pattern", "query", "url", "app",
        "name", "description", "goal", "question", "steps", "combo", "text",
        "action")
# A body: an old/new text, a whole file, a base64 image. It says nothing about
# what the step was for and is the largest thing in the call.
BODIES = ("old", "new", "edits", "content", "body", "data", "region", "zoom")

_lock = threading.Lock()
_busy = False
# The long step that ended while the namer was busy, as the arguments of its naming.
_waiting = None
# The names the last few steps were given, newest last. A run of ten steps all
# called "Reading the router" is a list nobody can scan; the step above is the one
# thing that says what this step is *not* doing again.
_recent = deque(maxlen=2)


def clean(name: str) -> str:
    """One head line: no quotes, no trailing period, cut on a word boundary."""
    t = re.sub(r"\s+", " ", (name or "").strip()).strip("\"'`* ")
    t = t.rstrip(".")
    if len(t) > MAX_NAME:
        t = t[:MAX_NAME].rsplit(" ", 1)[0].rstrip(" ,;:-") + "\u2026"
    return t


def _said(key: str, value) -> str:
    """One argument as part of a line: a string as written, a list or object as
    JSON, either cut on a word so a long command still says its first words.

    Two shapes are shortened the way a person would say them. A path is its last
    two segments: the four directories above them are the same for every call in a
    session, and they were eating the whole width -- `…/quik/src/view.rs` became
    `view.rs`. A command loses its leading `cd <dir> && `: the worker prefixes
    every shell call with it, so the first sixty characters said nothing and the
    actual command was the part that got cut.
    """
    text = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
    text = " ".join(text.split())
    if key in ("path", "file") and text.count("/") > 2:
        text = "/".join(text.rsplit("/", 2)[-2:])
    elif key in ("command", "cmd"):
        text = re.sub(r"^cd\s+\S+\s*&&\s*", "", text)
    return text if len(text) <= ARG_WIDTH else text[:ARG_WIDTH].rsplit(" ", 1)[0] + "\u2026"


def heads(calls: list) -> str:
    """What the step ran, one line each: the call, and what it was pointed at.

    No results: a result is kilobytes of file or stdout and says nothing about
    what the step was for. The call and its object is the whole signal, and it is
    a dozen tokens -- so the object is picked by name rather than taken from
    whatever argument happened to be short enough. Picking by position is what
    turned every long shell command into a bare `shell` and every edit into
    `file(edit)`: the identifier the name is supposed to keep was the one field
    dropped, and the step was named by a verb.
    """
    out = []
    for call in calls or []:
        if not isinstance(call, dict):
            continue
        name = call.get("name") or "?"
        args = call.get("args") if isinstance(call.get("args"), dict) else {}
        said = [f"{k}={_said(k, args[k])}" for k in SAYS
                if args.get(k) not in (None, "", [], {}, 0)]
        if not said:
            # Nothing in the shape we know: the longest string that is not a body.
            rest = [(k, v) for k, v in args.items()
                    if k not in BODIES and isinstance(v, str) and v]
            said = [_said(*max(rest, key=lambda kv: len(kv[1])))] if rest else []
        out.append(f"{name}({', '.join(said)})" if said else name)
    return "\n".join(out[:CALLS])


def excerpt(text: str) -> str:
    """A thought in the amount a name needs: its opening and its ending."""
    t = (text or "").strip()
    if len(t) <= THOUGHT_HEAD + THOUGHT_TAIL:
        return t
    return f"{t[:THOUGHT_HEAD]}\n[...]\n{t[-THOUGHT_TAIL:]}"


def prompt(asked: str, think: str, ran: str, called: str = "") -> str:
    """The whole of what a name is decided on: the request, the step above, the
    thought and the calls. One definition, because a second copy is how the thing
    the namer reads and the thing this file tests come apart. `ran` is None while the
    thought is still being written."""
    above = "\n".join(_recent)
    nothing = "(nothing yet, it is still thinking)" if ran is None else "(nothing)"
    return (f"What the user asked:\n{asked[:400] or '(not known)'}\n\n"
            f"The steps just above this one were named:\n{above or '(none)'}\n\n"
            + (f"This step has been called this so far:\n{called}\n\n" if called else "")
            + f"What the agent was thinking:\n{think or '(nothing)'}\n\n"
            f"What it ran:\n{ran or nothing}")


def _name(send, asked: str, thought: str, ran: str, provider: str, model: str, called: str, keep):
    """One naming. Never raises: a name is a nicety."""
    try:
        from handler.agent.subagent import AgentSpec, run as run_agent
        r = run_agent(AgentSpec(name="step-namer", tools=[], effort="off", max_rounds=1,
                                system=SYSTEM, schema=SCHEMA,
                                provider=provider, model=model or None),
                      prompt(asked, thought, ran, called))
        got = (r.get("output") or {}) if not r.get("error") else {}
        name = clean(str(got.get("name") or ""))
        if name:
            if ran is not None:
                with _lock:
                    _recent.append(name)
            if name != called or ran is not None:
                send("token", {"state": "step_name", "token": name, "of": thought[:HINT]})
            if keep: keep(name)
    except Exception as e:
        # A step the namer cannot label keeps the blank row it had; named here so a
        # namer that is broken for every step is not mistaken for a quiet one.
        faults.note("naming a step", e, "the row keeps no name")


def _work(job: tuple):
    """This naming and then the one that waited for it, on a thread of their own."""
    global _busy, _waiting
    while job:
        _name(*job)
        with _lock:
            job, _waiting = _waiting, None
            _busy = job is not None


def _start(job: tuple, wait: bool) -> bool:
    global _busy, _waiting
    with _lock:
        if _busy:
            if wait: _waiting = job
            return wait
        _busy = True
    threading.Thread(target=_work, daemon=True, args=(job,)).start()
    return True


def maybe_name(send, thinking: str, calls: list, asked: str = "", keep=None, called: str = ""):
    """Name a step that just closed, if anything is going to.

    `send` is the worker's own send: this module never imports it, so it can be
    tested without a pipe and cannot accidentally write to one twice. `keep` is handed
    the name once there is one, for the conversation to hold on to. `called` is the name
    it had while it was still being thought.
    """
    thinking = (thinking or "").strip()
    if len(thinking) < MIN_THOUGHT:
        return False
    provider, model = config.steps_helper()
    if not provider:
        return False
    return _start((send, asked, excerpt(thinking), heads(calls), provider, model, called, keep),
                  wait=len(thinking) >= LONG)


class Live:
    """The thought being written now, named as it goes when it goes on for long."""

    def __init__(self, send, asked: str = ""):
        self.send, self.asked = send, asked
        self.over()

    def over(self) -> str:
        """The thought has ended, and what it was called."""
        called = getattr(self, "called", "")
        self.parts, self.size, self.called = [], 0, ""
        self.at, self.after = LONG, None
        return called

    def feed(self, text: str, now: float = None):
        now = time.monotonic() if now is None else now
        self.parts.append(text)
        self.size += len(text)
        if self.after is None: self.after = now + SETTLE
        if self.size < self.at or now < self.after:
            return
        provider, model = config.steps_helper()
        thought, parts = "".join(self.parts).strip(), self.parts

        def keep(name):
            # Not one that lands after the thought it was for.
            if parts is self.parts: self.called = name

        if provider and not _start((self.send, self.asked, excerpt(thought), None, provider, model,
                                    self.called, keep), wait=False):
            return     # busy: the next words ask again
        self.at = min(int(self.size * GROWN), self.size + MORE)
        self.after = now + AGAIN
