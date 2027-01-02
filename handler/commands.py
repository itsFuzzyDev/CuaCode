"""The wire: every command a frontend can send, and what the worker does about it.

One table, and it is the protocol. It used to be a 500-line if/elif in main.py
with a second, shorter list beside it naming which commands answer on the reader
thread -- and the two had already drifted: `dir.list` was in one and not the
other, so whether it worked mid-run was decided by which list you read. Here a
command is one entry with its handler, a sentence, the fields it reads, and
whether it answers mid-run. `python3 main.py --wire` prints it, so the document
and the code cannot disagree.

The split that makes this readable is the other half of the change: a handler
does the wire half (read the envelope, reply to it) and `handler/worker.py` does
the conversation half. Nothing here owns a turn, and nothing there knows an id.
"""
import os, platform, re, subprocess, sys, threading, time, uuid
from dataclasses import dataclass
from typing import Callable, Tuple

from handler import account, apps, cachelife, compaction, computer, config, context, looks, models, page as pages, peers, retention, subagents, usage
from handler.agent import compact, inline, providers
from handler.agent.background import JOBS
from tools.loader import registry
from handler.protocol import Envelope, spoken
from handler.session import store
from handler.session.main import Session
from handler.worker import Refused, terminal_ctx
from integrations.memory import naming
from tools.loader import wire_result


# ---- the menu payloads ----
# Read on the reader thread while a turn is running, so they read what is loaded
# and never write: a menu that emptied itself for the length of a run is the bug
# these exist for.

def dir_listing(here: str, path: str = "") -> dict:
    """One directory's subdirectories, for the `/cwd` menu.

    Anywhere on **this** machine, unlike `fs_listing`: the point of `/cwd` is
    leaving where the conversation stands, so a path may be absolute, start with
    `~`, or step out with `..`. Only directories are rows, because only a
    directory can be an answer, and `.`-prefixed ones stay out the way they do
    in every menu here.

    `dir` is the absolute path actually listed, because that is what the
    `use this directory` row writes: the worker expanded `~`, and a frontend
    expanding it again would be a second idea of what a path is. `error` is why
    nothing is listed, so a menu can say "no such directory" instead of drawing
    an empty frame that looks like an empty folder.
    """
    want = os.path.expanduser((path or "").strip())
    if not os.path.isabs(want):
        want = os.path.join(here or os.getcwd(), want)
    want = os.path.normpath(want)
    parent = os.path.dirname(want)
    out = {"dir": want, "parent": "" if parent == want else parent,
           "entries": [], "error": ""}
    try:
        names = os.listdir(want)
    except OSError as e:
        out["error"] = e.strerror or str(e)
        return out
    entries = [{"name": n, "path": os.path.join(want, n), "dir": True}
               for n in names
               if not n.startswith(".") and os.path.isdir(os.path.join(want, n))]
    entries.sort(key=lambda e: e["name"].lower())
    out["entries"] = entries[:200]
    return out


def fs_listing(root: str, sub: str = "") -> dict:
    """One directory for a frontend's `@` menu: relative to the session's own
    directory and never above it, so `..` and an absolute path come back empty.
    Hidden entries stay out, and directories sort first.
    """
    base = os.path.realpath(root or os.getcwd())
    rel = (sub or "").strip().rstrip("/")
    if rel.startswith("/") or ".." in rel.split("/"):
        return {"dir": rel, "entries": []}
    target = os.path.realpath(os.path.join(base, rel))
    if target != base and not target.startswith(base + os.sep):
        return {"dir": rel, "entries": []}
    try:
        names = os.listdir(target)
    except OSError:
        return {"dir": rel, "entries": []}
    entries = []
    for n in names:
        if n.startswith("."):
            continue
        entries.append({"name": n, "dir": os.path.isdir(os.path.join(target, n)),
                        "path": (rel + "/" + n) if rel else n})
    entries.sort(key=lambda e: (not e["dir"], e["name"].lower()))
    return {"dir": rel, "entries": entries[:200]}


_PEER_BLOCK = re.compile(r"^\s*<peer_message\b[^>]*>\n?(.*?)\n?</peer_message>\s*$", re.S)


def _peer_text(text: str) -> str:
    """What the peer said, without the tag the model reads it inside. A peer that
    started a turn is recorded as the rendered block; one that arrived mid-turn is
    recorded as the words alone, and older records can be either."""
    m = _PEER_BLOCK.match(text)
    return m.group(1) if m else text


def _own_words(text: str) -> str:
    """A child's first message without what it was told about being one, which the first version
    of children put in front of it."""
    return text.partition("</child_agent>")[2].strip() if text.startswith("<child_agent>") else text


def _attached(w, image: dict) -> dict:
    """An attachment as a frontend is told of it: its name, and the file with its base64."""
    out, ref = {"name": image.get("name") or "image"}, image.get("b64")
    if isinstance(ref, dict) and (f := w.sess.blobs_dir / f"{ref.get('$blob')}.b64").is_file(): out["file"] = str(f)
    return out


