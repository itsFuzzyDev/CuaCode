"""Inline commands: `/command arg` typed at the start of a message.

A message can open with one or more commands, and the worker routes them instead
of sending them to the model. Once a message has said anything else, a `/name` in
it is prose: "see /model docs and fix it" is about the word, and reading it as a
command set the model to `docs` and dropped the request.

Two classes. Blocking (`provider`, `model`, `vision`, `effort`) must run
before the request goes out, because the request would otherwise be built
against the setting the command changes; the result is shown and generation
waits for the next message. Parallel (`context`, `usage`) are read-only, and
the rest of the message still generates.

Dispatch lives in main.py, which holds the session and the config; this only
decides what in the text is a command and what a command needs.
"""
import re
from dataclasses import dataclass

from handler.agent.effort import LADDER

# The commands, in the order a menu should list them: name, description, and
# whether it must run before the request goes out. One not in BLOCKING is
# parallel by definition, and one not in this table is not a command at all,
# it is a path, a URL, or prose with a slash in it. The description is what the
# frontend's `/` menu shows, so a command added here reaches the parser and the
# menu in the same edit.
COMMANDS = (
    ("provider", "Switch the provider", True),
    ("model",    "Switch the model", True),
    ("vision",   "Choose which provider reads images", True),
    ("effort",   "Set how hard it thinks: off, low, medium, high or max", True),
    ("cwd",      "Change the folder it works in", True),
    ("goal",     "Keep working until something is true, such as: all tests pass. Or pause, resume, status, clear", True),
    ("compact",  "Summarize older messages to free up context, or set when that happens", True),
    ("context",  "Show what is using the context", False),
    ("usage",    "Show the tokens your chats have used", False),
    ("version",  "Show the version", False),
)

# The old spelling, kept working and kept out of the menu. A command someone has
# in their fingers should go on working; a menu listing two names for one thing is
# a menu asking a question that has no answer.
ALIASES = {"compress": "compact"}

# A command whose argument is a **path** rather than a word. `/cwd /home/me/work`
# is the plain way to say it, and `/`, `~` and `..` are exactly what the word rule
# below refuses -- so these read the argument as a path, quoted when it has a
# space in it, and every other command keeps the word rule.
PATHS = frozenset({"cwd"})

# Words after /goal that are not a goal. "/goal done" ends the goal and does not set one called done.
GOAL_WORDS = {
    **dict.fromkeys(("clear", "stop", "off", "none", "reset", "cancel", "end", "done", "finish", "finished",
                     "waive", "waived"), "clear"),
    "pause": "pause",
    "resume": "resume", "continue": "resume",
    "status": "", "show": "",
}

# `/goal`, or `goal:` with words after it. Lower case only, because a pasted brief often starts with
# "Goal:". `composer::goal` in clovi lights up the same words.
_GOAL = re.compile(r"/goal(?=\s|$)|goal:(?=\s+\S)")

# Said after the argument, the choice is for this chat and no other: `/model x -s`.
THIS_CHAT = "-s"
SCOPED = frozenset({"provider", "model", "vision", "effort"})

_ALL = frozenset(name for name, _, _ in COMMANDS) | frozenset(ALIASES)
_BLOCKING = frozenset(name for name, _, blocking in COMMANDS if blocking) | frozenset(ALIASES)


def _argument(text: str, k: int) -> tuple[str, int]:
    """The argument starting at `k`, and where it ends.

    One token, or a quoted one when a path has a space in it: a path is not a
    word, and the quote is the only way to say where it stops.
    """
    n = len(text)
    if text[k] in "\"'":
        end = text.find(text[k], k + 1)
        if end != -1:
            return text[k + 1:end], end + 1
    end = k
    while end < n and not text[end].isspace():
        end += 1
    return text[k:end], end


def scoped(arg: str) -> tuple[str, bool]:
    """A command's argument, and whether it was only meant for this chat."""
    head, _, last = arg.rpartition(" ")
    return (head, True) if last == THIS_CHAT else (arg, False)


def listing() -> list:
    """Every inline command, for a frontend drawing a `/` menu."""
    out = []
    for name, desc, _ in COMMANDS:
        row = {"name": name, "description": desc}
        if old := [a for a, to in ALIASES.items() if to == name]: row["aliases"] = old
        # The values it takes, when they are a fixed few a menu can offer.
        if name == "effort": row["choices"] = list(LADDER)
        out.append(row)
    return out


@dataclass
class Result:
    blocking: list          # [(name, arg)] must run before the model starts
    parallel: list         # [(name, arg)] can ride beside generation
    text: str              # the message minus its command tokens


