import json, os, platform, re, shutil, uuid; from typing import Literal
from datetime import datetime, timezone
from pathlib import Path

HOME_ENV = "CUACODE_HOME"
_REPO = Path(__file__).resolve().parents[2]

def home() -> Path:
    """Root of everything persistent. CUACODE_HOME overrides it, for tests."""
    root = Path(os.environ.get(HOME_ENV) or "~/.cuacode").expanduser()
    root.mkdir(parents=True, exist_ok=True)
    return root

def sessions_root() -> Path:
    d = home() / "sessions"
    d.mkdir(parents=True, exist_ok=True)
    return d

# Read fresh on every load, never persisted into a session: editing the
# prompt has to reach old conversations too.
def system_prompt(system: str = "") -> str:
    """The prompt for this kind of computer. A Mac is worked in the background, and the others by
    the pointer, so a section can say which it is for: `<clicking os="windows linux">`."""
    here = (system or platform.system()).lower()
    text = (_REPO / "system_prompt.txt").read_text(encoding="utf-8")
    def keep(m): return f"<{m[1]}>{m[3]}</{m[1]}>\n\n" if here in m[2].split() else ""
    return re.sub(r'<(\w+) os="([^"]*)">(.*?)</\1>\n\n?', keep, text, flags=re.S)

def tools_dir() -> Path: return _REPO / "tools"

def now_iso() -> str: return datetime.now(timezone.utc).isoformat(timespec="seconds")

def spoken(text: str, voice) -> str:
    """The person's words as the model gets them, which is told when they were said out loud: a
    word that does not fit was then misheard and not mistyped. `voice` is True, or where they
    were when they said it: `in Safari`, `at this chat`. In a dict, where
    that is under `where`, it is what their mouse was on as well."""
    if not voice or not text: return text
    if isinstance(voice, dict):
        said = voice.get("pointed")          # how the first chats with this have it, as a sentence
        if not said:
            circled, words = voice.get("how") == "circled", voice.get("words") or []
            said = f"While they said it, they {'drew a circle with the mouse' if circled else 'had the mouse'} in {voice.get('app') or 'an app'}"
            if words: said += (" around: " if circled else " on: ") + "; ".join(f'"{w}"' for w in words)
            if voice.get("picture"): said += ". The picture shows it"
        return spoken(text, voice.get("where") or True) + f"\n<pointing>{said}</pointing>"
    return f"[voice, {voice}] {text}" if isinstance(voice, str) else f"[voice] {text}"

def said_by(text: str, sender: str) -> str:
    """A message as the model of a child gets it. What the agent that started it wrote is in a tag,
    because the person writes to the same chat and has the last word there."""
    return f"<parent_message>\n{text}\n</parent_message>" if sender == "agent" else text

def heard(voice) -> dict:
    """The same for the person: what went to the model along with their words. Empty where that is
    nothing but the words."""
    if isinstance(voice, str): return {"where": voice}
    return {k: v for k, v in voice.items() if k in ("where", "app", "how", "words", "picture") and v and v is not True or k == "picture" and v} if isinstance(voice, dict) else {}

def seconds_between(a: str, b: str):
    """How long from one `now_iso` to another, or None when either is not one."""
    try: return (datetime.fromisoformat(b) - datetime.fromisoformat(a)).total_seconds()
    except (TypeError, ValueError): return None

def unix(iso: str):
    """A `now_iso` as whole seconds since 1970, or None when it is not one."""
    try: return int(datetime.fromisoformat(iso).timestamp())
    except (TypeError, ValueError): return None

def new_id() -> str:
    """Timestamp-prefixed, so a sorted listing is already chronological and
    list_sessions() never opens a meta.json just to order results."""
    stamp = datetime.now(timezone.utc).strftime("%Y%m%d-%H%M%S")
    root = sessions_root()
    while True:
        sid = f"{stamp}-{uuid.uuid4().hex[:4]}"
        if not (root / sid).exists(): return sid

def safe_id(sid: str) -> str:
    """Ids arrive over IPC from the frontend. Reject anything that could
    resolve outside sessions_root() before it reaches a path join."""
    if not sid or not isinstance(sid, str): raise ValueError("session id required")
    if sid.startswith(".") or "/" in sid or "\\" in sid or "\x00" in sid:
        raise ValueError(f"bad session id: {sid!r}")
    return sid

def path(sid: str) -> Path: return sessions_root() / safe_id(sid)

