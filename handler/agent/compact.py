"""Folding a long conversation down before the window runs out.

The prompt is re-sent every round, so a conversation that grows past the window
does not degrade, it stops: the provider answers 413 and the loop treats that as
final. This keeps the head, keeps the tail, and replaces the middle with the past
cut into sections, plus one note saying where things stand.

## Sections and a note

The foldable middle is cut into stretches of about SECTION_TOKENS and each stretch
is summarized once, from its original records, into a topic and a summary that
makes it findable later. A section is frozen: a later fold writes sections for
the tail it is folding and leaves the old ones alone. No summary is rewritten, and
none is a summary of a summary.

The state note is the other half. It is rewritten on every fold, from the previous
note, the sections this fold wrote, the last few raw records and the first thing
asked. Sections describe the past; the note describes now. The record says so in
its own words, because a section read as current state is worse than no section.

## Where the trigger sits

A ratio, not a number, because the same conversation belongs in a 256k window and a
1M one. But a single ratio cannot serve both. At 70% of 1M there is 300k of slack,
which means every round re-sends half a million cached tokens before anything is
folded. So the ratio steps down as the window grows:

    256k or under  -> 70%      (179k of room left, one more round of tool output)
    1M or over     -> 40%      (600k of room left, same headroom, bigger window)
    linear between, clamped outside

Chosen, not tuned. `compact` in config.json overrides it, and `compact: 0` turns it
off. /compress sets that key.

## What folding down to

Folding to exactly the trigger is a bug with a delay on it: the next round is over
the line again and folds again. So a fold targets FOLD_TO of the trigger, which
leaves real room to work in.

## What survives

- The head, verbatim. The opening of a conversation is where the request that
  framed everything lives.
- The tail, verbatim. Recent work in progress, and the tool results the next
  decision is read off.
- The current request, verbatim, even when it is folded. A long single turn puts
  the user's message at the beginning and then hundreds of rounds of tool work
  after it; refusing to fold past it would make compaction useless exactly when it
  is needed, and folding it away without replacement would lose the thing the
  whole turn is for. So the last user turn inside the folded range is carried on
  the summary record as `request` and replayed word for word after it.

## What a fold may never do

Cut a tool result away from the assistant call that produced it. A tool message
with no call in front of it is a 400 on every provider. So the boundary is moved
backwards, past whole assistant/tool groups, until the kept side starts on
something that can legally open a round. The same rule holds for every section cut,
and a compact record never lands inside one: it is an index, rebuilt on every fold,
so a section covering it would file a summary of a summary.

The plan is pure -- records in, two numbers in, cut points out -- because the
arithmetic is the part that breaks, and it is testable without a provider.
"""
import bisect
import json
import sys
from pathlib import Path

# Run as a file, the package root is two levels up and not on the path; this
# module's own check is the reason anyone would run it that way.
if __name__ == "__main__": sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

from handler import context
from handler.session import store

HEAD_CHARS = 6000          # the opening, kept verbatim, until the target is small
HEAD_SHARE = 0.10          # of the target, when that is the smaller of the two
HEAD_MIN = 1500
TAIL_SHARE = 0.30          # of the target, kept verbatim
TAIL_MIN = 3000
FOLD_TO = 0.60             # of the trigger: fold down to here, not to the line
MIN_FOLD_RECORDS = 3       # a fold of two records is not worth a model call
MIN_SAVING_CHARS = 4000    # nor one that frees almost nothing

# One section is about this much of the window. Small enough that a reader can
# open one without paying for the rest, large enough that a long conversation does
# not become fifty sections.
SECTION_TOKENS = 30_000
LONG_WORDS = 300           # a section's detail, hard-capped
NOTE_WORDS = 300           # the state note, hard-capped
NOTE_TAIL = 20             # raw records the note is written from
THINKING_CHARS = 6000      # reasoning shown to the summarizer, per section
THINKING_EDGE = 250        # characters kept off each end of it

STATE_FILE = "sections.json"
FAILED = "summary failed, open full if you need it"

