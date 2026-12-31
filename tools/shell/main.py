import os, platform, re, signal, subprocess, threading, time
from pathlib import Path

from tools import _window
from handler import apps, faults
from handler.agent import ephemeral
from tools._safety import shell as safety


# What fills {opening_apps} in Description.md. On a Mac an app stays where it comes up. Elsewhere
# the agent and its apps share the screen side by side.
_OPENING_APPS = """If a command starts a GUI app, the app is placed on the right of the screen and listed under
opened_apps. Use app_open when opening the app is all you want."""
_OPENING_APPS_MAC = """To open an app, use app_open, which keeps the user's own app in front. A command such as `open`
brings the new app to the front, unless you pass -g."""


def describe(body: str) -> str:
    return body.replace("{opening_apps}", _OPENING_APPS_MAC if platform.system() == "Darwin" else _OPENING_APPS)


def irreversible(args: dict) -> str:
    """Why bypass mode must not wave this command through, or "".

    The same answer `safe` gives, for the opposite question: bypass asks nothing
    at all, so this is then the only thing between the user and the machine. A
    floor, not a screen -- see tools/_safety/shell.py.
    """
    return safety.destructive(str(args.get("command") or ""))


def runs_in(args: dict, ctx) -> str:
    """The directory this command would run in, which differs from the chat's own after a `cd`."""
    return os.path.expanduser(str(args.get("cwd") or "")) or _cwd or _start_dir(ctx)


def person_only(args: dict, ctx) -> str:
    """Why only the user may approve this command, or ""."""
    return safety.person_only(str(args.get("command") or ""), runs_in(args, ctx))

def rule(args: dict, ctx) -> tuple:
    """What auto mode does with this command without a model."""
    return safety.rule(str(args.get("command") or ""))


def brief(result: dict) -> dict:
    """The row says how much came back, not what it said.

    The output is in the conversation already, where the model reads it, and a
    build log on the wire is a build log in a frame. `bytes` is the fact a person
    wants from it: a command that printed nothing and one that printed forty
    lines are different rows.
    """
    r = result.get("result")
    if not isinstance(r, dict): return result
    row = {k: v for k, v in r.items() if k not in ("stdout", "stderr")}
    row["bytes"] = len(r.get("stdout") or "") + len(r.get("stderr") or "")
    return {"result": row}

OUT_CAP = 20_000        # chars per stream
DEFAULT_TIMEOUT = 30
# The loop watches this call from another thread, so this is only how long a
# command may be wrong before it is cut off, not how long the app is deaf.
MAX_TIMEOUT = 600
# Nobody waits for a command in the background, so it has the time that a build or a CI run takes.
BACKGROUND_TIMEOUT, BACKGROUND_MOST = 3600, 6 * 3600
MARK = "<<cuacode-cwd>>"

WINDOWS = platform.system() == "Windows"

# A child that gets no console of the frontend's, and why that is not tidiness.
#
# The console's input mode belongs to the *console*, not to a process. Every
# program attached to it can SetConsoleMode on it, and that mode decides what the
# next reader receives: with ENABLE_VIRTUAL_TERMINAL_INPUT set the console stops
# handing back mouse records and starts encoding input as escape sequences -- so a
# pointer crossing the window arrives as a run of characters
# (`ESC [ < b ; x ; y M`) that a TUI reading keys types straight into its message
# box, and the keyboard's own keys stop matching any binding. That is one process,
# not the terminal: measured on this machine, `0x0098` (WINDOW|MOUSE|EXTENDED, the
# mode the frontend sets) became `0x0298` when a grandchild of this tool set VT
# input, and stayed that way after it exited.
#
# DEVNULL on the three streams does not prevent it: that only redirects stdio, and
# the console stays attached, so CONIN$ still opens and still answers.
# CREATE_NO_WINDOW is the part that takes the console away -- a child launched
# with it has none to open, and a probe that sets VT input in the parent's console
# fails there instead of succeeding. Verified for CREATE_NO_WINDOW,
# DETACHED_PROCESS and CREATE_NEW_CONSOLE; this is the one that leaves an ordinary
# command's own streams exactly as they were.
#
# ponytail: a command that genuinely wants a console of its own (an interactive
# TUI the agent was asked to drive) has to allocate one, and that is app_open's
# job rather than a shell command's -- its DETACHED_PROCESS already says so.
CREATE_NO_WINDOW = 0x08000000
QUIET = {"creationflags": CREATE_NO_WINDOW} if WINDOWS else {}

