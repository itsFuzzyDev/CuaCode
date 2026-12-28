"""What every conversation has cost, added up.

A round's cost is stamped onto the assistant record it belongs to, which is the
only place it is unambiguous: one round, one model, one set of counts, and it
travels with the conversation when that is moved or reopened. commit() then rolls
the records into meta.json, so a question about a hundred sessions reads a hundred
small json files rather than a hundred transcripts full of screenshots.

A round another loop ran -- a subagent, a page digest, the permission gate -- is stamped the
same way onto a `usage` record beside the assistant ones. It is billed whether or not this
conversation's own loop ran it, and a total that quietly left it out read as a discount.

Nothing here estimates. Every figure is what a provider reported for a round, and a
provider that reports nothing contributes nothing. The one exception is thinking
tokens on providers that bill them without itemising them, marked wherever shown.
"""
import json, threading
from collections import defaultdict

from handler import context, faults, page as pages
from handler.session import store

# Side rounds, waiting for the loop to take them. A subagent bills on its own thread and
# meta.json has one writer, so nothing files these directly: the loop absorbs them between
# turns, the same path a finished name takes.
_queued, _queued_lock = [], threading.Lock()

# What a stamped round counts. Short keys: written once per assistant record, and a
# session can hold hundreds of them.
COUNTS = ("in", "out", "cache", "think", "secs")


def stamp(fields: dict, provider: str, model: str) -> dict:
    """One round's cost, in the shape it is stored in.

    Empty when the provider reported nothing, and an empty dict is never written:
    no usage means "not measured", not a round that cost zero.
    """
    out = {}
    for src, dst in (("in_tokens", "in"), ("out_tokens", "out"), ("cached_tokens", "cache"),
                     ("thinking_tokens", "think")):
        if n := fields.get(src): out[dst] = n
    if not out: return {}
    if secs := fields.get("gen_secs"): out["secs"] = round(secs, 3)
    if secs := fields.get("thinking_secs"): out["think_secs"] = round(secs, 1)
    if fields.get("thinking_est"): out["est"] = True
    if model: out["model"] = model
    if provider: out["provider"] = provider
    return out


def record(source: str, chunk: dict, provider: str) -> dict:
    """One side round's cost -- a subagent, a page digest, the permission gate.

    The chunk generate() yielded is the shape a main-loop round yields, so the same
    turn_fields and stamp it, and a side call lands in the report like any other; src is
    what ran it, the one thing that still tells a fan-out from a page fetch once the numbers
    are added up. Queued rather than filed: a side round is billed on its own thread and
    meta.json has one writer, so the loop takes these between turns, the way it does a
    finished name.
    """
    cost = stamp(context.turn_fields(chunk), provider, chunk.get("model") or "")
    if not cost: return {}
    cost["src"] = source or "side"
    with _queued_lock: _queued.append(cost)
    return cost


def absorb(session) -> int:
    """File every queued side round under the conversation that is live now, and say how
    many there were.

    Live-now rather than started-under because the alternative is worse: a backgrounded
    subagent outlives the turn that started it, and the session it began under may be closed
    and swapped out by the time its last round lands. Billed either way, so the choice is
    only about which conversation's report shows it.
    """
    with _queued_lock:
        queued, _queued[:] = list(_queued), []
    for cost in queued:
        try: session.add_spend(cost)
        except Exception as e:
            # A round nobody filed is a usage report that under-counts, which is
            # the one way this file can lie.
            faults.note(f"filing {cost.get('in', 0)} in / {cost.get('out', 0)} out", e,
                        "it is missing from the usage report")
    return len(queued)


def _add(into: dict, u: dict, peak: bool = True, src: str = None):
    """Fold one stamped round into a bucket.

    peak only for the conversation's own rounds: a subagent's prompt is its own window,
    and one let into the peak would claim a window this conversation never held. src folds
    a side round a second time, filed under what ran it, so where the money went is a
    reading rather than a search.
    """
    for k in COUNTS:
        if n := u.get(k): into[k] = round(into.get(k, 0) + n, 3)
    into["rounds"] = into.get("rounds", 0) + 1
    # Peak kept beside the running total because the two answer different questions:
    # a prompt is re-sent in full every round, so summing is what the provider bills
    # while the peak is how big the conversation actually got.
    if peak: into["peak"] = max(into.get("peak", 0), u.get("in") or 0)
    if src is not None: _add(into.setdefault("srcs", {}).setdefault(src, {}), u, peak=False)
    # One estimated round makes the bucket's thinking figure an estimate, carried
    # with the number so the tilde survives to the report.
    if u.get("est"): into["est"] = True


