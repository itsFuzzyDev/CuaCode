"""Compacting a long conversation before the window runs out.

The prompt is re-sent every round, so a conversation that grows past the window
does not degrade, it stops. This keeps the recent end of it as it was, and puts one
record in the place of everything before that.

## What the record holds

- **The note.** Where the work stands, written by the conversation's own model from
  the conversation itself. It is the one part a model carries on from, so it is not
  left to a small helper and is not made out of other summaries.
- **What the person said**, word for word. A summary of a correction is not the
  correction, and a model that lost one does the wrong thing with confidence.
- **What the runtime knows for a fact**: the plan, the files that were changed and read, the
  skills in force, the subagents it has, the apps it used, and what the person last said about
  using either. Read out of the records, never remembered by a model.
- **An index of sections.** The past cut into stretches of about SECTION_TOKENS, each
  summarized once from its own records and then left alone. `history` opens one.

Everything but the note and the summaries is rebuilt from the archives each time, so
nothing in it wears away from one compaction to the next.

## Where the trigger sits

A ratio, not a number, because the same conversation belongs in a 256k window and a
1M one. It steps down as the window grows, since 70% of 1M is a lot to re-send every
round:

    256k or under  -> 70%
    1M or over     -> 40%
    linear between, clamped outside

`compact` in config.json overrides it, and `compact: 0` turns it off. /compact sets
that key. Compacting aims for FOLD_TO of the trigger, or the next round is over the
line again.

A chat that was compacted starts again from what was kept, so the times after the first
can have a trigger of their own, `compact_again`. `compact_keep` is how many tokens of the
recent end stay as they were. `handler/compaction.py` sets all three.

## What it may never do

- Leave the conversation worse than it found it. With no note there is no compaction,
  unless the provider has already refused the conversation as it is.
- Cut a tool result away from the call that produced it, which every provider
  rejects. The kept end starts on a user turn or an assistant one.
- Summarize a summary. An older compact record is an index and is in no section.

plan() is pure, records and two numbers in and cut points out, because the
arithmetic is the part that breaks.
"""
import bisect
import contextvars
import json
import re
import sys
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

# Run as a file, the package root is two levels up and not on the path; this
# module's own check is the reason anyone would run it that way.
if __name__ == "__main__": sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from handler import context, faults
from handler.session import store

TAIL_SHARE = 0.40          # of the target, kept as it was
TAIL_MIN = 40_000          # characters, as long as that is not most of the target
TAIL_MOST = 0.60           # of the target
SAID_SHARE = 0.12          # of the target, for what the person said
SAID_MIN = 4000
SAID_MOST = 60_000
SAID_ONE = 4000            # one message: a pasted log is not worth its length twice
SKILL_SHARE = 0.08         # of the target, for the skills in force
SKILL_MOST = 24_000
FILES_MOST = 40
READ_MOST = 15             # files that were only read, by their paths
FOLD_TO = 0.60             # of the trigger: compact down to here, not to the line
MIN_FOLD_RECORDS = 3       # two records are not worth a model call
MIN_SAVING_CHARS = 4000    # nor is freeing almost nothing

# One section is about this much of the window. Small enough that a reader can
# open one without paying for the rest, large enough that a long conversation does
# not become fifty sections.
SECTION_TOKENS = 30_000
LONG_WORDS = 300           # a section's detail, hard-capped
NOTE_WORDS = 900           # what the note is asked to keep to
NOTE_MOST = 1500           # and where it is cut whatever it was asked
NOTE_READS = 800_000       # characters of conversation the note is written from, at most
NOTE_BLIND = 300_000       # and when nobody knows the size of its writer's window
SHORT_INDEXED = 24         # the newest sections say in the index what came of them
WRITERS = 4                # model calls at once
THINKING_CHARS = 6000      # reasoning shown to the summarizer, per section
THINKING_EDGE = 250        # characters kept off each end of it

STATE_FILE = "sections.json"
FAILED = "summary failed, open full if you need it"

SUMMARY_PROMPT = """You summarize one stretch of a working conversation so an agent can find it again later.

You see only this stretch. What came before and after it is kept elsewhere, so write only about
what is here.

Write four fields:

- long: what the user asked, in their own words where the wording matters. What was decided and why,
  with the options that were rejected. What was built or changed, by path. File paths, function names,
  commands, identifiers, versions and numbers, copied exactly. What is still open, broken or not
  checked. What was tried and failed, and what must not be tried again.
- short: one or two sentences that summarize long. Name the task and the outcome.
- use_when: one line that says when to read this section. Name the files, features and other words a
  later task would mention.
- topic: two to five words that name the task, such as "searchbar multi-select". "Working on the TUI"
  is too vague.

Rules:
- Start with the content. Do not write an introduction such as "this conversation covered".
- Write facts: "port 8080 is taken by an old dev server". Do not write "we discussed the port".
- If the stretch does not say something, leave it out. Never invent a detail.
- Keep long under {budget} words, and shorter if nothing is lost.
- Write in the language the conversation is in."""

SUMMARY_SCHEMA = {"properties": {
    # long first, so short is a compression of it rather than a guess made first.
    "long": {"type": "string",
             "description": "The detail: requests, decisions and why, paths, open items, dead ends."},
    "short": {"type": "string", "description": "One or two sentences compressed from long."},
    "use_when": {"type": "string", "description": "When to read this before acting, naming files and features."},
    "topic": {"type": "string", "description": "Two to five words naming the task."}},
    "required": ["long", "short", "use_when", "topic"]}

