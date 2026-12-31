"""The Mac half of using an app: one helper process, asked one thing at a time.

The helper (`native/mac`) works in a window that is behind the person's own. It never takes
the pointer, never moves a window and never brings one forward, so there is nothing here about
where windows go. It is started by the first call that needs it and lives as long as the
worker: its stdin is this process, and it leaves when that closes, pill and all.

What it does is seen in two places. The pill on the desktop is its own. The frontend is told by
`screen` events, sent through ctx because a tool cannot import the worker it runs inside, and
shows the picture the helper keeps writing to one file in the session's directory.
"""
import json, os, queue, re, shutil, subprocess, threading, time
from pathlib import Path
from urllib.parse import unquote

from handler import applocks, apps, computer, faults, looks

ROOT = Path(__file__).resolve().parent.parent / "native" / "mac"

# Longer than a list of steps ought to take, not counting what it was told to wait. A helper
# that says nothing for this long is stuck in an app that is, and is started again for the next
# call.
PATIENCE = 120.0


def _waits(steps) -> float:
    """The seconds a list of steps may spend waiting because it says so."""
    total = 0.0
    for s in steps or []:
        try:
            if "until" in s or "until_gone" in s: total += min(60.0, float(s.get("seconds") or 10))
            elif "wait" in s: total += min(10.0, float(s["wait"]) / 1000)
        except (TypeError, ValueError): pass
    return total


def _own(binary: Path) -> Path:
    """A copy of the helper for this worker alone.

    The part of macOS that gives out pictures tells programs apart by their path. With two chats
    on one file it takes them for one program, each throws the other out, and neither gets a
    picture of a window that is on another desktop, which is every window while the person has
    something full screen.
    """
    for old in binary.parent.glob("cuacode-mac-*-*"):
        pid = old.name.rpartition("-")[2]
        try:
            if pid.isdigit(): os.kill(int(pid), 0)
        except ProcessLookupError: old.unlink(missing_ok=True)
        except OSError: pass
    mine = binary.with_name(f"{binary.name}-{os.getpid()}")
    part = mine.with_name(f"part.{os.getpid()}")
    try:
        # In its place by rename: written over, one that still runs would be ended for it.
        shutil.copy2(binary, part); part.replace(mine)
    except OSError as e:
        faults.note("copying the macOS helper", e, "this chat shares one with the others")
        part.unlink(missing_ok=True)
        return binary
    return mine