# Survives between calls: `cd` in one command still holds for the next, which
# is what the model assumes a shell does. Resolved on first use, because the
# frontend only reports its terminal after the worker is up.
_cwd = None

def _start_dir(ctx) -> str:
    """The directory the user launched from, when there is one.

    Not the worker's own cwd: that is wherever the frontend process happened to
    be, which for a GUI launch is / or an app bundle. A frontend with no
    meaningful directory sends none, and home is the honest answer there.
    """
    d = (ctx or {}).get("cwd") if hasattr(ctx, "get") else None
    if d and Path(d).is_dir(): return str(Path(d).resolve())
    return str(Path.home())

def _argv(command: str) -> list[str]:
    """The command, plus a trailer that reports where it left off.

    The status is saved before the trailer runs and restored after it, or the
    printf would be the last command in the shell and every failure would come
    back as a success. A login shell, because launched from an app bundle the
    worker inherits a bare PATH.
    """
    if WINDOWS:
        # -NonInteractive, and the console handed nothing: without them, anything
        # that prompts writes its prompt to CONOUT$ -- the terminal the TUI is
        # drawing in -- while stdout is a pipe nobody is watching. A missing
        # mandatory parameter (an empty `Write-Output`, a bare `Remove-Item`)
        # then paints "Supply values for the following parameters" straight over
        # the composer, in the middle of the input box, and leaves it there.
        # Refusing to prompt turns that into an error on stderr instead.
        return ["powershell", "-NoProfile", "-NonInteractive", "-Command",
                f"{command}\n$__rc = $LASTEXITCODE; if ($null -eq $__rc) {{ $__rc = if ($?) {{ 0 }} else {{ 1 }} }}\n"
                f"Write-Output \"{MARK}$($PWD.Path)\"\nexit $__rc"]
    return [os.environ.get("SHELL") or "/bin/sh", "-lc",
            f"{command}\n__rc=$?; printf '\\n%s%s' '{MARK}' \"$PWD\"; exit $__rc"]

def _split_cwd(out: str) -> tuple[str, str | None]:
    """Take the trailer back off: absent whenever the command ended the shell
    itself, and then the directory is left where it was."""
    i = out.rfind(MARK)
    if i < 0: return out, None
    return out[:i].rstrip("\n"), out[i + len(MARK):].strip()

def _cap(s: str) -> tuple[str, bool]:
    """Head and tail both: a failing build puts the reason at the end and the
    context at the start, and keeping only one loses the failure."""
    if len(s) <= OUT_CAP: return s, False
    head, tail = s[:OUT_CAP * 2 // 3], s[-OUT_CAP // 3:]
    return f"{head}\n... [{len(s) - len(head) - len(tail)} chars omitted] ...\n{tail}", True

def _kill(proc):
    """The whole process group. Killing just the shell orphans whatever it
    spawned, which holds our pipe open and hangs the read."""
    try:
        if WINDOWS:
            # Windows has no process-group signal here. taskkill /T walks the
            # child tree, so a timeout or cancel does not leave a build holding
            # the stdout pipe open after its PowerShell parent is gone.
            subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                           stderr=subprocess.DEVNULL, timeout=5, **QUIET)
            if proc.poll() is None: proc.kill()
        else: os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
    except (ProcessLookupError, PermissionError, OSError, subprocess.TimeoutExpired):
        proc.kill()

def _limit(asked, cancel):
    """How many seconds the command has, asked again while it runs: the person can move it to the
    background at any time, and then what it had to finish in while somebody waited is too little."""
    began = getattr(cancel, "background", False)
    def now() -> float:
        if not getattr(cancel, "background", False): return max(1.0, min(asked or DEFAULT_TIMEOUT, MAX_TIMEOUT))
        return max(1.0, min((asked if began else 0) or BACKGROUND_TIMEOUT, BACKGROUND_MOST))
    return now

