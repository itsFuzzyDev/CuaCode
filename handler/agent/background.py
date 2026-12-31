"""Tool calls that outlive the round that started them. Two doors onto one Job holding one
interrupt.Call: the model backgrounds a slow call and carries on, or the user pushes one that is
already running, which is why this cannot be an input-schema flag, since by then the call has
started. A finished job is a one-line notice between rounds, since a whole result would land
in the middle of a task. When the agent has ended its turn, the job starts a new one with the end of
its output (`Registry.wakes`).
"""
from __future__ import annotations

import itertools, threading, time

from handler.agent.interrupt import Call

MAX_KEPT = 50          # finished jobs held for collection; running ones are never dropped
ARG_PREVIEW = 120      # chars of an argument kept for display
TAIL = 2_000           # chars of each stream that a job starts a turn with
KEPT_COMMAND = 300     # chars of a command in the note that a compacted chat goes on from
KEPT_ENDED = 5         # finished jobs that this note still names


def _short(args: dict) -> dict:
    """Arguments trimmed to something a status line can hold. The full ones are
    already in the transcript, so this is a label, not a record."""
    out = {}
    for k, v in (args or {}).items():
        if isinstance(v, str) and len(v) > ARG_PREVIEW: out[k] = v[:ARG_PREVIEW] + "..."
        elif isinstance(v, (str, int, float, bool)) or v is None: out[k] = v
        else: out[k] = f"<{type(v).__name__}>"
    return out


class Job:
    """One backgrounded call. State is read off the Call rather than copied, so there is
    exactly one place a result exists.
    """

    def __init__(self, jid: str, name: str, args: dict, call: Call, started: float, owner: str = "", wake: bool = False):
        self.id, self.name, self.args, self.call = jid, name, args, call
        # The chat whose agent started it, which is the only one told of it, and whether it
        # starts a turn there. One that somebody stopped does not.
        self.owner, self.wake = owner, wake
        self.started, self.finished = started, None
        # Whether the model has been handed this result. Only decides what the
        # between-rounds notice mentions; output can be read again.
        self.reported = False

    def _tick(self):
        if self.finished is None and self.call.done: self.finished = time.monotonic()

    @property
    def state(self) -> str:
        self._tick()
        if not self.call.done:
            return "killing" if self.call.token.cancelled() else "running"
        r = self.call.result
        return "error" if isinstance(r, dict) and r.get("error") else "done"

    @property
    def elapsed(self) -> float:
        self._tick()
        return round((self.finished or time.monotonic()) - self.started, 1)

    def brief(self) -> dict:
        d = {"job": self.id, "tool": self.name, "state": self.state, "elapsed": self.elapsed}
        if self.args: d["args"] = _short(self.args)
        return d

    @property
    def title(self) -> str:
        """The command it runs, or the tool for a call that is no command."""
        return self.command(80)

    def command(self, most: int) -> str:
        said = " ".join(str((self.args or {}).get("command") or (self.args or {}).get("url") or self.name).split())
        return said if len(said) <= most else said[:most].rstrip() + "..."

    def ended(self) -> str:
        """How it ended, in one line. A command that failed is a job that is done, so it says both."""
        got = self._output()
        how = ("ran out of time" if got.get("timeout") else "was stopped" if got.get("cancelled") else
               f"exit code {got['exit_code']}" if "exit_code" in got else self.state)
        return f"{self.id}, `{self.title}`, {how}, {self.elapsed:.0f}s"

    def _output(self) -> dict:
        got = self.call.result if isinstance(self.call.result, dict) else {}
        return got["result"] if isinstance(got.get("result"), dict) else got

    def tail(self) -> str:
        """The end of what it printed, or why it failed."""
        got, out = self._output(), []
        for name in ("stdout", "stderr", "error"):
            text = str(got.get(name) or "").strip()
            if text: out.append(f"{name}:\n" + (text if len(text) <= TAIL else f"[{len(text) - TAIL:,} characters before this]\n{text[-TAIL:]}"))
        return "\n".join(out)

    def full(self) -> dict:
        """brief plus the result, once there is one. A running job returns no
        result key at all rather than a null: absent and empty are different
        answers, and the model acts on the difference."""
        d = self.brief()
        if self.call.done: d["result"] = self.call.result
        return d


