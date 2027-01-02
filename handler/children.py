"""The agents a chat has started: their processes, what each was asked, and what came of it.

A child is a whole agent in a chat of its own. It runs in a worker of its own
(`main.py --child <parent>`), and this drives that worker over the same pipe a frontend would.
`Children` is all of them for one parent chat. It keeps `children.json` in the parent's folder,
which has one entry for each task: a spawn is a task, and so is every message to a child that
had finished.

What a child says is kept as the events it sent, so a frontend that opens a child draws it with
the code it draws any chat with. Nothing of it goes into the parent's chat but the news that
`take_news` hands over: that a task is over, or that a child has a question.

The methods are called from the reader thread, from tool calls, from the main loop and from one
reader per child. `_lock` is around all of it.
"""
import collections, functools, json, os, re, subprocess, sys, threading, time, uuid
from pathlib import Path

from handler import cachelife, config, faults
from handler.agent import providers
from handler.session import store
from handler.session.main import Session

MAIN = Path(__file__).resolve().parents[1] / "main.py"

# From the one that asks most to the one that never asks.
MODES = ("ask", "auto", "bypass", "off")
# What a child is not given: whatever starts another agent, or talks to one.
WITHHELD = ("child", "workflow", "roster")
OVER = ("done", "failed", "cancelled")
# How much of a result goes to the parent by itself.
RESULT_MOST = 4000
# Seconds a child has to end by itself before it is killed.
GRACE = 10
# Seconds between two reports of what the children are doing.
PACE = 0.25
# The result of a task that was still running when its worker went.
CLOSED = ("CuaCode closed while this was running. What it had done is in its chat, and a message to it "
          "continues from there.")

# A message that has a child stop short: "wrap up", "time check", "return your best picks now".
_HURRIES = re.compile(r"\bwrap(?:ping)?(?: \w+)? up\b|\btime check\b|\bhurry\b|\bas soon as possible\b|\basap\b"
                      r"|\bfinish (?:up|now|early|quickly)\b|\bstop (?:research|search|look|work|brows)ing\b"
                      r"|\b(?:return|reply|respond|report|send|give|answer|summari[sz]e|finish|stop)\b[^.\n]{0,80}"
                      r"\b(?:right now|now(?! that)|immediately|right away)\b", re.I)
_NOT = re.compile(r"(?:\bnot|n't|\bnever|\bno need to)(?: \w+)?\s*$", re.I)
UNHURRIED = ("Not sent: it tells a subagent that is still working to stop short. That you are done or waiting is no reason. "
             "Let it finish, and do not cancel it either. If you have no other work, tell the user what is running and "
             "end your turn. Only if the user asked for this, send it again with user_asked: true.")

# What a status line draws, wherever in the child's events it comes from.
ABOUT = ("session_id", "title", "provider", "model", "effort", "mode", "own", "goal", "msg_count",
         "context_used", "context_guess", "context_max", "context_left", "cache_ends", "replied")


def briefing(meta: dict) -> str:
    """What a child is told about being one, for its system prompt."""
    if meta.get("started_by") == "user":
        return ("<child_agent>\nThe user started you from another chat to do one task beside it. You cannot see that chat.\n"
                "You cannot start other agents.\n</child_agent>")
    return ("<child_agent>\n"
            "You are a child agent. Another agent, your parent, gives you your work. You cannot see its chat.\n"
            "- What your parent writes to you is in <parent_message>. Anything else is from the user, who can open\n"
            "  this chat, read all of it and write to you while you work. Do what the user says, also where it\n"
            "  differs from your parent's task, and say in your last message what changed.\n"
            "- Your last message is your result, and all that your parent gets. Put in it what you did, what you\n"
            "  found, the full paths of the files you changed, and what is not finished.\n"
            "- If something is missing that only the user or your parent knows, ask with ask_user.\n"
            "- You cannot start other agents.\n"
            "</child_agent>")


def hurries(text: str) -> bool:
    """Whether a message tells a child to stop short. "Do not wrap up yet" does not."""
    return any(not _NOT.search(text[:found.start()]) for found in _HURRIES.finditer(text))


def narrower(a: str, b: str) -> str:
    """The one of two permission modes that asks more."""
    return min(a, b, key=MODES.index)


def _locked(fn):
    @functools.wraps(fn)
    def run(self, *args, **kwargs):
        with self._lock: return fn(self, *args, **kwargs)
    return run


def _first_line(text: str) -> str:
    return next((line.strip() for line in (text or "").splitlines() if line.strip()), "")[:200]