def replay(w, env):
    """Re-send a reopened conversation as the same events the live run sent, so a
    frontend redraws it with the code it already has. Nothing here carries a
    `status`: a replay is not a run, and a clock for it would time the redraw.
    """
    p = providers.get(w.sess.provider)
    tools_seen = 0
    turn = None
    named = w.sess.step_names()
    # Asked for once: what every tool offers is worked out anew each time.
    tools = registry()

    def close():
        """What the turn just replayed cost. Its ending is there when a record says it:
        conversations from before that record existed have the figures and no word."""
        nonlocal turn
        if turn and turn["rounds"]:
            took, ended = store.seconds_between(turn["from"], turn["to"]), store.unix(turn["to"])
            w.ipc.reply(env, "token", {"state": "turn_end", "how": turn["how"],
                                       **({"secs": took} if took is not None else {}),
                                       **({"at": ended} if ended is not None else {}),
                                       **({"tokens": turn["out"]} if turn["out"] else {})})
        turn = None

    for r in w.sess.history():
        t = r.get("t")
        if t == "user" and not r.get("note"):
            close()
            turn = {"from": r.get("ts"), "to": r.get("ts"), "out": 0, "rounds": 0, "how": ""}
        elif turn and t in ("assistant", "tool", "end"):
            turn["to"] = r.get("ts") or turn["to"]
        if t == "end":
            if turn: turn["how"] = r.get("how") or ""
            close()
        elif t == "compact":
            # With no archive to read, the first turn's ending is gone, and a later turn must
            # not be charged for its time or tokens.
            if not w.sess.meta.get("compactions"): turn = None
            w.ipc.reply(env, "token", {"state": "notice", "token": "Earlier messages were compacted",
                                       **({"compacted": r["shown"]} if r.get("shown") else {})})
        elif t == "peer":
            w.ipc.reply(env, "token", {"state": "peer", "token":
                "Message from %s\n%s" % (r.get("from_name") or "?", _peer_text(r.get("text") or ""))})
        elif t == "user" and r.get("said"):
            kept = iter(r.get("images") or [])
            for m in r["said"]:
                w.ipc.reply(env, "token", {"state": "user", "token": m.get("text") or "", "mid": True, **_by(m), **_aloud(m),
                                           "images": [_attached(w, {**next(kept, {}), "name": n}) for n in m.get("images") or []]})
            if r.get("show"): w.ipc.reply(env, "token", {"state": "notice", "token": r["show"]})
        elif t == "user":
            # A record the worker marked as a note is runtime text it put in front of the
            # model, not a line the person typed: drawn as the notice it was, or a
            # reopened conversation puts words in their mouth. The tag in the text is
            # for the records written before that mark existed -- a turn carrying a
            # runtime block was never typed by a person.
            text = r.get("text") or ""
            if r.get("note") or "<todo_status>" in text:
                w.ipc.reply(env, "token", {"state": "notice", "token": text})
                continue
            # Where they are, never payloads: shipping the base64 back puts megabytes on the wire.
            data = {"state": "user", "token": _own_words(text), **_by(r), **_aloud(r)}
            if r.get("images"):
                data["images"] = [_attached(w, i) for i in r["images"]]
            w.ipc.reply(env, "token", data)
        elif t == "goal":
            w.ipc.reply(env, "token", {"state": "notice", "token": r.get("text", ""), "tone": r.get("tone") or "info"})
        elif t == "recall":
            # Shown, not hidden: runtime text put in front of the model is the user's to see.
            w.ipc.reply(env, "token", {"state": "notice", "token": r.get("text", "")})
        elif t == "assistant":
            cost = r.get("u") or {}
            if turn:
                turn["rounds"] += 1
                turn["out"] += cost.get("out") or 0
            if r.get("thinking"):
                secs = {"secs": cost["think_secs"]} if cost.get("think_secs") else {}
                name = named(r["thinking"])
                w.ipc.reply(env, "token", {"state": "thinking", "token": r["thinking"], **secs,
                                           **({"name": name} if name else {})})
            if r.get("content"):
                w.ipc.reply(env, "token", {"state": "content", "token": r["content"]})
            if r.get("calls"):
                w.ipc.reply(env, "token", {"state": "tool_calls", "token": p.native_calls(r["calls"])})
        elif t == "tool":
            name = r.get("name", "")
            w.ipc.reply(env, "token", {
                "state": "tool_output", "token": name,
                # The same brief a live turn sent, or reopening a conversation draws a
                # build log the turn itself had reduced to a byte count.
                "result": wire_result(tools, name, r.get("result", {})),
                "index": tools_seen})
            tools_seen += 1
    close()


# How much of a tree the `@` menu is handed, and how long it is worth waiting for one.
FIND_MOST, FIND_SECS = 20_000, 2.0


def find_paths(root: str, walk: bool = True) -> list:
    """Every file under `root` and the folders they are in, nearest first, for a menu
    that filters by typing. What git ignores stays out, and what it has not been told
    about yet is in: the file the agent made a moment ago is the likeliest one wanted.
    `walk=False` asks git and nothing else.
    """
    root = os.path.realpath(root or os.getcwd())
    files = []
    try:
        got = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                             cwd=root, capture_output=True, timeout=FIND_SECS)
        if got.returncode == 0:
            files = [f for f in got.stdout.decode("utf-8", "replace").split("\0") if f]
    except (OSError, subprocess.TimeoutExpired): pass
    if not files and walk:
        until = time.monotonic() + FIND_SECS
        for here, dirs, names in os.walk(root):
            dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("node_modules", "target", "__pycache__")]
            rel = os.path.relpath(here, root)
            files += [n if rel == "." else os.path.join(rel, n) for n in names if not n.startswith(".")]
            if len(files) >= FIND_MOST or time.monotonic() > until: break
    files = [f.replace(os.sep, "/") for f in files]
    folders = {f[:i + 1] for f in files for i, c in enumerate(f) if c == "/"}
    return sorted({*files, *folders}, key=lambda p: (p.rstrip("/").count("/"), not p.endswith("/"), p.lower()))[:FIND_MOST]


# ---- handlers ----
# (worker, envelope) -> None, replying on the envelope it was given.

def _terminal(w, env):
    w.ipc.reply(env, "status", {"terminal": w.ipc.terminal_info})
    w.ipc.terminal_info = env.data
    w.ctx = terminal_ctx(w.ipc.terminal_info)
    # The boot session predates this envelope, so its frontend and cwd are stamped
    # here; neither writes, so no folder is born yet.
    w.sess.set_frontend(w.ctx.get("term_program") or "")
    w.sess.set_cwd(w.ctx.get("cwd") or "")
    w.ctx["session"] = w.sess


