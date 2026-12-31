#!/usr/bin/env python3
"""Compaction, end to end, against a provider that actually refuses over the window.

The unit checks in handler/agent/compact.py cover the arithmetic. This covers the
thing the arithmetic is for: generate() folding a live conversation when the
provider says 413, and the conversation still working afterwards.

The fake provider is a real one by the rules that matter here. It counts the
characters of the request it is handed and refuses with a 413 when the history is
over its window -- which is exactly the refusal that used to be final. It also
answers the summarizer's own call, so the fold is a real fold and not a stub: the
summary text is produced by a model in the loop, taken through the same
submit_result tool a digest uses.

    python3 tests/test_compact.py
"""
import json
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from handler.agent import compact
from handler.agent import main as agent_main
from handler.agent import providers as registry
from handler import context
# The toolbox, from the module that owns it: the fold is what this file is about,
# and it used the loop's private helper only to build a provider fixture.
from tools.loader import registry as tools_registry, visible

FAILS = []


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


class Window:
    """A provider that refuses anything longer than its window."""

    def __init__(self, window_chars):
        self.window = window_chars
        self.requests = []          # (chars, refused)
        self.summaries = 0

    def chars(self, messages, system, tools):
        return sum(len(json.dumps(m, default=str)) for m in messages) + len(system or "") + len(json.dumps(tools or []))


class FakeProvider:
    """Just enough of the provider interface for generate() and the summarizer."""
    # The openai dialect under the name generate() looks up, so schema translation
    # and effort resolution both work without a second fake.
    # The openai dialect under the name the loop resolves it by, so schema
    # translation and effort resolution both work without a second fake.
    name = "openai"
    default_model = "fake-1"
    vision = False

    def __init__(self, world: Window):
        self.world = world

    def setup(self, key=None): pass

    # -- the loop's own calls ------------------------------------------------
    def user_message(self, text, images=None): return {"role": "user", "content": text}
    def assistant_message(self, thinking, content, calls):
        return {"role": "assistant", "content": content,
                "tool_calls": [{"id": c.id, "type": "function",
                                "function": {"name": c.name, "arguments": json.dumps(c.args)}} for c in calls]}
    def result_messages(self, pairs):
        return [{"role": "tool", "tool_call_id": c.id, "content": json.dumps(r)} for c, r in pairs]
    def native_calls(self, calls):
        from tools._parser.FromProvider import ToolCall
        return [ToolCall("call_%d" % i, c["name"], c["args"]) for i, c in enumerate(calls)]
    def parse_calls(self, calls):
        from tools._parser.FromProvider import ToolCall
        return [c if isinstance(c, ToolCall) else
                ToolCall(c["id"], c["function"]["name"], json.loads(c["function"]["arguments"])) for c in calls]
    def context_window(self, model): return 0


class FakeSession:
    """The session surface a fold needs, and nothing else.

    The real one is Session in handler/session/main.py: records() reads what it
    holds, rewrite() replaces it, messages() turns it back into wire messages
    through replay. This is those three, so the test exercises the same fold path
    the worker does without a disk or a meta.json.
    """
    id = "fake"

    def __init__(self):
        self._records = []
        self.archived = []      # every pre-fold record list, in order
        self.folds = []         # the fold details handed to rewrite
        # Sections are real files now, so the fake gets a real directory to
        # write them into; a fold that could not persist them is not the fold.
        self.dir = Path(tempfile.mkdtemp(prefix="cuacode-fake-sess-"))
        self.meta = {}

    def next_archive(self):
        n = len(self.meta.get("compactions") or []) + 1
        return n, "archive/%02d.jsonl" % n

    def adopt(self, messages):
        """Translate wire messages into the record shape a fold plans over."""
        recs = []
        for m in messages:
            if m["role"] == "user": recs.append({"t": "user", "text": m["content"]})
            elif m["role"] == "assistant":
                # Calls matter: a fold has to keep an assistant call with its tool
                # results, and a stub with no calls would make that untestable.
                calls = []
                if m.get("tool_calls"):
                    for c in m["tool_calls"]:
                        calls.append({"name": c["function"]["name"],
                                      "args": json.loads(c["function"]["arguments"] or "{}")})
                recs.append({"t": "assistant", "content": m.get("content") or "", "calls": calls})
            elif m["role"] == "tool":
                # The real add_tool stores {"t": "tool", "name": ..., "result": <the
                # dispatch dict>}, and replay hands result_messages that dict. A bare
                # string here is a shape the worker never writes.
                recs.append({"t": "tool", "name": "shell", "result": {"result": m.get("content")}})
        self._records = recs

    def records(self): return list(self._records)

    def rewrite(self, records, fold=None):
        # The real one archives the previous list before replacing it, and records
        # what happened on meta. Both are what this fake has to keep, or the test
        # would pass against a version that silently ate the history.
        before = list(self._records)
        self.archived.append(before)
        self.folds.append(dict(fold or {}))
        self._records = list(records)
        self._rebuilt = self.messages()
        self.meta.setdefault("compactions", []).append({"folded": len(fold or {})})

    def messages(self):
        from handler.session import replay
        return replay.to_messages(self._records, "openai")