class Child:
    """One task of a child, from when it was accepted until its process is gone."""

    def __init__(self, task: dict):
        self.task = task
        self.proc = None
        self.since = None           # when it last began to work, None while it does not
        self.ready = False          # it is up, and reads what it is sent
        self.loaded = False         # `events` has its chat from before
        self.messages = {}          # id -> what it was sent and has not read
        self.turn = ""              # the id of the message whose turn is running
        self.began = 0.0            # when that turn began
        self.tokens = 0             # what that turn was billed so far
        self.last = ("done", "")    # how the turn before ended, and what it said last
        self.asks = {}              # id -> a request it waits on, as it sent it
        self.about = {}
        self.mode = ""              # the permission mode it was last given
        self.doing = {"what": "starting"}
        self.calls = []             # of the round that runs: (name, args), the oldest first
        self.events = []            # its chat so far, as `token` envelopes
        self.screen = None          # the window it works in, the last it said about that
        self.stopped_by = ""
        self.did = ""               # "work" once the model ran a turn, "command" if it has only run a command
        self.over = threading.Event()
        self.stderr = collections.deque(maxlen=20)
        self.thought = 0.0          # when the thought that goes on began
        self.loading = uuid.uuid4().hex

    @property
    def id(self) -> str: return self.task["child_id"]

    def tell(self, type_: str, data: dict, id_: str = ""):
        """One line on its stdin. A child that is gone is noticed by its reader and not here."""
        if self.proc is None: return
        try:
            self.proc.stdin.write(json.dumps({"type": type_, "id": id_ or uuid.uuid4().hex, "data": data}) + "\n")
            self.proc.stdin.flush()
        except (OSError, ValueError): pass

    def cmd(self, action: str, id_: str = "", **fields): self.tell("cmd", {"action": action, **fields}, id_)

    def end(self):
        """End the process: it saves and exits when its stdin closes. Killed when it does not."""
        def reap():
            try: self.proc.stdin.close()
            except OSError: pass
            try: self.proc.wait(GRACE)
            except subprocess.TimeoutExpired: self.proc.kill()
        if self.proc is not None: threading.Thread(target=reap, daemon=True).start()