STATE_PROMPT = """You are in the middle of a long working conversation, and its earlier part is about to leave your context. Write the note that you will continue from.

Afterwards you will have this note, the person's messages word for word, and the latest messages as
they were. Everything else here will be gone. Write down what you would otherwise get wrong or have to
find out again.

Use these headings, and leave one out when there is nothing under it:

## Goal
What the person wants now, in their own terms. If they changed their mind, write the latest.

## How they want it done
Every instruction, correction and preference that still holds: what they like, what they rejected and
why, what not to touch. Also how they want you to work, such as with subagents or in their apps. Do
not leave any out.

## Done
What is finished, what was checked, and how. Call something done or checked only if the conversation
shows it.

## In progress
Where the work is now: the file, the function, what was just tried and what happened.

## Next
The next step, and what comes after it.

## Open
What is broken, not checked, waiting for the person, or asked for and not started.

## Facts to keep
Paths, names, commands that work, ports, ids, versions, numbers, exactly as written.
Decisions and the reason for each.

## Do not repeat
What was tried and failed, and why.

Rules:
- Stay under {budget} words. If it gets too long, cut finished work first, and what the person asked
  for last.
- Write facts, without an introduction.
- The end of the conversation is the latest state. If the previous note disagrees with what came after
  it, the previous note is out of date.
- Never invent a detail.
- Write in the language the conversation is in."""

STATE_SCHEMA = {"properties": {
    "state": {"type": "string",
              "description": "The note, in markdown, under the headings asked for."}},
    "required": ["state"]}


def ratio(window: int) -> float:
    """Where in the window this size starts folding. 0 when it never should."""
    if window <= 0: return 0.0
    if window <= 256_000: return 0.70
    if window >= 1_000_000: return 0.40
    return 0.70 - 0.30 * ((window - 256_000) / (1_000_000 - 256_000))


def number(value):
    """A number out of the config, or None for anything else somebody wrote there."""
    return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None


def trigger(settings: dict, cfg: dict = None, again: bool = False) -> int:
    """The token count at which this conversation folds, or 0 to never.

    `compact` in config.json wins when it is a number, and wins with 0 by turning
    folding off. Read before the window, because a count is a count: a provider
    that will not say how big its window is can still be given one, and a
    conversation with a written-down limit folds on it -- the alternative is that
    an unrecognized model has no way to fold on purpose before it hits the wall.
    A window nobody knows with no override means no trigger: guessing the size of
    the window is guessing when to throw away the user's context. `compact` is the
    default for every model; `model_params[<model>].compact` is that model's answer
    and wins, so a 300k and a 180k model need not share one count.

    `again` is for a chat that was compacted before, which goes by `compact_again` where
    that is set. A model with a count of its own does not take everybody's `compact_again`,
    and a chat that is never compacted by itself has no second time either.
    """
    from handler import config
    cfg = cfg if cfg is not None else config.current()
    name = settings.get("provider", "")
    model = settings.get("model") or config.model_for(name, cfg)
    own = config.local_param(name, model, "compact", cfg)
    override = number(cfg.get("compact") if own is None else own)
    if again and (override is None or override > 0):
        later = config.local_param(name, model, "compact_again", cfg)
        if later is None and own is None: later = cfg.get("compact_again")
        if number(later) is not None: override = later
    fixed = override is not None
    if fixed and override <= 0: return 0
    if fixed and override > 1: return int(override)      # a token count
    window = config.context_window(name, model, cfg)
    if not window: return 0
    r = override if fixed else ratio(window)            # a share of the window
    return int(window * r)


def _chars(rec: dict) -> int:
    return len(json.dumps(rec, default=str))


def _safe_cut(records: list, cut: int) -> int:
    """Move a cut point backwards until the kept side can open a round.

    records[cut:] is kept, so records[cut] has to be a person or the agent. A tool
    result there has lost the call that produced it, which every provider rejects. A
    recalled note or a peer's words have lost the message they rode in on.
    """
    while 0 < cut < len(records) and records[cut].get("t") not in ("user", "assistant"):
        cut -= 1
    return cut


def _share(target_tokens: int, share: float, most: int) -> int:
    """Characters one part of the record may take, for a target this size."""
    return min(most, int(max(target_tokens, 1) * context.CHARS_PER_TOKEN * share))


def _tail_room(target_tokens: int, keep: float = 0) -> int:
    """Characters of the recent end that stay as they were, `keep` tokens of it where that is
    set. Either gives way to the target: a window filled by its own tail compacts again at once."""
    room = max(target_tokens, 1) * context.CHARS_PER_TOKEN
    return int(min(keep * context.CHARS_PER_TOKEN if keep else max(TAIL_MIN, room * TAIL_SHARE), room * TAIL_MOST))


def keep(cfg: dict = None) -> float:
    """The tokens of the recent end that somebody asked to have kept, or 0."""
    from handler import config
    return max(number((cfg if cfg is not None else config.current()).get("compact_keep")) or 0, 0)


def kept(limit: int, keep: float) -> int:
    """About how many tokens of it stay when a chat is compacted at `limit`."""
    return round(_tail_room(int(limit * FOLD_TO), keep) / context.CHARS_PER_TOKEN) if limit > 0 else 0


def said_room(target_tokens: int) -> int:
    return max(SAID_MIN, _share(target_tokens, SAID_SHARE, SAID_MOST))


def sections_of(records: list, start: int, end: int) -> list[tuple[int, int]]:
    """The fold's [start, end) cut into stretches of about SECTION_TOKENS.

    A stretch opens on a user turn where the budget can reach one, else on an
    assistant turn, and never on a tool result: a tool result needs the call in
    front of it, and a section is read on its own. Pure, like plan().
    """
    budget = SECTION_TOKENS * context.CHARS_PER_TOKEN
    users = [i for i in range(start + 1, end) if records[i].get("t") == "user"]
    turns = [i for i in range(start + 1, end) if records[i].get("t") == "assistant"]

    def latest(cands: list, lo: int, hi: int) -> int | None:
        """The last candidate in (lo, hi], or None."""
        k = bisect.bisect_right(cands, hi) - 1
        return cands[k] if k >= 0 and cands[k] > lo else None

    out, a, i, taken = [], start, start, 0
    while i < end:
        taken += _chars(records[i]); i += 1
        if taken < budget or i >= end: continue
        # A user turn is the clean cut; an assistant turn is the fallback for a
        # stretch that has none, and a tool result is not a candidate at all.
        cut = latest(users, a, i) or latest(turns, a, i)
        if cut is None: continue        # keep growing until something can open
        out.append((a, cut))
        a = i = cut
        taken = 0
    out.append((a, end))
    return out