class Registry:
    """Every job this process has started, newest last."""

    def __init__(self):
        self._lock = threading.Lock()
        self._jobs: dict[str, Job] = {}
        self._seq = itertools.count(1)

    def start(self, name: str, args: dict, fn, token=None, owner: str = "", wake: bool = False) -> Job:
        """Launch fn on its own thread and hand the job back at once. The
        model-initiated door. `token` is the one fn watches, or `kill` stops nothing."""
        call = Call(fn, token)
        call.token.background = True
        return self.adopt(name, args, call.start(), owner, wake)

    def adopt(self, name: str, args: dict, call: Call, owner: str = "", wake: bool = False) -> Job:
        """Take over a call that is already running. The user-initiated door,
        and the reason Call carries its own box: the thread was started by the
        agent loop and keeps going without it."""
        call.token.background = True
        with self._lock:
            job = Job(f"bg_{next(self._seq)}", name, args or {}, call, time.monotonic(), owner, wake)
            self._jobs[job.id] = job
            self._trim()
        return job

    def _trim(self):
        """Caller holds the lock. Only finished jobs are ever dropped, oldest
        first: a running job has a live thread behind it and forgetting it
        would lose the only handle on that thread."""
        done = [j for j in self._jobs.values() if j.call.done]
        for j in done[:max(0, len(done) - MAX_KEPT)]: self._jobs.pop(j.id, None)

    def get(self, jid: str) -> Job | None:
        with self._lock: return self._jobs.get(jid)

    def list(self, state: str = None) -> list[Job]:
        with self._lock: jobs = list(self._jobs.values())
        return [j for j in jobs if not state or state == "all" or j.state == state]

    def running(self) -> list[Job]:
        return [j for j in self.list() if j.state in ("running", "killing")]

    def kill(self, jid: str) -> bool:
        """Ask, do not force: the token is cooperative, so a tool that watches it stops and
        one that does not runs to completion and is ignored. There is no way to kill a Python
        thread, and pretending otherwise would be a lie in the tool's output.
        """
        job = self.get(jid)
        if not job or job.call.done: return False
        job.wake = False
        job.call.token.cancel()
        return True

    def kill_all(self):
        for j in self.running(): j.call.token.cancel()

    def _unheard(self, owner: str = None) -> list[Job]:
        """Caller holds the lock."""
        return [j for j in self._jobs.values() if j.call.done and not j.reported and owner in (None, j.owner)]

    def newly_finished(self, owner: str = None) -> list[Job]:
        """Jobs that ended since the last time anyone asked, of one chat or of all. Marking
        them here rather than on read keeps the between-rounds notice to one mention per
        job."""
        with self._lock:
            out = self._unheard(owner)
            for j in out: j.reported = True
        return out

    def wakes(self, owner: str) -> bool:
        """Whether a job of this chat ended that is worth a turn of its own."""
        with self._lock: return any(j.wake for j in self._unheard(owner))

    def owed(self, owner: str) -> list[str]:
        """What is still running and starts a turn in this chat when it ends."""
        return [j.title for j in self.running() if j.wake and j.owner == owner]

    def kept(self, owner: str) -> tuple[str, list[str]]:
        """What a chat still knows of its jobs once it is compacted, and the titles of those that run.
        The calls that started them, with the ids, are in the part that goes."""
        mine = [j for j in reversed(self.list()) if j.owner == owner]
        running = [j for j in mine if not j.call.done]
        parts = []
        if running:
            lines = "\n".join(f"- {j.id}, running for {j.elapsed:.0f}s, `{j.command(KEPT_COMMAND)}`" + ("" if j.wake else ", read it with wait")
                              for j in running)
            parts.append("Running when this was written. Do not start one again, and do not sleep and check. One without a note starts a "
                         "turn by itself when it ends. If background(action=\"list\") does not have it, CuaCode was closed and it was "
                         f"stopped.\n\n{lines}")
        if ended := [j for j in mine if j.call.done][:KEPT_ENDED]:
            parts.append("Finished, newest first. background(action=\"output\", job=\"<id>\") has what one printed.\n\n"
                         + "\n".join(f"- {j.ended()}" for j in ended))
        return "\n\n".join(parts), [j.title for j in running]

    def news(self, owner: str) -> str:
        """What a turn starts with when a job of this chat ended, or ""."""
        done = self.newly_finished(owner)
        if not done: return ""
        # Frontends know such a turn by the first words.
        head = "Finished in the background: " + (done[0].title if len(done) == 1 else f"{len(done)} jobs")
        blocks = "\n\n".join(j.ended() + (f"\n{said}" if (said := j.tail()) else "") for j in done)
        return (f"{head}\n\n<background_jobs>\nThis started a turn by itself, and it is not a message from the user. Go on with "
                "the work it was for. background(action=\"output\", job=\"<id>\") has the whole output.\n\n"
                f"{blocks}\n</background_jobs>")


JOBS = Registry()