class Helper:
    def __init__(self):
        self._proc = None
        self._lock = threading.Lock()       # one call at a time: there is one pair of hands
        self._answers: queue.Queue = queue.Queue()
        self._n = 0
        self._tell = None                   # sends a `screen` event, for the turn that is running
        self._stop = None                   # ends that turn, for the pill's Stop
        self._file = ""
        self._shown = None
        self._over = None                   # set when that turn has ended
        self._writing = threading.Lock()    # a call and the end of a turn can write at once
        self._where: queue.Queue = queue.Queue()

    def _start(self):
        built = subprocess.run([str(ROOT / "build.sh")], stdin=subprocess.DEVNULL, capture_output=True, text=True)
        # Its last line is where the helper for this source is. Each version has its own file.
        binary = (built.stdout.strip().splitlines() or [""])[-1]
        if built.returncode or not Path(binary).is_file():
            raise RuntimeError("the macOS helper could not be built: " + (built.stderr.strip()[-600:] or "no reason given"))
        self._answers = queue.Queue()
        self._proc = subprocess.Popen([str(_own(Path(binary)))], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=subprocess.DEVNULL, text=True, bufsize=1)
        threading.Thread(target=self._read, args=(self._proc, self._answers), daemon=True).start()

    def _read(self, proc, answers):
        for line in proc.stdout:
            try: m = json.loads(line)
            except ValueError: continue
            event = m.get("event")
            if event == "using":
                self._say({"on": True, "app": m.get("app", ""), "window": m.get("window", ""),
                           "file": self._file, "w": m.get("w", 0), "h": m.get("h", 0)})
            elif event == "stop":
                if self._stop: self._stop()
            elif event == "where": self._where.put(m)
            else: answers.put(m)
        answers.put(None)                   # it is gone, and whoever waits is told

    def _say(self, fields: dict):
        # What an ended turn left behind can still report. Nobody is listening for it.
        if fields == self._shown or not self._tell or (self._over and self._over.is_set() and fields["on"]): return
        self._shown = fields
        try: self._tell({"state": "screen", **fields})
        except Exception as e: faults.note("telling the frontend which window is used", e, "it is not shown there")

    def _write(self, message: dict):
        with self._writing:
            self._proc.stdin.write(json.dumps(message) + "\n")
            self._proc.stdin.flush()

    def ask(self, ctx, op: str, **args) -> dict:
        """One request and its answer. Raises RuntimeError with words a model can act on."""
        look = ctx.get if hasattr(ctx, "get") else lambda k: None
        cancel, over, spoke = look("cancel"), look("turn_over"), look("message_waits")
        with self._lock:
            # A job in the background can outlive the turn that started it. With the turn went the
            # person's Stop and the pill, so it does not go on with their apps.
            if over is not None and over.is_set():
                raise RuntimeError("Apps can only be used while the turn that started this is running. Do this part in the chat itself.")
            if cancel is not None and cancel.cancelled(): raise RuntimeError("cancelled")
            if look("screen_event"): self._tell, self._stop, self._over = look("screen_event"), look("stop_turn"), over
            if look("session_dir"): self._file = str(Path(look("session_dir")) / "screen.jpg")
            if self._proc is None or self._proc.poll() is not None: self._start()
            self._n += 1
            if self._file: Path(self._file).parent.mkdir(parents=True, exist_ok=True)
            try: self._write({"id": self._n, "op": op, "file": self._file, "looks": looks.read(), "blocked": list(apps.blocked()), **{k: v for k, v in args.items() if v is not None}})
            except OSError as e: raise RuntimeError(f"the macOS helper stopped ({e}). The next call starts it again") from e
            patience = PATIENCE + _waits(args.get("steps")) + min(120.0, float(args.get("wait") or 0))
            deadline, halted, hurried = time.monotonic() + patience, False, False
            while True:
                try: m = self._answers.get(timeout=0.05)
                except queue.Empty:
                    if cancel is not None and cancel.cancelled() and not halted:
                        halted = True
                        self._write({"op": "halt", "id": self._n})
                    # While it waits for a click, what they say comes first.
                    if args.get("wait") and spoke and not hurried and spoke():
                        hurried = True
                        self._write({"op": "hurry", "id": self._n})
                    if time.monotonic() > deadline:
                        self._proc.kill()
                        raise RuntimeError(f"{args.get('app') or 'the app'} did not answer for {int(patience)} seconds. "
                                           "Some of the steps may have been done, so look before trying again")
                    continue
                if m is None: raise RuntimeError("the macOS helper stopped. The next call starts it again")
                if m.get("id") != self._n: continue         # the late answer to a call given up on
                if m.get("error"): raise RuntimeError(m["error"])
                return m.get("ok") or {}

    def status(self, text: str):
        """What the agent is thinking about, for the pill. Only where one is up, and nobody waits
        for it."""
        proc = self._proc
        if not text or proc is None or proc.poll() is not None or not (self._shown and self._shown.get("on")): return
        try: self._write({"op": "status", "text": text[:80]})
        except OSError: pass

    def look(self, show: bool):
        """How the agent looks from now on, and with `show` the cursor for a moment, so that the
        person sees what they chose. A helper that is busy does it all the same."""
        # Started for this alone it can have to be built first, and by then nobody is waiting.
        if self._proc is None or self._proc.poll() is not None:
            if not show or not self._lock.acquire(blocking=False): return
            try:
                begun = time.monotonic()
                self._start()
                show = time.monotonic() - begun < 4
            except (OSError, RuntimeError) as e: return faults.note("showing the cursor", e, "the setting is kept")
            finally: self._lock.release()
        try: self._write({"op": "looks", "looks": looks.read(), "show": show})
        except OSError: pass

    def drawings(self) -> list:
        """What was drawn for the person and is still up. Read apart from the requests, so that it
        never waits for one."""
        proc = self._proc
        if proc is None or proc.poll() is not None: return []
        while not self._where.empty(): self._where.get_nowait()
        try:
            self._write({"op": "where"})
            return self._where.get(timeout=0.5).get("drawings") or []
        except (OSError, queue.Empty): return []

    def clear(self):
        proc = self._proc
        if proc is None or proc.poll() is not None: return
        try: self._write({"op": "clear"})
        except OSError: pass

    def release(self):
        """The turn is over: what is still being done stops, the pill goes, and the live picture
        with it. Said even when nothing was shown yet, since that can be a moment away."""
        proc = self._proc
        if proc is not None and proc.poll() is None:
            try:
                self._write({"op": "halt", "id": self._n})
                self._write({"id": 0, "op": "release"})
            except OSError: pass
        elif self._file: Path(self._file).unlink(missing_ok=True)
        if self._shown: self._say({"on": False})
        self._tell = self._stop = self._shown = None