def parse(text: str) -> Result:
    """Pull the `/command arg` run off the front of `text`.

    A command is a `/` that opens a word followed by a known name and an
    optional argument, with nothing but other commands before it; every other
    slash is left alone. The residue, prose and any unknown `/word`, comes back
    as `text`, so a parallel command leaves its message intact for the model. `cwd`'s argument is a path and takes the
    characters a word refuses (`/cwd /home/me/work`).

    `/goal` takes the whole rest of the message. Setting or resuming a goal is parallel, because the
    model gets the message too. Asking for it, pausing it and clearing it are blocking.
    """
    blocking, parallel, out = [], [], []
    i, n = 0, len(text or "")
    prose = False
    while i < n:
        c = text[i]
        if not prose and (i == 0 or text[i - 1].isspace()) and (said := _GOAL.match(text, i)):
            arg = text[said.end():].strip()
            arg = GOAL_WORDS.get(arg.lower(), arg)
            if arg in ("", "clear", "pause"): blocking.append(("goal", arg))
            else:
                parallel.append(("goal", arg))
                out.append(text[i:])
            break
        if not prose and c == "/" and (i == 0 or text[i - 1].isspace()) and i + 1 < n and text[i + 1].isalpha():
            # The name is the longest run of letters after the slash; a word
            # glued to it (providerfr) is not a command, so the next char must
            # be a break.
            j = i + 1
            while j < n and text[j].isalpha():
                j += 1
            name = ALIASES.get(text[i + 1:j], text[i + 1:j])
            if name in _ALL and (j >= n or text[j].isspace()):
                k = j
                arg = ""
                # Only blocking commands take an argument (/provider fr);
                # context and usage read nothing, so anything after is prose.
                if name in _BLOCKING:
                    while k < n and text[k].isspace():
                        k += 1
                    if k < n and (name in PATHS or text[k].isalnum() or text[k] in "._:"):
                        arg, k = _argument(text, k)
                        # Handed on with the argument, for `scoped` to take off again.
                        rest = text[k:].lstrip()
                        if name in SCOPED and rest.split(None, 1)[:1] == [THIS_CHAT]:
                            arg, k = f"{arg} {THIS_CHAT}", n - len(rest) + len(THIS_CHAT)
                (blocking if name in _BLOCKING else parallel).append((name, arg))
                i = k
                continue
        prose = prose or not c.isspace()
        out.append(c)
        i += 1
    return Result(blocking=blocking, parallel=parallel, text="".join(out))


if __name__ == "__main__":
    # One runnable check: the smallest thing that fails if the parser breaks.
    def names(res):
        return [(n, a) for n, a in res.blocking] + [(n, a) for n, a in res.parallel]

    # The menu is not a second copy of the table: every command the parser
    # knows is one the frontend can list. An alias is the exception -- it is
    # kept working and kept out of the menu on purpose.
    assert {c["name"] for c in listing()} == {name for name, _, _ in COMMANDS}
    assert all(c["description"] for c in listing())

    # Only the front of a message is a command. In the middle it is a word, and
    # the message goes to the model exactly as typed.
    for said in ("see /model docs and fix it", "how does /usage count?", "a\n/compact"):
        r = parse(said)
        assert names(r) == [] and r.text == said, (said, r)
    r = parse(" /effort high /provider fr explain X")
    assert names(r) == [("effort", "high"), ("provider", "fr")] and r.text.strip() == "explain X", r
    r = parse("/model gpt-5 -s /effort high")
    assert names(r) == [("model", "gpt-5 -s"), ("effort", "high")] and r.text.strip() == "", r
    assert scoped("gpt-5 -s") == ("gpt-5", True) and scoped("gpt-5") == ("gpt-5", False)
    # One that starts with it is another word, and `/cwd` takes no such thing.
    assert names(parse("/model gpt-5 -sx")) == [("model", "gpt-5")]
    assert names(parse("/cwd /tmp -s")) == [("cwd", "/tmp")]
    assert names(parse("/context")) == [("context", "")]
    assert names(parse("/usage plus rest")) == [("usage", "")] and "rest" in parse("/usage plus rest").text
    # A slash glued to a word, a path, or an unknown name is prose.
    assert names(parse("a /providerfr /etc/passwd /nope")) == []
    assert parse("").text == ""
    # A path is an argument, not a word: `/`, `~` and `..` all start one, and a
    # path with a space is quoted. Nothing of it is left as prose.
    for typed, want in [("/cwd /home/me/work", "/home/me/work"),
                        ("/cwd ~/work", "~/work"),
                        ("/cwd ../there", "../there"),
                        ("/cwd \"/home/my work\"", "/home/my work")]:
        r = parse(typed)
        assert names(r) == [("cwd", want)], (typed, names(r))
        assert r.text == "", (typed, r.text)
    r = parse("/goal every test passes,\nand /usage is prose -s")
    assert r.blocking == [] and r.parallel == [("goal", "every test passes,\nand /usage is prose -s")], r
    assert r.text == "/goal every test passes,\nand /usage is prose -s", r
    assert [parse(t).blocking for t in ("/goal", "/goal  Stop ")] == [[("goal", "")], [("goal", "clear")]]
    assert parse("/goal stop the server leaking").parallel and names(parse("my /goal is this")) == []
    print("inline parse ok")