def _collect(proc, limit, cancel) -> tuple[str, str, str]:
    """Read the command to the end, while staying interruptible.

    It has to be communicate(), and communicate() blocks, but the pipes are why
    a plain poll loop is not an option: a command that fills the pipe buffer
    blocks in its own write() until somebody drains it, so waiting on the
    process without reading it is a deadlock. The read goes on a thread and the
    watching happens here.

    cancel is the token the agent loop puts in ctx. Honouring it is what makes
    stopping the run also stop the command.

    Returns (stdout, stderr, why) where why is ok | timeout | cancelled.
    """
    box: dict = {}

    def drain():
        try: box["io"] = proc.communicate()
        except Exception as e:
            # The command ran; what was lost is its output. Two empty strings would
            # read as a command that printed nothing, so the reason goes where the
            # output would have been.
            box["io"] = ("", f"the command's output could not be read: {e}")
            faults.note("reading the shell's output", e, "the result says so in stderr")
        finally: box["done"] = True

    t = threading.Thread(target=drain, daemon=True)
    t.start()
    started = time.monotonic()
    why = "ok"
    while True:
        t.join(0.05)
        if box.get("done"): break
        if cancel is not None and cancel.cancelled(): why = "cancelled"; break
        if time.monotonic() - started >= limit(): why = "timeout"; break
    if why != "ok":
        _kill(proc)
        # Killing the group closes the pipes, so the drain returns on its own;
        # the bound only stops a wedged read from holding this thread.
        t.join(5.0)
    out, err = box.get("io") or ("", "")
    return out, err, why


def safe(args: dict, ctx) -> bool:
    """Whether this command can run without asking.

    Only the ones that look: see tools/_safety/shell.py, which reads the
    command the way the shell will and says no to everything it cannot account
    for. `date && whoami && ls -la | grep a` is three lookups and a filter and
    has nothing to approve; `rm -rf build` is one word longer and does not come
    back. cwd is not consulted -- where a read-only command runs does not make
    it less read-only.
    """
    return safety.is_read_only(args.get("command") or "")[0]

# A command made of these and nothing else only passes the time.
_SLEEP = re.compile(r"(?:sleep|start-sleep(?:\s+-s(?:econds)?)?)\s+(\d+(?:\.\d+)?)([smhd]?)", re.I)
_IDLE = re.compile(r"(?:echo|printf|date|true|:)(?:\s[^|<>`$]*)?", re.I)
_UNITS = {"": 1, "s": 1, "m": 60, "h": 3600, "d": 86400}
# Seconds that are still a pause for something on the screen, and not a wait for a subagent.
PAUSE = 5
# From this many on, a sleep in front of a command is a wait for something that takes a while.
LONG = 10
_SLEEPS = re.compile(r"(?:^|[;&|\n({]|\bdo\b|\bthen\b)\s*" + _SLEEP.pattern + r"(?=\s|$|[;&|)}])", re.I)
_LOOP = re.compile(r"\b(?:while|until|for)\b.*?\bdo\b(.*?)\bdone\b", re.S)
# What GitHub says of a run that is still going, and the commands that say it.
_CI = re.compile(r"\bgh\s+(?:run\s+(?:view|list)|pr\s+(?:checks|view|status))\b")
_GOING = re.compile(r"\b(?:in_progress|queued|pending)\b", re.I)


def _idles(command: str) -> float:
    """The seconds a command only sleeps for, or 0 if it does anything else."""
    secs = 0.0
    for part in filter(None, (p.strip() for p in re.split(r"&&|\|\||[;&\n]", command))):
        if slept := _SLEEP.fullmatch(part): secs += float(slept[1]) * _UNITS[slept[2].lower()]
        elif not _IDLE.fullmatch(part): return 0
    return secs


def _waits_for(command: str, ctx) -> list:
    """The subagents that this command would only wait for. Their results start a turn, so a sleep
    keeps the chat busy for nothing. A workflow's agents have no turn to end."""
    owed = ctx.get("owed") if hasattr(ctx, "get") else None
    return owed() if owed and ephemeral.depth() == 0 and _idles(command) > PAUSE else []


def _slept(text: str) -> float: return sum(float(n) * _UNITS[unit.lower()] for n, unit in _SLEEPS.findall(text))