def of_records(records: list[dict]) -> dict:
    """A session's own total, rebuilt from its records.

    Recomputed on every commit rather than incremented: a rewound round takes its cost
    with it, and a counter that only went up would keep charging for turns the
    conversation no longer holds.
    """
    total, models, days = {}, defaultdict(dict), defaultdict(dict)
    for rec in records:
        t = rec.get("t")
        # An assistant round is one this conversation ran; a usage record is one it paid
        # for and did not run. Both are cost, so both fold in, and only the first can move
        # the peak.
        if t not in ("assistant", "usage"): continue
        u = rec.get("u") or {}
        if not u: continue
        mine = t == "assistant"
        src = None if mine else str(u.get("src") or "side")
        _add(total, u, peak=mine, src=src)
        key = " ".join(x for x in (u.get("provider", ""), u.get("model", "")) if x) or "unknown"
        _add(models[key], u, peak=mine, src=src)
        # Filed under the date the round happened, not the session's last-touched
        # date: a conversation carried across three days spent its tokens on three
        # days, and filing them all under the last one makes every long session a spike.
        if ts := rec.get("ts"): _add(days[ts[:10]], u, peak=mine, src=src)
    if not total: return {}
    return {**total, "models": dict(models), "days": dict(days)}


def plus(a: dict, b: dict) -> dict:
    """Two totals as one, breakdowns included. A peak is the larger of the two and an
    estimate anywhere makes the sum one; everything else adds up."""
    out = dict(a)
    for k, v in b.items():
        if k not in out: out[k] = v
        elif isinstance(v, dict): out[k] = plus(out[k], v)
        elif k == "peak": out[k] = max(out[k], v)
        elif isinstance(v, bool): out[k] = out[k] or v
        else: out[k] = out[k] + v
    return out


def past_of(records: list[dict]) -> dict:
    """What a conversation keeps of the rounds compaction takes out of it."""
    return {"usage": of_records(records), "turns": sum(1 for r in records if r.get("t") == "assistant")}


def _blank() -> dict:
    return {"in": 0, "out": 0, "cache": 0, "think": 0, "secs": 0.0, "rounds": 0, "peak": 0}


def rollup(days: int = 0, metas: list[dict] = None) -> dict:
    """Every session's total, added together.

    days limits it to the last N days by the date the tokens were spent, which is why
    the per-day buckets exist: filtering whole sessions by their last-touched date
    would drop the older half of a conversation still going.
    """
    metas = store.list_sessions() if metas is None else metas
    cutoff = _cutoff(days)

    total, models, per_day, sessions = _blank(), defaultdict(_blank), {}, []
    counted, unmeasured = 0, 0
    for meta in metas:
        u = _repaired(meta)
        if not u:
            # A session from before this existed, or one whose provider never reported
            # usage. Counted separately: a total that quietly omitted it would read as
            # those sessions costing nothing.
            unmeasured += 1
            continue
        kept, kept_days = _blank(), (u.get("days") or {})
        if cutoff:
            for day, spent in kept_days.items():
                if day >= cutoff: _merge(kept, spent)
        else:
            _merge(kept, u)
        if not kept["rounds"]:
            continue

        counted += 1
        _merge(total, kept)
        # Per-model and per-day are kept as two separate breakdowns: the crossing lives
        # in the records and a rollup is not worth reopening transcripts for. With a day
        # filter, a session counts toward a model only when all of it is inside the
        # window; half a session overstates its model.
        whole = kept["rounds"] == u.get("rounds")
        for name, spent in (u.get("models") or {}).items():
            if not cutoff or whole: _merge(models[name], spent)
        for day, spent in kept_days.items():
            if cutoff and day < cutoff: continue
            _merge(per_day.setdefault(day, _blank()), spent)
        sessions.append({"id": meta.get("id", ""), "title": meta.get("title", ""),
                         "updated": meta.get("updated", ""), **kept})

    # Ranked by context, not billed volume: the sum of re-sent prompts is what the
    # provider charged, and it reads as "how much I used" when it is really "how many
    # times the same window went up". The peak is how big the conversation got.
    sessions.sort(key=lambda s: s.get("peak") or 0, reverse=True)
    return {
        "sessions": counted, "unmeasured": unmeasured, "since": cutoff or _first_day(per_day),
        "total": total,
        "models": [{"name": k, **v} for k, v in sorted(models.items(), key=lambda kv: -(kv[1]["in"] + kv[1]["out"]))],
        "days": [{"day": d, **v} for d, v in sorted(per_day.items())],
        "top": sessions[:8],
    }