def write_json(p: Path, data: dict):
    """Atomic: a crash mid-write leaves the previous file intact, not a
    half-written one that fails to parse on next boot."""
    p.parent.mkdir(parents=True, exist_ok=True)
    tmp = p.with_name(p.name + ".tmp")
    tmp.write_text(json.dumps(data, indent=2))
    os.replace(tmp, p)

def read_json(p: Path) -> dict:
    try: return json.loads(p.read_text())
    except (OSError, json.JSONDecodeError): return {}

def read_jsonl(p: Path) -> list[dict]:
    if not p.exists(): return []
    out = []
    for line in p.read_text().splitlines():
        if not line.strip(): continue
        # A torn last line (killed mid-append) costs that one record, not
        # the whole conversation.
        try: out.append(json.loads(line))
        except json.JSONDecodeError: continue
    return out

def dropped(before: list[dict], after: list[dict]) -> list[dict]:
    """The records of one list that the list replacing it no longer has."""
    kept = {json.dumps(r, sort_keys=True, default=str) for r in after}
    return [r for r in before if json.dumps(r, sort_keys=True, default=str) not in kept]

def _archives(d: Path) -> list[list[dict]]:
    """The conversation as it stood before each compaction, in order. `folds/` is what the
    folder was called before."""
    found = [p for name in ("folds", "archive") for p in (d / name).glob("*.jsonl")]
    return [read_jsonl(p) for p in sorted(found, key=lambda p: p.name)]

def before_last_compaction(d: Path) -> list[dict]:
    """The whole conversation as it was said, up to the last compaction, with each earlier
    one where it happened. Empty when it was never compacted.

    An archive is the list as it stood: the compact record first, then the messages that were
    kept, then what was said since. The kept ones are in the archive before it too, so what
    an archive adds is the compaction and what came after."""
    lists = _archives(d)
    return [r for old, new in zip([[], *lists], lists) for r in dropped(new, old)]

def archived(d: Path, live: list[dict]) -> list[dict]:
    """Every record compaction took out of this conversation, oldest first. Each archive is
    the whole list as it stood, so what one dropped is what the next does not have."""
    lists = _archives(d) + [live]
    return [r for old, new in zip(lists, lists[1:]) for r in dropped(old, new)]

def append_jsonl(p: Path, records: list[dict]):
    if not records: return
    p.parent.mkdir(parents=True, exist_ok=True)
    with open(p, "a") as f:
        for r in records: f.write(json.dumps(r) + "\n")
        f.flush()
        os.fsync(f.fileno())

def write_jsonl(p: Path, records: list[dict]):
    """Replace a jsonl file outright. Only the compaction fold does this: everything
    else appends, because a record is a thing that happened. A fold is the one
    deliberate rewrite, and it goes through here so the truncation is in one place.
    """
    p.parent.mkdir(parents=True, exist_ok=True)
    tmp = p.with_suffix(p.suffix + ".tmp")
    with open(tmp, "w") as f:
        for r in records: f.write(json.dumps(r) + "\n")
        f.flush()
        os.fsync(f.fileno())
    # Renamed rather than truncated in place: a kill mid-write leaves the old
    # conversation intact instead of a half-written one.
    os.replace(tmp, p)

def is_scheduled(meta: dict) -> bool:
    """Was this conversation started by a scheduled job rather than a person?

    Two markers, because the runs already on disk only have one: the worker
    records frontend "cuacode-schedule" whenever the scheduler starts it, and
    runs from now on also carry `scheduled: <job name>`.
    """
    return bool(meta.get("scheduled")) or meta.get("frontend") == "cuacode-schedule"

def list_sessions(include_scheduled: bool = True) -> list[dict]:
    """Meta only, newest first. Never reads messages.jsonl: a listing must not
    pay for megabytes of screenshot history.

    include_scheduled=False leaves out the conversations a scheduled job made.
    They stay on disk and stay resumable; the picker just is not the place a
    job that fires every few minutes gets to bury the user's own list.
    """
    out = []
    for d in sorted(sessions_root().iterdir(), reverse=True):
        if not d.is_dir(): continue
        meta = read_json(d / "meta.json")
        if not meta: continue
        if is_scheduled(meta) and not include_scheduled: continue
        out.append(meta)
    return out

def scheduled_visible() -> bool:
    """Whether this listing should include job conversations.

    Off by default. CUACODE_SESSIONS_ALL=1 puts them back, and `cuacode schedule
    sessions` prints them with their ids, so any one can be opened again.
    """
    return os.environ.get("CUACODE_SESSIONS_ALL", "").strip().lower() not in (
        "", "0", "no", "false", "off")

