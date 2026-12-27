"""The answer when the launcher is handed a name it does not know.

`cuacode schulder` used to stop at `no such frontend`, which says the name was
wrong and nothing about what was right. The command it meant and the list of
real ones both took a second command to find. Here the name is matched against
the table `run.sh` built, the nearest real one is offered, and when somebody is
at the keyboard the list opens under the error as a menu with that name already
under the cursor, so a typo costs one keystroke instead of a retype.

The table arrives in `CUACODE_COMMANDS`, one `name<TAB>what it is` per line, and
is never rebuilt here: `run.sh` is what knows which frontends the manifests
build, and a second copy of that list in Python goes stale the next time a crate
is added. stdout is left empty, so nothing that reads this command's output
mistakes a diagnostic for a result.
"""
import os, select, shutil, sys

# Close enough to be a misspelling of that name rather than a word that merely
# shares letters with one. Every misspelling worth guessing at lands at or under
# this (`schulder` is the worst of them, at 0.33) and a name that is not a
# misspelling of anything lands at 0.6 and up.
GUESS = 0.34

VOWELS = set("aeiouy")


def apart(a: str, b: str) -> int:
    """Single-letter edits to turn one into the other, a swap counting as one.

    A swap is the mistake a fast typist makes most -- `lsit` for `list` -- and it
    is one keystroke to a hand and two to this algorithm unless it says so.
    """
    prev2 = None
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i] + [0] * len(b)
        for j, cb in enumerate(b, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb))
            if prev2 is not None and i > 1 and j > 1 and ca == b[j - 2] and a[i - 2] == cb:
                cur[j] = min(cur[j], prev2[j - 2] + 1)
        prev2, prev = prev, cur
    return prev[-1]


def _ratio(a: str, b: str) -> float:
    longest = max(len(a), len(b))
    return apart(a, b) / longest if longest else 0.0


def _novowel(word: str) -> str:
    return "".join(c for c in word if c not in VOWELS)


def distance(typed: str, real: str) -> float:
    """How unlike two command names are, 0 being the same word.

    Two ways people miss these names are worth forgiving: dropping the dashes of
    a flag (`usag` for `--usage`), and spelling it the way it sounds. `schulder`
    is four edits from `schedule` letter for letter and two with the vowels out,
    which is what makes that misspelling worth guessing at rather than listing.
    """
    typed, real = typed.lstrip("-").lower(), real.lstrip("-").lower()
    out = _ratio(typed, real)
    # Only once there is a word to hear: `quik` without its vowels is `qk`, and
    # two letters in common say nothing about what was meant.
    if min(len(typed), len(real)) >= 4:
        out = min(out, _ratio(_novowel(typed), _novowel(real)))
    return out


def nearest(typed: str, names) -> str | None:
    """The real name `typed` was probably reaching for, or None when nothing is close."""
    names = list(names)
    if not names:
        return None
    bare = typed.lstrip("-").lower()
    # A name somebody stopped halfway through typing is a choice, not a
    # near-miss, so the prefix answers before the distance does: `doc` is
    # `doctor` however far the letters after it are.
    if len(bare) >= 2:
        for name in names:
            if name.lstrip("-").lower().startswith(bare):
                return name
    score, best = min((distance(typed, n), n) for n in names)
    return best if score <= GUESS else None


def table(text: str) -> list[tuple[str, str]]:
    """`CUACODE_COMMANDS` read back into (name, what it is), in the order it was written."""
    rows = []
    for line in text.splitlines():
        if line.strip():
            name, _, about = line.partition("\t")
            rows.append((name.strip(), about.strip()))
    return rows


def paint(rows, chosen: int, width: int, color: bool = True) -> list[str]:
    """One frame of the list: a name, what it is, and the cursor's row inverted.

    Padded to the longest row rather than to the terminal, because a highlight
    running the full width of the window reads as a band rather than as a cursor.
    """
    if not rows:
        return []
    gutter = max(len(name) for name, _ in rows)
    body = [f"  {name:<{gutter}}  {about}"[:width] for name, about in rows]
    if not color:
        return body
    span = max(len(line) for line in body)
    return ["\x1b[7m" + line.ljust(span) + "\x1b[0m" if i == chosen else line
            for i, line in enumerate(body)]


FOOT = "  arrows to move, enter to run, esc to close"


