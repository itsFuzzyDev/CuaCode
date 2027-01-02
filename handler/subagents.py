"""What the person has set about subagents, and what the agent is told of it.

A subagent here is a child: an agent in a chat of its own (`handler/children.py`). The settings are
`subagents` in config.json and are the same in every chat. The system prompt and the tool describe
the first choice of each, so a chat hears of them only once somebody has chosen something else.
"""
import re
import threading
from pathlib import Path

from handler import config, mentions
from handler.agent import providers
from handler.agent.effort import LADDER
from handler.session import store

# What there is to choose from, in the order they go round. The first is what a setting is until
# somebody changes it. `maximum` is how many the person wants running at the same time, and 0 is as
# many as there is work for. The agent is told, and nothing stops it from starting more.
CHOICES = {"maximum": (4, 6, 8, 12, 16, 0, 1, 2, 3), "use": ("balanced", "often", "most", "asked")}

# The permission modes the person can give them. "" is the mode of the chat that starts them. There is
# no `off`: a subagent in a chat that never asks still asks about what it cannot undo.
MODES = ("", "ask", "auto", "bypass")

_USE = {
    "balanced": "Start one when it helps, as <delegation> in your instructions says.",
    "often": ("Use them often. Before you begin a task, look for parts that can be done side by side, and start a "
              "child for each. Do the part that the others need first yourself."),
    "most": ("Use them as much as you can. Plan the task, then give away every part that can be given away. When a "
             "part is done, have another child check it. Only do yourself what takes one or two calls."),
    "asked": ("Only start one when the user asks. If one would help a lot, say so and let the user decide."),
}

# "subagents", "sub-agent", "child agents". Not inside a longer word or a path. `composer::named` in
# clovi lights up the same words. The tests of both read `rust/fixtures/subagents.json`.
_NAMED = re.compile(r"(?<![\w\-/\\])(?:sub[ -]?|child[ -])agents?(?![\w\-/\\]|\.\w|['\u2019]\w)", re.I)

HEAD = "Subagents mentioned"
_DO = """Those are the children that the child tool starts. Use them, also
where you would have done the work yourself, and start as many as the user says. Start them first. Do not
look into the task yourself before that, because that is work for them too. If they ask you not to use
subagents, do not. If they only ask a question about subagents, answer it."""
_MENTIONED = f"""{HEAD}

<subagents>
The user's message mentions subagents. {_DO}
</subagents>"""
_BEFORE = f"""{HEAD} in the last message

<subagents>
The user's last message mentions subagents, and this one has the task. {_DO}
</subagents>"""

_lock = threading.Lock()


def _kept(cfg: dict) -> dict:
    kept = cfg.get("subagents")
    return kept if isinstance(kept, dict) else {}


def read() -> dict:
    """Both settings. One that is missing or is not a choice is as it was at first."""
    kept = _kept(config.current())
    return {k: kept[k] if kept.get(k) in all_ else all_[0] for k, all_ in CHOICES.items()}


def mode() -> str:
    """The permission mode the person gave them, or "" for that of the chat. Anything else in the
    file is `ask`."""
    kept = _kept(config.current()).get("permission") or ""
    return kept if kept in MODES else "ask"


def mode_under(chats: str, chosen: str = None) -> str:
    """The most that a subagent is allowed without asking, in a chat with this mode."""
    most = (mode() if chosen is None else chosen) or chats
    return "bypass" if most == "off" else most


def set_mode(chosen: str):
    if chosen not in MODES: raise ValueError(f"Subagents cannot have the permission mode {chosen}. Choose default, ask, auto or bypass.")
    with _lock:
        cfg = config.load()
        config.save({**cfg, "subagents": {**_kept(cfg), "permission": chosen}})


def picks() -> list[dict]:
    """The models the person listed for subagents, each with every key of `config.NO_MODEL`.
    A line without a model is left out, and so is an effort that is no level."""
    rows = _kept(config.current()).get("models")
    rows = [{k: " ".join(str(row.get(k) or "").split()) for k in config.NO_MODEL}
            for row in (rows if isinstance(rows, list) else []) if isinstance(row, dict)]
    return [{**row, "effort": row["effort"] if row["effort"] in LADDER else ""} for row in rows if row["model"]]