def plan(records: list, used: int, limit: int, keep: float = 0) -> dict | None:
    """What to fold, or None. Pure: records and token counts in, a plan out.

    `limit` is the trigger, and FOLD_TO of it is the target. Nothing at the front is
    kept as it was: the opening of a long conversation is usually a job that is long
    done, and what the person said in it is on the record word for word.
    """
    if limit <= 0 or used <= limit: return None
    target = int(limit * FOLD_TO)
    tail = _tail_room(target, keep)

    # Everything after the last compact record. That record is an index, rebuilt every
    # time, and filing it in a section would be a summary of a summary.
    last = max((i for i, r in enumerate(records) if r.get("t") == "compact"), default=-1)
    start = last + 1

    # Whole records from the end until the tail has what it may keep.
    taken, end = 0, len(records)
    while end > start and taken < tail:
        end -= 1; taken += _chars(records[end])
    end = _safe_cut(records, end)

    if end - start < MIN_FOLD_RECORDS: return None
    freed = sum(_chars(r) for r in records[start:end])
    if freed < MIN_SAVING_CHARS: return None
    # The request still in force, when the kept end does not have it. Marked as such on
    # the record, or a model reads the last thing said to it as new. A turn long enough
    # to be compacted twice said nothing since the last one, so it is on that record.
    request = ""
    if not said(records[end:]):
        asked = said(records[start:end])
        request = asked[-1] if asked else (records[last].get("request") or "" if last >= 0 else "")
    return {"start": start, "end": end, "freed": freed, "folded": end - start,
            "request": request, "target": target, "tail": tail,
            "sections": sections_of(records, start, end)}


_TYPED = re.compile(r"<user_message>\n?(.*?)\n?</user_message>", re.S)


def typed(rec: dict) -> str:
    """What the person said in this record, or "". In a child that is also what the agent that started
    it wrote, in the tag its model had it in. A user record is also how the runtime
    puts its own words in front of the model, and those are not theirs."""
    if rec.get("t") != "user": return ""
    text, names = store.said_by(store.spoken(rec.get("text") or "", rec.get("voice")), rec.get("sender")), [i.get("name") or "image" for i in rec.get("images") or []]
    if parts := rec.get("said"):
        text = "\n\n".join(store.said_by(store.spoken(m.get("text") or "", m.get("voice")), m.get("sender")) for m in parts)
        names = [n for m in parts for n in m.get("images") or []]
    elif rec.get("note") or "<user_message>" in text:
        # From before a record kept the two apart.
        text, names = "\n\n".join(_TYPED.findall(text)), []
    text = text.strip()
    if names: text = (text + "\n" if text else "") + "[attached: " + ", ".join(names) + "]"
    return text


def said(records: list) -> list[str]:
    """Everything the person said in these records, oldest first."""
    out = []
    for i, rec in enumerate(records):
        # The words in front of a message that started a turn are the runtime's.
        led = not rec.get("note") and i + 1 < len(records) and records[i + 1].get("t") == "peer"
        text = "" if led else typed(rec)
        if text and (not out or out[-1] != text): out.append(text)
    return out


def said_text(messages: list[str], room: int) -> tuple[str, int]:
    """Their messages within `room`, and how many that is: the first, then as many of the
    newest as fit, saying how many are missing between. Never a summary of one."""
    short = [_middle(t, SAID_ONE) for t in messages]
    if not short: return "", 0
    spent, first = len(short[0]), len(short)
    while first > 1 and spent + len(short[first - 1]) <= room:
        first -= 1; spent += len(short[first])
    out = [f"[1] {short[0]}"]
    if first > 1: out.append(f"({first - 1} more here, not shown for length. The sections have them.)")
    out += [f"[{i + 1}] {short[i]}" for i in range(first, len(short))]
    return "\n\n".join(out), 1 + len(short) - first


def _results(records: list):
    """Every call in these records with the result that answered it."""
    for i, rec in enumerate(records):
        if rec.get("t") != "assistant": continue
        for n, call in enumerate(rec.get("calls") or [], i + 1):
            got = records[n] if n < len(records) and records[n].get("t") == "tool" else {}
            yield call, got.get("result") if isinstance(got.get("result"), dict) else {}


def changed_files(records: list) -> list[str]:
    """Paths the file tool changed, newest first. What a shell command changed is not
    known here, and the note is asked for it."""
    out = {}
    for call, result in _results(records):
        args = call.get("args") or {}
        if call.get("name") == "file" and args.get("action") in ("write", "edit", "move", "delete") \
                and args.get("path") and "error" not in result:
            path = str(args["path"])
            out.pop(path, None); out[path] = args["action"]
    return [p + (f" ({a}d)" if a in ("move", "delete") else "") for p, a in reversed(out.items())]


_SKILL = re.compile(r'<skill name="([^"]*)" dir="([^"]*)">.*?</skill>', re.S)


