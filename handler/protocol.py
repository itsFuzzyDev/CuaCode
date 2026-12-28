import json, queue, re, sys, threading, time, uuid
from dataclasses import dataclass
from typing import Callable, Optional

from handler.session.store import heard


@dataclass
class Envelope:
    type: str
    id: str
    data: dict

    def to_dict(self) -> dict: return {"type": self.type, "id": self.id, "data": self.data}

    @classmethod
    def from_dict(cls, raw) -> "Envelope":
        """One line as an envelope, or ValueError naming the field that is not one.

        Missing data reads as {}: a command with no arguments is legitimate. A
        data that is not an object does not -- it used to be turned into {} and
        answered as `unknown action: None`, which blames the caller's spelling
        for what is a wrong shape. And a line whose JSON is not an object at all
        raised out of the reader thread, which is a worker that never sees stdin
        close again.

        Unknown types and unknown fields stay welcome: that is the frontend
        compatibility `rust/src/wire.rs` is built on, and it is not this
        function's business to reject what it merely does not recognise.
        """
        if not isinstance(raw, dict):
            raise ValueError(f"an envelope must be a JSON object, got a {type(raw).__name__}"
                             " - send {\"type\":\"cmd\",\"id\":\"1\",\"data\":{...}}")
        type_ = raw.get("type")
        if not isinstance(type_, str) or not type_:
            keys = ", ".join(sorted(raw)[:6]) or "nothing"
            raise ValueError(f"an envelope with no type, and this one has {keys}"
                             " - send \"type\":\"cmd\" or \"status\"")
        id_ = raw.get("id", "")
        if not isinstance(id_, str):
            raise ValueError(f"{type_} envelope id must be a string, got a {type(id_).__name__}"
                             " - the reply quotes it back to whatever sent it")
        data = raw.get("data", {})
        if data is None: data = {}
        if not isinstance(data, dict):
            raise ValueError(f"{type_} envelope data must be a JSON object, got a {type(data).__name__}"
                             " - the fields this worker reads live under \"data\"")
        return cls(type=type_, id=id_, data=data)


def _is_command(env: Envelope) -> bool:
    """Whether a chat message opens with one of the /commands the worker runs itself."""
    from handler.agent import inline
    said = inline.parse(str((env.data or {}).get("text") or ""))
    return bool(said.blocking or said.parallel)


def _is_goal(env: Envelope) -> bool:
    """Whether this message is a /goal and nothing else. It is the one command that a running turn acts
    on, because a turn with a goal can last for hours."""
    from handler.agent import inline
    said = inline.parse(str((env.data or {}).get("text") or ""))
    return [name for name, _ in said.blocking + said.parallel] == ["goal"]


def _said_from():
    """Which app somebody was in when they spoke, or True where that is not known."""
    if sys.platform != "darwin": return True
    from tools import _mac
    return _mac.place() or True


def _own_terminal(at: dict) -> bool:
    """Whether the mouse was in the terminal this chat runs in. The agent cannot use that app, so
    words or a circle from it would only mislead it. Older voice helpers still send them."""
    if sys.platform != "darwin": return False
    from tools import _mac
    clean = lambda s: " ".join(str(s or "").split()).casefold()
    app = clean(at.get("app"))
    return bool(app) and app == clean(_mac.terminal())


def spoken(data: dict, sees: bool) -> dict:
    """Put what the mouse was on while a message was said into it, and give what the model gets
    besides the words, for the screen to show. The picture goes with the ones that were attached,
    and only to a model that can see: nobody attached this one, so nobody is told it was not sent."""
    voice, at = data.get("voice"), data.pop("pointed", None)
    if not voice: return {}
    if not isinstance(at, dict) or _own_terminal(at): return {"context": got} if (got := heard(voice)) else {}
    # An app's own words, which must not read as the end of the block they are in.
    clean = lambda s, n: " ".join(re.sub(r"[<>]", "", str(s)).split())[:n]
    b64 = at.get("picture") if sees else None
    data["voice"] = {"where": voice, "app": clean(at.get("app") or "an app", 40), "how": "circled" if at.get("how") == "circled" else "rested",
                     "words": [w for w in (clean(w, 210) for w in (at.get("words") or [])[:40]) if w], "picture": bool(b64)}
    got = heard(data["voice"])
    if b64:
        data["images"] = [*(data.get("images") or []), {"name": f"circled in {data['voice']['app']}.jpg", "b64": b64}]
        got["picture"] = {"name": data["images"][-1]["name"], "b64": b64}
    return {"context": got}