SUMMARY_PROMPT = """You summarize one stretch of a working conversation so an agent can find it again later.

Everything before and after this stretch is kept or summarized elsewhere and you
will not see it, so write only about what is here.

Write four fields:

- long: what the user asked, in their words where the wording matters. What was
  decided and why, including options rejected and the reason. What was built or
  changed, by path. Exact file paths, function names, commands, identifiers,
  versions and numbers, verbatim. What is still open, broken or unverified. Dead
  ends, and anything that would be actively wrong to repeat.
- short: one or two sentences, compressed from long. Concrete: name the task and
  the outcome. Never write this on its own; it is a summary of long.
- use_when: one line saying when to read this before acting. Name the files,
  features and nouns a later task would mention, so the section can be found.
- topic: two to five words naming the task, not the activity. "searchbar
  multi-select", not "working on the TUI".

Rules:
- No preamble. No "this conversation covered". Start with the content.
- Facts, not narration. "port 8080 is taken by an old dev server" beats "we
  discussed the port situation".
- Never invent a detail to fill a gap. If the stretch does not say, leave it out.
- Keep long under {budget} words. Shorter is better when nothing is lost.
- Write in the language the conversation is in."""

SUMMARY_SCHEMA = {"properties": {
    # long first, so short is a compression of it rather than a guess made first.
    "long": {"type": "string",
             "description": "The detail: requests, decisions and why, paths, open items, dead ends."},
    "short": {"type": "string", "description": "One or two sentences compressed from long."},
    "use_when": {"type": "string", "description": "When to read this before acting, naming files and features."},
    "topic": {"type": "string", "description": "Two to five words naming the task."}},
    "required": ["long", "short", "use_when", "topic"]}

STATE_PROMPT = """You keep a running note on where a working conversation stands, so an agent carrying on in a smaller window knows what is true now.

Write one note, under {budget} words. It describes the present, not the history.

- The task, in the user's own terms, when the first thing asked still describes it.
- Where it stands, and the next concrete step.
- What is open, broken or unverified.
- Files and paths touched, exactly as written.
- Anything that would be actively wrong to repeat: a failed approach, a dead end.

Rules:
- No preamble. No "the state is". Start with the task.
- Facts, not narration.
- If it runs long, drop finished items first.
- Never invent a detail to fill a gap. If what you were given does not say, leave
  it out.
- Write in the language the conversation is in."""

STATE_SCHEMA = {"properties": {
    "state": {"type": "string",
              "description": "What is true now: the task, where it stands, the next step, what is open."}},
    "required": ["state"]}


def ratio(window: int) -> float:
    """Where in the window this size starts folding. 0 when it never should."""
    if window <= 0: return 0.0
    if window <= 256_000: return 0.70
    if window >= 1_000_000: return 0.40
    return 0.70 - 0.30 * ((window - 256_000) / (1_000_000 - 256_000))


def trigger(settings: dict, cfg: dict = None) -> int:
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
    """
    from handler import config
    cfg = cfg if cfg is not None else config.load()
    name = settings.get("provider", "")
    model = settings.get("model") or config.model_for(name, cfg)
    override = config.local_param(name, model, "compact", cfg)
    if override is None:
        override = cfg.get("compact")
    fixed = isinstance(override, (int, float)) and not isinstance(override, bool)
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

    records[:cut] is folded and records[cut:] is kept, so what has to be true is
    about records[cut], not records[cut - 1]: if it is a tool result, the assistant
    call that produced it is on the folded side and the kept side opens with a tool
    message, which every provider rejects.
    """
    while 0 < cut < len(records) and records[cut].get("t") == "tool":
        cut -= 1
    return cut


def _safe_start(records: list, start: int, end: int) -> int:
    """Move the fold's opening forward until the *folded* side is a legal round too.

    The other half of the same problem, and the one that is easy to miss. If the
    fold begins on a tool record, the assistant call that produced it is folded away
    while its result is kept -- an orphaned result, which is illegal in the other
    direction. So the fold may not start on a tool result; it moves forward to the
    end of that group, and then back to a legal point.
    """
    while start < end and records[start].get("t") == "tool":
        start += 1
    # Now it may sit on an assistant whose calls are all folded with it, which is
    # fine, or on a user turn, which is the cleanest place. Never past end.
    return min(start, end)


