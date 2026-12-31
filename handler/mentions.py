"""What the user names in a message, computer use or subagents, and whether the agent gets to it.

The note for it stands beside the message. That was not enough in two cases, seen in a real chat. A
message can name it before there is a task, and a model does not connect the note to the message that
has one. And a model can put it off to look into the task first, and never come back to it.
"""

# After this many rounds of calls without it the agent is reminded, and again after as many more, up
# to so many times. It can put off the first one too.
PATIENCE, REMINDERS = 2, 3

_UNUSED = {
    "<subagents>": (lambda call: call.name == "child", """Subagents not used yet

<reminder>
The user mentioned subagents, and you have not started one. Start them in your next step, with what you
know so far, and give each a part of the work that is left. What you still have to find out is work for
them. Go on without them only if the user said not to use them, or only has a question about them.
</reminder>"""),
    "<computer_use>": (lambda call: call.name in ("app_open", "look", "act"), """Computer use not used yet

<reminder>
The user mentioned computer use, and you have not opened an app. Open the one for this task in your next
step and go on there. For a website that is their browser. Go on without it only if the user said not to
use apps, only has a question about computer use, or no app can do any part of this.
</reminder>"""),
}


def waits(records: list[dict], head: str) -> bool:
    """Whether the message before the newest one got the note that begins with `head`, and nothing
    was done with it. A note that this put there has another head, so it is said once."""
    newest = True
    for record in reversed(records):
        kind = record.get("t")
        if newest:
            newest = kind != "user" or bool(record.get("note"))
        elif kind in ("user", "tool") or record.get("calls"):
            return False
        elif kind == "recall" and (record.get("text") or "").startswith(head + "\n"):
            return True
    return False


class Unused:
    """What was named in this turn and has not been used, with the rounds since."""

    def __init__(self, told):
        self._rounds = {}
        self.hear(told)

    def hear(self, told):
        """`told` is a message to the model with the notes beside it, in the shape of any provider."""
        self._rounds.update({tag: 0 for tag in _UNUSED if tag in str(told)})

    def after(self, calls: list) -> str:
        """The reminder that is due once these calls were made, or ""."""
        due = []
        for tag, rounds in list(self._rounds.items()):
            uses, reminder = _UNUSED[tag]
            self._rounds[tag] = rounds = rounds + 1
            used = any(uses(call) for call in calls)
            if not used and rounds % PATIENCE == 0: due.append(reminder)
            if used or rounds >= PATIENCE * REMINDERS: del self._rounds[tag]
        return "\n\n".join(due)
