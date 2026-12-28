"""The /goal of a conversation: the command, and what a turn does about it.

The goal is in the session's meta.json. It is `{"text", "since", "checks"}`, with `last` for what the
latest check found missing and `paused` for when it was paused. The texts for the models are in
`handler/agent/goal.py`.
"""
import time
from functools import partial

from handler.agent import goal, interrupt
from handler.faults import Refused

# After this many checks in a row with no tool call between them, the agent is stopped.
IDLE_CHECKS = 3

STILL_SET = "The goal is still set. Send a message to go on."


def spent(now: dict) -> str:
    """`Checked 2 times in 14m.` The time it was paused is not in `since`."""
    checks = now.get("checks", 0)
    seconds = (now.get("paused") or int(time.time())) - now.get("since", 0)
    hours, minutes = divmod(max(seconds, 0) // 60, 60)
    took = f"{hours}h {minutes:02d}m" if hours else f"{minutes}m"
    return f"Checked {checks} time{'' if checks == 1 else 's'} in {took}."


class Goals:
    def __init__(self, worker):
        self.worker = worker
        self.unread = []             # goals typed into this turn that the model has not read yet
        self.pausing = False         # /goal pause was typed into this turn, which has to end
        self.tell_paused = False     # the model has not been told yet that the goal is paused
        self.worked = False          # a tool ran since the last check
        self.idle = 0                # checks in a row with no tool call between them

    @property
    def now(self) -> dict: return self.worker.sess.goal

    def fields(self, checking: bool = False) -> dict:
        """The goal as a frontend gets it, empty when there is none."""
        return {**self.now, "checking": checking} if self.now else {}

    # ---- the command

    def command(self, arg: str) -> str:
        """Run `/goal arg` and return the notice for the person. It is "" when the goal goes to the
        model, because the note that goes with it is shown too."""
        if arg in ("clear", "pause", "resume"):
            if not self.now: raise Refused(f"There is no goal to {arg}")
            return getattr(self, f"_{arg}")()
        if arg: return self._set(arg)
        return self._status()

    def _set(self, text: str) -> str:
        self.pausing = self.tell_paused = False
        self.idle = 0
        self.worker.sess.set_goal({"text": text, "since": int(time.time()), "checks": 0})
        return ""

    def _clear(self) -> str:
        self.pausing = False
        self.worker.sess.set_goal()
        return "The goal is cleared"

    def _pause(self) -> str:
        if self.now.get("paused"): raise Refused("The goal is paused already. /goal resume goes on with it")
        self.pausing = self.tell_paused = True
        self.worker.sess.set_goal({**self.now, "paused": int(time.time())})
        return "The goal is paused. /goal resume goes on with it"

    def _resume(self) -> str:
        self.pausing = self.tell_paused = False
        self.idle = 0
        resumed, at = dict(self.now), int(time.time())
        paused = resumed.pop("paused", None) or at
        resumed["since"] = resumed.get("since", paused) + at - paused
        self.worker.sess.set_goal(resumed)
        return ""

    def _status(self) -> str:
        now = self.now
        if not now: return "There is no goal. Set one with /goal and what has to be true, such as /goal all tests pass"
        lines = [f"The goal is: {now['text']}", spent(now)]
        if now.get("last"): lines.append(f"Still missing at the last check: {now['last']}")
        if now.get("paused"): lines.append("It is paused. /goal resume goes on with it, and /goal clear ends it.")
        else: lines.append("/goal pause pauses it, and /goal clear ends it.")
        return "\n".join(lines)

    # ---- the conversation

    def opened(self) -> None:
        """A chat was opened from disk. Its goal is counted from now, not from before it was closed."""
        self.unread = []
        self.tell_paused = bool(self.now.get("paused"))
        if not self.now: return
        at = int(time.time())
        goal_now = {**self.now, "since": at, "checks": 0}
        if self.tell_paused: goal_now["paused"] = at
        self.worker.sess.meta["goal"] = goal_now

    def note(self, text: str) -> str:
        """What the model is told about the goal along with this message, or ""."""
        if self.tell_paused and self.now.get("paused"):
            self.tell_paused = False
            return goal.PAUSED
        return goal.mentioned(text, self.now.get("text", ""))

    # ---- the turn

    def begin_turn(self) -> None:
        self.worked, self.idle, self.pausing = False, 0, False

    def listen(self) -> None:
        """Run each /goal typed since the last look. One for the model waits in `unread`."""
        ipc = self.worker.ipc
        for message in getattr(ipc, "take_goals", list)():
            for_model, notices = self.worker.inline(message["text"])
            for notice, tone in notices:
                ipc.send("token", {"state": "notice", "token": notice, "tone": tone, "status": "running"})
            ipc.send("status", {"state": "goal", "goal": self.fields()})
            if for_model: self.unread.append({**message, "goal": self.now.get("text", "")})

    def steer(self) -> list:
        """What was typed since the last round, for the model. Nothing when the goal was paused: the
        turn ends then, and the messages start the next one."""
        self.listen()
        if self.pausing: return []
        unread, self.unread = self.unread, []
        return unread + self.worker.ipc.take_steer()

    def unfinished(self, stop):
        """generate() asks this when the model stops calling tools. Returns None to end the turn, or
        a note that starts another round."""
        self.listen()
        now = self.now
        if self.unread or not now or now.get("paused"): return self._unread_or_end()

        self.idle = 0 if self.worked else self.idle + 1
        self.worked = False
        yield {"type": "goal", "checking": True}
        got = self._check(now, stop)
        self.listen()
        if got is None or self.now is not now:
            # Stopped, or the person changed the goal during the check.
            yield {"type": "goal"}
            return self._unread_or_end()

        notice, tone = self._settle(now, got)
        yield {"type": "goal"}
        if not notice: return goal.unmet(now["text"], got["reason"])
        self.worker.sess.add_goal(notice, tone)
        yield {"type": "notice", "local": True, "tone": tone, "text": notice}
        return None

    def _unread_or_end(self):
        """"" starts a round in which the model reads a new goal. None ends the turn."""
        if self.unread and not self.pausing: return ""
        self.pausing = False
        return None

    def _check(self, now: dict, stop):
        """The checker's answer, or None when the person stopped it."""
        token = interrupt.Token()
        ctx = interrupt.ctx_with(self.worker.ctx, token)
        ask = partial(goal.check, now, self.worker.sess.records(), spent(now), ctx)
        state, got = interrupt.run(ask, stop=stop, token=token, label="checking the goal")
        return got if state == "done" else None

    def _settle(self, now: dict, got: dict) -> tuple[str, str]:
        """Keep the result of a check. Returns the notice that ends the turn and its tone, or "" when
        the agent has to continue."""
        sess, verdict, reason = self.worker.sess, got.get("verdict"), got.get("reason", "")
        if verdict == "met":
            sess.set_goal()
            return f"Goal met: {reason}", "good"
        checked = {**now, "checks": now.get("checks", 0) + 1}
        if reason: checked["last"] = reason
        sess.set_goal(checked)
        if verdict == "blocked":
            return (f"The goal needs you: {reason}\n"
                    "Reply to go on. You can also change the goal or drop a part of it, and /goal clear ends it."), "warn"
        if verdict != "not_met":
            return ("It could not be checked whether the goal is met, so the agent stopped. "
                    f"The error was: {got.get('error') or 'no answer'}\n{STILL_SET}"), "warn"
        if self.idle >= IDLE_CHECKS:
            return (f"Stopped, because {IDLE_CHECKS} checks in a row found that nothing had been done. "
                    f"Still missing: {reason}\n{STILL_SET}"), "warn"
        return "", ""