def _by(rec: dict) -> dict:
    """That a message is from another agent. One without this is the person's."""
    return {"sender": "agent"} if rec.get("sender") == "agent" else {}


def _aloud(rec: dict) -> dict:
    """That a message was spoken, and what went to the model along with the words."""
    if not rec.get("voice"): return {}
    return {"voice": True, **({"context": got} if (got := store.heard(rec["voice"])) else {})}


def _chat(w, env):
    data = env.data or {}
    # One that waited for the last turn to end is told it is being answered now, which is
    # when a frontend moves it from what is waiting into the chat.
    w.ipc.reply(env, "status", {"type": "chat_read", **spoken(data, bool(data.get("pointed")) and w.ipc.sees())})
    # A peer message that took this door reads as one from the moment the turn is
    # built, not after: it has no user record, so the peer record is the only thing
    # the model's turn is filed under.
    for kind, payload in w.turn(data.get("text", ""),
                                peer_tag=data.get("peer") or None,
                                attached=data.get("images") or [],
                                policy=data.get("policy") or None,
                                voice=data.get("voice") or False,
                                sender=data.get("sender") or ""):
        w.ipc.reply(env, kind, payload)


# ---- the agents this chat has started: see `handler/children.py` ----

class _Tape:
    """A worker as far as `replay` reads one. What it is told to send is kept."""

    def __init__(self, sess):
        self.sess, self.ipc, self.sent = sess, self, []

    def reply(self, env, type_, data): self.sent.append({"type": type_, "id": env.id, "data": data})


def _saved_chat(sid: str) -> list:
    """The chat of a child that is not running, as the events it would send."""
    tape = _Tape(Session.open(sid))
    meta, used = tape.sess.meta, context.how_full(tape.sess.records())
    about = {k: meta.get(k) or "" for k in ("title", "provider", "model", "effort")}
    about.update(state="session", session_id=sid, context_used=used.get("input", 0) + used.get("output", 0),
                 context_guess=bool(used.get("guess")),
                 **cachelife.fields(tape.sess))
    if window := config.context_window(about["provider"], about["model"]): about["context_max"] = window
    env = Envelope("cmd", sid, {})
    tape.reply(env, "status", about)
    replay(tape, env)
    return tape.sent


def _family(w):
    if not (family := w.children): raise Refused("This chat has not started any subagents.")
    return family


def _child_list(w, env):
    # Asking is how a frontend says that it can show children, so from here on there can be some.
    w.shows_children = not w.parent
    w.show_children()


def _child_watch(w, env):
    _family(w).watch(env.data.get("child_id") or "", _saved_chat)


def _message(env) -> dict:
    """What the person typed for a child, under the id that the frontend knows it by."""
    d = env.data
    return {"id": env.id, "text": d.get("text") or "", "sender": "user",
            **{k: d[k] for k in ("images", "voice", "pointed") if d.get(k)}}


def _child_new(w, env):
    w.ipc.reply(env, "status", {"type": "child_started", **w.start_worker(_message(env))})


def _child_input(w, env): _family(w).message(env.data.get("child_id") or "", _message(env))


def _child_cancel(w, env): _family(w).cancel_child(env.data.get("child_id") or "")


def _child_answer(w, env):
    _family(w).answer_user(env.data.get("child_id") or "", env.data.get("id") or "", env.data.get("reply") or {})


def _child_recall(w, env): _family(w).recall(env.data.get("child_id") or "", env.data.get("id") or "")


def _child_background(w, env):
    _family(w).relay(env.data.get("child_id") or "", env.id, {"action": "background"})


def _child_detail(w, env):
    sid, index = env.data.get("child_id") or "", int(env.data.get("index", -1))
    # A running one has steps that are not on the disk yet.
    if not _family(w).relay(sid, env.id, {"action": "tool.detail", "index": index}):
        w.ipc.reply(env, "detail", tool_detail(Session.open(sid), index))


def _wake(w, env, text: str, **by):
    """A turn that the children or a job started, because the agent had ended its own."""
    for kind, payload in w.turn(text, **by): w.ipc.reply(env, kind, payload)


# ---- and what a child is told by the worker that runs it ----

def _child_mode(w, env):
    """In the middle of a turn too, unlike `permission.mode`: a stricter parent does not wait."""
    w.standing_mode = w.mode = w.ctx["permissions"] = env.data["mode"]


def _pause(w, env): w.ipc.paused.set()


def _resume(w, env): w.ipc.paused.clear()


def _stop(w, env):
    # Background work first: the threads are daemons, but a shell job holds a real
    # process group that outlives us unless it is killed.
    w.close_children()
    JOBS.kill_all()
    w.sess.commit()
    w.drop_empty()
    w.ipc.reply(env, "status", {"state": "stopped"})
    sys.exit(0)


def _cancel(w, env):
    # The run itself was already stopped by the flag IPC set on the reader thread;
    # this is only the acknowledgement. The children go on: `child.cancel` stops one.
    w.ipc.reply(env, "status", {"state": "cancel_ack"})


def _background(w, env):
    # Same shape as cancel: the flag was set on the reader thread while this loop
    # was inside generate(), so the call has already moved.
    w.ipc.reply(env, "status", {"state": "background_ack"})


def _jobs(state: str = "all") -> list:
    # Whether the model has heard that it finished, for a frontend about to close the
    # worker: a result nobody has read goes with it.
    return [{**j.brief(), "reported": j.reported} for j in JOBS.list(state)]


def _background_list(w, env):
    w.ipc.reply(env, "jobs", {"jobs": _jobs(env.data.get("state") or "all")})