HELPER = Helper()


YES, LONGER, NO = "Yes, for this chat", "Yes, for longer", "No, open a new one"
LEAVE = "No, leave it alone"       # where a new one would come up over what they have full screen
ANY = "Any of them, for longer"
_YES = {"yes", "y", "yeah", "yep", "sure", "ok", "okay", "go ahead", "yes for this chat", "for this chat", "this chat", "yes use it", "use it", "use mine"}
_NO = {"no", "n", "nope", "no open a new one", "no leave it alone", "leave it alone", "open a new one", "new one", "new window", "open a new window"}
_answers = {}       # (session, a window, or the process for a no to all) -> may it be used, in this chat
_lent = {}          # the same -> the app's identifier, where it is used because of a longer answer
_unasked = set()    # the same, where it is used because the mode was one that does not ask


def ask(ctx, op: str, **args) -> dict:
    """One thing done in one app, in a window that the person is fine with."""
    if why := computer.refusal(callable(ctx.get("ask_user") if hasattr(ctx, "get") else None)): raise RuntimeError(why)
    if op not in ("open", "look", "act", "show") or not args.get("app"):
        # A picture of the whole screen leaves the blocked apps out, so it has to be known which they are.
        if op == "screen" and (why := apps.refusal("", "")): raise RuntimeError(why)
        return HELPER.ask(ctx, op, **args)
    found = HELPER.ask(ctx, "whose", app=args.get("app"), window=args.get("window"))
    name = found.get("app") or args["app"]
    if why := apps.refusal(found.get("id") or "", name): raise RuntimeError(why)
    # Finder and others open an app when they are given one.
    what = str(args.get("open") or "").removeprefix("file://").rstrip("/")
    if what.lower().endswith(".app") and (why := apps.refusal(apps.at(unquote(what)), Path(what).stem)): raise RuntimeError(why)
    applocks.hold(found.get("id") or name, name, _chat(ctx))
    while _over(ctx, found):
        # What they said yes to in this chat stays, and every other window of that copy goes back.
        # Forgotten only once that is done: a stop can come in between.
        key = _key(ctx, found)
        keep = [k[2] for k, yes in _answers.items() if yes and len(k) == 3 and k[0] == key[0]]
        HELPER.ask(ctx, "give back", app=f"pid:{key[1]}", keep=keep)
        _lent.pop(key, None); _unasked.discard(key)
        found = HELPER.ask(ctx, "whose", app=args.get("app"), window=args.get("window"))
    over = (f"The person has {found.get('app')} full screen in front of them, and what is opened there comes up over it. Nothing was done. "
            "If they asked for it in that very window, look at it and open it there with act. Otherwise use another app for this")
    if op == "open" and args.get("open") and found.get("watched"): raise RuntimeError(over)
    if op == "show" and found.get("away"):
        raise RuntimeError("Its window is on another desktop, and can only be drawn on while the person is there. Nothing was drawn. Tell them in words")
    if not found.get("theirs"): return HELPER.ask(ctx, op, **args)
    what = args.get("open") or ""
    # A file comes up in a window of its own in most apps, so there is nothing to ask. One that
    # shows files as tabs would put it in theirs.
    alone = op == "open" and what and "://" not in what and not found.get("tabs")
    # One on another desktop cannot be used from here, so asking for it would be for nothing.
    found = {**found, "named": bool(args.get("window")), "ask": args.get("app")}
    if not alone and not found.get("elsewhere") and _allowed(ctx, found):
        # The very window they were asked about: they can have gone to another one meanwhile.
        if _answers.get((_key(ctx, found)[0], "window", found.get("wid"))):
            HELPER.ask(ctx, "use", app=args.get("app"), wid=found["wid"])
        return HELPER.ask(ctx, op, **args)
    if found.get("own") and args.get("window"):
        raise RuntimeError(f"\"{found.get('window')}\" is the person's own window and they want it left alone. "
                           "Leave out `window` to go on in yours")
    if op == "show":
        why = ("Its window is on another desktop or fills a screen of its own, and can only be drawn on while the person is there" if found.get("elsewhere")
               else "That is the person's own window and they want it left alone" if ctx.get("ask_user") else "That is the person's own window, and there is nobody to ask about it")
        raise RuntimeError(why + ". Nothing was drawn. Tell them in words")
    if found.get("watched"): raise RuntimeError(over.split(",")[0] + " and wants that window left alone. A new one would come up over it, so none was opened. Use another app for this")
    new = {k: v for k, v in args.items() if k in ("app", "open", "picture", "zoom", "read", "keep")}
    if args.get("window"): new["near"] = args["window"]     # in the copy of the app that one is of
    got = HELPER.ask(ctx, "open", **new, fresh=True)
    if op == "act":
        # Its steps were for the other window.
        got = {**got, "did": [], "stopped": "The person wants their own window left alone, so this is a new one. Nothing was done in it yet."}
    return got