def read_files(records: list, changed: list, base: str) -> list[str]:
    """Paths the file tool read that are not in `changed`: the most read first, then the newest."""
    def full(path: str) -> str: return str((Path(base) / Path(path).expanduser()).resolve())
    skip = {full(re.sub(r" \((moved|deleted)\)$", "", p)) for p in changed}
    times, last = {}, {}
    for n, (call, result) in enumerate(_results(records)):
        args = call.get("args") or {}
        path = str(args.get("path") or "")
        if call.get("name") != "file" or args.get("action") != "read" or not path or "error" in result: continue
        if full(path) in skip: continue
        times[full(path)] = times.get(full(path), 0) + 1
        last[full(path)] = (n, path)
    order = sorted(times, key=lambda p: (times[p], last[p][0]), reverse=True)
    return [last[p][1] for p in order]


def _loaded_skills(records: list) -> dict:
    """`{name: (dir, block)}` for each skill loaded in these records, the one loaded last at the end."""
    found = {}
    def add(name: str, where: str, block: str):
        found.pop(name, None)          # loaded again, it moves to the end
        found[name] = (where, block)
    for rec in records:
        if rec.get("t") in ("user", "recall"):
            for m in _SKILL.finditer(rec.get("text") or ""): add(m[1], m[2], m[0])
        elif rec.get("t") == "tool" and rec.get("name") == "skill" and isinstance(rec.get("result"), dict):
            got = rec["result"].get("result")
            if not isinstance(got, dict) or not got.get("name"): continue
            name, where = got["name"], got.get("dir") or ""
            add(name, where, f"<skill name=\"{name}\" dir=\"{where}\">\n{got.get('instructions') or ''}\n</skill>")
    return found


def skills_text(records: list, room: int) -> tuple[str, list[dict]]:
    """The skills loaded in these records as text, the one loaded last first. A skill that does not fit
    in `room` is only named, with the file to read. Also returns each skill's `name`, and `whole` for
    whether its text is there."""
    out, skills = [], []
    for name, (where, block) in reversed(_loaded_skills(records).items()):
        whole = len(block) <= room
        if whole: room -= len(block)
        out.append(block if whole else f"{name}: read {where}/SKILL.md before you use it again")
        skills.append({"name": name, "whole": whole})
    return "\n\n".join(out), skills


def plan_text(session_dir) -> str:
    """The to-do list as it stands, or "" when nothing on it is open."""
    from tools.todo import state
    try: items = state.load({"session_dir": str(session_dir)})["items"]
    except Exception as e:
        faults.note("the to-do list", e, "the compacted chat goes on without it")
        return ""
    if not any(i.get("state") in state.OPEN for i in items): return ""
    return "\n".join(f"- [{i.get('state')}] {i.get('id')}. {i.get('text')}" for i in items)


def earlier(session_dir, sections: list) -> list[dict]:
    """The records every section so far was cut from, out of the archives, and the opening
    of the conversation, which an older version kept and so filed in no section."""
    out, open_ = [], {}
    for n, s in enumerate(sections):
        name = str(s.get("archive") or "")
        if name not in open_:
            try: open_[name] = store.read_jsonl(Path(session_dir) / name)
            except (OSError, ValueError) as e:
                faults.note(f"reading {name}", e, "what was said in it is not carried over")
                open_[name] = []
        out += open_[name][int(s.get("start") or 0) if n else 0:int(s.get("end") or 0)]
    return out


def still_read(records: list, base: str) -> set[str]:
    """Files whose whole text is still in front of the model, as the edit gate names them."""
    out = set()
    for call, result in _results(records):
        args = call.get("args") or {}
        if call.get("name") == "file" and args.get("action") in ("read", "write") and args.get("path") \
                and "error" not in result:
            out.add(str((Path(base) / Path(str(args["path"])).expanduser()).resolve()))
    return out


def _middle(text: str, n: int) -> str:
    """`text` with its middle cut out when it is over n characters."""
    if len(text) <= n: return text
    return f"{text[:n * 2 // 3].rstrip()}\n[{len(text) - n:,} characters cut]\n{text[-(n // 3):].lstrip()}"


def _edges(text: str, n: int = THINKING_EDGE) -> str:
    """The start and end of a long string, nothing from the middle."""
    return text if len(text) <= 2 * n else text[:n].rstrip() + " ... " + text[-n:].lstrip()


def _render(records: list, thinking: bool = False) -> str:
    """Records as text for a summarizer. Records, not wire messages: they carry
    results and names the dialect shape drops.

    `thinking` adds each assistant turn's reasoning, cut to its two ends. It is
    input to a summary and never a field of one. The total is capped, oldest
    dropped first, so a stretch of heavy reasoning cannot double the call.
    """
    out, thoughts = [], []
    for r in records:
        t = r.get("t")
        if t == "user":
            words = typed(r)
            if words: out.append("USER: " + words)
            elif r.get("text"): out.append("RUNTIME: " + _middle(r["text"], 600))
        elif t == "peer": out.append(f"ANOTHER AGENT, {r.get('from_name') or 'unnamed'}: " + (r.get("text") or ""))
        elif t == "assistant":
            said = (r.get("content") or "").strip()
            if said: out.append("AGENT: " + said)
            think = (r.get("thinking") or "").strip() if thinking else ""
            if think:
                thoughts.append(len(out))
                out.append("  THOUGHT: " + _edges(think))
            for c in r.get("calls") or []:
                out.append("  CALL %s %s" % (c.get("name"), json.dumps(c.get("args") or {}, default=str)[:800]))
        elif t == "tool":
            res = json.dumps(r.get("result") or {}, default=str)
            out.append("  RESULT %s: %s" % (r.get("name"), res[:1200]))
        elif t == "compact":
            out.append("EARLIER NOTE: " + (r.get("text") or ""))
    spent = 0
    for i in reversed(thoughts):
        spent += len(out[i])
        if spent > THINKING_CHARS: out[i] = ""
    return "\n".join(x for x in out if x)