def _background_kill(w, env):
    jid = env.data.get("job", "")
    w.ipc.reply(env, "jobs", {"killed": JOBS.kill(jid), "job": jid,
                              "jobs": _jobs()})


def _permission_mode(w, env):
    mode = config.mode_of(env.data.get("mode"))
    if (here := _here(env)) is not None:
        _said(w, env, w.choose_mode(mode, here))
    else:
        # A program set this for the worker it started. It covers every chat the worker
        # opens, and is not written to the config.
        w.standing_mode = mode if mode in config.MODES else "ask"
        w.sess.set_own({k: v for k, v in w.sess.own.items() if k != "mode"})
        w.settle()
    # What was actually set, so no screen shows a mode that nothing honours.
    w.ipc.reply(env, "status", {"state": "permission", "mode": w.mode, "own": w.own_names()})


def _here(env):
    """Who a choice is for: True for this chat only, False for all chats, None when the
    envelope has no scope."""
    scope = env.data.get("scope")
    if scope is None: return None
    if scope not in ("chat", "all"): raise ValueError(f"scope is chat or all, not {scope!r}")
    return scope == "chat"


def _said(w, env, notice: str):
    """Show the choice in the chat, when the envelope had a scope."""
    if _here(env) is not None:
        w.ipc.reply(env, "token", {"state": "notice", "token": notice, "tone": "good"})


def _detail(w, env):
    """One call in full, arguments and result, read from the records. Images stay
    as blob refs: the point is to read what happened, not to move a megabyte."""
    try: want = int((env.data or {}).get("index", -1))
    except (TypeError, ValueError): want = -1
    w.ipc.reply(env, "detail", tool_detail(w.sess, want))


def _aside(w, env, kind: str, what: str, build):
    """Answer off the main loop and off the reader thread, so a report opens during a reply
    and a `cancel` is not kept waiting behind it."""
    def run():
        try: w.ipc.reply(env, kind, build())
        except Exception as e:
            w.ipc.reply(env, "status", {"state": "error", "error": f"Could not work out {what}. The error was: {e}"})
    threading.Thread(target=run, daemon=True).start()


def _context_report(w, env):
    # Read off the prompt, the tool schemas and the history in memory: the readout
    # itself costs no tokens.
    def build():
        # A copy, because a reply that is running goes on adding to it.
        rep = context.report(w.sess, w.settings, w.ctx, messages=list(w.messages), last=dict(w.last_turn))
        limit = compact.trigger(w.settings, again=bool(w.sess.meta.get("compactions")))
        about = cachelife.said(cachelife.of(w.sess))
        return {**rep, "compact_at": limit, "page": context.page(rep, limit, about), "more": context.more(rep)}
    _aside(w, env, "context", "what is using the context", build)


def _usage_report(w, env):
    # The same rollup --usage prints. Read from the meta files, so a hundred
    # conversations cost a hundred small json reads.
    try: days = int(env.data.get("days") or 0)
    except (TypeError, ValueError): days = 0

    def build():
        rep = usage.rollup(days)
        # This conversation's own, including the rounds not yet committed.
        rep["session"] = {"id": w.sess.id, **w.sess.spent()}
        rows, rep["more"] = usage.page(rep), usage.more(rep)
        # At once with what is on disk, and again when the provider has answered.
        active = w.settings.get("provider") or ""
        if (now := account.standing(active)) is not None: w.ipc.reply(env, "usage", {**rep, "page": now + rows})
        return {**rep, "page": account.page(active) + rows}
    _aside(w, env, "usage", "what your chats have used", build)


def _commands(w, env):
    w.ipc.reply(env, "commands", {"commands": inline.listing()})


def _skills(w, env):
    from integrations.skills import loader as skills
    w.ipc.reply(env, "skills", {"skills": skills.listing("user")})


def _session_root(w):
    return w.sess.meta.get("cwd") or w.ctx.get("cwd") or os.getcwd()


def _files(w, env):
    w.ipc.reply(env, "files", fs_listing(_session_root(w), env.data.get("dir", "")))


def _find(w, env):
    # On a thread of its own: this is asked mid-turn, on the thread that also hears a
    # cancel, and a big tree must not make esc wait.
    root = _session_root(w)
    # `ahead` is a frontend getting ready for an `@` nobody has typed. Git answers that in no
    # time; walking a home folder for it would be slow, and has the system ask the person
    # for permission to look in there.
    ahead = bool(env.data.get("ahead"))
    threading.Thread(target=lambda: w.ipc.reply(env, "found", {"paths": find_paths(root, walk=not ahead)}),
                     daemon=True).start()


def _dirs(w, env):
    # `/cwd`'s menu: the directories anywhere on this machine, because choosing one
    # is leaving the directory the conversation is in.
    w.ipc.reply(env, "dirs", dir_listing(_session_root(w), env.data.get("dir", "")))


def _providers(w, env):
    w.ipc.reply(env, "providers", _providers_payload())


def _providers_payload() -> dict:
    return {"providers": config.listing(),
            "vision": config.vision_helper()[0], "vision_model": config.vision_helper()[1],
            "sighted": config.sighted()}


def _listed() -> list:
    """The chats for a picker. A child is under the chat that started it, and not beside it."""
    return [m for m in store.list_sessions(include_scheduled=store.scheduled_visible()) if not m.get("parent")]


def _sessions(w, env):
    w.ipc.reply(env, "sessions", {"sessions": _listed(), "active": w.sess.id})


# ---- projects: directories the user promoted, persisted in projects.json ----

def projects_data(**extra) -> dict:
    """The tree's project payload, one shape on every projects reply: the promoted
    dirs, the pin order, the custom names and icons."""
    names, icons = store.list_project_details()
    return {"projects": store.list_projects(), "pinned": store.list_pinned(),
            "names": names, "icons": icons, **extra}