class IPC:
    def __init__(self):
        self.inbox: queue.Queue[Envelope] = queue.Queue()
        self._lock = threading.Lock()
        self._pending: dict[str, Callable[[Envelope], None]] = {}
        self.terminal_info: dict = {}
        # Whether the model takes pictures, which the worker knows.
        self.sees: Callable[[], bool] = lambda: True
        self._cancel = threading.Event()
        # A child worker holds between steps while its parent view is away. The
        # reader thread sets and clears it; the round loop waits at safe points.
        self._paused = threading.Event()
        # Handed straight to generate(), which clears it as it consumes it:
        # one press moves one call.
        self.background = threading.Event()
        # Set when stdin hits EOF, meaning the frontend that owned the pipe is gone:
        # the main loop checks it, so a dead frontend leaves no orphan worker.
        self._eof = threading.Event()
        # True while a turn is running, which is what tells a chat envelope
        # whether it is the next message or a mid-turn one.
        self._running = threading.Event()
        # Messages typed while a turn was in flight, oldest first. Envelopes,
        # not strings: an unspoken one goes back to the inbox as a normal turn.
        self._steer: list[Envelope] = []
        self._steer_lock = threading.Lock()
        # Commands answered on the reader thread, by action, since the loop sits inside
        # generate() for a whole turn: handlers must be read-only and quick.
        self.direct: dict[str, Callable[[Envelope], None]] = {}
        threading.Thread(target=self._read_loop, daemon=True).start()

    def _read_loop(self):
        for number, line in enumerate(sys.stdin, start=1):
            line = line.strip()
            if not line: continue
            try:
                raw = json.loads(line)
            except json.JSONDecodeError as e:
                # Said, not dropped. A line that is not JSON is not a message this
                # worker can answer, and a client with nothing else on the pipe has
                # no other way to find out -- it waits on a reply that will not come.
                self.send("status", {"state": "error", "status": "error",
                                     "error": f"stdin line {number} is not JSON: {e.msg} at "
                                              f"column {e.colno} - one JSON object per line"})
                continue
            # Whatever the client called it, answered on that id when it is a string:
            # a shape error is still one command's error, not the next one's.
            reply_id = raw.get("id") if isinstance(raw, dict) else None
            try:
                env = Envelope.from_dict(raw)
                
                # Set on the reader thread, not through the main loop, so it is readable mid-run.
                if env.type == "terminal": self.terminal_info = env.data

                # Flagged on the reader thread: the main loop is blocked inside generate()
                # for the whole run, and the envelope is still queued below for it.
                action = (env.data or {}).get("action") if env.type == "cmd" else None
                # Where they were when they said it, and not when it is read: that can be later.
                if action == "chat" and env.data.get("voice"): env.data["voice"] = _said_from()
                if action == "cancel":
                    self._cancel.set()
                    self._paused.clear()
                if action == "pause":
                    self._paused.set()
                    self.send("status", {"state": "paused"}, id_=env.id)
                    continue
                if action == "resume":
                    self._paused.clear()
                    self.send("status", {"state": "resumed"}, id_=env.id)
                    continue
                # Same reason: anything meant to reach a call already in flight
                # has to be flagged from the reader thread.
                elif action == "background": self.background.set()
                # A message typed mid-turn, not queued for the main loop, which would
                # answer it as a second turn; the loop drains it between calls.
                elif action == "chat" and self._running.is_set():
                    # `command` says which wait it is in for: a command runs once the turn
                    # is over, and words are read at the next round.
                    # Shaped like chat_received: an acknowledgement, not a state, since a
                    # `state` field would be folded into the snapshot and move a frontend.
                    # Sent before it can be drained, so `chat_read` never overtakes it.
                    with self._steer_lock:
                        self.send("status", {"type": "chat_queued", "command": _is_command(env) and not _is_goal(env)}, id_=env.id)
                        self._steer.append(env)
                    continue
                # Taken back by whoever typed it, which only works until it is read. No
                # answer means it was too late, and `chat_read` is what says so.
                elif action == "chat.recall":
                    if self._recall(str((env.data or {}).get("id") or "")):
                        self.send("status", {"type": "chat_recalled"}, id_=env.data["id"])
                    continue

                # Answered here, not queued, since the point of these is to work mid-run.
                # A raising handler must not strand every later envelope, cancel included.
                if action and (fn := self.direct.get(action)):
                    try: fn(env)
                    except Exception as e:
                        # The action's name is the one thing that says which command
                        # failed: two handlers can raise the same exception text, and
                        # `str(e)` alone is a report nobody can act on.
                        self.send("status", {"state": "error", "error": f"{action}: {e}"}, id_=env.id)
                    continue

                cb = self._pending.pop(env.id, None)
                if cb: cb(env)
                else: self.inbox.put(env)
            except ValueError as e:
                self.send("status", {"state": "error", "status": "error",
                                     "error": f"stdin line {number}: {e}"},
                          id_=reply_id if isinstance(reply_id, str) else None)
        # stdin closed: the frontend that spawned us is gone. Signal the main
        # loop so it shuts down instead of running on as an orphan.
        self._eof.set()

    def eof(self) -> bool:
        """True once stdin has closed, meaning the frontend that spawned us is gone."""
        return self._eof.is_set()

    @property
    def running(self) -> bool:
        """Whether a turn is in flight. Read by the main loop, which must not hand an
        idle agent peer mail the round seam is already going to deliver."""
        return self._running.is_set()

    def wait_if_paused(self) -> float:
        """Hold at a safe step until resumed or cancelled. Returns seconds held."""
        began = None
        while self._paused.is_set() and not self.cancelled():
            if began is None: began = time.monotonic()
            time.sleep(0.02)
        return 0.0 if began is None else time.monotonic() - began

    def paused(self) -> bool:
        return self._paused.is_set()

    def begin_run(self):
        """Drop anything that arrived while idle so it cannot act on the next
        run. A background press with nothing running was aimed at nothing."""
        self._cancel.clear()
        self.background.clear()
        self._eof.clear()
        # Last, after the two clears: setting it earlier would hold back a chat
        # envelope belonging to the run that has not started, stranding it a turn.
        self._running.set()

    def end_run(self):
        """Close the turn and hand back whatever was typed during it.

        Anything the loop never got to goes on the inbox now, answered as an ordinary next turn: queued is a
        delay, not a place messages die. Safe to call twice."""
        self._running.clear()
        with self._steer_lock: left, self._steer = self._steer, []
        for env in left: self.inbox.put(env)

    def message_waits(self) -> bool:
        """Whether something was said that the turn has not read yet."""
        with self._steer_lock: return any(not _is_command(e) for e in self._steer)

    def _recall(self, id_: str) -> bool:
        """Drop a waiting message, and say whether it was still there."""
        with self._steer_lock:
            kept = [e for e in self._steer if e.id != id_]
            gone = len(kept) < len(self._steer)
            self._steer = kept
        return gone

    def take_steer(self) -> list[dict]:
        """Every message typed since the last drain, oldest first. Commands stay: the model
        would be handed one as words, so it waits for `end_run` and is run like any other.

        Handed to generate() as a callable so the loop asks at the one place a user message is legal for every provider,
        straight after a round's tool results. Messages, not strings: one with nothing but an attachment is still a message."""
        return self._take(lambda e: not _is_command(e))

    def take_goals(self) -> list[dict]:
        """The same for each `/goal`. The worker runs it before the model reads it."""
        return self._take(_is_goal)

    def _take(self, wanted: Callable[[Envelope], bool]) -> list[dict]:
        with self._steer_lock:
            got = [e for e in self._steer if wanted(e)]
            self._steer = [e for e in self._steer if e not in got]
        out = []
        for e in got:
            d = e.data or {}
            self.send("status", {"type": "chat_read", **spoken(d, self.sees())}, id_=e.id)
            text = d.get("text") or ""
            images = [a for a in (d.get("images") or []) if isinstance(a, dict) and a.get("b64")]
            if text.strip() or images: out.append({"text": text, "images": images, **({"voice": d["voice"]} if d.get("voice") else {})})
        return out

    def stop(self):
        """What a cancel from the frontend does, for a Stop that is somewhere else on the screen."""
        self._cancel.set()

    def cancelled(self) -> bool:
        """True once a cancel has arrived for the run in flight, or the frontend is gone.

        EOF reads as a cancel on purpose: the reader thread sees a dead pipe at once, but the
        main loop is inside generate() and cannot look at it until the run ends. A laptop
        closing is exactly that, and without this the turn it was in the middle of keeps going
        with nobody to show it to.
        """
        return self._cancel.is_set() or self._eof.is_set()

    def send(self, type_: str, data: Optional[dict] = None, id_: Optional[str] = None) -> str:
        """Send an envelope. Returns the id (generated if not provided)."""
        id_ = id_ or str(uuid.uuid4())
        env = Envelope(type=type_, id=id_, data=data or {})
        with self._lock:
            try:
                sys.stdout.write(json.dumps(env.to_dict()) + "\n")
                sys.stdout.flush()
            except BrokenPipeError:
                # The frontend is gone and nobody is left to read this. Flagged like stdin
                # closing, so the run in flight stops and the main loop shuts the process
                # down instead of streaming a whole turn into a pipe with no reader.
                self._eof.set()
        return id_

    def reply(self, to: Envelope, type_: str, data: Optional[dict] = None) -> str:
        """Reply to an envelope, echoing its id back."""
        return self.send(type_, data, id_=to.id)

    def call(self, type_: str, data: Optional[dict] = None, timeout: Optional[float] = None,
             stop: Optional[Callable[[], bool]] = None) -> Optional[Envelope]:
        """Send and block until a response with the same id arrives.

        stop makes the wait abandonable: a permission prompt is asked with no timeout on purpose, but a cancel arriving while
        one is up must still end it. Giving up returns None, which callers already read as "no answer"."""
        event = threading.Event()
        result: list[Optional[Envelope]] = [None]

        def cb(env: Envelope):
            result[0] = env
            event.set()

        id_ = self.send(type_, data)
        self._pending[id_] = cb
        if stop is None:
            if event.wait(timeout=timeout): return result[0]
        else:
            deadline = None if timeout is None else time.monotonic() + timeout
            while not stop():
                if event.wait(timeout=0.05): return result[0]
                if deadline is not None and time.monotonic() >= deadline: break
        self._pending.pop(id_, None)
        return None

    def poll(self) -> list[Envelope]:
        cmds = []
        while not self.inbox.empty(): cmds.append(self.inbox.get())
        return cmds