def _repaired(meta: dict) -> dict:
    """A session's rollup, recomputed from its transcript if it predates the peak.

    A rollup written before the peak was recorded has no peak, and adding rollups
    together cannot produce one because the number only exists in the records. So a
    stale meta is recomputed once from its own transcript and written back. Bounded
    work: it happens once per session that predates the field.
    """
    u = meta.get("usage") or {}
    if meta.get("compactions") and "past" not in meta:
        # Compacted before what that took away was kept, so the total is short by it.
        try: d = store.path(meta.get("id") or "")
        except ValueError: return u
        past = past_of(store.archived(d, store.read_jsonl(d / "messages.jsonl")))
        u = plus(past["usage"], u)
        store.write_json(d / "meta.json", {**meta, "past": past, "usage": u,
                                           "turns": past["turns"] + (meta.get("turns") or 0)})
        return u
    if not u or not u.get("rounds") or u.get("peak"): return u
    sid = meta.get("id") or ""
    try: d = store.path(sid)
    except ValueError: return u
    records = store.read_jsonl(d / "messages.jsonl")
    if not records: return u
    fresh = of_records(records)
    # Only when the recompute agrees about what it is recomputing: a transcript moved
    # or trimmed under its meta is left alone rather than rewritten to disagree with
    # the number the session reported.
    if fresh.get("rounds") != u.get("rounds") or not fresh.get("peak"): return u
    store.write_json(d / "meta.json", {**meta, "usage": fresh})
    return fresh


def _merge(into: dict, u: dict):
    for k in ("in", "out", "cache", "think", "rounds"):
        into[k] = into.get(k, 0) + (u.get(k) or 0)
    into["secs"] = round(into.get("secs", 0.0) + (u.get("secs") or 0), 3)
    into["peak"] = max(into.get("peak", 0), u.get("peak") or 0)
    if u.get("est"): into["est"] = True
    # The side rounds ride along in their own buckets, so an answer about a window of
    # days can still say what the subagents inside it cost.
    for name, spent in (u.get("srcs") or {}).items():
        _merge(into.setdefault("srcs", {}).setdefault(name, {}), spent)


def _cutoff(days: int) -> str:
    if not days or days <= 0: return ""
    from datetime import datetime, timedelta, timezone
    # UTC, because that is what a record's `ts` is stamped in and what the
    # per-day buckets are keyed by. `date.today()` is the LOCAL date, which is
    # already tomorrow in +03:00 while every record still says today, so a
    # local cutoff makes `--days 1` report an empty window for the last three
    # hours of every evening and makes the newest day look like it is missing.
    return (datetime.now(timezone.utc).date() - timedelta(days=days - 1)).isoformat()


def _first_day(per_day: dict) -> str:
    return min(per_day) if per_day else ""


def tps(u: dict) -> float:
    secs = u.get("secs") or 0
    return round((u.get("out") or 0) / secs, 1) if secs >= 1 else 0.0


# ---------------------------------------------------------------------------
# the terminal report


def amount(v: float) -> str:
    """`350`, `5.3k`, `123k`, `1m`: a count in a sentence, spelled as the frontends do."""
    if v < 1_000: return str(int(v))
    v, unit = ((v / 1e3, "k") if v < 999_500 else (v / 1e6, "m") if v < 999_500_000 else (v / 1e9, "b"))
    return (f"{v:.1f}" if v < 10 else f"{v:.0f}").removesuffix(".0") + unit


def _n(v: int) -> str:
    if v >= 1_000_000: return f"{v / 1e6:.2f}M"
    if v >= 10_000: return f"{v // 1000}k"
    if v >= 1_000: return f"{v / 1000:.1f}k"
    return str(v)


def _dur(secs: float) -> str:
    s = int(secs)
    if s >= 3600: return f"{s // 3600}h {s % 3600 // 60:02d}m"
    if s >= 60: return f"{s // 60}m {s % 60:02d}s"
    return f"{s}s"


# What a helper is called where a person reads it. The records keep the names on the left.
HELPERS = {"step-namer": "step names", "namer": "chat names", "compactor": "chat summaries",
           "decider": "auto approvals", "goal-checker": "goal checks", "eyes": "images"}


def _spent_rows(u: dict, largest: str) -> list:
    est = "~" if u.get("est") else ""
    cached = f"{pages.share(u['cache'], u['in'])} from cache" if u.get("cache") and u.get("in") else ""
    out = [pages.row("Sent to the model", amount(u.get("in", 0)), cached),
           pages.row("Written by the model", amount(u.get("out", 0)),
                     f"{est}{pages.share(u['think'], u['out'])} thinking" if u.get("think") and u.get("out") else ""),
           pages.row("Requests", f"{u.get('rounds', 0):,}")]
    if (u.get("secs") or 0) >= 1: out.append(pages.row("Time spent writing", _dur(u["secs"]), f"{tps(u):.0f} tokens/s"))
    if u.get("peak"): out.append(pages.row(largest, amount(u["peak"])))
    return out