def _project_list(w, env):
    w.ipc.reply(env, "projects", projects_data())


def _project_add(w, env):
    d = store.add_project(env.data.get("dir", ""))
    w.ipc.reply(env, "projects", projects_data(added=d))


def _project_rename(w, env):
    # Cosmetics only: the group key stays the basename.
    store.rename_project(env.data.get("dir", ""), env.data.get("name", ""), env.data.get("icon", ""))
    w.ipc.reply(env, "projects", projects_data())


def _project_remove(w, env):
    gone = store.remove_project(env.data.get("dir", ""))
    w.ipc.reply(env, "projects", projects_data(removed=gone))


def _project_pin(w, env):
    store.pin_project(env.data.get("name", ""), bool(env.data.get("on", True)))
    w.ipc.reply(env, "projects", projects_data())


def _project_move(w, env):
    # One slot up or down inside the section the group sits in: pin order for
    # pinned groups, promotion order for the rest.
    try: delta = int(env.data.get("delta") or 0)
    except (TypeError, ValueError): delta = 0
    store.move_project(env.data.get("name", ""), env.data.get("dir", ""), delta)
    w.ipc.reply(env, "projects", projects_data())


# ---- providers ----

def _provider_use(w, env):
    _said(w, env, w.choose_provider(env.data.get("name", ""), bool(_here(env))))
    w.ipc.reply(env, "status", {"state": "provider", **w.settings_fields(),
                                "msg_count": len(w.messages)})


def _provider_set(w, env):
    data = env.data
    name, model, here = data.get("name", ""), data.get("model"), _here(env)
    # A model chosen for a chat, or for all of them, rather than an entry being written.
    if model and (here is not None or name == w.settings["provider"]):
        _said(w, env, w.choose_model(model, bool(here), name))
        model = None
    rest = {"key": data.get("api_key"), **{k: data.get(k) for k in ("vision", "params", "effort_map", "model_params")}}
    if model or any(v is not None for v in rest.values()): config.update(name, model=model, **rest)
    if name == w.settings.get("provider"):
        # `vision` may have changed, and the history has the images or not depending on it.
        w.settle()
        w.messages = w.sess.messages()
        w.ipc.reply(env, "status", w.settings_fields())
    # Reply from listing(), never the request: echoing env.data puts the key in the log.
    w.ipc.reply(env, "providers", _providers_payload())


def _model_list(w, env):
    # Asked of the provider, not kept in a table here: the catalogs rotate.
    name = env.data.get("name") or w.settings["provider"]
    providers.get(name)          # raises on unknown
    _aside(w, env, "models", f"which models {name} has",
           lambda: models.listing(name, lambda early: w.ipc.reply(env, "models", {**early, "more": True})))


def _vision_use(w, env):
    # A role, not a provider setting: set here rather than through provider.set.
    # Validated on the spot, or it fails later in a tool call.
    w.choose_helper(["vision"], env.data.get("name", ""), env.data.get("model") or "")
    w.ipc.reply(env, "providers", _providers_payload())


def _helpers(w, env):
    mine = w.sess.own.get("helpers") or {}
    w.ipc.reply(env, "helpers", {"helpers": [{**h, "own": h["role"] in mine} for h in config.helpers()]})


def _helper_use(w, env):
    # `roles` gives several jobs to one model, as one choice.
    roles = env.data.get("roles") or [env.data.get("role", "")]
    _said(w, env, w.choose_helper(roles, env.data.get("name", ""), env.data.get("model", ""), bool(_here(env))))
    _helpers(w, env)


def _compaction(w, env):
    w.ipc.reply(env, "compaction", compaction.listed(w.settings, bool(w.sess.meta.get("compactions"))))


def _compaction_set(w, env):
    try: compaction.put(env.data.get("key") or "", str(env.data.get("value") or ""))
    except ValueError as e: raise Refused(str(e))
    _compaction(w, env)


def _retention(w, env):
    w.ipc.reply(env, "retention", retention.listed())


def _retention_set(w, env):
    days = env.data.get("days")
    if isinstance(days, bool) or not isinstance(days, int) or days < 0:
        raise ValueError("Choose how many days old chats stay whole: 0, 30 or 90.")
    config.set_retention(days)
    # Turning it on cleans what is already old at once, not only at the next start.
    if days > 0: retention.sweep(days, exclude=(w.sess.id,))
    w.ipc.reply(env, "retention", retention.listed())


# ---- sessions ----

def _session_fields(w) -> dict:
    return {"state": "session", "session_id": w.sess.id, **w.settings_fields(),
            **w.context_fields(context.how_full(w.sess.records())), "msg_count": len(w.messages)}


def _session_effort(w, env):
    _said(w, env, w.choose_effort(env.data.get("effort", ""), bool(_here(env))))
    w.ipc.reply(env, "status", {"state": "effort", "effort": w.sess.effort,
                                "session_id": w.sess.id, "own": w.own_names()})


def _session_cwd(w, env):
    # Where the next conversation stands, said as a notice because it is the answer
    # to a question someone asked by typing a directory into a picker.
    notice = w.set_cwd_here(env.data.get("path") or "")
    w.ipc.reply(env, "token", {"state": "notice", "token": notice,
                               "tone": "good" if notice.startswith("Now working") else "warn"})


def _wipe():
    """What this chat drew on the screen goes with it. Not imported for it: nothing was drawn then."""
    mac = sys.modules.get("tools._mac")
    if mac: mac.clear()


def _session_new(w, env):
    _wipe()
    w.new_session()
    w.ipc.reply(env, "status", _session_fields(w))
    w.show_children()
    # Saying the empty name is the point: the frontend is showing the one that just went.
    w.announce_title(env)