def _ends(target_tokens: int) -> tuple[int, int]:
    """How many characters the head and the tail may keep, for a fold targeting this size.

    Both scale with the target, because keeping a fixed 6k head and 4k tail is a
    fold that cannot land under a 20k trigger: the two ends alone are most of the
    window and the next round folds again immediately. The mins still apply to a
    big target, where they are what stops a fold throwing away the opening of the
    conversation to save a few hundred characters.
    """
    room = max(target_tokens, 1) * context.CHARS_PER_TOKEN
    head = max(HEAD_MIN, min(HEAD_CHARS, int(room * HEAD_SHARE)))
    tail = max(TAIL_MIN, int(room * TAIL_SHARE))
    # The guarantee, which outranks the floors: after the fold the head, the tail
    # and a summary have to fit in the target with room to spare, or this fold is
    # only a prelude to the next one.
    budget = int(room * 0.80)
    if head + tail > budget:
        scale = budget / (head + tail)
        head, tail = int(head * scale), int(tail * scale)
    return head, tail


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


def plan(records: list, used: int, limit: int) -> dict | None:
    """What to fold, or None. Pure: records and two token counts in, a plan out.

    `limit` is the trigger. The fold targets FOLD_TO of it, so the next round is
    not over the line again the moment this one lands.
    """
    if limit <= 0 or used <= limit: return None
    target = int(limit * FOLD_TO)
    head, tail = _ends(target)

    # Head: whole records until the head budget is covered.
    taken, start = 0, 0
    while start < len(records) and taken < head:
        taken += _chars(records[start]); start += 1

    # Tail: whole records from the end until the tail budget is covered.
    taken, end = 0, len(records)
    while end > start and taken < tail:
        end -= 1; taken += _chars(records[end])
    end = _safe_cut(records, end)
    # The kept side may not open on a user turn either: the compact replays as a
    # user message, and a user turn right behind it is the second in a row. A
    # trailing user turn is folded instead, and the last one is carried as
    # `request`, so nothing the person said is lost.
    while end < len(records) and records[end].get("t") == "user":
        end += 1
    # Both edges, or the fold creates the exact shape it is supposed to avoid: an
    # assistant call on one side of the cut and its result on the other.
    start = _safe_start(records, start, end)
    # An older compact record is an index, not history: it is rebuilt from
    # sections.json by this fold. Filing it in a section would be a summary of a
    # summary, so the head keeps it and the fold opens after it.
    last = max((i for i, r in enumerate(records) if r.get("t") == "compact"), default=-1)
    if start <= last: start = _safe_start(records, last + 1, end)

    if end - start < MIN_FOLD_RECORDS: return None
    freed = sum(_chars(r) for r in records[start:end])
    if freed < MIN_SAVING_CHARS: return None
    # The request still in force, if the fold swallowed it. Carried verbatim on
    # the summary so a turn's own opening survives being folded.
    request = ""
    for r in reversed(records[start:end]):
        if r.get("t") == "user" and (r.get("text") or "").strip():
            request = r["text"]; break
    return {"start": start, "end": end, "freed": freed, "folded": end - start,
            "request": request, "target": target, "head": head, "tail": tail,
            "sections": sections_of(records, start, end)}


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
        if t == "user": out.append("USER: " + (r.get("text") or ""))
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
    parts = text.split()
    return text if len(parts) <= n else " ".join(parts[:n]).rstrip(" .,;:") + " ..."


def compactor(cfg: dict = None) -> dict:
    """Which provider and model write the sections and the note. Blank means the
    conversation's own, which is what a fold did before there was a setting."""
    from handler import config
    cfg = cfg if cfg is not None else config.load()
    got = cfg.get("compactor")
    got = got if isinstance(got, dict) else {}
    return {"provider": str(got.get("provider") or ""), "model": str(got.get("model") or "")}