def _words(text: str, n: int) -> str:
    """`text` cut to n words, with a marker when it was. A cap that holds, not one
    a model is asked to respect: a summary twice its budget is paid every round."""
    ends = [m.end() for m in re.finditer(r"\S+", text)]
    return text if len(ends) <= n else text[:ends[n - 1]].rstrip(" .,;:") + " ..."


def compactor(cfg: dict = None) -> dict:
    """Which provider and model write the sections. Blank means the conversation's own.
    The note is always the conversation's own model's: see note()."""
    from handler import config
    cfg = cfg if cfg is not None else config.current()
    got = cfg.get("compactor")
    got = got if isinstance(got, dict) else {}
    return {"provider": str(got.get("provider") or ""), "model": str(got.get("model") or "")}


def _ask(system: str, schema: dict, prompt: str, ctx=None, who: dict = None, effort: str = "low") -> dict:
    from handler.agent.ephemeral import AgentSpec, run as run_agent
    who = who or compactor()
    spec = AgentSpec(name="compactor", tools=[], effort=effort, max_rounds=2,
                     system=system, schema=schema,
                     provider=who["provider"], model=who["model"])
    # A copy: several of these run at once, and a run writes into the ctx it is given.
    return run_agent(spec, prompt, ctx=dict(ctx or {}))


def summarize(records: list, ctx=None) -> dict:
    """One section, one model call: {topic, use_when, short, long} or {error}."""
    out = _ask(SUMMARY_PROMPT.replace("{budget}", str(LONG_WORDS)), SUMMARY_SCHEMA,
               _middle(_render(records, thinking=True), NOTE_BLIND), ctx=ctx)
    if "error" in out: return {"error": out["error"]}
    got = out.get("output") or {}
    long = _words(str(got.get("long") or "").strip(), LONG_WORDS)
    if not long: return {"error": "the summarizer returned nothing"}
    short = str(got.get("short") or "").strip()
    if not short:
        # Two sentences off the front of the detail, capped: a fallback for a model
        # that filled long and left this empty, not a second summary call.
        short = _words(" ".join(long.split(".")[:2]).strip() + ".", 60)
    topic = " ".join(str(got.get("topic") or "").split()[:8])
    return {"long": long, "short": short, "topic": topic,
            "use_when": str(got.get("use_when") or "").strip()}


def _note_room(who: dict) -> int:
    """Characters of conversation the note's writer can be shown: half its window."""
    from handler import config
    from handler.agent import providers
    name = who["provider"] or config.current().get("active") or "ollama"
    try: window = config.context_window(name, who["model"] or config.model_for(name))
    except Exception as e:
        faults.note(f"the context window of {name}", e, "the note is written from less of the chat")
        window = 0
    return min(NOTE_READS, int(window * context.CHARS_PER_TOKEN / 2)) if window else NOTE_BLIND


def note(previous: str, asked: str, records: list, ctx=None, who: dict = None) -> dict:
    """Where things stand, written from the conversation itself. {state} or {error}.

    `who` is the conversation's own provider and model. The compactor setting is for the
    sections: a small model doing those costs a worse index, and a small model doing this
    is every later round working from its idea of what was going on. It is asked only when
    the conversation's own could not answer.
    """
    who = who or {"provider": "", "model": ""}
    tries, out = [who] + [w for w in [compactor()] if w != who and w["provider"]], {}
    for w in tries:
        told = _render(records, thinking=True)
        room = _note_room(w)
        # The newest of it, when not all of it fits: the previous note covers the oldest.
        if len(told) > room: told = "[earlier messages cut for length]\n" + told[-room:]
        body = ("The previous note:\n\n" + (previous.strip() or "(none, this is the first)")
                + "\n\nEverything the person has said:\n\n" + (asked or "(nothing)")
                + "\n\nThe conversation since the previous note, oldest first:\n\n" + told
                + "\n\nThat is where the conversation stands. Write the note.")
        out = _ask(STATE_PROMPT.replace("{budget}", str(NOTE_WORDS)), STATE_SCHEMA, body,
                   ctx=ctx, who=w, effort="medium")
        text = _words(str((out.get("output") or {}).get("state") or "").strip(), NOTE_MOST)
        if text: return {"state": text}
        stop = (ctx or {}).get("cancelled")
        if callable(stop) and stop(): break
    return {"error": out.get("error") or "the note came back empty"}


class Unwritten(Exception):
    """Nothing was compacted, and nothing was changed: the note could not be written, or
    the person stopped it."""


def write(records: list, plan: dict, previous: str, asked: str, ctx=None, who: dict = None,
          must: bool = False, stop=None):
    """The note and one summary per section, as many at once as WRITERS allows. Yields
    how many are done, and returns (note, summaries in order).

    Raises Unwritten when the note fails, unless `must`: then the conversation cannot go
    on as it is, and a stale note is better than none of it.
    """
    stop = stop or (lambda: False)
    side = {**(ctx or {}), "cancelled": stop}
    cuts = plan["sections"]
    pool = ThreadPoolExecutor(WRITERS, thread_name_prefix="compact")
    try:
        def go(fn, *args, **kw):
            return pool.submit(contextvars.copy_context().run, fn, *args, **kw)
        # First in, so the one that decides whether any of this happens is not waited for.
        first = go(note, previous, asked, records[plan["start"]:], ctx=side, who=who)
        rest = {go(summarize, records[a:b], ctx=side): n for n, (a, b) in enumerate(cuts)}
        state, got, done = {}, [{"error": "not written"}] * len(cuts), 0
        for job in as_completed([first, *rest]):
            try: out = job.result()
            except Exception as e: out = {"error": f"{type(e).__name__}: {e}"}
            if stop(): raise Unwritten("it was stopped")
            if job is first:
                state = out
                if "error" in out and not must: raise Unwritten(out["error"])
            else: got[rest[job]] = out
            done += 1
            yield done
    finally:
        # Not waited for: a stopped one ends by itself, and one whose note failed is
        # finishing a summary nobody will read.
        pool.shutdown(wait=False, cancel_futures=True)
    return state, got