def _session_load(w, env):
    _wipe()
    w.load_session(env.data.get("id", ""))
    # Status first, so a frontend can clear what it was showing before the replayed
    # conversation starts arriving.
    w.ipc.reply(env, "status", _session_fields(w))
    w.show_children()
    w.announce_title(env)
    cachelife.prepare(lambda: w.ipc.send("status", {"state": "cache", **cachelife.fields(w.sess)}))
    replay(w, env)
    w.ipc.reply(env, "token", {"state": "done", "token": "done", "status": "done",
                               "msg_count": len(w.messages)})


def _session_delete(w, env):
    sid = env.data.get("id", "")
    if sid and sid in w.families: w.families.pop(sid).close()
    # Found by what they say of themselves: the list of them goes with the chat.
    for m in store.list_sessions():
        if sid and m.get("parent") == sid: store.delete(m["id"])
    w.ipc.reply(env, "status", {"state": "deleted" if store.delete(sid) else "error",
                                "session_id": sid})


def _session_archive(w, env):
    # The trash can, not the delete: out of every listing, back by moving the folder in.
    sid = env.data.get("id", "")
    if sid and sid in w.families: w.families.pop(sid).close()
    w.ipc.reply(env, "status", {"state": "archived" if store.archive(sid) else "error",
                                "session_id": sid})


def _session_pin(w, env):
    # The reply is a fresh sessions list, so the frontend re-stamps its pins.
    sid = env.data.get("id", "")
    on = bool(env.data.get("on", True))
    if sid == w.sess.id: w.sess.set_pinned(on)
    else: store.pin_session(sid, on)
    w.ipc.reply(env, "sessions", {"sessions": _listed(), "active": w.sess.id})


def _session_rename(w, env):
    # A name set by hand is stamped `user`, which is what stops the namer renaming it
    # back later: the auto title never overwrites a chosen one.
    sid = env.data.get("id", "")
    title = (env.data.get("title") or "").strip()
    if not title: raise ValueError("Type a name for the chat first.")
    if sid == w.sess.id:
        w.sess.set_title(title, "user")
        w.announce_title(env)
    else:
        title = store.rename_session(sid, title)
        w.ipc.reply(env, "status", {"state": "session_title", "title": title,
                                    "source": "user", "session_id": sid})


def _apps(w, env):
    # Only a Mac has them: elsewhere the agent has the pointer and no windows of its own.
    if platform.system() != "Darwin": raise ValueError("Apps are only allowed one by one on a Mac.")
    w.ipc.reply(env, "status", {"state": "apps", "apps": apps.listed(), "blocked": apps.listed_blocked(), "bypass": apps.bypass(), "looks": looks.read(),
                                "use": computer.state()})


def _app_installed(w, env):
    if platform.system() != "Darwin": raise ValueError("Apps are only allowed one by one on a Mac.")
    w.ipc.reply(env, "status", {"state": "installed", "apps": apps.installed()})


def _app_allow(w, env):
    app = env.data.get("id") or ""
    if not app: raise ValueError("Say which app.")
    apps.allow(app, env.data.get("name") or app, "Always")
    _apps(w, env)


def _app_block(w, env):
    apps.block(env.data.get("id") or "", env.data.get("name") or "")
    _apps(w, env)


def _app_forget(w, env):
    apps.forget(env.data.get("id") or "")
    _apps(w, env)


def _app_bypass(w, env):
    apps.set_bypass(env.data.get("apps") or "")
    _apps(w, env)


def _app_use(w, env):
    if platform.system() != "Darwin": raise ValueError("Computer use is only turned on and off on a Mac.")
    if not isinstance(env.data.get("on"), bool): raise ValueError("Choose on or off.")
    computer.turn(env.data["on"])
    _apps(w, env)


def _app_look(w, env):
    if platform.system() != "Darwin": raise ValueError("Apps are only used in the background on a Mac.")
    key = env.data.get("key") or ""
    looks.step(key)
    _apps(w, env)
    from tools import _mac
    # A size and a colour are for the eye, so it is shown. Nobody waits for that.
    threading.Thread(target=_mac.look, args=(key.startswith("cursor"),), daemon=True).start()


def _subagents(w, env):
    w.ipc.reply(env, "status", {"state": "subagents", **subagents.read(), "permission": subagents.mode(),
                                "default": w.mode_below(""), "models": subagents.picks()})


def _subagents_step(w, env):
    subagents.step(env.data.get("key") or "")
    _subagents(w, env)


def _subagents_mode(w, env):
    if w.detached: raise Refused("Permissions stay on yolo on this computer, because nobody is there to answer.")
    subagents.set_mode(env.data.get("mode") or "")
    # The ones at work too: a stricter mode does not wait for their next task.
    if family := w.children: family.mode_changed()
    _subagents(w, env)


def _subagents_model(w, env):
    data = env.data
    subagents.set_pick(data.get("line"), {k: data[k] for k in config.NO_MODEL if k in data}, data.get("remove") is True)
    _subagents(w, env)


def _shrink(value, limit: int = 20_000):
    """Cap the strings in a stored payload. The detail view exists because the
    wire strips output, but a 5MB build log still should not cross as one line."""
    if isinstance(value, str):
        if len(value) <= limit: return value
        return value[:limit] + f"\n... [{len(value) - limit} more characters]"
    if isinstance(value, dict): return {k: _shrink(v, limit) for k, v in value.items()}
    if isinstance(value, list): return [_shrink(v, limit) for v in value]
    return value