class Children:
    """Every child of one chat.

    `parent()` is what the parent's chat runs on right now: provider, model, effort, cwd, tools, the
    terminal it is in, and `mode`, the most that a child of it is allowed without asking.
    `send(type, data)` is the way to the frontend."""

    def __init__(self, parent_id: str, parent, send, launch=None):
        self.parent_id, self.parent, self._send = parent_id, parent, send
        self._launch = launch or self._start_worker
        self._lock = threading.RLock()
        self._path = store.path(parent_id) / "children.json"
        self._owned = None          # the open file that says this worker runs these children
        self._live = {}             # child id -> Child with a process
        self._queue = []            # Child without one yet
        self._here = True           # whether the parent is the chat on the screen
        self._watched = ""          # the child on the screen, if one is
        self._views = 0             # how many times that changed
        self._has = set()           # the messages that screen has already
        self._taken = set()         # news that a turn has and has not saved
        self._told = set()          # questions the parent has read
        self._quiet = False         # the parent's last turn failed: news waits for the person
        self._reported = 0.0
        self._timer = None
        self.tasks = []
        self._own()

    # ---- on disk ----

    def _own(self) -> bool:
        """Whether this worker is the one that runs these children. The same chat can be open in
        two windows, and the second one only looks."""
        if self._owned: return True
        if self._path.exists(): self.tasks = self._read()
        try: import fcntl
        except ImportError: self._owned = True      # Windows: nothing to ask, so the last one wins
        else:
            self._path.parent.mkdir(parents=True, exist_ok=True)
            f = open(self._path.with_suffix(".lock"), "w")
            try: fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                f.close()
                return False
            self._owned = f
        # What still ran when the last worker went is not running now. The parent hears of it
        # with the next message, because opening a chat is no reason to start a turn.
        left = [t for t in self.tasks if t["state"] not in OVER]
        for t in left:
            t.update(state="failed", paused=False, wake=False, ended=store.now_iso(), result=CLOSED)
        if left: self._save()
        return True

    def _read(self) -> list:
        """The tasks as they were saved. The first version had more states and one more name."""
        tasks = (store.read_json(self._path) or {}).get("tasks") or []
        for t in tasks:
            if t.get("state") == "incomplete": t["state"] = "done"
            t.setdefault("secs", t.pop("active_seconds", 0))
        return [t for t in tasks if t.get("task_id") and t.get("child_id") and t.get("state")]

    def _save(self): store.write_json(self._path, {"tasks": self.tasks})

    # ---- looking things up ----

    def _task(self, task_id: str) -> dict:
        for t in self.tasks:
            if t["task_id"] == task_id: return t
        raise ValueError(f"there is no task {task_id}")

    def _last(self, child_id: str) -> dict:
        for t in reversed(self.tasks):
            if t["child_id"] == child_id: return t
        raise ValueError(f"there is no child {child_id}")

    def _open(self, child_id: str) -> Child | None:
        """The child as it is running or waiting to, or None when it is finished."""
        for child in (*self._live.values(), *self._queue):
            if child.id == child_id and not child.over.is_set(): return child
        return None

    def _for_parent(self, child: Child, id_: str) -> bool:
        """Whether the parent answers this request. Permissions and apps are the person's to give,
        and so is every answer to a worker that they started."""
        ask = child.asks[id_]
        return (ask.get("kind") == "question" and not ask.get("about") and not child.task.get("priority")
                and not ask.get("to_user"))

    def _state(self, task: dict) -> str:
        child = self._open(task["child_id"])
        if task["state"] in OVER or not child or not child.asks: return task["state"]
        return "waiting_parent" if self._for_parent(child, next(iter(child.asks))) else "waiting_user"

    # ---- starting and sending ----

    @_locked
    def spawn(self, text: str, title: str, provider: str = "", model: str = "", effort: str = "", mode: str = "",
              tools: list = None, cwd: str = "", priority: bool = False, message: dict = None) -> dict:
        """Start a child on a task. Raises ValueError for a choice that cannot be."""
        if not self._own(): raise ValueError("this chat is open in another window, and the subagents are run from there")
        now = self.parent()
        text, title = (text or "").strip(), " ".join((title or "").split())[:60]
        if not text: raise ValueError("a child needs a task")
        if not title: raise ValueError("a child needs a title")
        if provider: providers.get(provider)
        provider = provider or now["provider"]
        model = model or (now["model"] if provider == now["provider"] else config.model_for(provider)) or ""
        effort = config.check_effort(effort) or now["effort"]
        if mode and mode not in MODES: raise ValueError(f"there is no permission mode {mode}. Choose one of {', '.join(MODES)}")
        if mode and narrower(mode, now["mode"]) != mode:
            raise ValueError(f"a child cannot have the mode {mode}, because the most it can have here is {now['mode']}, which asks more")
        if tools is None: tools = now["only"]
        elif (no := [t for t in tools if t not in now["tools"] or t in WITHHELD]):
            raise ValueError(f"a child cannot have these tools: {', '.join(no)}")
        where = os.path.abspath(os.path.join(now["cwd"], os.path.expanduser(cwd or "")))
        if not os.path.isdir(where): raise ValueError(f"there is no folder {where}")

        # Its chat is there before its worker is, with the link to this one in it. The worker
        # writes that file from then on, and nobody else does.
        chat = Session.create(provider, model, effort, "cuacode-child")
        chat.meta.update(parent=self.parent_id, started_by="user" if priority else "agent", title=title,
                         title_source="user", cwd=where,
                         own={"provider": provider, "model": model, "effort": effort})
        chat.persist()
        task = {"child_id": chat.id, "title": title, "priority": priority, "provider": provider, "model": model,
                "effort": effort, "mode": mode, "tools": tools, "cwd": where}
        return self._begin(task, {"text": text, "sender": "user" if priority else "agent", **(message or {})})

    def _begin(self, about: dict, message: dict, compact: bool = False) -> dict:
        by_user = message.get("sender") != "agent"
        task = {**about, "task_id": "t_" + uuid.uuid4().hex[:8], "state": "queued", "paused": False,
                "text": message["text"], "asked_by": "user" if by_user else "agent",
                "started": store.now_iso(), "ended": "", "secs": 0, "result": "",
                # The parent hears how it ended. If the person asked for it, that waits for their
                # next message and does not start a turn.
                "delivered": False, "wake": not by_user}
        # The parent also hears once that the person started one, so it does not do the same work.
        if about.get("priority"): task["announced"] = any(t["child_id"] == task["child_id"] for t in self.tasks)
        self.tasks.append(task)
        child = Child(task)
        # `/compact` goes first, in a message of its own, because a command cannot share one.
        if compact: child.messages[uuid.uuid4().hex] = {"text": "/compact", "sender": message.get("sender")}
        child.messages[message.pop("id", "") or uuid.uuid4().hex] = message
        self._queue.append(child)
        self._save()
        self._fill()
        self._report(now=True)
        return {"task_id": task["task_id"], "child_id": task["child_id"], "state": task["state"]}

    @_locked
    def message(self, child_id: str, message: dict) -> dict:
        """Say something to a child: `text`, `sender`, and what else a `chat` can have. It joins
        the task that is going on, or is the next one. `compact` compacts a finished one first."""
        if not self._own(): raise ValueError("this chat is open in another window, and the subagents are run from there")
        if not (message.get("text") or "").strip() and not message.get("images"): raise ValueError("there is nothing to send")
        task, by_user = self._last(child_id), message.get("sender") != "agent"
        if task.get("priority") and not by_user: raise ValueError("the user started that worker, and only they write to it")
        if by_user and child_id == self._watched and message.get("id"): self._has.add(message["id"])
        child, asked, compact = self._open(child_id), message.pop("user_asked", False), message.pop("compact", False)
        if child is None or child.stopped_by:
            keep = ("child_id", "title", "priority", "provider", "model", "effort", "mode", "tools", "cwd")
            return self._begin({k: task.get(k) for k in keep}, dict(message), compact)
        if not by_user and not asked and hurries(message["text"]): raise ValueError(UNHURRIED)
        id_ = message.pop("id", "") or uuid.uuid4().hex
        # Counted before it is written, so that an ending which is on its way does not end the task.
        child.messages[id_] = message
        if child.ready: self._say(child, id_)
        return {"task_id": child.task["task_id"], "child_id": child_id, "state": self._state(child.task)}

    def outlived(self, child_id: str) -> int:
        """The tokens a finished child would pay for again, because its chat is long and its cache has
        probably expired. 0 if going on is cheap."""
        with self._lock:
            # Raises on an unknown id. The agent cannot write to one the person started.
            if self._last(child_id).get("priority") or self._open(child_id): return 0
        # Reading a long chat is slow, so this happens outside the lock.
        try: now = cachelife.of(Session.open(child_id))
        except Exception as e:
            faults.note("working out whether a subagent is worth compacting", e, "it is not asked about")
            return 0
        return now["used"] if cachelife.gone(now) else 0

    def _say(self, child: Child, id_: str):
        child.cmd("chat", id_, **child.messages[id_], policy={"tools": child.task.get("tools")})

    @_locked
    def recall(self, child_id: str, id_: str):
        """Take back a message the child has not read. One that is on its way is the child's to give back."""
        child = self._open(child_id)
        if child is None or id_ not in child.messages: return
        if child.ready: return child.cmd("chat.recall", id=id_)
        self._recalled(child, id_)

    def _recalled(self, child: Child, id_: str):
        child.messages.pop(id_, None)
        self._show(child, {"type": "status", "id": id_, "data": {"type": "chat_recalled"}})
        if not child.messages and not child.turn: self._finish(child, "cancelled", "")

    # ---- processes ----

    def _fill(self):
        """Start whoever waits."""
        if not self._here: return
        for child in list(self._queue):
            # Taken by a call of this that a failed start made, or its last process is still saving.
            if child not in self._queue or child.id in self._live: continue
            self._queue.remove(child)
            try: child.proc = self._launch(child.task)
            except OSError as e:
                self._finish(child, "failed", f"It could not be started. The error was: {e}")
                continue
            child.task["state"], child.since = "running", time.monotonic()
            self._live[child.id] = child
            threading.Thread(target=self._listen, args=(child,), daemon=True).start()
            threading.Thread(target=lambda c=child: c.stderr.extend(c.proc.stderr), daemon=True).start()
        self._save()

    def _start_worker(self, task: dict):
        return subprocess.Popen([sys.executable, str(MAIN), "--child", self.parent_id], cwd=task["cwd"], text=True, bufsize=1,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                # Ctrl+C in the terminal is for the parent, which then ends this one.
                                start_new_session=True)

    def _listen(self, child: Child):
        """Read one child until its pipe closes, which is when it is gone."""
        for line in child.proc.stdout:
            try: env = json.loads(line)
            except ValueError: continue
            with self._lock: self._heard(child, env)
        code = child.proc.wait()
        with self._lock:
            if self._live.get(child.id) is child: del self._live[child.id]
            if not child.over.is_set():
                why = "".join(child.stderr).strip()[-600:] or f"It ended with code {code}"
                self._finish(child, "cancelled" if child.stopped_by else "failed", child.last[1] if child.stopped_by else f"Its process ended. {why}")
            self._fill()
            self._report(now=True)

    def _boot(self, child: Child):
        """Open its chat, and give it everything that it was sent until now."""
        now = self.parent()
        child.tell("terminal", {**now["terminal"], "cwd": child.task["cwd"]})
        child.cmd("session.load", child.loading, id=child.id)
        self._give_mode(child, now["mode"])
        if not self._here: child.cmd("pause")
        child.ready = True
        for id_ in list(child.messages): self._say(child, id_)

    @staticmethod
    def _give_mode(child: Child, most: str):
        """Tell a child its permission mode, if that is another one than it has."""
        mode = narrower(child.task.get("mode") or most, most)
        if mode != child.mode:
            child.mode = mode
            child.cmd("child.mode", mode=mode)

    @_locked
    def mode_changed(self):
        """What a child may have can be another mode now, and none keeps more than that."""
        most = self.parent()["mode"]
        for child in self._live.values():
            if child.ready: self._give_mode(child, most)

    # ---- what a child says ----

    def _heard(self, child: Child, env: dict):
        kind, id_, data = env.get("type") or "", env.get("id") or "", env.get("data") or {}
        state = data.get("state") or ""
        if child.over.is_set(): return
        if state == "ready": return self._boot(child)
        child.about.update({k: data[k] for k in ABOUT if k in data})
        if id_ == child.loading:
            # Its chat from before. Whoever watches has read that from the disk.
            if state == "error": self._finish(child, "failed", data.get("error") or "Its chat could not be opened")
            elif kind == "token":
                if state == "done": child.loaded = True
                else: child.events.append(env)
            return
        said = data.get("type") or ""
        if said == "chat_recalled": return self._recalled(child, id_)
        if kind == "permission":
            child.asks[id_] = data
            self._report(now=True)
        elif state == "screen": child.screen = env
        elif state == "usage": child.tokens += data.get("out_tokens") or 0
        self._show(child, env)
        if said == "chat_read" and id_ in child.messages: self._was_read(child, id_)
        elif kind == "token":
            self._keep(child, env)
            self._note(child, state, data)
        # A message that was only a command ends without a `done`, and one that broke the
        # command itself with an error that is not a token.
        ended = (kind == "token" and (state in ("done", "cancelled") or state == "error" and data.get("status") == "error")
                 or kind == "status" and (data.get("status") == "idle" or state == "error"))
        if ended and id_ == child.turn: self._turn_over(child, state, data)

    def _was_read(self, child: Child, id_: str):
        """The child has a message: it is in the turn that runs, or begins one."""
        message, mid = child.messages.pop(id_), bool(child.turn)
        if not mid:
            child.turn, child.began, child.tokens = id_, time.time(), 0
            child.doing = {"what": "thinking"}
        echo = {"type": "token", "id": id_, "data": self._echo(message, mid=True) if mid else self._echo(message)}
        child.events.append(echo)
        if id_ not in self._has: self._show(child, self._timed(child, echo))
        self._report(now=True)

    @staticmethod
    def _echo(message: dict, **more) -> dict:
        """A message as a reopened chat has it. The child does not say it back."""
        return {"state": "user", "token": message.get("text") or "", "voice": bool(message.get("voice")),
                "images": [{"name": i.get("name") or "image"} for i in message.get("images") or []],
                **({"sender": "agent"} if message.get("sender") == "agent" else {}), **more}

    def _timed(self, child: Child, event: dict) -> dict:
        """The message whose turn is running says since when that is, and what it has cost."""
        if event["id"] != child.turn or event["data"].get("state") != "user" or event["data"].get("mid"): return event
        return {**event, "data": {**event["data"], "running": time.time() - child.began, "tokens": child.tokens}}

    def _keep(self, child: Child, env: dict):
        """Remember an event for whoever opens this child later, without the `status` that says
        it is live. Words that stream are put together: one answer is thousands of tokens and
        one row, and a thought says how long it took, as it does in a chat from the disk."""
        data, last = env["data"], child.events[-1] if child.events else None
        streams = data.get("state") in ("content", "thinking")
        if (streams and last and last["id"] == env["id"] and last["data"].get("state") == data["state"]
                and isinstance(data.get("token"), str)):
            last["data"]["token"] += data["token"]
            if data["state"] == "thinking": last["data"]["secs"] = round(time.monotonic() - child.thought, 1)
        elif data.get("state") not in ("done", "cancelled"):
            child.thought = time.monotonic()
            child.events.append({**env, "data": {k: v for k, v in data.items() if k != "status"}})

    def _note(self, child: Child, state: str, data: dict):
        """What the child is doing, for the list."""
        if state == "tool_calls":
            native = data.get("token")
            calls = providers.get(child.about.get("provider") or child.task["provider"]).parse_calls(native if isinstance(native, list) else [])
            child.calls = [(c.name, c.args or {}) for c in calls]
        elif state == "tool_output" and child.calls: child.calls.pop(0)
        elif state not in ("thinking", "content", "step_name", "tool_output"): return
        if child.calls:
            name, args = child.calls[0]
            short = {k: v[:200] for k, v in args.items() if isinstance(v, str)}
            doing = {"what": "call", "name": name, "args": short}
        elif state == "step_name": doing = {"what": "thinking", "step": data.get("token") or ""}
        elif state == "thinking" and child.doing.get("what") == "thinking": doing = child.doing
        else: doing = {"what": "writing" if state == "content" else "thinking"}
        if doing != child.doing:
            child.doing = doing
            self._report()

    def _turn_over(self, child: Child, state: str, data: dict):
        result = data.get("result") if isinstance(data.get("result"), dict) else {}
        how = {"cancelled": "cancelled", "error": "failed"}.get(state, "done")
        text = result.get("text") or ""
        if how == "failed": text = "\n".join(filter(None, (data.get("token") or data.get("error"), text)))
        # A command has no reply, so the last turn's result stays.
        if data.get("status") == "idle": child.did = child.did or "command"
        else: child.last, child.did = (how, text), "work"
        child.events.append({"type": "token", "id": child.turn, "data": {
            "state": "turn_end", "how": {"failed": "error"}.get(how, how), "secs": round(time.time() - child.began, 1),
            "at": int(time.time()), **({"tokens": child.tokens} if child.tokens else {})}})
        child.turn, child.calls, child.asks, child.screen = "", [], {}, None
        # What it was sent and has not read is the next turn of the same task.
        if child.stopped_by or not child.messages: self._finish(child, "cancelled" if child.stopped_by else how, child.last[1])

    def _finish(self, child: Child, state: str, result: str):
        """The end of a task, whichever way it came. The first one counts."""
        if child.over.is_set(): return
        self._clock(child)
        child.task.update(state=state, paused=False, ended=store.now_iso(), result=result)
        if child.stopped_by: child.task["stopped_by"] = child.stopped_by
        child.asks = {}
        child.over.set()
        if child in self._queue: self._queue.remove(child)
        # A lone command such as /compact is not a task. The list keeps the task before it, and
        # the parent hears nothing.
        if child.did == "command" and child.task["asked_by"] == "user" and sum(t["child_id"] == child.id for t in self.tasks) > 1:
            self.tasks.remove(child.task)
        child.end()
        self._save()
        self._fill()
        self._report(now=True)

    def _clock(self, child: Child):
        """Add up the seconds it worked. The ones that it was paused for do not count."""
        since, child.since = child.since, None
        if since is not None: child.task["secs"] = round((child.task.get("secs") or 0) + time.monotonic() - since, 1)

    # ---- stopping, pausing, answering ----

    @_locked
    def cancel(self, task_id: str, by: str = "agent") -> dict:
        task = self._task(task_id)
        if task.get("priority") and by == "agent": raise ValueError("the user started that worker, and only they stop it")
        child = self._open(task["child_id"])
        if child and child.task is task and not child.stopped_by:
            child.stopped_by = by
            if not child.turn: self._finish(child, "cancelled", child.last[1])
            else: threading.Thread(target=self._stop, args=(child,), daemon=True).start()
        return {"task_id": task_id, "state": task["state"] if task["state"] in OVER else "stopping"}

    def _stop(self, child: Child):
        """Cancel the turn, and say so again until it is over: a turn that is only just
        beginning drops a cancel that came before it."""
        until = time.monotonic() + GRACE
        while time.monotonic() < until:
            with self._lock: child.cmd("cancel")
            if child.over.wait(0.5): return
        child.proc.kill()

    @_locked
    def cancel_child(self, child_id: str): self.cancel(self._last(child_id)["task_id"], by="user")

    @_locked
    def leave(self):
        """Another chat is on the screen. Everyone holds before the next step."""
        self._here, self._watched, self._views = False, "", self._views + 1
        for child in self._live.values():
            if child.over.is_set() or child.task["paused"]: continue
            self._clock(child)
            child.task["paused"] = True
            if child.ready: child.cmd("pause")
        self._save()

    @_locked
    def enter(self):
        """The parent is on the screen again, and everyone goes on."""
        self._here = True
        for child in self._live.values():
            if child.over.is_set() or not child.task["paused"]: continue
            child.task["paused"], child.since = False, time.monotonic()
            if child.ready: child.cmd("resume")
        self._fill()
        self._report(now=True)

    @_locked
    def answer(self, task_id: str, question_id: str, answer: str) -> dict:
        """The parent's answer to a question."""
        child = self._open(self._task(task_id)["child_id"])
        if child is None or question_id not in child.asks: raise ValueError("that question is not waiting any more")
        if not self._for_parent(child, question_id): raise ValueError("only the user can answer that one")
        if not (answer or "").strip(): raise ValueError("the answer is empty")
        self._reply(child, question_id, {"answer": answer})
        return {"ok": True}

    @_locked
    def answer_user(self, child_id: str, id_: str, reply: dict):
        """The person's answer, to whatever the child asked."""
        child = self._open(child_id)
        if child and id_ in child.asks: self._reply(child, id_, reply)

    def _reply(self, child: Child, id_: str, reply: dict):
        del child.asks[id_]
        child.tell("permission", reply, id_)
        self._show(child, {"type": "status", "id": id_, "data": {"type": "answered"}})
        self._report(now=True)

    @_locked
    def relay(self, child_id: str, id_: str, command: dict) -> bool:
        """Hand a command of the frontend's to a child that is running."""
        child = self._open(child_id)
        if child is None or not child.ready: return False
        child.tell("cmd", command, id_)
        return True

    @_locked
    def close(self):
        """The parent's worker is going, and the children go with it."""
        self._here = False
        going = [c for c in self._live.values() if c.proc.poll() is None]
        for child in (*self._live.values(), *self._queue):
            if child.over.is_set(): continue
            child.task["wake"] = False
            self._finish(child, "failed", CLOSED)
        if self._timer: self._timer.cancel()
        until = time.monotonic() + 3
        for child in going:
            try: child.proc.wait(max(0, until - time.monotonic()))
            except subprocess.TimeoutExpired: child.proc.kill()
        if hasattr(self._owned, "close"): self._owned.close()
        self._owned = None

    # ---- what the parent hears ----

    def _news(self) -> tuple:
        """What the parent has not heard yet: finished tasks, open questions and children the person
        started."""
        # For a child of the person's own, only its latest task counts.
        last = {t["child_id"]: t for t in self.tasks}
        over = [t for t in self.tasks if t["state"] in OVER and not t.get("delivered") and t["task_id"] not in self._taken
                and (not t.get("priority") or t is last[t["child_id"]])]
        began = [t for t in self.tasks if t["state"] not in OVER and not t.get("announced", True) and self._began(t) not in self._taken]
        asked = [(c, i) for c in self._live.values() for i in c.asks
                 if self._for_parent(c, i) and i not in self._told and i not in self._taken]
        return over, asked, began

    @staticmethod
    def _began(task: dict) -> str: return f"{task['task_id']} began"

    @_locked
    def wakes(self) -> bool:
        """Whether there is news worth a turn of its own."""
        if not self._here or self._quiet or not self._owned: return False
        over, asked, _ = self._news()
        return bool(asked) or any(t.get("wake", True) for t in over)

    def _untold(self) -> set:
        """The ids of the children whose news waits for the person's next message."""
        over, _, began = self._news()
        return {t["child_id"] for t in [*began, *(t for t in over if self._quiet or not t.get("wake", True))]}

    @_locked
    def take_news(self) -> tuple:
        """What the parent does not know yet, as the text for it, with what to give to `heard` once
        that text is saved or to `unheard` if it never is."""
        if not self._owned: return "", []
        over, asked, began = self._news()
        if not over and not asked and not began: return "", []
        blocks = [self._theirs(t) if t.get("priority") else self._result(t) for t in [*began, *over]] + [self._question(c, i) for c, i in asked]
        words = {"done": "finished", "failed": "failed", "cancelled": "was stopped"}
        said = [f"{t['title']} {words.get(t['state'], 'started')}" for t in [*began, *over]] + [f"{c.task['title']} has a question" for c, _ in asked]
        head = said[0] if len(said) == 1 else f"{len(said)} updates from subagents: {', '.join(said)}"
        keys = [self._began(t) for t in began] + [t["task_id"] for t in over] + [i for _, i in asked]
        self._taken.update(keys)
        return "\n\n".join([head, *blocks]), keys

    @staticmethod
    def _tag(name: str, body: str, **attrs) -> str:
        said = " ".join('{}="{}"'.format(k, str(v).replace('"', "'")) for k, v in attrs.items() if v)
        # What a child wrote does not end its own block and go on as somebody else.
        body = re.sub(r"</?child_(update|question)", "[child", body)
        return f"<{name} {said}>\n{body}\n</{name}>"

    def _result(self, task: dict) -> str:
        text = task.get("result") or "It ended without saying anything."
        if len(text) > RESULT_MOST: text = f"{text[:RESULT_MOST]}\n[The rest is in child(action=\"status\", task_id=\"{task['task_id']}\")]"
        notes = []
        if task.get("stopped_by") == "user": notes.append("The user stopped this. Do not start it again unless they ask.")
        if task.get("asked_by") == "user": notes.append(f"The user wrote to this child themselves: {_first_line(task.get('text'))}")
        return self._tag("child_update", "\n".join([*notes, text]), task_id=task["task_id"], child_id=task["child_id"],
                         title=task["title"], state=task["state"])

    def _theirs(self, task: dict) -> str:
        """A shorter version for a child the person started, since the parent did not ask for it."""
        if task["state"] in OVER:
            said = _first_line(task.get("result")) or "It ended without saying anything."
            more = ("The user started this child, not you. The line above is the first line of its result. Keep working on what the "
                    f"user asked you. If you need the full result, read it with child(action=\"status\", task_id=\"{task['task_id']}\").")
        else:
            said = f"Its task: {_first_line(task.get('text'))}"
            more = ("The user started this child, not you. Do not do the same work. It may change files in the folder you "
                    "are working in.")
        return self._tag("child_update", f"{said}\n{more}", task_id=task["task_id"], child_id=task["child_id"], title=task["title"],
                         state=task["state"] if task["state"] in OVER else "running", started_by="user")

    def _question(self, child: Child, id_: str) -> str:
        ask = child.asks[id_]
        lines = [ask.get("question") or "", *(f"- {o}" for o in ask.get("options") or [])]
        lines.append("It waits for child(action=\"answer\"). If neither its task nor the user has said, ask the user first and do not guess.")
        return self._tag("child_question", "\n".join(lines), task_id=child.task["task_id"], question_id=id_, title=child.task["title"])

    @_locked
    def heard(self, keys: list):
        """The parent's chat has this news, and it is saved."""
        self._taken.difference_update(keys)
        self._told.update(keys)
        told = {t["child_id"] for t in self.tasks if t["task_id"] in keys and t.get("priority")}
        for t in self.tasks:
            if t["task_id"] in keys or t["child_id"] in told and t["state"] in OVER: t["delivered"] = True
            if "announced" in t and (self._began(t) in keys or t.get("delivered")): t["announced"] = True
        self._save()
        self._report(now=True)

    @_locked
    def unheard(self, keys: list):
        self._taken.difference_update(keys)
        self._report(now=True)

    @_locked
    def parent_done(self, failed: bool):
        """The parent's turn is over. A question that it read and left is the person's to answer,
        and after a turn that failed the next one is theirs to start."""
        self._quiet = failed
        for child in self._live.values():
            for id_, ask in child.asks.items():
                if failed or id_ in self._told: ask["to_user"] = True
        self._report(now=True)

    @_locked
    def status(self, task_id: str) -> dict:
        """A task in full, for the parent. Reading how it ended is hearing it."""
        task = self._task(task_id)
        if task["state"] in OVER and not task.get("delivered"): self.heard([task_id])
        out = {k: task.get(k) for k in ("task_id", "child_id", "title", "result", "secs")}
        out.update(state=self._state(task), paused=bool(task.get("paused")))
        if out["state"] == "waiting_parent":
            id_, ask = next(iter(self._open(task["child_id"]).asks.items()))
            self._told.add(id_)
            out["question"] = {"question_id": id_, "question": ask.get("question"), "options": ask.get("options")}
        return out

    def wait(self, task_id: str, secs: float, stop) -> dict:
        """Wait for a task, but not past a question or a cancel."""
        until = time.monotonic() + secs
        while time.monotonic() < until and not stop():
            with self._lock: state = self._state(self._task(task_id))
            if state in OVER or state.startswith("waiting"): break
            time.sleep(0.05)
        return self.status(task_id)

    @_locked
    def listed(self) -> list:
        return [{"task_id": t["task_id"], "child_id": t["child_id"], "title": t["title"], "state": self._state(t)}
                for t in self.tasks if not t.get("priority")]

    @_locked
    def owed(self) -> list:
        """The titles of those at work whose result comes to the parent by itself."""
        return [c.task["title"] for c in (*self._live.values(), *self._queue)
                if not c.over.is_set() and not c.stopped_by and not c.task.get("priority")]

    # ---- what the person sees ----

    @_locked
    def busy(self) -> bool: return bool(self._queue) or any(not c.over.is_set() for c in self._live.values())

    @_locked
    def rows(self) -> list:
        """The list of children, each as its latest task has it, in the order they were started."""
        last = {t["child_id"]: t for t in self.tasks}
        out, untold = [], self._untold()
        for id_, task in last.items():
            child, row = self._open(id_), {k: task.get(k) for k in ("child_id", "title", "secs", "model")}
            row.update(state=self._state(task), priority=bool(task.get("priority")), untold=id_ in untold, paused=bool(task.get("paused")), stopping=bool(child and child.stopped_by),
                       started=store.unix(task.get("started")), ended=store.unix(task.get("ended")))
            if child is None: row["said"] = _first_line(task.get("result"))
            else:
                row["doing"] = child.doing
                if child.since is not None: row["secs"] = round((task.get("secs") or 0) + time.monotonic() - child.since, 1)
                if child.asks:
                    ask_id, ask = next(iter(child.asks.items()))
                    row["ask"] = {"id": ask_id, "kind": "app" if ask.get("about") else ask.get("kind") or "permission",
                                  "app": ask.get("about") or "", "parent": self._for_parent(child, ask_id)}
            out.append(row)
        return out

    def _report(self, now: bool = False):
        """Send the list, at once for news and otherwise no more often than `PACE`."""
        if not self._here: return
        left = 0 if now else self._reported + PACE - time.monotonic()
        if left > 0:
            if self._timer is None:
                self._timer = threading.Timer(left, self._report_late)
                self._timer.daemon = True
                self._timer.start()
            return
        self._reported = time.monotonic()
        self._send("children", {"children": self.rows()})

    @_locked
    def _report_late(self):
        self._timer = None
        self._report(now=True)

    def _show(self, child: Child, env: dict):
        """Pass an event on to the screen, when it is this child that is on it."""
        if self._here and child.id == self._watched: self._send("child", {"child_id": child.id, "event": env})

    def watch(self, child_id: str, saved):
        """Put a child on the screen: its chat up to now, and what it does from here on. An empty
        id takes it off again. `saved(child_id)` is the chat of one that is not running."""
        with self._lock:
            self._views += 1
            self._watched, self._has = "", set()
            if child_id:
                self._last(child_id)        # raises on unknown
                threading.Thread(target=self._open_view, args=(self._views, child_id, saved), daemon=True).start()

    def _open_view(self, view: int, child_id: str, saved):
        # Reading a long chat is slow, so this happens outside the lock.
        with self._lock: child = self._open(child_id)
        try: past = saved(child_id) if child is None or not child.loaded else None
        except Exception as e:
            return self._send("child", {"child_id": child_id, "error": f"That chat could not be opened. The error was: {e}"})
        with self._lock:
            if view != self._views: return      # another one was opened since, or this one closed
            child = self._open(child_id)
            if child and child.loaded: past = self._chat_now(child)
            elif past is None: past = saved(child_id)       # it ended in between
            self._watched = child_id
            waiting = [{"type": "token", "id": i, "data": self._echo(m, waiting=True)} for i, m in child.messages.items()] if child else []
            asks = [{"type": "permission", "id": i, "data": a} for i, a in child.asks.items()] if child else []
            self._has = {w["id"] for w in waiting}
            self._send("child", {"child_id": child_id, "opened": True})
            for env in [*past, *waiting, *asks]: self._send("child", {"child_id": child_id, "event": env})
            self._send("child", {"child_id": child_id, "ready": True})

    def _chat_now(self, child: Child) -> list:
        about = {"type": "status", "id": child.loading, "data": {**child.about, "state": "session"}}
        screen = [child.screen] if child.screen else []
        return [about, *(self._timed(child, e) for e in child.events), *screen]