def mark_scheduled(sid: str, job: str, run: str = "") -> bool:
    """Record that a scheduled job, not a person, started this conversation.

    The scheduler calls this after the worker has exited, because commit()
    rewrites meta.json from the worker's own copy and would drop a field added
    while it was alive. Missing meta is not an error: a run can end before its
    session was ever written.
    """
    try:
        p = sessions_root() / safe_id(sid) / "meta.json"
    except ValueError:
        return False
    meta = read_json(p)
    if not meta: return False
    meta["scheduled"] = job
    if run: meta["scheduled_run"] = run
    write_json(p, meta)
    return True

# ---- projects ----
# A project is a directory the user said matters, not any directory a session happened to start in; every session stays findable through the palette.

def projects_path() -> Path: return home() / "projects.json"

def list_projects() -> list[str]:
    return [p for p in read_json(projects_path()).get("projects", []) if isinstance(p, str)]

def list_pinned() -> list[str]:
    """Project group names in pin order (oldest pin first). By name, not dir:
    the pin rides the tree's group, and the tree groups by basename."""
    return [p for p in read_json(projects_path()).get("pinned", []) if isinstance(p, str)]

def list_project_details() -> tuple[dict, dict]:
    """Custom display names and icons per promoted dir. The group key stays
    the basename; a custom name is render-only cosmetics."""
    data = read_json(projects_path())
    names = {d: n for d, n in (data.get("names") or {}).items() if isinstance(d, str) and isinstance(n, str)}
    icons = {d: i for d, i in (data.get("icons") or {}).items() if isinstance(d, str) and isinstance(i, str)}
    return names, icons

def rename_project(d: str, name: str, icon: str) -> tuple[dict, dict]:
    """Set a project's display name and/or icon.

    An icon is one emoji (up to 8 chars), a gradient circle "grad:<n>", or an uploaded image "img:data:image/...;base64,..."
    capped at 96KB; anything else is dropped, and an empty string clears the field."""
    p = _norm_dir(d)
    if not Path(p).is_dir(): raise ValueError(f"There is no folder {p}")
    data = read_json(projects_path())
    names, icons = data.get("names") or {}, data.get("icons") or {}
    name = (name or "").strip()[:60]
    icon = (icon or "").strip()
    ok = (icon.startswith("img:data:image/") and len(icon) <= 98304) \
        or (icon.startswith("grad:") and len(icon) <= 12) \
        or (not icon.startswith(("img:", "grad:")) and len(icon) <= 8)
    if not ok: icon = ""
    if name: names[p] = name
    else: names.pop(p, None)
    if icon: icons[p] = icon
    else: icons.pop(p, None)
    data["names"], data["icons"] = names, icons
    write_json(projects_path(), data)
    return names, icons

def pin_project(name: str, on: bool) -> list[str]:
    """Pin/unpin a project group. Idempotent; returns the pin order."""
    if not name or not isinstance(name, str): raise ValueError("project name required")
    cur = list_pinned()
    if on and name not in cur: cur.append(name)
    if not on and name in cur: cur.remove(name)
    data = read_json(projects_path())
    data["pinned"] = cur
    write_json(projects_path(), data)
    return cur

def move_project(name: str, dir_: str, delta: int) -> None:
    """Move a group one slot up/down: within the pin order for a pinned group, within
    the promotion order otherwise. No-op at the edges and in neither list."""
    if not name or not isinstance(name, str): raise ValueError("project name required")
    delta = 1 if (delta or 0) > 0 else -1
    data = read_json(projects_path())
    pinned = [p for p in (data.get("pinned") or []) if isinstance(p, str)]
    if name in pinned:
        i = pinned.index(name)
        j = i + delta
        if 0 <= j < len(pinned):
            pinned[i], pinned[j] = pinned[j], pinned[i]
            data["pinned"] = pinned
            write_json(projects_path(), data)
        return
    dirs = [p for p in (data.get("projects") or []) if isinstance(p, str)]
    i = next((k for k, d in enumerate(dirs) if d == dir_), -1)
    if i < 0:  # by basename, since the tree only knows names
        i = next((k for k, d in enumerate(dirs) if Path(d).name == name), -1)
    j = i + delta
    if 0 <= i and 0 <= j < len(dirs):
        dirs[i], dirs[j] = dirs[j], dirs[i]
        data["projects"] = dirs
        write_json(projects_path(), data)

def _norm_dir(d: str) -> str:
    """Expand and normalize a directory argument. Not required to exist: the
    tree hands over basenames, and a promoted folder may since have moved."""
    if not d or not isinstance(d, str): raise ValueError("project dir required")
    return str(Path(d).expanduser().resolve())