def tool_detail(session, index: int) -> dict:
    """One call in full, arguments and result, read from the records."""
    calls, results = [], []
    for r in session.history():
        if r.get("t") == "assistant": calls.extend(r.get("calls") or [])
        elif r.get("t") == "tool": results.append(r)
    if not 0 <= index < len(results):
        # Not "error": that key means a failed envelope everywhere else, and a call
        # that was rewound away is absent, not broken.
        return {"index": index, "total": len(results), "unavailable": "This step is no longer in the chat"}
    rec = results[index]
    # Positional, since every call yields one tool record in order, but checked by
    # name so a drifted history shows no arguments rather than another call's.
    call = calls[index] if index < len(calls) and calls[index].get("name") == rec.get("name") else {}
    return {"index": index, "total": len(results), "name": rec.get("name", ""), "ts": rec.get("ts", ""),
            "args": _shrink(call.get("args") or {}), "result": _shrink(rec.get("result") or {})}


@dataclass(frozen=True)
class Command:
    """One action on the wire.

    `direct` means answered on the reader thread: the main loop is inside
    `generate()` for a whole turn, so a command a person needs while one runs has
    to answer there. A direct handler is read-only and quick -- it must never wait
    on a model, a lock, or a subprocess.
    """
    handler: Callable
    summary: str
    direct: bool = False
    fields: Tuple[str, ...] = ()


TABLE = {
    "chat": Command(_chat, "send a message and run one turn",
                    fields=("text", "images", "peer", "policy", "sender")),
    "child.list": Command(_child_list, "the agents this chat has started, now and whenever one changes. Send it to be able to have any", direct=True),
    "child.watch": Command(_child_watch, "the chat of one of them, and what it does from here on; no id ends that", direct=True, fields=("child_id",)),
    "child.new": Command(_child_new, "start one that belongs to the person and not to the agent", direct=True, fields=("text", "images")),
    "child.input": Command(_child_input, "write to one as the person", direct=True, fields=("child_id", "text", "images")),
    "child.answer": Command(_child_answer, "answer what one asked: `id` is the request's, `reply` its data", direct=True, fields=("child_id", "id", "reply")),
    "child.cancel": Command(_child_cancel, "stop one", direct=True, fields=("child_id",)),
    "child.recall": Command(_child_recall, "take back a message that one has not read", direct=True, fields=("child_id", "id")),
    "child.background": Command(_child_background, "move the running command of one to the background", direct=True, fields=("child_id",)),
    "child.detail": Command(_child_detail, "one of its calls in full", direct=True, fields=("child_id", "index")),
    "child.mode": Command(_child_mode, "sent to a child by its parent: the permission mode, from the next call on", direct=True, fields=("mode",)),
    "pause": Command(_pause, "sent to a child by its parent: hold before the next step", direct=True),
    "resume": Command(_resume, "sent to a child by its parent: go on", direct=True),
    "stop": Command(_stop, "kill background work, commit, and exit"),
    "cancel": Command(_cancel, "stop the run in flight (the flag is set on the reader thread)"),
    "background": Command(_background, "move the running command to the background"),
    "background.list": Command(_background_list, "every job, or those in `state`", fields=("state",)),
    "background.kill": Command(_background_kill, "end one job", fields=("job",)),
    "permission.mode": Command(_permission_mode, "ask | auto | bypass | off", fields=("mode", "scope")),
    "tool.detail": Command(_detail, "one call in full: args and result", direct=True, fields=("index",)),
    "context.report": Command(_context_report, "what the context window is full of", direct=True),
    "usage.report": Command(_usage_report, "tokens and rounds over `days`", direct=True, fields=("days",)),
    "command.list": Command(_commands, "the inline /commands", direct=True),
    "skill.list": Command(_skills, "installed skills the user may load", direct=True),
    "fs.list": Command(_files, "one directory for the @ menu", direct=True, fields=("dir",)),
    "fs.find": Command(_find, "every file in the project, for the @ menu", direct=True),
    "dir.list": Command(_dirs, "one directory for the /cwd menu", direct=True, fields=("dir",)),
    "provider.list": Command(_providers, "providers, their models and whether they can see", direct=True),
    "model.list": Command(_model_list, "what a provider says it offers", direct=True, fields=("name",)),
    "provider.use": Command(_provider_use, "point the conversation at another provider", fields=("name", "scope")),
    "provider.set": Command(_provider_set, "write a provider's settings",
                            fields=("name", "model", "api_key", "vision", "params", "effort_map", "model_params", "scope")),
    "vision.use": Command(_vision_use, "name the provider that looks at pictures", fields=("name", "model")),
    "helper.list": Command(_helpers, "which model does each side job", direct=True),
    "helper.use": Command(_helper_use, "give a side job to a model, or take it back with no name",
                          fields=("role", "roles", "name", "model", "scope")),
    "compact.list": Command(_compaction, "when a chat is compacted by itself, and how much of it stays", direct=True),
    # Answered during a turn, which is when somebody sees that the limit is near. The turn
    # reads it before its next request.
    "compact.set": Command(_compaction_set, "set one of those: first, again or keep", direct=True, fields=("key", "value")),
    "retention.list": Command(_retention, "whether old chats keep only their input and final answers, and after how many days", direct=True),
    "retention.set": Command(_retention_set, "set how many days old chats stay whole: 0, 30 or 90", direct=True, fields=("days",)),
    "subagents.list": Command(_subagents, "how much the agent uses subagents, and how many it should run at most", direct=True),
    "subagents.step": Command(_subagents_step, "the next choice for one of those: use or maximum", direct=True, fields=("key",)),
    "subagents.mode": Command(_subagents_mode, "the permission mode of subagents: ask, auto, bypass, or blank for the chat's", direct=True, fields=("mode",)),
    "subagents.model": Command(_subagents_model, "add, change or remove one of the models listed for subagents", direct=True,
                               fields=("line", "provider", "model", "effort", "for", "remove")),
    "app.list": Command(_apps, "apps the agent may use for longer than one chat (macOS)", direct=True),
    "app.use": Command(_app_use, "turn computer use on or off; it stays off until macOS allows it", direct=True, fields=("on",)),
    "app.look": Command(_app_look, "the next choice for how the agent looks on the screen: cursor_size, cursor_color or announce", direct=True, fields=("key",)),
    "app.bypass": Command(_app_bypass, "whether bypass mode uses all open apps or asks about each: all or ask", direct=True, fields=("apps",)),
    "app.installed": Command(_app_installed, "the apps on this Mac that can be allowed or blocked", direct=True),
    "app.allow": Command(_app_allow, "let the agent use one from now on, without asking", direct=True, fields=("id", "name")),
    "app.block": Command(_app_block, "never let the agent use one, in any mode", direct=True, fields=("id", "name")),
    "app.forget": Command(_app_forget, "ask about one again, whether it was allowed or blocked", direct=True, fields=("id",)),
    "session.list": Command(_sessions, "every conversation, newest first", direct=True),
    "session.new": Command(_session_new, "start a fresh conversation"),
    "session.load": Command(_session_load, "reopen one, then replay it", fields=("id",)),
    "session.delete": Command(_session_delete, "remove a conversation's folder", fields=("id",)),
    "session.archive": Command(_session_archive, "move one out of every listing", fields=("id",)),
    "session.pin": Command(_session_pin, "pin or unpin one", fields=("id", "on")),
    "session.rename": Command(_session_rename, "name one by hand", fields=("id", "title")),
    "session.effort": Command(_session_effort, "how hard this conversation thinks", fields=("effort", "scope")),
    "session.cwd": Command(_session_cwd, "where the next conversation stands", fields=("path",)),
    "project.list": Command(_project_list, "promoted directories, pins, names and icons"),
    "project.add": Command(_project_add, "promote a directory", fields=("dir",)),
    "project.rename": Command(_project_rename, "a display name and icon", fields=("dir", "name", "icon")),
    "project.remove": Command(_project_remove, "demote one", fields=("dir",)),
    "project.pin": Command(_project_pin, "pin a group", fields=("name", "on")),
    "project.move": Command(_project_move, "move a group one slot", fields=("name", "dir", "delta")),
}