def _key(fd: int) -> str:
    """One press as a word. An arrow arrives as three bytes and is read as one key."""
    first = os.read(fd, 1)
    if first != b"\x1b":
        return _named(first)
    # An escape on its own is a cancel; one followed by `[A` or `OA` is up. The
    # timeout is what tells them apart, and it has to be short enough that a
    # cancel does not feel like a pause.
    ready, _, _ = select.select([fd], [], [], 0.02)
    if not ready:
        return "esc"
    rest = os.read(fd, 2).decode("latin-1", "replace")
    return {"[A": "up", "OA": "up", "[B": "down", "OB": "down",
            "[H": "home", "OH": "home", "[F": "end", "OF": "end"}.get(rest, "esc")


def _named(raw: bytes) -> str:
    ch = raw.decode("latin-1", "replace")
    if ch in ("\r", "\n"):
        return "enter"
    if ch == "\x03":
        return "esc"          # ctrl-c: leave, the same as escape
    return ch


def menu(rows, chosen: int, err) -> int | None:
    """Scroll the list until a row is picked; None when the person leaves.

    Drawn by hand instead of with curses: this is six lines and a library would
    take the whole screen to show them, wiping the error that explains why the
    list is up in the first place.

    Picking erases the list before returning, so it is a thing that was there
    while a choice was being made and not a thing left in the scrollback above
    whatever the choice printed. Leaving keeps it: the list is the answer to a
    name nobody knows, and a person who escaped has nowhere else to read it.
    """
    import termios, tty  # noqa: PLC0415 - POSIX only, and this is the one path that needs them

    fd = sys.stdin.fileno()
    saved = termios.tcgetattr(fd)
    width = shutil.get_terminal_size((80, 24)).columns
    color = not os.environ.get("NO_COLOR")
    block = len(rows) + 1          # the rows and the line of keys under them

    def draw(first):
        if not first:
            err.write(f"\x1b[{block}A")
        for line in paint(rows, chosen, width, color) + [FOOT]:
            err.write("\r\x1b[2K" + line + "\n")
        err.flush()

    def erase():
        err.write(f"\x1b[{block}A")
        for _ in range(block):
            err.write("\r\x1b[2K\n")
        err.write(f"\x1b[{block}A")   # back to where the list began, for what runs next
        err.flush()

    tty.setcbreak(fd)
    err.write("\x1b[?25l")     # the cursor belongs to the menu, not to a line of it
    try:
        draw(True)
        while True:
            key = _key(fd)
            if key in ("up", "k"):
                chosen = max(0, chosen - 1)
            elif key in ("down", "j"):
                chosen = min(len(rows) - 1, chosen + 1)
            elif key == "home":
                chosen = 0
            elif key == "end":
                chosen = len(rows) - 1
            elif key == "enter":
                erase()
                return chosen
            elif key == "esc":
                return None
            else:
                continue        # a key that means nothing here is not a reason to redraw
            draw(False)
    except KeyboardInterrupt:
        return None             # ctrl-c leaves, the same as escape, and without a traceback
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, saved)
        err.write("\x1b[?25h")
        err.flush()


def cli(argv: list[str]) -> int:
    """`python3 -m handler.launcher <name> [args...]`, the table in the environment.

    When it is a person at a terminal and the list fits, the answer is a menu and
    the chosen command replaces this process, so a typo ends in the thing it meant
    to run with the terminal it was run from. Everywhere else the answer is the
    message, the suggestion and the list, and the exit is a usage error.
    """
    rows = table(os.environ.get("CUACODE_COMMANDS", ""))
    launcher = os.environ.get("CUACODE_RUN", "")
    typed = argv[0] if argv else ""
    err = sys.stderr
    size = shutil.get_terminal_size((80, 24))

    print(f"cuacode: there is no command called '{typed}'", file=err)
    guess = nearest(typed, [name for name, _ in rows])
    if guess:
        print(f"         Did you mean '{guess}'? {dict(rows).get(guess, '')}".rstrip(), file=err)
    print(file=err)
    err.flush()

    # A menu wants somebody at the keyboard, a window tall enough to hold the
    # list, and the launcher on the other end to run what is picked. Short of
    # all three the list is printed instead, and one choice is never made for
    # them: a typo is a question, not an instruction.
    tall = size.lines > len(rows) + 5
    if rows and launcher and tall and _interactive():
        start = next((i for i, (name, _) in enumerate(rows) if name == guess), 0)
        picked = menu(rows, start, err)
        if picked is not None:
            os.execv(launcher, [launcher, rows[picked][0], *argv[1:]])
        return 2

    for line in paint(rows, -1, size.columns, color=False):
        print(line, file=err)
    return 2


def _interactive() -> bool:
    return sys.stderr.isatty() and sys.stdin.isatty() and os.environ.get("TERM") != "dumb"


if __name__ == "__main__":
    sys.exit(cli(sys.argv[1:]))