def entry(n: int, got: dict, archive: str, a: int, b: int, records: list) -> dict:
    """One stored section. A failed summary still gets an entry: the range is what
    a fold may never lose, and full mode reads the records without a summary."""
    out = {"id": n, "topic": "", "short": FAILED, "use_when": "", "long": "",
           "archive": archive, "start": a, "end": b,
           "size": sum(_chars(r) for r in records), "ts": store.now_iso()}
    if "error" in got: return out
    out.update(topic=got.get("topic") or "", short=got.get("short") or FAILED,
               use_when=got.get("use_when") or "", long=got.get("long") or "")
    return out


def record_text(state: str, sections: list, asked: str = "", plan: str = "",
                files: list = (), skills: str = "", read: list = (), agents: str = "", apps: str = "",
                jobs: str = "") -> str:
    """The compact record's text. Rebuilt every time, never carried forward."""
    parts = ["# Where things stand\n\n" + (state.strip() or "(No note could be written. Use the messages below, "
                                             "and read a section before you rely on what happened in it.)")]
    if jobs: parts.append("# Background jobs\n\n" + jobs)
    if agents: parts.append("# Subagents\n\n" + agents)
    if apps: parts.append("# Computer use\n\n" + apps)
    if plan: parts.append("# The to-do list\n\n" + plan)
    if files:
        more = f"\n- and {len(files) - FILES_MOST} more" if len(files) > FILES_MOST else ""
        parts.append("# Files changed so far, newest first\n\n" + "\n".join(f"- {f}" for f in files[:FILES_MOST]) + more)
    if read:
        parts.append("# Files read and not changed, most used first\n\n"
                     "These are only the paths. Read a file again when you need it.\n\n"
                     + "\n".join(f"- {f}" for f in read[:READ_MOST]))
    if skills: parts.append("# Skills loaded earlier\n\nFollow one of these if it still applies to what "
                             "you are doing.\n\n" + skills)
    lines = ["# Sections, oldest first", "",
             "Each describes how things were when it was written. `history(id)` opens one."]
    for n, s in enumerate(sections):
        topic = (s.get("topic") or "untitled").strip().rstrip(".")
        # What came of it, for the ones still likely to matter. The rest say when to look.
        recent = n >= len(sections) - SHORT_INDEXED
        about = ((s.get("short") if recent else "") or s.get("use_when") or "").strip().rstrip(".")
        lines.append(f"{s['id']}. {topic}." + (f" {about}." if about else "") + f" {s.get('size', 0) // 1000}k chars")
    parts.append("\n".join(lines))
    if asked:
        parts.append("# What the person said, word for word, oldest first\n\n" + asked)
    return "\n\n".join(parts)


def fold(records: list, end: int, steps: dict) -> list:
    """records[:end] replaced by one compact record, in place.

    Everything in front of `end` goes, an older compact record and whatever an older
    version kept of the opening with it. The index is rebuilt from sections.json and what
    the person said is on the new record, so either would be the same thing twice.
    """
    rec = {"t": "compact", "ts": store.now_iso(), "text": steps["text"],
           "folded": end - steps["start"], "freed": steps["freed"]}
    # What a screen says about it, now and when the conversation is opened again.
    if steps.get("shown"): rec["shown"] = steps["shown"]
    if steps.get("request"): rec["request"] = steps["request"]
    records[:] = [rec] + records[end:]
    return records


def load_sections(session_dir) -> dict:
    """The state note and every section written so far. Missing or unreadable is
    the normal case: most conversations never fold."""
    try:
        data = json.loads((Path(session_dir) / STATE_FILE).read_text())
    except (OSError, ValueError):
        return {"state": "", "sections": []}
    if not isinstance(data, dict) or not isinstance(data.get("sections"), list):
        return {"state": "", "sections": []}
    return {"state": str(data.get("state") or ""), "sections": data["sections"]}


def save_sections(session_dir, data: dict):
    """Written before the session rewrite, so a crash leaves sections with no fold
    rather than a fold with no sections."""
    store.write_json(Path(session_dir) / STATE_FILE, data)


def tokens(records: list) -> int:
    """What this costs in the window. Records or wire messages, either will do:
    both are json, and the difference between the two shapes is a few hundred
    characters of key names against a window measured in hundreds of thousands.

    Images are charged flat through context.strip_images, the way /context charges
    them: read as base64 text one screenshot would cost a hundred thousand tokens of
    prose that is not there.
    """
    clean, images = context.strip_images(records)
    chars = sum(len(json.dumps(r, default=str)) for r in clean)
    return context.tokens_for_chars(chars) + images * context.IMAGE_TOKENS