def _chat(ctx) -> str:
    """What this chat is called, for another one that is told who has the app."""
    session = ctx.get("session") if hasattr(ctx, "get") else None
    return (session.meta.get("title") if session else "") or "another chat"


def _key(ctx, found: dict) -> tuple:
    return str((ctx.get("session_dir") if hasattr(ctx, "get") else "") or ""), found.get("pid")


def _plain(got: dict) -> str:
    said = str(got.get("choice") or got.get("answer") or "")
    return " ".join(re.sub(r"[^\w\s]", " ", said.lower()).split())


def _silent(ctx, app: str) -> bool:
    """Whether the mode is one that lets it into this app without a question. Bypass is for not
    being asked, but what passwords and System Settings hold is asked about even so, as it does
    for what cannot be undone. The person can have it ask about every app."""
    mode = ctx.get("permissions") if hasattr(ctx, "get") else None
    return mode == "off" or mode == "bypass" and apps.longer(app) and apps.bypass() == "all"


def _over(ctx, found: dict) -> bool:
    """Whether what let the agent into this app holds no more, which counts in this chat too: the
    time ran out, it was taken back in the settings, or the mode is one that asks again."""
    key = _key(ctx, found)
    return key in _lent and not apps.allowed(_lent[key]) or key in _unasked and not _silent(ctx, found.get("id") or "")


def _allowed(ctx, found: dict) -> bool:
    """Whether the person's window can be used. They are asked once in a chat for each app,
    unless they have said yes for longer."""
    get = ctx.get if hasattr(ctx, "get") else lambda k: None
    key, name, app = _key(ctx, found), found["app"], found.get("id") or ""
    # A yes is for one window. A no to all of them is for the app.
    window = (key[0], "window", found.get("wid"))
    for k in ((window,) if found.get("named") else (window, key)):
        if k in _answers: return _answers[k]
    if apps.allowed(app):
        _lent[key] = app
        return True
    # Nothing is remembered as an answer: the mode can change.
    if _silent(ctx, app):
        _unasked.add(key)
        return True
    put = get("ask_user")
    if not callable(put): return False      # with nobody there to ask, theirs is left alone
    # Asked for another copy of the app, a longer yes would be one for that copy too.
    longer = apps.longer(app) and found.get("copies", 1) < 2
    no = LEAVE if found.get("watched") else NO
    several = [] if found.get("named") else found.get("choices") or []
    if several:
        got = put(f"Which {name} window can I use?", [c["title"] for c in several] + ([ANY] if longer else []) + [no], "", about=name)
    else:
        got = put(f"Can I use your open {name} window?", [YES, LONGER, no] if longer else [YES, no], found.get("window") or "", about=name)
    plain = _plain(got)
    picked = next((c for c in several if got.get("choice") == c["title"]), None) or _meant(plain, several)
    if picked:
        HELPER.ask(ctx, "use", app=found.get("ask") or name, wid=picked["wid"])
        _answers[(key[0], "window", picked["wid"])] = True
        return True
    # A yes to which one is the one they used last.
    if plain in _YES: _answers[window] = True
    elif plain in _NO or got.get("error") == "declined":
        _answers[window] = False
        if not found.get("named"): _answers[key] = False
    elif got.get("choice") in (LONGER, ANY):
        # Said out loud it is for this chat: speech is misheard, and this would outlast it.
        if got.get("voice"): _answers[window] = True
        else: return _for_longer(put, key, window, name, app)
    # Neither: a cancel, or an answer with more in it than a yes. Nothing is remembered.
    elif plain: raise RuntimeError(f"asked if you can use their open {name} window, the person said: {got.get('answer')!r}. Nothing was done")
    else: raise RuntimeError(got.get("error") or "the person did not answer, and nothing was done")
    return _answers[window]


