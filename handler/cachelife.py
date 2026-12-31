"""How long a provider keeps a chat's prompt after a reply, and so when the next message pays
for all of it again.

No provider says when it lets go of one. It shows in the next reply: how much of the last prompt
came from the cache, after how long a pause. Those pairs are kept for each model in
`~/.cuacode/cache.json`, from the chats on this machine the first time and from every reply after.
"""
import threading, time
from datetime import datetime
from urllib.parse import urlsplit

from handler import faults
from handler.agent import providers
from handler.session import store

# A smaller prompt costs little to send again.
HIGH = 100_000
# A prompt under this, or a pause under this, says nothing about how long a cache is kept.
SMALL, SHORT = 10_000, 60
# How many pairs are kept for a model, the newest ones.
KEPT = 500
# It is said to be gone after a pause that this many were longer than, this share of them lost.
FEW, SURE = 8, 0.8
# Where nothing is known yet: what the provider's own pages say. Anthropic's is from the last use,
# and is the kind that handler/agent/providers/anthropic.py asks for. OpenAI's is "typically".
SAID = {"api.anthropic.com": 300, "api.openai.com": 1800}
# No provider keeps a cache this long by default. `rust/src/cache.rs` has the same number.
DAY = 24 * 3600

_lock, _reading = threading.Lock(), threading.Event()


def _path(): return store.home() / "cache.json"


def _seen() -> dict:
    d = store.read_json(_path())
    return d if isinstance(d, dict) else {}


def _at(rec: dict) -> float:
    try: return datetime.fromisoformat(str(rec.get("ts")).replace("Z", "+00:00")).timestamp()
    except ValueError: return 0.0


def _of(rec: dict) -> str:
    u = rec.get("u") or {}
    return f"{u.get('provider')} {u.get('model')}" if rec.get("t") == "assistant" and u.get("in") else ""


def pairs(records: list, known=(), since: str = "") -> list:
    """(when, model, pause, share of the last prompt that was still there), for each reply after one
    by the same model. A model that never reports a cache is not in it: a reply without the figure is
    one that found nothing only if the model gives the figure at all."""
    reports = {_of(r) for r in records if (r.get("u") or {}).get("cache")} | set(known)
    out, last = [], None
    for r in records:
        if r.get("t") in ("compact", "peer"): last = None
        # Before messages had a clock of their own, the time was in the system prompt. Each new
        # message changed that, and what was lost then says nothing about the provider.
        if r.get("t") == "user" and not (r.get("clock") or r.get("note")): last = None
        if not (name := _of(r)): continue
        u, was = r["u"], last
        last = r
        if not was or _of(was) != name or name not in reports or (r.get("ts") or "") < since: continue
        pause, before = _at(r) - (u.get("secs") or 0) - _at(was), was["u"]["in"]
        # A shorter prompt is another one: rewound, or with its pictures taken out.
        if pause < SHORT or before < SMALL or u["in"] < before * 0.8: continue
        out.append((r["ts"], name, round(pause), round(min((u.get("cache") or 0) / before, 1), 2)))
    return out


def _keep(new: list, read: bool = False):
    if not new and not read: return
    with _lock:
        d = _seen()
        seen = d.get("seen") or {}
        for _, name, pause, share in sorted(new):
            seen[name] = [*seen.get(name, []), [pause, share]][-KEPT:]
        store.write_json(_path(), {"read": bool(read or d.get("read")), "seen": seen})


def learn(records: list, since: str):
    """Take in the replies since then."""
    d = _seen()
    # Until the older chats are read, which reads these as well.
    if d.get("read"): _keep(pairs(records, d.get("seen") or {}, since))


def prepare(then):
    """Read the older chats once, on a thread of its own, and call `then`."""
    if _seen().get("read") or _reading.is_set(): return
    _reading.set()

    def run():
        try:
            new = []
            for d in store.sessions_root().iterdir():
                if (d / "messages.jsonl").is_file():
                    old = [r for records in store._archives(d) for r in records]
                    records = {(r.get("t"), r.get("ts"), str(r.get("u"))): r for r in [*old, *store.read_jsonl(d / "messages.jsonl")]}
                    new += pairs(sorted(records.values(), key=lambda r: r.get("ts") or ""))
            _keep(new, read=True)
            then()
        except Exception as e:
            faults.note("reading how long caches last", e, "the hint about it is left out")
        finally: _reading.clear()
    threading.Thread(target=run, daemon=True).start()