def _ask(system: str, schema: dict, prompt: str, ctx=None) -> dict:
    from handler.agent.subagent import AgentSpec, run as run_agent
    who = compactor()
    spec = AgentSpec(name="compactor", tools=[], effort="low", max_rounds=2,
                     system=system, schema=schema,
                     provider=who["provider"], model=who["model"])
    # Capped: the summarizer's own window is smaller than the conversation's, and a
    # fold that cannot be read is worse than no fold.
    return run_agent(spec, prompt[:300_000], ctx=ctx)


def summarize(records: list, ctx=None) -> dict:
    """One section, one model call: {topic, use_when, short, long} or {error}."""
    out = _ask(SUMMARY_PROMPT.replace("{budget}", str(LONG_WORDS)), SUMMARY_SCHEMA,
               _render(records, thinking=True), ctx=ctx)
    if "error" in out: return {"error": out["error"]}
    got = out.get("output") or {}
    long = _words(str(got.get("long") or "").strip(), LONG_WORDS)
    if not long: return {"error": "the summarizer returned nothing"}
    short = str(got.get("short") or "").strip()
    if not short:
        # Two sentences off the front of the detail, capped: a fallback for a model
        # that filled long and left this empty, not a second summary call.
        short = _words(" ".join(long.split(".")[:2]).strip() + ".", 60)
    topic = " ".join(str(got.get("topic") or "").split()[:5])
    return {"long": long, "short": short, "topic": topic,
            "use_when": str(got.get("use_when") or "").strip()}


def note(previous: str, fresh: list, records: list, ctx=None) -> dict:
    """The state note, rewritten from the old one, this fold's sections, the tail
    still in context and the first thing asked. {state} or {error}."""
    first = next((r.get("text") or "" for r in records if r.get("t") == "user"), "")
    tail = records[-NOTE_TAIL:]
    body = ("The note so far:\n\n" + (previous.strip() or "(none yet)") + "\n\n"
            + "Sections this compaction just wrote, oldest first:\n\n"
            + ("\n\n".join(f"[{e['id']}] {e['long']}" for e in fresh if e.get("long"))
               or "(none: no section could be summarized)")
            + "\n\nThe first thing that was asked:\n\n" + first[:4000]
            + f"\n\nThe last {len(tail)} records, still in context:\n\n" + _render(tail))
    out = _ask(STATE_PROMPT.replace("{budget}", str(NOTE_WORDS)), STATE_SCHEMA, body, ctx=ctx)
    if "error" in out: return {"error": out["error"]}
    text = _words(str((out.get("output") or {}).get("state") or "").strip(), NOTE_WORDS)
    return {"state": text} if text else {"error": "the note came back empty"}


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


def record_text(state: str, sections: list) -> str:
    """The compact record's text: what is true now, then one line per section.
    Rebuilt from sections.json on every fold, never carried forward."""
    lines = ["State now:", state.strip() or "(no note yet)", "",
             "Sections, oldest first. Each one is the past as it was at the compaction that "
             "wrote it, not current state: the note above is current. "
             "history(id) opens one. Each line is id, topic, when to read it, size."]
    for s in sections:
        topic = (s.get("topic") or "untitled").strip().rstrip(".")
        bits = [f"{s['id']}.", topic + "."]
        when = (s.get("use_when") or "").strip().rstrip(".")
        if when: bits.append(when + ".")
        bits.append(f"{s.get('size', 0) // 1000}k chars")
        lines.append(" ".join(bits))
    return "\n".join(lines)