def wire_doc() -> dict:
    """The protocol, read off the table that implements it."""
    return {"commands": [{"action": a, "summary": c.summary,
                          "reads": list(c.fields), "answers_mid_run": c.direct}
                         for a, c in sorted(TABLE.items())]}


def _answer(w, env, handler):
    """Run one handler. An exception becomes an error envelope rather than a dead
    worker: the loop serves every later command, and a consumer's typo gets an
    answer it can read instead of silence.

    The action is in the answer because a consumer can have a dozen commands in
    flight, and the exception text alone does not say which one this was.
    """
    action = (env.data or {}).get("action", "")
    try:
        handler(w, env)
    except SystemExit:
        raise
    except Exception as e:
        said = str(e) if isinstance(e, Refused) else f"That did not work. {e}"
        w.ipc.reply(env, "status", {"state": "error", "action": action, "error": said})


def serve(w):
    """The loop: poll, answer, sleep. Returns when the frontend goes away."""
    ipc = w.ipc
    # Registered once, from the same table the loop dispatches from, so the two
    # cannot disagree about which commands work mid-run.
    ipc.direct = {a: (lambda env, fn=c.handler: _answer(w, env, fn))
                  for a, c in TABLE.items() if c.direct}
    while True:
        # The frontend is gone: pipe EOF or reparented to launchd. Mirrors `stop`:
        # background work killed first, then the session committed, empty dropped.
        if ipc.eof() or os.getppid() == 1:
            w.close_children()
            JOBS.kill_all()
            w.sess.commit()
            w.drop_empty()
            sys.exit(0)
        # Names that finished while the loop was busy, applied here rather than on
        # the thread that produced them, so meta.json and stdout have one writer.
        for finished in naming.drain():
            naming.apply(finished, w.sess)
        w.announce_title()
        # Peer mail for an idle agent: nobody is at the prompt, so a message would sit
        # in the mailbox until the person pressed enter. Shaped like the cmd a
        # frontend sends, so it goes through the same door and becomes an ordinary
        # turn. Skipped while a run is in flight, where the round seam owns delivery.
        if not ipc.cancelled() and not ipc.running:
            for mail in peers.as_cmds(w.sess.id): ipc.inbox.put(mail)
        for env in ipc.poll():
            if env.type == "terminal":
                _answer(w, env, _terminal)
                continue
            if env.type != "cmd": continue
            cmd = TABLE.get(env.data.get("action"))
            if cmd is None:
                # Said rather than swallowed: a consumer's typo costs one envelope to
                # find instead of an afternoon.
                ipc.reply(env, "status", {"state": "error",
                                          "error": f"unknown action: {env.data.get('action')!r}"})
                continue
            _answer(w, env, cmd.handler)
        # A child that finished or asks something, when nothing else is going on. Not held back
        # by a cancel, which is about the turn that it ended.
        if (family := w.children) and family.wakes():
            text, news = family.take_news()
            _answer(w, Envelope("cmd", uuid.uuid4().hex, {"action": "child.news"}), lambda w, env: _wake(w, env, text, news=news))
        # The same for a command that went on in the background. A job of another chat waits until
        # that one is open again.
        if w.jobs_wake and JOBS.wakes(w.sess.id):
            told = JOBS.news(w.sess.id)
            _answer(w, Envelope("cmd", uuid.uuid4().hex, {"action": "background.news"}), lambda w, env: _wake(w, env, told, by_job=True))
        # Fifty wakeups a second, not a thousand. Nothing a person does waits on this
        # loop: a turn runs inside `chat()` and a key arrives on the reader thread. At
        # 1ms this loop, which stats a peer mailbox and a session's own files on every
        # pass, cost 13% of a core with the machine sitting still.
        time.sleep(0.02)
