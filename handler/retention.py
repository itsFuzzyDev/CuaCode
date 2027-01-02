"""Clean old chats down to the person's input and the agent's final answers.

Off unless `retention.days` in config.json is above zero. A chat is old when its `updated`
time is older than that many days. Its folder then keeps `meta.json`, the user records that
are not runtime notes, and the assistant replies that made no tool calls and said
something. What a compaction moved into `archive/` is read for those first, so a compacted
chat keeps all of them and not only the ones said since. A message typed while the agent was
working is in a note, and that note stays. Tool calls and results, thinking,
runtime notes, peer messages, usage records, summaries and archives go. Screenshots, undo
copies, notebooks, thought names and step names go with them. Blobs stay only when a kept
record still points at them.

`meta.json` keeps the name, the dates, the turns and every token count, and gains a `pruned`
entry saying when this happened and how much went. The records that the counts were added up
from are gone, so the totals are also kept under `past`, where a compaction keeps them: a
cleaned chat that is used again goes on counting from there. `updated` does not move: the
chat is still as old as it was, and opening it to read does not make it new.
"""
import json, os, re, shutil, threading, time
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from pathlib import Path

from handler import config, faults, usage
from handler.session import store

DAYS = 30
MONTHS_3 = 90
# What the setting offers, in days. Zero keeps everything. The worker owns the list.
CHOICES = (0, DAYS, MONTHS_3)
KEEP = {"meta.json", "messages.jsonl"}
_DIGEST = re.compile(r"^[0-9a-f]{64}$")
_LOCK = threading.Lock()
_state = {"ran": 0.0}
# A sweep costs a walk over the session folders. One an hour is enough while a worker stays
# open for days; turning the setting on runs one at once.
EVERY = 3600


def kept(records: list[dict]) -> list[dict]:
    """What survives in a chat: what the person put in, and what the agent finally answered."""
    out = []
    for r in records:
        t = r.get("t")
        # A note with `said` in it is what the person typed while the agent was working.
        if t == "user" and (r.get("said") or not r.get("note")):
            out.append(r)
        elif t == "assistant" and not r.get("calls"):
            content = r.get("content") or ""
            if isinstance(content, str) and content.strip():
                out.append({k: r[k] for k in ("t", "ts", "content") if k in r})
    return out


def _once(records: list[dict]) -> list[dict]:
    """Each record the first time. A sweep that was killed before it removed the archives
    leaves the same words in them and in the chat."""
    return list({json.dumps(r, sort_keys=True, default=str): r for r in records}.values())


def _spent(meta: dict, archived: list[dict], live: list[dict]) -> dict:
    """What the whole chat came to, as {"usage", "turns"}: the rounds that a compaction took
    out, and the ones still in it. What `meta.json` says wins where it knows of more rounds,
    since a chat that was cleaned before has lost the records they were counted from."""
    past = meta.get("past") or usage.past_of(archived)
    now, known = usage.past_of(live), meta.get("usage") or {}
    total = usage.plus(past.get("usage") or {}, now["usage"])
    if (known.get("rounds") or 0) > (total.get("rounds") or 0): total = known
    turns = (past.get("turns") or 0) + now["turns"]
    return {"usage": total, "turns": max(turns, meta.get("turns") or 0, (meta.get("pruned") or {}).get("turns_before") or 0)}


def _blobs(value):
    """Every `$blob` digest a kept record still needs."""
    if isinstance(value, dict):
        if set(value) == {"$blob"} and isinstance(value["$blob"], str) and _DIGEST.match(value["$blob"]):
            yield value["$blob"]
        else:
            for v in value.values(): yield from _blobs(v)
    elif isinstance(value, list):
        for v in value: yield from _blobs(v)


def _utc(when) -> datetime:
    if isinstance(when, str):
        when = datetime.fromisoformat(when.replace("Z", "+00:00"))
    if when.tzinfo is None: when = when.replace(tzinfo=timezone.utc)
    return when.astimezone(timezone.utc)


def _updated(meta: dict):
    try: return _utc(meta.get("updated") or "")
    except (TypeError, ValueError): return None


def _size(path: Path) -> int:
    total = 0
    for here, _, files in os.walk(path, followlinks=False):
        for name in files:
            try: total += os.lstat(os.path.join(here, name)).st_size
            except OSError: pass
    return total


def _remove(path: Path) -> bool:
    try:
        if path.is_symlink() or not path.is_dir():
            path.unlink()
        else:
            shutil.rmtree(path)
        return True
    except FileNotFoundError:
        return False


def _busy(d: Path) -> bool:
    """A worker still holds this chat. Its pid is alive."""
    try:
        pid = int((d / "worker.pid").read_text().strip())
        if pid <= 0: return False
    except (OSError, ValueError):
        return False
    if os.name == "nt":
        # os.kill(pid, 0) terminates a Windows process. Ask instead.
        import ctypes
        handle = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle: return False
        ctypes.windll.kernel32.CloseHandle(handle)
        return True
    try:
        os.kill(pid, 0)
        return True
    except PermissionError:
        return True
    except OSError:
        return False