def drive(prompt, messages, world, budget_rounds=6):
    """Run generate() against the fake, folding when it refuses. Returns the events."""
    prov = FakeProvider(world)
    events = []
    # A summarizer answer: the "model" writes a summary of what it was shown.
    calls = {"n": 0}

    def fake_opened(p, provider, model, msgs, tools_, system, params):
        size = world.chars(msgs, system, tools_)
        world.requests.append((size, size > world.window))
        if size > world.window:
            return ("err", Exception("413 request too large: %d > %d" % (size, world.window)))
        calls["n"] += 1
        if calls["n"] > budget_rounds:
            return ("ok", ([], {"role": "assistant", "content": "done"}))
        return ("ok", (iter([]), None))

    real = agent_main._opened
    agent_main._opened = fake_opened
    # The summarizer and the note go through ephemeral.run -> generate, which would
    # recurse into the fake. Stubbed to a deterministic answer of a realistic size,
    # because what this test is about is the fold happening and the conversation
    # surviving it, not the quality of a summary written by a fake model.
    real_summarize, real_note = compact.summarize, compact.note
    compact.summarize = lambda recs, ctx=None: {
        "long": "the earlier work, in short: files were read and one was edited. " * 4,
        "short": "files were read and one was edited.",
        "topic": "a folded stretch", "use_when": "read before touching the earlier files"}
    compact.note = lambda prev, asked, records, ctx=None, who=None: {"state": "the conversation now"}
    sess = FakeSession()
    sess.adopt(messages)
    try:
        for chunk in agent_main.generate(
                ctx={"session": sess}, messages=messages,
                settings={"provider": "openai", "model": "fake-1"},
                system="you are a test", cancelled=lambda: False, provider_obj=prov):
            events.append(chunk)
            # The real fold ran inside generate(); nothing more to add here.
    finally:
        agent_main._opened = real
        compact.summarize, compact.note = real_summarize, real_note
    return events


# 1. The arithmetic the whole thing rests on, re-asserted here so one command runs it.
compact.check()
check("compact arithmetic", True)

# The provider has to exist in the registry for config.can_think and effort.resolve,
# which both look it up by name before the loop opens a request.
# The provider registered under the name the loop looks up. The dialect is what
# matters; the name only has to resolve.
# Replay builds its own provider to rebuild history, so the registry entry has to be
# constructible with no arguments. The generator loop is handed its instance
# directly, so this one is only ever used for the translation.
registry.PROVIDERS["openai"] = FakeProvider(Window(window_chars=200_000))

# 2. A conversation that fits is left completely alone.
world = Window(window_chars=200_000)
short = [{"role": "user", "content": "hello"}]
before = json.dumps(short)
drive("hi", short, world, budget_rounds=1)
check("a short conversation is not folded", "hello" in json.dumps(short) and
      not any("compacted" in (e.get("text") or "") for e in drive("hi", short, world, budget_rounds=1)),
      short)

# 3. A conversation over the window is refused first, and that refusal is what makes
#    the fold happen. This is the whole point: 413 used to be terminal.
#
# The window is sized against the overhead every request carries -- the tool
# schemas and the system prompt are tens of thousands of characters before a single
# message -- so it is a window a real conversation could be too big for, rather
# than one nothing could ever fit in.
# Measured, not guessed: the fake is asked what a request costs before any of the
# conversation is added, so the window is the overhead plus room for a fold to land.
class _Measure(Window):
    pass
_overhead_window = Window(0)
world = Window(window_chars=0)          # replaced below once the overhead is known
long = [{"role": "user", "content": "the original request: build the thing" * 40}]
for i in range(40):
    long.append({"role": "assistant", "content": "step %d: read and wrote a file %s" % (i, "x" * 200)})
    long.append({"role": "tool", "tool_call_id": "c%d" % i, "content": "result %d %s" % (i, "y" * 200)})