def check():
    """The arithmetic that breaks, none of it needing a provider."""
    # The curve: exact at the ends, monotone in between, clamped outside.
    assert ratio(256_000) == 0.70
    assert ratio(1_000_000) == 0.40
    assert ratio(0) == 0.0
    assert ratio(100_000) == 0.70 and ratio(2_000_000) == 0.40
    assert 0.40 < ratio(628_000) < 0.70

    # A written-down count is honoured even when the provider will not say how big
    # its window is, and 0 still means never. Neither branch may reach the
    # provider, which is why a name no registry entry has is the test case.
    unknown = {"provider": "no-such-provider", "model": "unknown-1"}
    assert trigger(unknown, {"compact": 400_000}) == 400_000
    assert trigger(unknown, {"compact": 0}) == 0
    assert trigger(unknown, {"compact": 0.4}) == 0        # a share of nothing
    assert trigger(unknown, {}) == 0
    prev = 1.0
    for w in (50_000, 256_000, 400_000, 700_000, 1_000_000, 3_000_000):
        r = ratio(w) or 1.0
        assert r <= prev + 1e-9, (w, r, prev)
        prev = r

    # A cut never leaves the kept side starting on a tool result.
    recs = [{"t": "assistant", "content": "", "calls": [{"name": "shell", "args": {}}]},
            {"t": "tool", "name": "shell", "result": {}},
            {"t": "user", "text": "next"}]
    assert _safe_cut(recs, 1) == 0, _safe_cut(recs, 1)
    # Cutting at 2 folds the assistant and its tool result together and keeps the
    # user turn: a legal pair on both sides, so it stands.
    assert _safe_cut(recs, 2) == 2
    assert _safe_cut(recs, 0) == 0
    assert _safe_cut(recs, 3) == 3           # end of list is always safe

    # Under the trigger: nothing planned.
    assert plan(recs, 10, 100) is None
    # Over it, but nothing worth folding: still nothing.
    assert plan([{"t": "user", "text": "hi"}], 500, 100) is None

    # A real fold, sized like a real conversation rather than like a toy: records
    # of a few hundred characters and a trigger in the thousands.
    big = ([{"t": "user", "text": "the request " * 60}] +
           [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(200)] +
           [{"t": "user", "text": "now do the next thing"}])
    limit = tokens(big) * 2 // 3
    before = tokens(big)
    assert before > limit
    p = plan(big, used=before, limit=limit)
    assert p, "expected a plan at this size"
    after = before - context.tokens_for_chars(p["freed"]) + context.tokens_for_chars(400)
    assert p["start"] == 0 and p["end"] < len(big), p
    # Kept side opens on something legal.
    assert big[p["end"]].get("t") in ("user", "assistant"), p
    # It folds below the trigger rather than down to it, or the next round folds again.
    assert after < limit * FOLD_TO, (after, limit, p)
    assert p["request"] == "", "the last request is in the kept end, so it is not said twice"

    # A long turn: a request, then more work than the tail holds. It is still what the
    # work is for, so it is carried on the record.
    turn = ([{"t": "user", "text": "opening ask" * 40}] +
            [{"t": "assistant", "content": "filler " * 300, "calls": []} for _ in range(60)] +
            [{"t": "user", "text": "SECOND REQUEST: rename the field"}] +
            [{"t": "assistant", "content": "working " * 300, "calls": []} for _ in range(60)] +
            [{"t": "assistant", "content": "latest work", "calls": []}])
    q = plan(turn, used=tokens(turn), limit=tokens(turn) * 2 // 3)
    assert q, "expected a plan"
    assert q["request"].startswith("SECOND REQUEST"), q["request"][:40]

    # One that is longer than the tail by itself stays where it is, as the last thing said.
    last_word = ([{"t": "user", "text": "opening " * 60}] +
                 [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(120)] +
                 [{"t": "user", "text": "and now the last word " * 9000}])
    pw = plan(last_word, used=tokens(last_word), limit=tokens(last_word) * 2 // 3)
    assert pw and pw["end"] == len(last_word) - 1 and not pw["request"], pw

    # Compacted twice within one turn: nothing was said since, so the request is the one
    # the last compaction carried.
    long_turn = ([{"t": "compact", "text": "a note", "request": "THE JOB"}] +
                 [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(120)])
    pl = plan(long_turn, used=tokens(long_turn), limit=tokens(long_turn) * 2 // 3)
    assert pl and pl["request"] == "THE JOB", pl

    # What a person said, apart from what the runtime put in front of the model.
    mixed = [{"t": "user", "text": "build it"}, {"t": "recall", "text": "3 memories"},
             {"t": "user", "note": True, "text": "todo: 1/2 done"},
             {"t": "user", "note": True, "text": "the user sent this\n\n<user_message>\nin blue\n</user_message>"},
             {"t": "user", "note": True, "text": "x", "said": [{"text": "no, red", "images": ["a.png"]}]},
             {"t": "user", "text": "Another agent wrote"}, {"t": "peer", "text": "hello"}]
    assert said(mixed) == ["build it", "in blue", "no, red\n[attached: a.png]"], said(mixed)
    # The first and the newest survive a small room, and the gap is owned up to.
    few, shown = said_text([f"message {n} " + "x" * 100 for n in range(50)], 1000)
    assert few.startswith("[1] message 0 ") and "[50] message 49 " in few and "not shown" in few, few
    assert shown == few.count(" message "), (shown, few)
    assert _words("## A\n- one\n- two three", 4) == "## A\n- one ...", _words("## A\n- one\n- two three", 4)

    # Files and skills are read off the records: a failed edit changed nothing.
    did = lambda name, args, result: [{"t": "assistant", "calls": [{"name": name, "args": args}]},
                                      {"t": "tool", "name": name, "result": result}]
    work = (did("file", {"action": "edit", "path": "/a"}, {"result": {}}) + did("file", {"action": "write", "path": "/b"}, {"result": {}})
            + did("file", {"action": "edit", "path": "/c"}, {"error": "old string not found"})
            + did("file", {"action": "read", "path": "/d"}, {"result": {}}))
    assert changed_files(work) == ["/b", "/a"], changed_files(work)
    assert still_read(work, "/") == {str(Path(p).resolve()) for p in ("/b", "/d")}, still_read(work, "/")
    skill = [{"t": "recall", "text": 'skill loaded: x\n\n<skill name="x" dir="/s/x">\nbe brief\n</skill>'}]
    assert "be brief" in skills_text(skill, 500)[0] and skills_text(skill, 5)[0].startswith("x: read /s/x/SKILL.md")
    # The one loaded last has the room, whoever loaded it, and loading one again counts.
    old = did("skill", {"name": "old"}, {"result": {"name": "old", "dir": "/s/old", "instructions": "y" * 60}})
    for order, whole in ((old + skill, "x"), (skill + old, "old"), (old + skill + old, "old")):
        got = skills_text(order, 110)[1]
        assert [g["name"] for g in got if g["whole"]] == [whole] and got[0]["name"] == whole, got
    # What was read is told apart from what was changed, however either was written.
    looked = sum((did("file", {"action": "read", "path": p}, {"result": {}}) for p in ("/w/one", "two", "/w/two", "a", "/w/gone", "/w/new")), [])
    looked += did("file", {"action": "read", "path": "/w/never"}, {"error": "no such file"})
    assert read_files(looked, ["/w/a", "gone (deleted)"], "/w") == ["/w/two", "/w/new", "/w/one"], read_files(looked, ["/w/a", "gone (deleted)"], "/w")

    # Three sections, cut on user turns, covering the fold exactly once. One block
    # is a request and the work after it, sized at one section.
    def block(n: int) -> list:
        out = [{"t": "user", "text": f"request {n}: rename the searchbar field " * 8}]
        while sum(_chars(r) for r in out) < SECTION_TOKENS * context.CHARS_PER_TOKEN:
            out.append({"t": "assistant", "content": "work " * 600, "calls": []})
        return out

    work = [{"t": "user", "text": "the opening ask " * 40}] + block(1) + block(2) + block(3) + \
        [{"t": "assistant", "content": "latest work", "calls": []}]
    used = tokens(work)
    r = plan(work, used=used, limit=used - 1)
    assert r, "expected a plan over three sections"
    cuts = r["sections"]
    assert len(cuts) == 3, (len(cuts), [b - a for a, b in cuts])
    assert cuts[0][0] == r["start"] and cuts[-1][1] == r["end"], (cuts, r["start"], r["end"])
    for a, b in cuts:
        assert a < b and work[a].get("t") != "tool", (a, work[a].get("t"))
    for (_, b), (a, _) in zip(cuts, cuts[1:]):
        assert b == a, (b, a)                       # covered once, no gap, no overlap
    # Every cut after the fold's own opening is a user turn.
    for a, _ in cuts[1:]:
        assert work[a].get("t") == "user", (a, work[a].get("t"))

    # A stretch with no user turn cuts on an assistant turn, never on a tool.
    flat = ([{"t": "assistant", "content": "work " * 400, "calls": [{"name": "shell", "args": {}}]}
             for _ in range(120)])
    flat = [rec for pair in zip(flat, [{"t": "tool", "name": "shell", "result": {"result": "x" * 900}}] * 120)
            for rec in pair]
    flat = [{"t": "user", "text": "start"}] + flat + [{"t": "assistant", "content": "done", "calls": []}]
    cuts = sections_of(flat, 0, len(flat))
    assert len(cuts) > 1, cuts
    for a, _ in cuts[1:]:
        assert flat[a].get("t") == "assistant", (a, flat[a].get("t"))

    # An older compact record is never covered by a new section: it is an index,
    # and a section built over it would be a summary of a summary.
    again = ([{"t": "user", "text": "opening " * 40},
              {"t": "compact", "text": "the note and the index"}] +
             [{"t": "assistant", "content": "later work " * 300, "calls": []} for _ in range(120)] +
             [{"t": "user", "text": "carry on"}])
    p2 = plan(again, used=tokens(again), limit=tokens(again) * 2 // 3)
    assert p2, "expected a second plan"
    assert p2["start"] == 2, p2["start"]
    assert all(a > 1 for a, _ in p2["sections"]), p2["sections"]

    # A failed summary still leaves an entry with its range, and the index names
    # it once. A fold may never lose a range.
    lost = entry(7, {"error": "the provider went away"}, "archive/02.jsonl", 10, 20,
                 [{"t": "user", "text": "x" * 100}])
    assert lost["short"] == FAILED and lost["archive"] == "archive/02.jsonl"
    assert (lost["start"], lost["end"]) == (10, 20) and lost["size"] > 100, lost

    # The index lists every section exactly once, and the note is at the top.
    kept = [entry(n, {"long": "L%d" % n, "short": "S%d" % n, "topic": "topic %d" % n,
                      "use_when": "read before touching file %d" % n},
                  "archive/03.jsonl", n * 10, n * 10 + 10, [{"t": "user", "text": "y"}])
            for n in (1, 2, 3)]
    text = record_text("the task, where it stands, the next step", kept + [lost])
    assert text.startswith("# Where things stand\n\nthe task"), text[:40]
    for n in (1, 2, 3, 7):
        assert sum(1 for line in text.splitlines() if line.startswith(f"{n}. ")) == 1, (n, text)
    assert "S2" in text, "the index says what came of a section"

    # Compacting is in place, and leaves one record in front of what was kept.
    n = len(big)
    fold(big, p["end"], dict(p, text="a note and an index"))
    assert len(big) == n - p["end"] + 1 and big[0].get("t") == "compact", (len(big), n, p["end"])
    fold(turn, q["end"], dict(q, text="s"))
    assert turn[0].get("request", "").startswith("SECOND REQUEST")

    # A conversation an older version compacted has its opening in front of that record.
    # Neither is left standing in front of the new one.
    old = ([{"t": "user", "text": "first ask"}, {"t": "compact", "text": "an older note and index"}] +
           [{"t": "assistant", "content": "work " * 300, "calls": []} for _ in range(90)])
    p3 = plan(old, used=tokens(old), limit=tokens(old) * 2 // 3)
    assert p3 and p3["start"] == 2, p3
    fold(old, p3["end"], dict(p3, text="the new note and index"))
    assert [r["t"] for r in old[:2]] == ["compact", "assistant"] and "new note" in old[0]["text"], old[:2]
    print("compact: ok")


if __name__ == "__main__":
    check()