def add_project(d: str) -> str:
    """Promote a directory. Idempotent; returns the normalized path."""
    p = Path(d).expanduser().resolve()
    if not p.is_dir(): raise ValueError(f"There is no folder {d}")
    p = str(p)
    cur = list_projects()
    if p not in cur:
        write_json(projects_path(), {"projects": cur + [p]})
    return p

def remove_project(d: str) -> str:
    """Demote by directory, or by basename since the tree only knows names. Returns the
    removed path, empty when nothing went; the custom name and icon go with it."""
    cur = list_projects()
    want = _norm_dir(d).lower()
    gone = next((p for p in cur if p.lower() == want or Path(p).name.lower() == Path(want).name), "")
    if gone:
        data = read_json(projects_path())
        data["projects"] = [p for p in cur if p != gone]
        (data.get("names") or {}).pop(gone, None)
        (data.get("icons") or {}).pop(gone, None)
        write_json(projects_path(), data)
    return gone

def transcript(sid: str, turns: int = 12, cap: int = 6000) -> dict:
    """What was said in a past conversation, in text.

    The counterpart to list_sessions() refusing to open messages.jsonl: reading one on purpose is the only time that cost is
    worth paying. Text only, and only the tail, with a tool call kept as its name."""
    meta = read_json(path(sid) / "meta.json")
    if not meta: raise ValueError(f"no session {sid!r}")
    lines, tools = [], []
    for r in read_jsonl(path(sid) / "messages.jsonl"):
        t = r.get("t")
        if t == "user":
            if tools: lines.append(f"[tools: {', '.join(tools)}]"); tools = []
            if (x := (r.get("text") or "").strip()): lines.append(f"user: {x}")
        elif t == "assistant":
            # Names, not results: what matters later is that the shell was run,
            # not the eighty lines it printed.
            tools += [c.get("name", "?") for c in (r.get("calls") or [])]
            if (x := (r.get("content") or "").strip()):
                if tools: lines.append(f"[tools: {', '.join(tools)}]"); tools = []
                lines.append(f"assistant: {x}")
    if tools: lines.append(f"[tools: {', '.join(tools)}]")
    # The opening survives the trim: the tail says how it ended, the first line
    # says what it was ever about.
    keep = lines[-max(turns, 1) * 2:]
    opening = next((l for l in lines if l.startswith("user: ")), "")
    if opening and opening not in keep: keep = [opening, "..."] + keep
    text = "\n\n".join(keep)
    clipped = len(text) > cap or len(keep) < len(lines)
    # Trimmed from the front: the tail is the conclusion, the reason anyone
    # reopened this.
    if len(text) > cap: text = "..." + text[-cap:]
    return {"id": meta.get("id", sid), "title": meta.get("title", ""), "cwd": meta.get("cwd", ""),
            "updated": meta.get("updated", ""), "turns": meta.get("turns", 0),
            "transcript": text, "clipped": clipped}

def delete(sid: str) -> bool:
    d = path(sid)
    if not d.is_dir(): return False
    shutil.rmtree(d)
    return True


def archive(sid: str) -> bool:
    """Move a session into the archive: gone from every listing, back by moving
    the folder in. The trash can, not the dump."""
    d = path(sid)
    if not d.is_dir(): return False
    out = home() / "archive" / "sessions"
    out.mkdir(parents=True, exist_ok=True)
    try:
        os.rename(d, out / safe_id(sid))
    except OSError:
        return False   # a folder of that id is already in the archive
    return True

def pin_session(sid: str, on: bool) -> str:
    """Pin a conversation for the tree: a ts on the meta, oldest pin first. Returns the
    ts, empty when unpinned. Not for the worker's own open session, whose commit()
    rewrites meta.json from memory; callers pin that one through the Session."""
    d = path(sid)
    meta = read_json(d / "meta.json")
    if not meta: raise ValueError(f"The chat {sid} could not be found. It may have been deleted.")
    if on: meta["pinned"] = now_iso()
    else: meta.pop("pinned", None)
    write_json(d / "meta.json", meta)
    return meta.get("pinned", "")


def rename_session(sid: str, title: str, source: str = "user") -> str:
    """Name a conversation the worker is not in. Returns the name as stored. The
    twin of pin_session, and for the same reason: the worker's own open session
    rewrites meta.json from memory on the next commit, so it is named through the
    Session instead and never here."""
    d = path(sid)
    meta = read_json(d / "meta.json")
    if not meta: raise ValueError(f"The chat {sid} could not be found. It may have been deleted.")
    meta["title"], meta["title_source"] = title.strip()[:80], source
    write_json(d / "meta.json", meta)
    return meta["title"]