def _meant(plain: str, several: list):
    """The one window whose title has these words, for an answer that was typed or spoken."""
    if not plain or plain in _YES or plain in _NO: return None
    has = [c for c in several if plain in _plain({"answer": c["title"]})]
    return has[0] if len(has) == 1 else None


def _for_longer(put, key: tuple, window: tuple, name: str, app: str) -> bool:
    got = put(f"For how long can I use your {name} windows?", list(apps.TIMES), "You can take it back in the settings, under Apps it can use.", typed=False, about=name)
    picked = got.get("choice")
    if picked in apps.TIMES and not got.get("voice"):
        apps.allow(app, name, picked)
        _lent[key] = app
        return True
    if _plain(got) in _NO:
        _answers[window] = _answers[key] = False
        return False
    # They had said yes before this, so without a time it is a yes for this chat.
    if picked or got.get("error") == "declined":
        _answers[window] = True
        return True
    raise RuntimeError(got.get("error") or f"asked for how long you can use their {name} windows, the person said: {got.get('answer')!r}. Nothing was done")


def release():
    HELPER.release()
    applocks.release()


def status(text: str): HELPER.status(text)


def clear(): HELPER.clear()


def look(show: bool): HELPER.look(show)


def drawings() -> str:
    """For the start of a turn: what is still drawn on the screen from the ones before."""
    up = HELPER.drawings()
    return f"<drawings>Still on the person's screen from before: {'; '.join(up)}</drawings>" if up else ""


_host = None        # the program this chat is in, once it is known


def _above() -> dict:
    """Every process this one was started by, nearest first, and the app each is or nothing. Empty
    where no app is among them."""
    listed = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True, timeout=2).stdout
    parent = dict(line.split() for line in listed.splitlines() if len(line.split()) == 2)
    at, out = str(os.getpid()), {}
    while at in parent and at not in out and at not in ("0", "1"):
        out[at] = subprocess.run(["lsappinfo", "find", f"pid={at}"], capture_output=True, text=True, timeout=1).stdout.strip()
        at = parent[at]
    return out if any(out.values()) else {}


def terminal() -> str:
    """The app this chat is in, by its name. It is the one macOS allows things for."""
    try:
        app = next((asn for asn in reversed(_above().values()) if asn), "")
        said = subprocess.run(["lsappinfo", "info", "-only", "name", app], capture_output=True, text=True, timeout=1).stdout if app else ""
        name = re.search(r'"([^"\n]+)"', said)
        return name[1] if name else "the terminal"
    except (OSError, subprocess.SubprocessError, ValueError): return "the terminal"


def place() -> str:
    """Which app the person is in, in words that follow `[voice, `. Empty where it cannot be told.
    Asked of macOS by a tool that needs no permission, so it works before any app was used."""
    global _host
    try:
        run = lambda *a: subprocess.run(["lsappinfo", *a], capture_output=True, text=True, timeout=1).stdout
        said = run("info", "-only", "name,pid", run("front").strip())
        name, pid = re.search(r'"([^"\n]+)"', said), re.search(r"\bpid\s*=\s*(\d+)", said)
        if not name or not pid: return ""
        if _host is None: _host = _above()
        # A chat with no app above it, such as one in tmux, cannot tell the terminal from the rest.
        if not _host: return ""
        if pid[1] in _host: return "at this chat"
        return "in " + re.sub(r"[\[\]<>]", "", name[1])[:40].strip()
    except (OSError, subprocess.SubprocessError, ValueError): return ""


def sees(ctx) -> bool:
    """Whether the model of this turn takes pictures. The lists are enough to work by without."""
    return bool(ctx.get("vision", True)) if hasattr(ctx, "get") else True


def result(ctx, got: dict) -> dict:
    """An answer from the helper, as a tool's result: the picture under the key every provider
    looks for one, and none at all for a model that cannot see."""
    image = got.pop("image", None)
    if image and sees(ctx): got["image_base64"] = image
    return got


def brief(result: dict) -> dict:
    """What a row says: which app, and what was done in it."""
    r = result.get("result")
    if not isinstance(r, dict): return result
    return {"result": {k: r[k] for k in ("app", "window", "did", "stopped", "notes") if r.get(k)}}