def _polls(command: str) -> bool:
    """Whether this sleeps and then looks, to find out if something is done. Each look costs a round,
    and the chat is busy for all of it. A short loop, for a server that starts, is none."""
    command = "\n".join(safety.spoken(command))
    return any(_slept(inside) >= PAUSE for inside in _LOOP.findall(command)) or _slept(_LOOP.sub(" ", command)) >= LONG


def _can_wait(ctx) -> bool:
    """Whether this is a call that somebody waits for, of an agent that has the background tool."""
    if not hasattr(ctx, "get") or not ctx.get("session") or ephemeral.depth() > 0: return False
    only = ctx.get("only_tools")
    return not getattr(ctx.get("cancel"), "background", False) and (only is None or "background" in only)


def _instead(ctx) -> str:
    then = ("Its result starts a new turn by itself, so go on with other work, or tell the user what is running and end your turn."
            if ctx.get("jobs_wake") else 'Then wait for it with background(action="wait").')
    return ("run one command that ends when the thing is done, with background: true. For GitHub Actions that is "
            "`gh run watch <run id> --exit-status`, and for anything else `until <check>; do sleep 15; done`. " + then)


def run(args: dict, ctx) -> dict:
    global _cwd
    command = (args.get("command") or "").strip()
    if not command: return {"error": "command required"}
    if names := _waits_for(command, ctx):
        return {"error": f"Not run: do not sleep while subagents work ({', '.join(names)}). If you have no other work, "
                         "tell the user what is running and end your turn now. Each result starts a new turn by itself."}

    if _can_wait(ctx) and _polls(command):
        return {"error": f"Not run: do not sleep and then check. Instead, {_instead(ctx)}"}

    if platform.system() == "Darwin" and (name := apps.in_command(command)):
        return {"error": f"Not run: the person has blocked {name}, and this command would use it. Go on without it, or say that this is left."}

    if _cwd is None: _cwd = _start_dir(ctx)
    if args.get("cwd"):
        d = Path(args["cwd"]).expanduser()
        if not d.is_dir(): return {"error": f"not a directory: {d}"}
        _cwd = str(d.resolve())

    cancel = ctx.get("cancel") if hasattr(ctx, "get") else None
    limit = _limit(float(args.get("timeout") or 0), cancel)
    started = time.monotonic()
    # What was on screen before the command ran. A shell command is an ordinary
    # way to start a GUI app -- for an MCP-driven browser, the only way -- so
    # anything that appears during the call is parked like an app_open would
    # have parked it, instead of opening on top of the terminal.
    _window.baseline()
    # stdin closed: a command that would prompt fails immediately instead of
    # waiting on input nobody is there to give it.
    proc = subprocess.Popen(_argv(command), cwd=_cwd, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            text=True, errors="replace",
                            **({} if WINDOWS else {"start_new_session": True}), **QUIET)
    out, err, why = _collect(proc, limit, cancel)

    out, ended_in = _split_cwd(out)
    if ended_in and Path(ended_in).is_dir(): _cwd = ended_in
    out, cut_out = _cap(out)
    err, cut_err = _cap(err)

    # Only the apps that were not running before this call; one whose window
    # arrives later than its process is caught on the screenshot path instead.
    # The command's own duration goes with it: a person who typed or clicked while
    # it ran is the one who opened whatever appeared, so it is named as neither.
    opened = _window.park_new(getattr(ctx, "self_identity", None),
                              ran_for=time.monotonic() - started)

    result = {"cwd": _cwd, "exit_code": proc.returncode, "stdout": out, "stderr": err,
              "duration": round(time.monotonic() - started, 2)}
    if opened: result["opened_apps"] = opened
    if cut_out or cut_err: result["truncated"] = True
    if why == "timeout":
        result["timeout"] = True
        if _can_wait(ctx): result["note"] = f"Killed after {limit():.0f}s. If it needs longer, run it with background: true."
    elif _can_wait(ctx) and _CI.search(command) and _GOING.search(out):
        result["note"] = f"This is still going. Do not check again and again. To wait for it, {_instead(ctx)}"
    # Reported rather than raised, because a cancelled call still has whatever
    # the command printed before it was cut off, and a backgrounded one that is
    # later killed is read back through exactly this dict.
    if why == "cancelled": result["cancelled"] = True
    return result