def page(rep: dict) -> list:
    """The report as a page: this chat, every chat, then where it went."""
    from datetime import date, datetime, timedelta, timezone
    total, mine = rep["total"], rep.get("session") or {}
    both = lambda u: (u.get("in") or 0) + (u.get("out") or 0)
    out = []
    if mine.get("rounds"):
        out += [pages.head("This chat", amount(both(mine)), "chat"), *_spent_rows(mine, "Largest it got"), pages.GAP]
    if not total["rounds"]:
        return out or [pages.say("Nothing has been counted yet.")]
    since = f" since {_day(date.fromisoformat(rep['since']))}" if rep.get("since") else ""
    out += [pages.head(f"{pages.plural(rep['sessions'], 'chat')}{since}", amount(both(total)), "chat"),
            *_spent_rows(total, "Largest chat")]
    # Every request sends the chat again, which is why the sum is so far over any one chat.
    out.append(pages.say("Every request sends the whole chat again, so these add up fast.", "quiet"))

    # By UTC, which is what a record's day is.
    today = datetime.now(timezone.utc).date()
    spent = {d["day"]: both(d) for d in rep["days"]}
    days = [today - timedelta(days=n) for n in range(14)]
    last = [(d, spent.get(d.isoformat(), 0)) for d in days]
    if any(n for _, n in last):
        top = max(n for _, n in last)
        names = {0: "Today", 1: "Yesterday"}
        out += [pages.GAP, pages.head("Last 14 days", amount(sum(n for _, n in last)), "chat")]
        out += [pages.row(names.get(i) or _day(d), amount(n), "", n / top) for i, (d, n) in enumerate(last)]

    def group(label, rows, tone):
        if not rows: return
        top = max(both(u) for _, u in rows) or 1
        out.extend([pages.GAP, pages.head(label, "", tone)])
        out.extend(pages.row(name, amount(both(u)), pages.plural(u.get("rounds", 0), "request"), both(u) / top, tone)
                   for name, u in rows)

    group("Models", [(m["name"], m) for m in rep["models"][:6]], "chat")
    helpers = sorted((total.get("srcs") or {}).items(), key=lambda kv: -both(kv[1]))
    group("Subagents and helpers", [(HELPERS.get(k, k).capitalize() if k in HELPERS else k, u) for k, u in helpers[:6]], "fixed")

    chats = [s for s in rep["top"] if s.get("peak")][:6]
    if chats:
        out += [pages.GAP, pages.head("Largest chats", "", "chat")]
        out += [pages.row((s["title"] or s["id"])[:48], amount(s["peak"]), pages.plural(s["rounds"], "request"),
                          s["peak"] / chats[0]["peak"]) for s in chats]
    if n := rep.get("unmeasured"):
        out += [pages.GAP, pages.say(f"{pages.plural(n, 'chat')} recorded no usage and {'is' if n == 1 else 'are'} not counted.", "quiet")]
    return out


def _day(d) -> str: return f"{d:%a} {d.day} {d:%b}"