def fit(seen: list):
    """The pause that best parts the prompts that were still there from the ones that were gone, or
    None. A few are lost early whatever the pause, when another machine answers."""
    lost = sorted((pause, share < 0.5) for pause, share in seen)
    early, late, best = 0, sum(not gone for _, gone in lost), None
    for i, (pause, gone) in enumerate(lost):
        rest = len(lost) - i
        # Wrong are the ones gone before it and the ones there after it. As good is the longer one.
        if rest >= FEW and rest - late >= SURE * rest and (best is None or early + late <= best[0]): best = early + late, pause
        early, late = early + gone, late - (not gone)
    return best and best[1]


def life(provider: str, model: str, host: str = ""):
    """(seconds, whether that is from the chats here), or None when there is nothing to go by."""
    seen = _seen().get("seen") or {}
    own = seen.get(f"{provider} {model}") or []
    # A model that is new here is taken to be like the others of its provider.
    if secs := fit(own) or fit([p for name, all_ in seen.items() if name.startswith(f"{provider} ") for p in all_]): return secs, True
    return (SAID[host], False) if host in SAID else None


def standing(records: list, provider: str, model: str, host: str = "") -> dict:
    """When the last reply was and when its prompt is let go of: `{replied, ends, used, learned}`, or
    nothing for a small one. `ends` is 0 when nobody can say, or when it was another model's."""
    # A compaction writes its own record first and the replies it kept after it. Only the time
    # shows which replies are older than the compaction.
    compacted = max((r.get("ts") or "" for r in records if r.get("t") == "compact"), default="")
    for r in reversed(records):
        if r.get("t") == "compact": return {}
        if not (name := _of(r)): continue
        if (r.get("ts") or "") < compacted: return {}
        used = r["u"]["in"] + (r["u"].get("out") or 0)
        if used < HIGH or not (at := _at(r)): return {}
        secs, learned = (name == f"{provider} {model}" and life(provider, model, host)) or (0, False)
        return {"replied": round(at), "ends": round(at + secs) if secs else 0, "used": used, "learned": learned}
    return {}


def of(sess) -> dict:
    """`standing` for a chat, using the chat's own provider and model."""
    name = sess.provider
    p = providers.get(name)
    base = getattr(p, "base_url", None) or f"https://api.{getattr(p, 'name', '')}.com"
    return standing(sess.records(), name, sess.meta.get("model", ""), urlsplit(base).hostname or "")


def fields(sess) -> dict:
    """The same for the frontend. These are times, so it can run its own countdown. 0 means there is
    nothing to show."""
    try:
        now = of(sess)
        return {"cache_ends": now.get("ends", 0), "replied": now.get("replied", 0)}
    except Exception as e:
        faults.note("working out how long the cache lasts", e, "the hint about it is left out")
        return {"cache_ends": 0, "replied": 0}


def gone(now: dict, at: float = None) -> bool:
    """Whether the next message to a long chat probably pays for all of it again."""
    if not now: return False
    at = at or time.time()
    return now["ends"] <= at if now["ends"] else at - now["replied"] >= DAY


def said(now: dict, at: float = None) -> str:
    """The same as a sentence, for /context."""
    from handler.usage import amount
    if not now.get("ends"): return ""
    left = now["ends"] - (at or time.time())
    mins = max(round(abs(left) / 60), 1)
    span = f"{mins} minute{'' if mins == 1 else 's'}" if mins < 120 else f"{round(mins / 60)} hours"
    basis = "going by your past chats" if now["learned"] else "going by what the provider says"
    if left > 0: return f"The cache probably lasts another {span}, {basis}. Compacting after that costs little extra."
    return (f"The cache probably ran out {span} ago, {basis}. The next message sends all {amount(now['used'])} tokens "
            "again, so compacting first costs little extra.")