def _prune(d: Path, days: int, now: datetime):
    meta, msg = store.read_json(d / "meta.json"), d / "messages.jsonl"
    if not meta or not msg.is_file(): return None
    live = store.read_jsonl(msg)
    archived = store.archived(d, live)
    after = _once(kept(archived + live))
    # A compaction keeps some of the older messages, which puts them behind the ones it took out.
    if archived and all(r.get("ts") for r in after): after.sort(key=lambda r: r["ts"])
    spent = _spent(meta, archived, live)
    before_bytes = _size(d)
    changed = after != live
    # Written before anything is removed: a kill in between leaves too much and never too little.
    if changed: store.write_jsonl(msg, after)
    removed = False
    for entry in list(d.iterdir()):
        if entry.name in KEEP or entry.name == "blobs": continue
        removed = _remove(entry) or removed
    refs = {digest for r in after for digest in _blobs(r)}
    blobs = d / "blobs"
    if blobs.exists() or blobs.is_symlink():
        if blobs.is_symlink() or not blobs.is_dir():
            removed = _remove(blobs) or removed
        else:
            for f in list(blobs.iterdir()):
                digest = f.name[:-4] if f.name.endswith(".b64") else ""
                if f.is_file() and not f.is_symlink() and digest in refs: continue
                removed = _remove(f) or removed
            try:
                os.rmdir(blobs)
                removed = True
            except OSError:
                pass
    answers = sum(1 for r in after if r.get("t") == "assistant")
    past = {"usage": spent["usage"], "turns": spent["turns"] - answers}
    counted = (meta.get("past") or {"usage": {}, "turns": 0}) == past
    if not changed and not removed and counted: return None
    before = len(archived) + len(live)
    meta.update(records=len(after), past=past, **spent)
    if changed or removed:
        meta["pruned"] = {"at": now.isoformat(timespec="seconds"), "days": days,
                          "records_before": before, "records_after": len(after),
                          "records_removed": before - len(after),
                          "turns_before": spent["turns"], "bytes_before": before_bytes}
    store.write_json(d / "meta.json", meta)
    return {"records_before": before, "records_after": len(after),
            "freed": max(0, before_bytes - _size(d))}


@contextmanager
def _exclusive():
    """One sweep at a time across every worker on this machine."""
    lock = store.home() / ".retention-lock"
    held = False
    try:
        try: os.mkdir(lock); held = True
        except FileExistsError:
            # A worker killed mid-sweep left its lock. Nothing a sweep does takes an hour.
            try:
                if time.time() - lock.stat().st_mtime > EVERY: shutil.rmtree(lock, ignore_errors=True)
                os.mkdir(lock); held = True
            except OSError: pass
        yield held
    finally:
        if held:
            try: os.rmdir(lock)
            except OSError: pass


def sweep(days: int = None, now=None, exclude=()) -> dict:
    """Prune every chat last updated more than `days` ago. Zero days does nothing."""
    days = config.retention_days() if days is None else int(days)
    stats = {"sessions": 0, "records_before": 0, "records_after": 0, "freed": 0, "errors": 0}
    if days <= 0: return stats
    now = _utc(now or datetime.now(timezone.utc))
    cutoff = now - timedelta(days=days)
    skip = set(exclude)
    with _exclusive() as held:
        if not held: return {**stats, "busy": True}
        roots = [store.sessions_root(), store.home() / "archive" / "sessions"]
        for root in roots:
            try: names = sorted(os.listdir(root))
            except OSError: continue
            for name in names:
                d = root / name
                if name in skip or d.is_symlink() or not d.is_dir(): continue
                meta = store.read_json(d / "meta.json")
                when = _updated(meta)
                if not when or when >= cutoff or _busy(d): continue
                try: did = _prune(d, days, now)
                except OSError as e:
                    faults.note(f"keeping old chats: {d}", e, "nothing else in it was touched")
                    stats["errors"] += 1
                    continue
                if not did: continue
                stats["sessions"] += 1
                stats["records_before"] += did["records_before"]
                stats["records_after"] += did["records_after"]
                stats["freed"] += did["freed"]
    with _LOCK: _state["ran"] = time.monotonic()
    return stats


def _background(days: int, exclude: tuple):
    try: sweep(days, exclude=exclude)
    except Exception as e: faults.note("keeping old chats", e, "the next run tries again")


def kick(exclude=()) -> bool:
    """Start a sweep in the background when the setting is on and one has not run this hour."""
    days = config.retention_days()
    if days <= 0: return False
    now = time.monotonic()
    with _LOCK:
        if now - _state["ran"] < EVERY: return False
        _state["ran"] = now
    threading.Thread(target=_background, args=(days, tuple(exclude)), name="retention", daemon=True).start()
    return True


def listed() -> dict:
    """The setting as the worker keeps it. Zero days is off. A hand-edited number stays on the list."""
    days = config.retention_days()
    return {"days": days, "choices": sorted({*CHOICES, days})}