def render(rep: dict) -> str:
    total = rep["total"]
    head = f"Usage for {rep['sessions']} chat" + ("" if rep["sessions"] == 1 else "s")
    if rep.get("since"): head += f" since {rep['since']}"
    if rep.get("unmeasured"): head += f", not counting {rep['unmeasured']} that recorded no usage"

    est = "~" if total.get("est") else ""
    # Known only for rounds recorded since the peak was; an older session says nothing
    # rather than claiming zero.
    peak = _n(total["peak"]) if total.get("peak") else "\u2013"
    # "context" comes first because it means the most: the largest window a session ever
    # held. "billed input" is the same window re-sent every round, and a sum that dwarfs
    # the peak invites the same misreading when it is the headline.
    lines = [head, "",
             f"  {'largest chat':<13} {peak:>10}  the most context any one chat used",
             f"  {'input':<13} {_n(total['in']):>10}  every request sends the whole chat again"]
    # A cached prompt is billed too, at a fraction of a fresh token, so it is a slice of the
    # line above rather than a discount off it. Rounds recorded before this was read say
    # nothing, which is why zero prints no row rather than claiming nothing was ever cached.
    if total.get("cache"):
        share = round(total["cache"] * 100 / total["in"]) if total["in"] else 0
        lines.append(f"  {'cached input':<13} {_n(total['cache']):>10}  {share}% of the input, billed at a lower rate")
    lines.append(f"  {'output':<13} {_n(total['out']):>10}  {est}{_n(total['think'])} of it thinking")
    # Counted above, and said again by whatever ran them: with a fan-out going these are
    # most of what was spent, and with no line here they cannot be seen at all.
    srcs = total.get("srcs") or {}
    if srcs:
        side = {k: sum(s.get(k) or 0 for s in srcs.values()) for k in ("in", "out", "rounds")}
        # One source named here, several broken out below: the summary already is the
        # breakdown when there is only one, and printing it twice says it once too often.
        only = f" ({HELPERS.get(name := next(iter(srcs)), name)})" if len(srcs) == 1 else ""
        lines.append(f"  {'side requests':<13} {side['rounds']:>10}  by subagents and helper models{only}"
                     f", {_n(side['in'])} in and {_n(side['out'])} out")
        if len(srcs) > 1:
            width = max(len(HELPERS.get(name, name)) for name in srcs)
            for name, s in sorted(srcs.items(), key=lambda kv: -((kv[1].get('in') or 0) + (kv[1].get('out') or 0))):
                rounds = f"{s.get('rounds', 0)} request" + ("" if s.get("rounds") == 1 else "s")
                lines.append(f"    {HELPERS.get(name, name):<{width}}   in {_n(s.get('in', 0)):>7}   out {_n(s.get('out', 0)):>7}   {rounds}")
    lines += [f"  {'requests':<13} {total['rounds']:>10}",
              f"  {'generating':<13} {_dur(total['secs']):>10}  {tps(total)} tok/s average"]

    if rep["models"]:
        lines += ["", "by model"]
        width = max(len(m["name"]) for m in rep["models"])
        # The cache share rides beside the input it belongs to, padded so that the columns
        # after it line up whether or not a model reported one.
        shares = [f" ({round(m['cache'] * 100 / m['in'])}% cached)" if m.get("cache") and m.get("in") else ""
                  for m in rep["models"]]
        sw = max(len(s) for s in shares)
        for m, share in zip(rep["models"], shares):
            rounds = f"{m['rounds']} request" + ("" if m["rounds"] == 1 else "s")
            think = ("~" if m.get("est") else "") + _n(m["think"])
            lines.append(f"  {m['name']:<{width}}   in {_n(m['in']):>7}{share:<{sw}}   out {_n(m['out']):>7}   "
                         f"think {think:>7}   {tps(m):>6} tok/s   {rounds}")

    if rep["days"]:
        recent = rep["days"][-14:]
        peak = max(d["in"] + d["out"] for d in recent) or 1
        lines += ["", "by day"]
        for d in recent:
            spent = d["in"] + d["out"]
            lines.append(f"  {d['day']}  {'█' * max(round(spent / peak * 24), 1):<24}  {_n(spent)}")

    if rep["top"]:
        # Context, rounds and billed volume together, ranked by peak because that is how
        # big each conversation got. The billed column adds up every round's prompt, which
        # goes up in full each round, so a conversation that never held more than 25k can
        # have been charged 472k over 24 of them.
        lines += ["", f"  {'largest chats':<21}  {'':<40}  {'tokens':>7}  {'requests':>8}  {'peak':>7}"]
        for s in rep["top"]:
            # One showing nothing but its id is a session not yet named, which is the
            # truth about it.
            title = (s["title"] or "")[:40]
            # Unknown for sessions rolled up before the peak was recorded, which says
            # nothing rather than claiming zero.
            peak = _n(s["peak"]) if s.get("peak") else "-"
            lines.append(f"  {s['id']}  {title:<40}  {_n(s['in'] + s['out']):>7}  "
                         f"{s['rounds']:>8}  {peak:>7}")

    return "\n".join(lines)


def cli(argv: list[str]) -> int:
    """`python3 -m handler.usage [--days N] [--json]`, printed and gone.

    Its own entry point rather than a flag on the worker: the question is about the app
    rather than inside a conversation with it, and starting a session to answer it would
    add to the number being asked about.
    """
    days = 0
    if "--days" in argv:
        try: days = int(argv[argv.index("--days") + 1])
        except (IndexError, ValueError):
            print("usage: cuacode --usage [--days N] [--json]")
            return 2
    rep = rollup(days)
    print(json.dumps(rep, indent=2) if "--json" in argv else render(rep))
    return 0


if __name__ == "__main__":
    import sys
    sys.exit(cli(sys.argv[1:]))