def fold(records: list, start: int, end: int, steps: dict) -> list:
    """records with [start, end) replaced by one compact record, in place.

    Every older compact record goes with it: the index is rebuilt from
    sections.json, so a second copy is a stale one taking up the head.
    """
    rec = {"t": "compact", "ts": store.now_iso(), "text": steps["text"],
           "folded": end - start, "freed": steps["freed"]}
    if steps.get("request"): rec["request"] = steps["request"]
    # No join across the seam: plan never leaves a user turn at `end` (see there),
    # so dropping an older compact cannot put two user records together, and
    # rewriting a record to fit the seam would move its words and lose its images.
    before = [r for r in records[:start] if r.get("t") != "compact"]
    records[:] = before + [rec] + list(records[end:])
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
    assert p["start"] > 0 and p["end"] <= len(big), p
    # Kept side opens on something legal: not a tool result, and not a user turn
    # either, since the compact replays as a user message right in front of it.
    assert p["end"] == len(big) or big[p["end"]].get("t") not in ("tool", "user"), p
    # It folds below the trigger rather than down to it, or the next round folds again.
    assert after < limit * FOLD_TO, (after, limit, p)

    # A later request that the fold swallows is carried on the record, not lost.
    # Pattern of a long turn: an opening, then a second request, then the work it
    # set off, then the tail. The head keeps the opening; the second request is in
    # the middle and has to come back with the summary.
    turn = ([{"t": "user", "text": "opening ask" * 40}] +
            [{"t": "assistant", "content": "filler " * 300, "calls": []} for _ in range(60)] +
            [{"t": "user", "text": "SECOND REQUEST: rename the field"}] +
            [{"t": "assistant", "content": "working " * 300, "calls": []} for _ in range(60)] +
            [{"t": "assistant", "content": "latest work", "calls": []}])
    q = plan(turn, used=tokens(turn), limit=tokens(turn) * 2 // 3)
    assert q, "expected a plan"
    assert q["request"].startswith("SECOND REQUEST"), q["request"][:40]

    # A conversation that ends on the user's own turn folds that turn rather than
    # keeping it: a user record at the seam would be the second user message in a
    # row once the compact merged. The turn comes back as `request`, word for word.
    last_word = ([{"t": "user", "text": "opening " * 60}] +
                 [{"t": "assistant", "content": "work " * 400, "calls": []} for _ in range(120)] +
                 [{"t": "user", "text": "and now the last word " * 2500}])
    pw = plan(last_word, used=tokens(last_word), limit=tokens(last_word) * 2 // 3)
    assert pw, "expected a plan"
    assert pw["end"] == len(last_word), (pw["end"], len(last_word))
    assert pw["request"].startswith("and now the last word"), pw["request"][:40]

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
    assert p2["start"] > 1, p2["start"]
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
    assert text.startswith("State now:\nthe task"), text[:40]
    for n in (1, 2, 3, 7):
        assert sum(1 for line in text.splitlines() if line.startswith(f"{n}. ")) == 1, (n, text)
    assert "read before touching file 2" in text

    # Folding is in place and shrinks the list by exactly what it replaced.
    n = len(big)
    steps = dict(p, text="a note and an index")
    fold(big, p["start"], p["end"], steps)
    assert len(big) == n - p["folded"] + 1, (len(big), n, p["folded"])
    assert big[p["start"]].get("t") == "compact"

    # The carried request survives the fold itself, not just the plan.
    n2 = len(turn)
    fold(turn, q["start"], q["end"], dict(q, text="s"))
    assert len(turn) == n2 - q["folded"] + 1
    assert turn[q["start"]].get("request", "").startswith("SECOND REQUEST")

    # One compact record, ever: the older one is dropped, and the two user turns
    # it was sitting between do not end up touching.
    twice = ([{"t": "user", "text": "first ask"}] +
             [{"t": "assistant", "content": "work " * 300, "calls": []} for _ in range(40)] +
             [{"t": "user", "text": "second ask"}] +
             [{"t": "assistant", "content": "more work " * 300, "calls": []} for _ in range(40)] +
             [{"t": "user", "text": "third ask"}])
    p3 = plan(twice, used=tokens(twice), limit=tokens(twice) * 2 // 3)
    assert p3, "expected a plan"
    twice.insert(p3["start"], {"t": "compact", "text": "an older note and index"})
    p3 = plan(twice, used=tokens(twice), limit=tokens(twice) * 2 // 3)
    assert p3 and p3["start"] > 1, p3
    fold(twice, p3["start"], p3["end"], dict(p3, text="the new note and index"))
    assert sum(1 for r in twice if r.get("t") == "compact") == 1, twice
    assert all(not (twice[i - 1].get("t") == "user" and twice[i].get("t") == "user")
               for i in range(1, len(twice))), "two user turns in a row"
    print("compact: ok")


if __name__ == "__main__":
    check()