def set_pick(line: int | None, fields: dict, remove: bool = False):
    """Change what `fields` names on one line of that list, or remove the line. None adds one."""
    with _lock:
        rows = picks()
        if line is None: rows.append(dict(config.NO_MODEL))
        elif not isinstance(line, int) or not 0 <= line < len(rows): raise ValueError("That model is not in the list any more.")
        at = len(rows) - 1 if line is None else line
        if remove: del rows[at]
        else:
            row = rows[at] = {**rows[at], **{k: str(v or "").strip() for k, v in fields.items() if k in config.NO_MODEL}}
            if not row["model"]: raise ValueError("Choose a model first.")
            if row["provider"]: providers.get(row["provider"])
            config.check_effort(row["effort"])
        cfg = config.load()
        # The blank line comes back with the last one gone, for whoever opens the file.
        config.save({**cfg, "subagents": {**_kept(cfg), "models": rows or [dict(config.NO_MODEL)]}})


def step(key: str):
    """Turn one of them on to its next choice."""
    if key not in CHOICES: raise ValueError(f"There is no setting called {key!r}.")
    with _lock:
        now, all_ = read(), CHOICES[key]
        now[key] = all_[(all_.index(now[key]) + 1) % len(all_)]
        cfg = config.load()
        config.save({**cfg, "subagents": {**_kept(cfg), **now}})


def mentioned(text: str) -> str:
    """The note for a message that names them, or "". Words the person quotes are not theirs."""
    own = "\n".join(line for line in (text or "").splitlines() if not line.startswith(">"))
    return _MENTIONED if _NAMED.search(own) else ""


def note(text: str, records: list[dict]) -> str:
    """The same for a message that starts a turn, which can be the task for the one before it."""
    return mentioned(text) or (_BEFORE if mentions.waits(records, HEAD) else "")


def _line(row: dict) -> str:
    named = ", ".join(f"{k} {row[k]}" for k in ("provider", "model", "effort") if row[k])
    return f"  - {named}" + (f": {row['for']}" if row["for"] else "")


def _as_at_first() -> bool:
    return not picks() and read() == {k: all_[0] for k, all_ in CHOICES.items()}


def _said() -> str:
    now, rows = read(), picks()
    most = now["maximum"]
    many = (f"Try not to have more than {most} running at the same time. The user recommends that number. You can go "
            "over it when the task needs it." if most else "Run as many at the same time as there is work for.")
    lines = [f"- {_USE[now['use']]}", f"- {many}"]
    if rows:
        lines += ["- The user chose these models for some kinds of work. When a task fits one, give spawn what its line "
                  "names. Otherwise leave them out, and the child uses yours.", *map(_line, rows)]
    return ("Subagent settings\n\n<subagent_settings>\n"
            "The user has set how you use subagents, the children that the child tool starts. If a message asks for "
            "something else, do what the message says.\n" + "\n".join(lines) + "\n</subagent_settings>")


def changed(messages: list) -> str:
    """The settings, when they are not what this chat was last told, or "". Looking in the chat
    itself is what has it told again after a compaction."""
    note = _said()
    for message in reversed(messages):
        if message.get("role") != "user": continue
        content = message.get("content")
        texts = [content] if isinstance(content, str) else [part.get("text") for part in content or [] if isinstance(part, dict)]
        told = [text for text in texts if isinstance(text, str) and "<subagent_settings>" in text]
        if told: return "" if note in told[-1] else note
    return "" if _as_at_first() else note


# How many of a chat's subagents a compaction lists.
KEPT_MOST = 12
_ENDED = {"done": "finished", "failed": "failed", "cancelled": "was stopped"}


def kept(spoken: list[str], still: list[str], folder) -> tuple[str, list[str]]:
    """What a chat still knows about subagents once it is compacted, and the titles of those it has.
    The settings are in it because a turn can go on for a hundred rounds after a compaction, and
    `changed` only tells them with the next message."""
    parts = [] if _as_at_first() else [_said()]
    if said := mentions.carried(spoken, still, _NAMED, "subagents"): parts.append(said)
    # Each as its latest task has it, newest first. The person's own are not the agent's to write to.
    last = {}
    for t in store.read_json(Path(folder) / "children.json").get("tasks") or []:
        if t.get("priority"): continue
        last.pop(t.get("child_id"), None)
        last[t.get("child_id")] = t
    mine = list(reversed(last.values()))[:KEPT_MOST]
    if mine:
        parts.append("The children you started, newest first. Send more work to one if it builds on what that one did.\n\n"
                     + "\n".join(f"- {t.get('title')}, child_id {t.get('child_id')}, {_ENDED.get(t.get('state'), 'not finished yet')}" for t in mine))
    return "\n\n".join(parts), [str(t.get("title")) for t in mine]