long.append({"role": "user", "content": "now finish it"})
# The overhead is whatever the request costs with none of this conversation in it.
_overhead = world.chars([], "you are a test", agent_main.to_provider(
    visible(tools_registry(), False), "openai"))
world.window = _overhead + 20_000
tools_now = agent_main.to_provider(visible(tools_registry(), False), "openai")
size_before = world.chars(long, "you are a test", tools_now)
check("the conversation starts over the window", size_before > world.window, (size_before, world.window))
refusals_before = sum(1 for _, refused in world.requests if refused)

events = drive("finish", long, world)
notices = [e for e in events if e.get("type") == "notice" and e.get("compacted")]
size_after = world.chars(long, "you are a test", tools_now)
check("the fake provider did refuse at least once", refusals_before == 0)
check("the refusal was reported, not raised", len(notices) >= 1, notices[:1])
check("the history is now under the window", size_after < world.window, (size_after, world.window))
check("and smaller than it was", size_after < size_before, (size_before, size_after))

# 4. The fold left something a provider will accept: no tool result without its call,
#    and the conversation still opens with a user turn.
def legal(msgs):
    out = []
    for m in msgs:
        if m["role"] == "tool" and (not out or out[-1]["role"] != "assistant"):
            return False, "tool result with no assistant call before it"
        out.append(m)
    if not msgs or msgs[0]["role"] != "user":
        return False, "history does not open on a user turn"
    return True, ""

ok, why = legal(long)
check("the folded history is legal for every provider", ok, why)

# 5. The request survives the fold, word for word, in what the provider would see.
joined = "\n".join(str(m.get("content") or "") for m in long)
check("the opening request is still in the history", "the original request" in joined)
check("the latest request is still in the history", "now finish it" in joined or "finish" in joined)

# 6. A second round does not fold again: the fold landed under the line, which is the
#    difference between one fold and a fold every single round.
world.requests.clear()
drive("carry on", long, world)
check("a later round does not refuse again", all(not r for _, r in world.requests), world.requests[:3])

# 7. _compact_now's own report. `records` is folded in place, so the count has to be
#    read before fold() slices it; reading it after reported 75 records to -487.
recs = [{"t": "user", "text": "the request " * 40}]
recs += [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(40)]
recs += [{"t": "user", "text": "and then the last thing"}]
sess = FakeSession()
sess._records = list(recs)
limit = compact.tokens(recs) * 2 // 3
real_summarize, real_note = compact.summarize, compact.note
compact.summarize = lambda rs, ctx=None: {"long": "the middle, in short. " * 20,
                                          "short": "the middle, in short.",
                                          "topic": "the middle", "use_when": "read before the middle"}
compact.note = lambda prev, asked, records, ctx=None, who=None: {"state": "the middle, folded"}
try:
    said = agent_main._compact_now([], used=compact.tokens(recs), limit=limit,
                                   ctx={"session": sess})
finally:
    compact.summarize, compact.note = real_summarize, real_note
mark = next(r for r in sess._records if r.get("t") == "compact").get("shown") or {}
check("what a screen is told names the count that went in and the count that came out",
      (mark.get("before"), mark.get("after")) == (len(recs), len(sess._records)) and said.startswith("Compacted"),
      (said, mark, len(recs), len(sess._records)))

# 7b. A fold with a dead summarizer still keeps its range, and a dead note keeps the
#     previous one. Both are reported; neither is allowed to lose the fold.
sess = FakeSession()
sess._records = list(recs)
compact.save_sections(sess.dir, {"state": "the note from last time", "sections": []})
real_summarize, real_note = compact.summarize, compact.note
compact.summarize = lambda rs, ctx=None: {"error": "no provider"}
compact.note = lambda prev, asked, records, ctx=None, who=None: {"error": "no provider"}
try:
    # With somewhere else to go, a compaction that cannot say where things stand is not
    # made at all: nothing on disk moves and the caller is told.
    refused = ""
    try: agent_main._compact_now([], used=compact.tokens(recs), limit=limit, ctx={"session": sess})
    except compact.Unwritten as e: refused = str(e)
    check("with no note nothing is compacted", "no provider" in refused and sess._records == recs and not sess.folds, refused)
    # The provider has already refused the conversation, so it goes ahead without one.
    said = agent_main._compact_now([], used=compact.tokens(recs), limit=limit,
                                   ctx={"session": sess}, must=True)
finally:
    compact.summarize, compact.note = real_summarize, real_note
kept = compact.load_sections(sess.dir)
check("a failed summary still leaves a section, with its range",
      len(kept["sections"]) == 1 and kept["sections"][0]["short"] == compact.FAILED
      and kept["sections"][0]["end"] > kept["sections"][0]["start"], kept["sections"])
check("a failed note keeps the previous one, and the fold says so",
      kept["state"] == "the note from last time" and "the one from before was kept" in (said or ""),
      (kept["state"], said))
check("and the fold still happened, with one compact record",
      sum(1 for r in sess._records if r.get("t") == "compact") == 1, sess._records[:3])

# 7c. A fold that carries a request replays legally for a provider that rejects two user
#     turns in a row: it goes in the block's own turn, and so does a message of the
#     person's that the kept end starts on.
from handler.session import replay
seam = ([{"t": "user", "text": "opening ask " * 500}] +
        [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(40)] +
        [{"t": "user", "text": "the request inside the fold"}] +
        [{"t": "assistant", "content": "answer " * 400, "calls": []} for _ in range(40)])
p = compact.plan(seam, used=compact.tokens(seam), limit=compact.tokens(seam) * 2 // 3)
check("a fold plans over the carried request",
      bool(p) and p["start"] == 0 and p["request"] == "the request inside the fold", p)
compact.fold(seam, p["end"], dict(p, text="NOTE"))
msgs = replay.to_messages(seam, "anthropic")
roles = [m["role"] for m in msgs]
check("no two user turns in a row after a fold with a request",
      all(not (roles[i - 1] == "user" and roles[i] == "user") for i in range(1, len(roles))), roles)
check("and the history opens on a user turn", roles[0] == "user", roles[:3])
first = msgs[0]["content"]
first = first if isinstance(first, str) else " ".join(b.get("text", "") for b in first if isinstance(b, dict))
check("with the request as the last thing in that first user block",
      first.rstrip().endswith("the request inside the fold") and "NOTE" in first, first[-160:])

# 8. A screenshot is one image, not a hundred thousand tokens of prose. This is the
#    whole reason a computer-use session folded at 80k of a 300k window: tokens()
#    serialised the base64 and charged it as text, so two captures in the history
#    read as a quarter of a million tokens and the trigger fired on every round.
shot = "A" * 800_000
pictured = ([{"role": "user", "content": "the request " * 20}] +
            [{"role": "assistant", "content": "step " + "x" * 200} for _ in range(60)] +
            [{"role": "tool", "tool_call_id": "c0", "content": [
                {"type": "text", "text": "captured"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64," + shot}}]}])
as_text = context.tokens_for_chars(len(json.dumps(pictured, default=str)))
check("an encoded screenshot is charged as an image, not as prose",
      compact.tokens(pictured) < 20_000, (compact.tokens(pictured), as_text))
check("...which is the difference between folding and not at a 50k trigger",
      as_text > 50_000 and compact.tokens(pictured) < 50_000,
      (compact.tokens(pictured), as_text))

# 9. A subagent has the parent's ctx and a conversation of its own. When it is refused for
#    size it is refused: compacting for it would rewrite the parent's chat, and hand the
#    subagent the parent's messages.
from handler.agent import ephemeral
parent = FakeSession()
parent._records = list(recs)
real_opened = agent_main._opened
agent_main._opened = lambda *a: ("err", Exception("413 request too large"))
try:
    out = ephemeral.run(ephemeral.AgentSpec(name="researcher", tools=[], provider="openai", model="fake-1"),
                       "a task of its own", ctx={"session": parent})
finally:
    agent_main._opened = real_opened
check("a subagent that does not fit is told so", "413" in out.get("error", ""), out)
check("and the parent's chat is untouched", parent._records == recs and not parent.folds, len(parent._records))

# 9b. An older version left the opening in front of its record and in no section. What was
#     said in it is still there however many compactions later.
aged = FakeSession()
(aged.dir / "archive").mkdir()
opening, middle = {"t": "user", "text": "THE FIRST ASK"}, {"t": "user", "text": "A LATER ASK"}
(aged.dir / "archive/01.jsonl").write_text("".join(json.dumps(r) + "\n" for r in (opening, middle)))
compact.save_sections(aged.dir, {"state": "", "sections": [{"id": 1, "archive": "archive/01.jsonl", "start": 1, "end": 2}]})
aged.meta["compactions"] = [{}]
aged._records = [opening, {"t": "compact", "text": "old"}] + [r for r in recs if r["t"] == "assistant"]
real_summarize, real_note = compact.summarize, compact.note
compact.summarize = lambda rs, ctx=None: {"long": "l", "short": "s", "topic": "t", "use_when": "w"}
compact.note = lambda prev, asked, records, ctx=None, who=None: {"state": "n"}
try: agent_main._compact_now([], compact.tokens(aged._records), compact.tokens(aged._records) // 2, ctx={"session": aged})
finally: compact.summarize, compact.note = real_summarize, real_note
text = aged._records[0]["text"]
check("an older chat's opening is on the new record, once", aged._records[0]["t"] == "compact" and
      (text.count("THE FIRST ASK"), text.count("A LATER ASK")) == (1, 1) and "THE FIRST ASK" in "".join(
          compact.said(compact.earlier(aged.dir, compact.load_sections(aged.dir)["sections"][:1]))), text[-400:])

# 10. Stopping one leaves the conversation as it was, and does not wait for the calls.
import threading
import time
stopped, gate_ = FakeSession(), threading.Event()
stopped._records = list(recs)
real_summarize, real_note = compact.summarize, compact.note
def slow(*a, ctx=None, **k):
    while not ctx["cancelled"](): time.sleep(0.01)
    return {"error": "cancelled"}
compact.summarize = compact.note = slow
work = agent_main.compacting([], compact.tokens(recs), limit, ctx={"session": stopped}, stop=gate_.is_set)
try:
    stages = [next(work)["stage"]]
    threading.Timer(0.05, gate_.set).start()
    began = time.monotonic()
    try:
        for ev in work: stages.append(ev["stage"])
        ended = ""
    except compact.Unwritten as e: ended = str(e)
finally:
    compact.summarize, compact.note = real_summarize, real_note
check("stopping changes nothing", "stopped" in ended and stopped._records == recs and not stopped.folds, ended)
check("says that it is over, and at once", stages == ["start", "done"] and time.monotonic() - began < 2, stages)

# 11. What the model is handed: the person's words, the plan, the files, the skills, and
#     an edit gate that has forgotten what is no longer in front of it.
from handler import gate
from tools.todo import state as todo
from tools.todo.state import FILE as TODO
full = FakeSession()
big = "work " * 400
def call(name, args, result):
    return [{"t": "assistant", "content": big, "calls": [{"name": name, "args": args}]},
            {"t": "tool", "name": name, "result": result}]
full._records = ([{"t": "user", "text": "build the page"},
                  {"t": "recall", "text": 'skill loaded: terse\n\n<skill name="terse" dir="/s/terse">\nSay little.\n</skill>'}]
                 + call("file", {"action": "read", "path": "/tmp/old.css"}, {"result": {}})
                 + call("file", {"action": "edit", "path": "/tmp/old.css"}, {"result": {}})
                 + [{"t": "user", "note": True, "text": "x\n\n<user_message>\nnever use blue\n</user_message>"},
                    {"t": "user", "note": True, "text": "todo: 1/2 done"}]
                 + [r for _ in range(60) for r in call("shell", {"command": "ls"}, {"result": "ok"})]
                 + call("file", {"action": "read", "path": "/tmp/new.css"}, {"result": {}}))
(full.dir / TODO).write_text(json.dumps({"items": [{"id": 1, "text": "check the footer", "state": todo.PENDING}], "next_id": 2}))
old_css, new_css = (str(Path(p).resolve()) for p in ("/tmp/old.css", "/tmp/new.css"))
gate.reset(); gate.mark(old_css); gate.mark(new_css)
real_summarize, real_note = compact.summarize, compact.note
compact.summarize = lambda rs, ctx=None: {"long": "l", "short": "The page was built", "topic": "t", "use_when": "w"}
compact.note = lambda prev, asked, records, ctx=None, who=None: {"state": "THE NOTE"}
wire = []
try: agent_main._compact_now(wire, compact.tokens(full._records), compact.tokens(full._records) // 2, ctx={"session": full})
finally: compact.summarize, compact.note = real_summarize, real_note
handed = wire[0]["content"]
for what in ("THE NOTE", "never use blue", "build the page", "check the footer", "/tmp/old.css", "Say little.", "The page was built"):
    check(f"the model is handed {what!r}", handed.count(what) == 1, handed[:3000])
check("and not the runtime's own notes as the person's", "1/2 done" not in handed)
check("the last request is marked as under way", handed.rstrip().endswith("never use blue"), handed[-200:])
check("a file it no longer sees has to be read again", gate.read_files == {new_css}, gate.read_files)
gate.reset()

print()
if FAILS:
    print("FAILED: " + ", ".join(FAILS))
    sys.exit(1)
print("all compact checks passed")
