"""One worker: the conversation it is holding, and the one turn that runs on it.

Everything a turn needs is here, and nothing about the wire is. `main.py` reads
envelopes and hands them to `handler/commands.py`, which calls these methods.
That split is the whole point: a turn is `worker.turn(text)` yielding the events
it produced, so a caller with no frontend -- a test, or a consumer in another
repo driving the process -- gets the same turn a person gets, and can say what it
wants about the run (which tools, how much it may spend) without reaching in here.

Before, both halves were in main.py and the turn was assembled inline out of six
module-level names (`SETTINGS`, `sess`, `messages`, `ctx`, `LAST_TURN`,
`PERM_MODE`), three of which were rebound from five different branches. Which
conversation a function was talking about therefore depended on which branch had
run last, and nothing said so.
"""
import os, re, sys, threading, time
from functools import partial


from handler import cachelife, children, compaction, computer, config, context, environment, faults, gate, peers, retention, subagents, usage, version
from handler.agent import compact, inline, stepname
from handler.agent.main import compacting, failure, generate
from handler.faults import Refused
from handler.goals import Goals
from tools.loader import registry
from handler.agent import providers
from handler.session import store
from handler.session.main import Session
from integrations.instructions import loader as instructions
from integrations.memory import loader as memory, naming, recall
from integrations.skills import loader as skills
from integrations.permissions import decider


class Ctx(dict):
    """Envelope fields, plus the attribute spellings some tools read off it."""

    self_identity = property(lambda s: s.get("frontmost_app"))
    session_dir = property(lambda s: s.get("session_dir"))
    cwd = property(lambda s: s.get("cwd"))


def terminal_ctx(data) -> Ctx:
    """Terminal facts, with the foreground app filled in on Windows.

    The Rust frontend can only probe this cheaply on macOS; the worker already
    has pywin32 and can name the terminal it is speaking to. Without a name,
    screenshot cannot park the agent's own window and app_open cannot find it
    when the two swap places.
    """
    info = dict(data or {})
    # The directory, when the frontend sent none. A frontend on another machine has
    # no path to send: the wire may cross to a box, where its cwd names nothing, so
    # it leaves the field out. The worker is standing in a directory either way, and
    # this is that one -- a session that cannot say where it happened is a session
    # recall and app-scoped memory cannot find again.
    if not info.get("cwd"):
        info["cwd"] = os.getcwd()
    if os.name == "nt" and not info.get("frontmost_app"):
        try:
            from tools.screenshot._capture_windows import active_app_name
            info["frontmost_app"] = active_app_name()
        except Exception as e:
            # Said, not swallowed: without a name here, screenshot cannot park this
            # worker's own window and app_open cannot find it when the two swap.
            faults.note("frontmost_app", e, "app_open and screenshot cannot place this worker's window")
    return Ctx(info)


def _tilde(path: str) -> str:
    """A path the way a person writes it, from home when it is under it."""
    home = os.path.expanduser("~")
    return "~" + path[len(home):] if path == home or path.startswith(home + os.sep) else path


def _first_words(text: str) -> str:
    """The first sentence of what was said before a call, when it is short enough to read in passing."""
    line = next((l.strip(" #*-`>") for l in (text or "").splitlines() if l.strip(" #*-`>")), "")
    line = re.split(r"(?<=[.!?:])\s", line)[0].rstrip(".:")
    return line if len(line) <= 60 else ""


# The side jobs, as a sentence names them.
SIDE_JOBS = {"vision": "images", "steps": "step names", "compactor": "chat summaries",
             "permission": "auto approvals", "goal": "goal checks"}


class Worker:
    """One process's agent. One conversation at a time, swapped by session.new/load."""

    def __init__(self, ipc, detached: bool = False, parent: str = ""):
        self.ipc = ipc
        # The chat that started this one, where another agent's worker runs this process.
        self.parent = parent
        # The children of each chat that was open here: they are kept while another one is.
        self.families = {}
        self._raising = threading.Lock()
        # Whether the frontend can show children. Without that nobody could answer or stop one,
        # so the model is not offered any.
        self.shows_children = False
        ipc.sees = lambda: config.can_see(self.settings["provider"])
        # `main.py --detached` is a worker **hosted** on a machine by something that
        # outlives any frontend (tmux, through `Host::hosted`). Nothing is attached to
        # it by definition - that is what detach means - so it may never stop to ask a
        # person. `bypass` is not enough: it still puts some of the irreversible calls
        # to a person, and that person is exactly who is not there.
        self.detached = detached
        self.ctx = terminal_ctx(ipc.terminal_info)
        # Set by `permission.mode` without a scope, for every chat this process opens.
        self.standing_mode = ""
        # A session exists from boot: its folder is born with the first record and an
        # unused one is dropped on exit.
        self.sess = Session.create()
        self.settle()
        self.messages = self.sess.messages()
        # Set at boot and on every swap: /compact runs at the prompt with no turn in
        # flight, and a fold that could only find the session mid-turn would answer
        # "nothing to fold" to the one command that exists to fold on demand.
        self.ctx["session"] = self.sess
        # The last round's cost, read by /context: one round, not a running total.
        self.last_turn = {}
        # Set when a turn is cancelled, spent on the next one. It has to travel between
        # turns: it is a user message, and the user is about to send one of their own.
        self.pending_note = ""
        self.goals = Goals(self)
        # The last title sent, so the same one is not sent twice. None rather than "",
        # because "no name yet" is worth saying once: after a swap the title is stale.
        self._last_title = None
        # The pid a peer checks to tell a slow agent from a dead one. meta.json's
        # `updated` only moves when a round commits, so without this an agent ten
        # minutes into a build is indistinguishable from one that was killed.
        peers.become(self.sess.id)
        # Old chats lose their work when the setting is on. In the background: a chat that
        # opens must not wait on a sweep of every folder, and a child does not sweep.
        if not parent: retention.kick(exclude=(self.sess.id,))
        # Tools run in this process, so the memory tool retitles the object the loop
        # holds, not the file underneath it.
        naming.set_live(self.sess)
        # The ready line carries the session id, so a frontend can tie its live row to
        # the record committed later, plus the mode and settings for the header.
        ipc.send("status", {"state": "ready", "session_id": self.sess.id,
                            **self.settings_fields()})

    # ---- the agents this chat has started ----

    @property
    def children(self):
        """The children of the open chat, or None for one that never had any."""
        if family := self.families.get(self.sess.id): return family
        return self.raise_children() if self.shows_children and (self.sess.dir / "children.json").exists() else None

    def raise_children(self):
        """The same, made when it is not there."""
        with self._raising:     # a tool call and the person can both be the first
            if self.sess.id not in self.families:
                self.families[self.sess.id] = children.Children(self.sess.id, self.as_parent, self.ipc.send)
            return self.families[self.sess.id]

    def mode_below(self, chosen: str = None) -> str:
        """The most a child of this chat is allowed without asking. On a hosted machine nobody is
        there to answer, so a child there asks nothing either."""
        return "off" if self.detached else subagents.mode_under(self.mode, chosen)

    def as_parent(self) -> dict:
        """What a child gets from this chat when it starts."""
        return {"provider": self.sess.provider, "model": self.settings.get("model") or "", "effort": self.sess.effort,
                "mode": self.mode_below(), "cwd": self.ctx.get("cwd") or os.getcwd(), "terminal": dict(self.ipc.terminal_info),
                "tools": list(registry()), "only": self.ctx.get("only_tools")}

    def show_children(self):
        """The open chat is another one: its children go on, and the frontend is told of them."""
        if family := self.children: family.enter()
        elif self.shows_children: self.ipc.send("children", {"children": []})

    def owed(self) -> list:
        """The titles of the children at work whose results will come to this chat by themselves."""
        family = self.children
        return family.owed() if family else []

    @property
    def jobs_wake(self) -> bool:
        """Whether a job that ends starts a turn here. Only where a screen shows a turn that nobody asked
        for: a program that sent one message is gone when it is answered, and so is a child."""
        return self.shows_children and not self.parent

    def interrupted(self) -> str:
        """The note about the turn that was stopped, with the children that a stop leaves running."""
        if not self.pending_note or not (names := self.owed()): return self.pending_note
        return (f"{self.pending_note}\n\n<subagents_running>\nThe stop was only for you. These subagents are still "
                f"at work: {', '.join(names)}. Do not start them again. Their results come to you by themselves.\n"
                "</subagents_running>")

    def leave_children(self):
        if family := self.families.get(self.sess.id): family.leave()

    def start_worker(self, message: dict) -> dict:
        """One the person starts beside this chat. The chat can be a new one, with nothing in it."""
        text = message.get("text") or ""
        if not self.sess.records():
            if not self.sess.meta.get("title"):
                self.sess.meta["title"], self.sess.meta["title_source"] = naming.provisional(text), "stub"
            self.sess.persist()
        return self.raise_children().spawn(text, naming.provisional(text) or "Worker", priority=True, message=message)

    def close_children(self):
        for family in self.families.values(): family.close()

    # ---- what this chat runs on ----

    def settle(self) -> bool:
        """Apply this chat's own settings, and the config file's for the rest.

        Runs at boot, on every swap, after every choice and before every turn. Returns whether
        anything changed. The caller rebuilds `messages`."""
        config.follow(self.sess.own)
        before = (getattr(self, "settings", None), self.sess.effort, getattr(self, "mode", ""))
        self.settings = config.settings()
        self.sess.runs_on(self.settings["provider"], self.settings.get("model", ""), config.default_effort())
        # ask | auto | bypass | off, for calls a tool declares need asking. A detached worker
        # keeps `off`: a gate there would wait for a person who is not attached.
        self.mode = ("off" if self.detached else
                     self.sess.own.get("mode") or self.standing_mode or config.permission_mode())
        if family := self.families.get(self.sess.id): family.mode_changed()
        return before != (self.settings, self.sess.effort, self.mode)

    def _keep(self, here: bool, **choice) -> str:
        """Save a choice on this chat, or remove the chat's own so that it follows the file.
        Returns how the notice says which."""
        own = {k: v for k, v in self.sess.own.items() if k not in choice}
        self.sess.set_own({**own, **choice} if here else own)
        self.settle()
        # A model swap can turn vision off, and a history holding screenshots fails every
        # request after. Records keep the blobs.
        self.messages = self.sess.messages()
        return "for this chat only" if here else "for all chats"

    def choose_provider(self, name: str, here: bool = False) -> str:
        if here:
            providers.get(name)          # raises on unknown
            model = config.entry(name, config.load()).get("model") or ""
        else:
            config.use(name)
            model = ""
        where = self._keep(here, provider=name, model=model)
        return f"Provider set to {name} {where}, using {self.model_name()}"

    def choose_model(self, model: str, here: bool = False, provider: str = "") -> str:
        provider = provider or self.settings["provider"]
        if here: providers.get(provider)
        else:
            config.update(provider, model=model)
            # This chat can be on another provider than the rest. The model needs that provider.
            if config.load().get("active") != provider: config.use(provider)
        return f"Model set to {model} {self._keep(here, provider=provider, model=model)}"

    def choose_effort(self, level: str, here: bool = False) -> str:
        # Refused rather than approximated: every other rung lands on the nearest thing the
        # model has, but "off" has to mean off.
        if reason := config.effort_block(level): raise Refused(reason)
        if here: config.check_effort(level)
        else: config.set_default_effort(level)
        return f"Effort set to {level or config.DEFAULTS['effort']} {self._keep(here, effort=level)}"

    def choose_mode(self, mode: str, here: bool = False) -> str:
        if self.detached: raise Refused("Permissions stay on yolo on this computer, because nobody is there to answer.")
        mode = config.mode_of(mode)
        if mode not in config.MODES:
            raise Refused(f"There is no permission mode called {mode}. Choose ask, auto, bypass or yolo.")
        if not here: config.set_permission_mode(mode)
        self.standing_mode = ""
        return f"Permissions set to {config.mode_name(mode)} {self._keep(here, mode=mode)}"

    def choose_helper(self, roles: list, name: str, model: str = "", here: bool = False) -> str:
        """Give side jobs to a model. All of them are checked before any is given."""
        who = [(role, *config.helper(role, name, model)) for role in roles]
        mine = dict(self.sess.own.get("helpers") or {})
        for role, provider, model in who:
            mine.pop(role, None)
            if here: mine[role] = {"provider": provider, "model": model}
            else: config.set_helper(role, provider, model)
        own = {k: v for k, v in self.sess.own.items() if k != "helpers"}
        self.sess.set_own({**own, "helpers": mine} if mine else own)
        self.settle()
        jobs = " and ".join(filter(None, [", ".join(SIDE_JOBS[r] for r in roles[:-1]), SIDE_JOBS[roles[-1]]]))
        said = f"set to {model or name if name else 'automatic'}"
        return f"{jobs[0].upper()}{jobs[1:]} {said} {'for this chat only' if here else 'for all chats'}"

    def model_name(self) -> str:
        return self.settings.get("model") or config.model_for(self.settings["provider"]) or "no model"

    # ---- what the header says ----

    def settings_fields(self) -> dict:
        """Who is answering, how hard it thinks, what it asks about, how much window it has,
        and which of those are set for this chat only."""
        out = {"provider": self.sess.provider, "model": self.sess.meta.get("model", ""),
               "effort": self.sess.effort, "mode": self.mode, "own": self.own_names(),
               "goal": self.goals.fields(),
               **cachelife.fields(self.sess)}
        # No window beats a window somebody invented.
        if window := config.context_window(self.sess.provider, self.sess.meta.get("model", "")):
            out["context_max"] = window
        return out

    def own_names(self) -> list:
        """The settings this chat has for itself. A model is saved with its provider, so the
        provider counts only when the other chats use a different one."""
        own = self.sess.own
        shared = config.load().get("active") or "ollama"
        return [k for k in ("provider", "model", "effort", "mode")
                if k in own and not (k == "provider" and own[k] == shared)]

    def remember_turn(self, chunk: dict) -> dict:
        """What the round that just generated cost, remembered for /context."""
        fields = context.turn_fields(chunk)
        self.last_turn.clear()
        self.last_turn.update({"input": (chunk.get("usage") or {}).get("input", 0), **fields})
        return fields

    def context_fields(self, use: dict) -> dict:
        """The context readout. Spent tokens only, and the window only when the
        model's size is actually known.

        Asked about the session's own pair, not the account's: after a reload those
        are two different conversations, and the worker used to answer with whatever
        model the config named.
        """
        use = use or {}
        used = use.get("input", 0) + use.get("output", 0)
        if not used: return {}
        # Said both ways, because whoever keeps the last one has to hear that it is over.
        out = {"context_used": used, "context_guess": bool(use.get("guess"))}
        if window := config.context_window(self.sess.provider, self.sess.meta.get("model", "")):
            out["context_max"] = window
            out["context_left"] = max(window - used, 0)
        return out

    def announce_title(self, env=None):
        """Tell the frontend what this conversation is called, if that changed.
        Replied to when there is an envelope to answer, sent unprompted when the
        namer finishes on its own thread."""
        title = self.sess.meta.get("title", "")
        if title == self._last_title: return
        self._last_title = title
        data = {"state": "session_title", "title": title,
                "source": self.sess.meta.get("title_source", ""), "session_id": self.sess.id}
        if env is not None: self.ipc.reply(env, "status", data)
        else: self.ipc.send("status", data)

    def drop_empty(self):
        """A session that recorded nothing leaves nothing behind. Anything with a
        record, even just the user's message from a run that never answered, stays, and so
        does one that only started workers."""
        if not self.sess._records and self.sess.id not in self.families:
            store.delete(self.sess.id)

    def hold(self):
        """Wait while the chat that started this one is not on the screen."""
        if self.ipc.paused.is_set(): self._on_pill("Paused")
        self.ipc.hold()

    # ---- who answers a permission ----

    @staticmethod
    def _on_pill(text: str):
        # Not imported for it: without an app in use there is no pill.
        mac = sys.modules.get("tools._mac")
        if text and mac: mac.status(text)

    @staticmethod
    def _on_screen() -> str:
        """What the agent drew on the screen in the turns before and is still there."""
        mac = sys.modules.get("tools._mac")
        up = mac.drawings() if mac else ""
        return "\n" + up if up else ""

    def ask_user(self, question: str, options: list, detail: str = "", n: int = 1, of: int = 1, typed: bool = True,
                 about: str = "") -> dict:
        """Put a question to the user and wait, without ending the turn.

        The same envelope a permission uses, with `question`, `options` and `detail`
        added. A frontend that only knows the binary prompt ignores the extras and
        answers allow/deny, which reads as yes to the first option -- so an old build
        asks a worse question instead of drawing nothing and hanging.

        `about` is the app this is about, for a request to use one: no other agent may answer that.
        """
        options = [str(o) for o in (options or [])]
        # `kind` says what this is, rather than letting a frontend infer it from the
        # name: a permission can be raised for a tool called anything, and inferring
        # "this is a question" from a tool name is the kind of guess that draws the
        # wrong screen for one of the two cases. The absence of `kind` means permission.
        payload = {"name": "ask_user", "kind": "question", "question": question,
                   "options": options, "n": n, "of": of,
                   "args": {"question": question, "options": options}}
        if detail: payload["detail"] = detail
        # Only what is listed makes sense for some, and a box to type in is then one more thing to read.
        if not typed: payload["typed"] = False
        if about: payload["about"] = about
        # No timeout, deliberately, and the same as a permission asks. A question the
        # person walked away from is still a question when they come back: expiring it
        # would either fail the call under them or, worse, let the model decide what
        # they would have said. `stop` is what ends the wait, and the only thing that
        # should -- a cancel, or the frontend going away.
        reply = self.ipc.call("permission", payload, timeout=None, stop=self.ipc.cancelled)
        data = (reply.data or {}) if reply else {}
        # Three answer shapes, newest first: a pick, a typed answer, and the plain
        # allow/deny an unmigrated frontend sends back.
        if data.get("choice"): return {"choice": str(data["choice"]), **({"voice": True} if data.get("voice") else {})}
        if (data.get("answer") or "").strip(): return {"answer": str(data["answer"]).strip(), **({"voice": True} if data.get("voice") else {})}
        if reply is None: return {"error": "no answer: cancelled, or the frontend never showed it"}
        # Only a yes is a yes. An empty answer picked the first option once, whatever it was.
        if data.get("allow") is not True: return {"error": "declined"}
        return {"choice": options[0]} if options else {"answer": "yes"}

    def ask_permission(self, tool, name: str, args: dict, preview: dict = None,
                       note: str = None) -> bool:
        """Put one call to the user. timeout=None keeps the question open as long as
        they need; a cancel ends the run it belonged to. preview is what the call
        would do; note is why the auto gate flagged it.

        Takes the tool as well as its name, the same as `auto_decide`: the two are
        asked the same question about the same call, and a gate that could not see
        the tool had to be told which tools were dangerous from outside.
        """
        payload = {"name": name, "kind": "permission", "args": args}
        if preview: payload["preview"] = preview
        if note: payload["note"] = note
        reply = self.ipc.call("permission", payload, timeout=None, stop=self.ipc.cancelled)
        return bool(reply and (reply.data or {}).get("allow"))

    def auto_decide(self, tool, name: str, args: dict, preview: dict, tail: str, ctx) -> tuple:
        """The auto gate: a configured small model decides. Returns (allow, reason)."""
        _, only, cwd = self.weigh(tool, args, ctx)
        if only: return False, only
        # Most calls are plainly fine or plainly the user's to decide, and need no model.
        try: runs, why = tool.rule(args, ctx) if tool is not None and tool.rule else (None, "")
        except Exception as e:
            faults.note(f"the rules for {name}", e, "the model looks at the call instead")
            runs, why = None, ""
        if runs is not None: return runs, why and f"Auto mode always asks about this: {why}."
        return decider.decide(ctx, tool, name, args, preview, tail, cwd=cwd)

    @staticmethod
    def weigh(tool, args: dict, ctx) -> tuple:
        """(whether this call cannot be undone, why only the user may approve it or "", where it runs)."""
        if tool is None: return False, "", ""
        try:
            cwd = tool.runs_in(args, ctx) if tool.runs_in else ""
            if not tool.irreversible or not tool.irreversible(args): return False, "", cwd
            only = tool.person_only(args, ctx) if tool.person_only else ""
        except Exception as e:
            # A tool that cannot answer the question is asked about. The other
            # direction is a gate that fails open exactly when the tool is confused
            # about what it is about to do.
            return True, f"You are asked about this one because it could not be checked: {e}", ""
        return True, f"CuaCode always asks about this: {only}." if only else "", cwd

    def bypass_decide(self, tool, name: str, args: dict, preview: dict, tail: str, ctx) -> tuple:
        """The bypass gate. Ordinary calls run. One that cannot be undone goes to the model, and to the
        user if the model says no.

        Which calls those are is the tool's own answer (`Tool.irreversible`), not a
        list of tool names kept here: this said `if name == "shell"`, so a second
        tool that could wipe something would have been waved through by a gate
        written to catch exactly that. The tool also says
        which calls only the user may approve (`Tool.person_only`).
        """
        final, only, cwd = self.weigh(tool, args, ctx)
        if not final: return True, ""
        if only: return False, only
        return decider.decide(ctx, tool, name, args, preview, tail, system=decider.DELETES, cwd=cwd)

    def screen(self, tool, name: str, args: dict, preview: dict, tail: str, ctx) -> tuple:
        """Whether a call may run without asking, and if not, why. This reads the mode at every call,
        because the user can switch to a stricter one during a turn."""
        if self.mode == "off": return True, ""
        if self.mode == "auto": return self.auto_decide(tool, name, args, preview, tail, ctx)
        if self.mode == "bypass": return self.bypass_decide(tool, name, args, preview, tail, ctx)
        return False, None

    def gate(self) -> tuple:
        """Who decides on a call that needs asking, as (the user, the screen that goes first).

        Returned rather than applied, so a mode with nobody to ask answers None and
        the run proceeds instead of hanging on a question nothing will ever answer.
        """
        if self.parent or self.mode in ("auto", "bypass"): return self.ask_permission, self.screen
        return (self.ask_permission if self.mode == "ask" else None), None

    # ---- the conversation's place on disk ----

    def set_cwd_here(self, arg: str) -> str:
        """Where this conversation stands, and the one place that decides it.

        Before the first record only: the worker stamps the directory on the session
        and every tool the run calls runs there, so moving it under a live conversation
        is not a setting, it is a lie about where the work has been happening. Checked
        against **this** process's filesystem, which on a box is that box's: a path that
        does not exist where the work happens is not a location.

        Every answer says which of the three it is: where it stands (and that it can
        still move), where it now stands (and that this conversation starts there),
        or why it cannot move and what to do instead. A path is read against the
        directory the conversation stands in, not against the worker's own launch
        directory, because that is the directory the person is looking at.

        One function for both doors - the `/cwd` command and the `session.cwd` a picker
        sends - because two spellings of "set the directory" is how one of them forgets
        that a conversation that has started cannot move.
        """
        here = self.sess.meta.get("cwd") or self.ctx.get("cwd") or os.getcwd()
        started = bool(self.sess.records())
        if not arg:
            if started:
                return f"Working in {_tilde(here)}. Start a new chat to work somewhere else."
            return f"Working in {_tilde(here)}"
        # `~` first: it is the only spelling that does not depend on where the
        # process was launched, and a relative path is a path from the conversation's
        # own directory rather than from wherever the worker happened to start.
        want = os.path.abspath(os.path.join(here, os.path.expanduser(arg)))
        if not os.path.isdir(want):
            return f"There is no folder {arg}"
        if started:
            return (f"This chat stays in {_tilde(here)}, where it started. "
                    "Start a new chat to work somewhere else.")
        self.sess.set_cwd(want)
        self.ctx["cwd"] = want
        return f"Now working in {_tilde(want)}"

    # ---- the inline /commands ----

    def inline(self, text: str) -> tuple:
        """Act on the /commands in a chat message.

        `(text still to send, notices to show)`. The text is None when a blocking
        command (provider, model, vision, effort) ran: its result is the whole
        answer and the turn stops. A read-only command's notice is shown and the
        rest of the message still goes to the model.
        """
        res = inline.parse(text)
        names = res.blocking or res.parallel
        notices, keep = [], not res.blocking
        for name, arg in names:
            # With an argument it changed something, and without one it was a question.
            tone = "good" if arg else "info"
            try: notice = self.run_inline(name, arg)
            except Refused as e:
                notice, tone = str(e), "warn"
                # `/goal resume` without a goal has nothing in it for the model.
                if name == "goal": keep = False
            except ValueError as e: notice, tone = f"/{name} did not work. {e}", "warn"
            if notice: notices.append((notice, tone))
        if res.blocking and res.text.strip():
            # Said, because the rest of the line is a request nobody is answering.
            notices.append(("Only the command ran. The rest of your message was not sent.", "warn"))
        return (res.text if keep else None), notices

    def run_inline(self, name, arg) -> str:
        """Run one inline command, returning the notice line to show the user."""
        if name == "goal": return self.goals.command(arg)
        arg, here = inline.scoped(arg)
        if name == "provider":
            if not arg: return f"The provider is {self.settings['provider']}, with {self.model_name()}"
            return self.choose_provider(arg, here)
        if name == "model":
            if not arg: return f"The model is {self.model_name()}, from {self.settings['provider']}"
            return self.choose_model(arg, here)
        if name == "vision":
            if not arg:
                return f"Images go to {config.vision_helper()[0] or 'any provider that can see them'}"
            return self.choose_helper(["vision"], arg, here=here)
        if name == "effort":
            if not arg:
                return f"The effort is {self.sess.effort}"
            return self.choose_effort(arg, here)
        if name == "cwd":
            said = self.set_cwd_here(arg)
            if arg and not said.startswith("Now working"): raise Refused(said)
            return said
        if name == "compact":
            # Three jobs, one word. With no argument it folds now; with a size it sets
            # the limit the conversation folds at; with a share it sets that instead,
            # because a limit in tokens means something different on a 256k model than
            # on a 1M one and both spellings are honest about what they are.
            if not arg:
                return self.fold_now()
            want = arg.strip().lower()
            if want in ("off", "never", "none"):
                config.set_compact(0)
                return "Automatic compaction is off. You can still run /compact yourself."
            if want in ("auto", "default", "ratio"): n = None
            else:
                try: n = compaction.limit(arg)
                except ValueError as e: raise Refused(str(e))
            config.set_compact(n)
            first, later = compact.trigger(self.settings), compact.trigger(self.settings, again=True)
            if n is None:
                if not first:
                    return ("This model's context size is not known, so the chat is only compacted once it is too long "
                            "for the model. To compact sooner, set a size such as /compact 400k.")
                # Say the actual rule rather than "automatic": on this window it is a
                # number, and a number is what someone can check against /context.
                window = config.context_window(self.settings["provider"], self.settings.get("model", ""))
                said = f"at {round(compact.ratio(window) * 100) if window else 0}% of the context"
            else:
                # A count is a count; a share is a share. Formatted from what was typed, so
                # "400k" is not echoed back as "400,000.0".
                said = f"at {usage.amount(n)} tokens" if n > 1 else f"at {round(n * 100)}% of the context"
            # The model's own limit can be under the one asked for.
            here = f", {usage.amount(first)} tokens with this model" if first and first != n else ""
            # The times after the first can have a limit of their own, which this leaves alone.
            then = "" if later == first else f". After the first time, at {usage.amount(later)} tokens" if later else ". Only the first time"
            return f"Compacts automatically {said}{here}{then}"
        if name == "context":
            r = context.report(self.sess, self.settings, self.ctx, messages=self.messages,
                               last=self.last_turn)
            # An estimate says so. A measured figure needs no word.
            about = "" if r.get("calibrated") else "About "
            if not r.get("window"): return f"{about}{usage.amount(r['used'])} tokens of context used"
            return (f"{about}{usage.amount(r['used'])} of {usage.amount(r['window'])} tokens used, "
                    f"{round(r['used'] * 100 / r['window'])}% of the context")
        if name == "usage":
            t = usage.rollup(0)
            tot = t.get("total") or {}
            # The cache share, when any round reported one: without it the input figure reads as
            # every prompt at full price, which is what made this command worth distrusting.
            cached = tot.get("cache") or 0
            share = f" ({round(cached * 100 / tot['in'])}% from cache)" if cached and tot.get("in") else ""
            n = t.get("sessions", 0)
            return (f"{n:,} chat{'' if n == 1 else 's'} so far: {usage.amount(tot.get('in', 0))} tokens in{share}, "
                    f"{usage.amount(tot.get('out', 0))} out")
        if name == "version":
            # The build the worker is running out of, which is not always the one a
            # frontend was built from: both read the same tree, and only one of them
            # is rebuilt when the other's source moves.
            return f"CuaCode {version.stamp()}. `cuacode doctor` checks for a newer one."
        return None

    def fold_now(self) -> str:
        """Compact the conversation this instant and say what it bought.

        Asked for by hand, so it does not wait for the trigger. It is the round loop's own
        compacting(), run with no round around it.
        """
        # As if it were over the line, by enough to be worth it and not by so much that
        # most of the recent end goes too.
        here = compact.tokens(self.messages)
        nothing = "There is not enough to compact yet"
        if not here: return nothing
        # For a chat that was just opened, where no turn has set it yet.
        self.ctx["children"] = self.raise_children if self.shows_children and not self.parent else None
        # A run of its own as far as stopping goes, so that Esc reaches it.
        self.ipc.begin_run()
        work = compacting(self.messages, used=here, limit=max(here * 3 // 4, 1), ctx=self.ctx,
                          stop=self.ipc.cancelled)
        try:
            while True:
                # A status line is only drawn while the frontend thinks something is in
                # flight, so this says that it is.
                self.ipc.send("status", {**self.fold_fields(next(work)), "status": "running"})
        except StopIteration as over:
            if not over.value: return nothing
            self.ipc.send("token", {"state": "notice", "token": over.value["text"],
                                    "compacted": over.value["shown"]})
            return ""
        except compact.Unwritten as e:
            if self.ipc.cancelled(): return "Stopped. The chat was not changed."
            raise Refused(f"The chat was not compacted, because its summary could not be written. The error was: {e}")
        finally:
            self.ipc.end_run()

    def fold_fields(self, ev: dict) -> dict:
        """A `compacting` chunk as the screen is sent it."""
        did = ev.get("stage") == "done" and ev.get("of") and ev.get("done") == ev["of"]
        return {"state": "compacting", "stage": ev.get("stage", ""), "folded": ev.get("folded", 0),
                "freed": ev.get("freed", 0), "step": ev.get("done", 0), "steps": ev.get("of", 0),
                # What was cached was the longer chat.
                **({"cache_ends": 0, "replied": 0} if ev.get("stage") == "done" else {}),
                **(self.context_fields(context.how_full(self.sess.records())) if did else {})}

    # ---- sessions ----

    def new_session(self) -> None:
        """A fresh conversation, and everything that has to follow the swap. It starts on the
        config file, whatever the last one had for itself."""
        self.leave_children()
        recall.forget(self.sess.id)
        instructions.forget(self.sess.id)
        # Nothing from the last conversation is read in this one. load_session gets
        # the same treatment from gate.restore, which clears before it seeds.
        gate.reset()
        self.last_turn.clear()
        # Committed before it goes: a backgrounded subagent holds this session's bound
        # add_spend, and whatever it has billed so far has nowhere else to land.
        self.sess.commit()
        self.drop_empty()
        self.sess = Session.create(frontend=self.ctx.get("term_program") or "")
        self.settle()
        self.sess.meta["origin"] = self.sess.provider
        self.messages = self.sess.messages()
        self.ctx["session"] = self.sess
        naming.set_live(self.sess)
        peers.become(self.sess.id)
        self.pending_note, self.goals = "", Goals(self)

    def load_session(self, sid: str) -> None:
        """Open a conversation from disk and put it behind everything."""
        loaded = Session.open(sid)
        if parent := loaded.meta.get("parent"):
            # Two workers in one chat would write over each other.
            if self.parent != parent: raise Refused("This chat belongs to another one. Open it from there.")
        self.leave_children()
        # The edit gate follows the conversation: a file it read before the reload is
        # still read, unless it moved on disk meanwhile.
        gate.restore(loaded.meta.get("read_files") or [])
        self.last_turn.clear()
        # Same reason as new_session: spend still arriving from a backgrounded
        # subagent is this session's, and this is its last door out.
        self.sess.commit()
        self.drop_empty()
        self.sess = loaded
        self.goals.opened()
        self.settle()
        self.messages = self.sess.messages()
        self.ctx["session"] = self.sess
        naming.set_live(self.sess)
        # The pid follows the session: a peer has to stop believing a worker
        # is holding the conversation it just navigated away from.
        peers.become(self.sess.id)
        self.pending_note = ""

    # ---- the turn ----

    def _result_of(self, stop: str, since: int = 0) -> dict:
        """The turn as data: what the model last said, why it ended, how big it got.

        Every frontend ignores this, and a program on the other end of the pipe
        needs it: concatenating content tokens and inferring a stop reason from
        which ones arrived is not a result. `stop` is one of `done`, `cancelled`,
        `max_rounds`, `deadline`, `error` -- the reason this turn is over, said by
        the only side that knows.
        """
        text = ""
        for r in reversed(self.sess.records()[since:]):
            if r.get("t") == "assistant":
                text = r.get("content") or ""
                break
        return {"text": text, "stop": stop, "messages": len(self.messages),
                "session": self.sess.id}

    def turn(self, text: str, peer_tag: dict = None, attached: list = None,
             policy: dict = None, voice=False, sender: str = "", news: tuple = (), by_job: bool = False):
        """Run one turn, yielding `(envelope type, payload)` for what it produced.

        Events rather than envelopes: this has no id to answer on, and a caller with
        no frontend has nothing to answer. `commands.chat` pairs each one with the
        envelope that asked for it.

        `policy` is the second door's half of a turn, and every part of it is
        optional: `tools` is the allowlist (absent means everything installed),
        `max_rounds` a ceiling on model calls, `max_seconds` a ceiling on the wall
        clock. The two ceilings end the run the way a cancel does -- closed off and
        resumable -- and the last event says which one it was, because a program
        cannot read that off a stream of text.

        `sender` is `agent` for a message from the chat that started this one. `news` is for a turn
        that this chat's children started: what `Children.take_news` gave, in place of a message.
        `by_job` is for one that a job in the background started.
        """
        woke = bool(news) or by_job
        policy = policy or {}
        # A worker kept open for weeks still cleans a chat that turns thirty days old.
        retention.kick(exclude=(self.sess.id,))
        began = store.now_iso()
        allow = policy.get("tools")
        withheld = children.WITHHELD if self.parent else () if self.shows_children else ("child",)
        self.ctx["only_tools"] = allow
        if withheld: allow = [t for t in (registry() if allow is None else allow) if t not in withheld]
        try: max_rounds = int(policy.get("max_rounds") or 0)
        except (TypeError, ValueError): max_rounds = 0
        try: max_seconds = float(policy.get("max_seconds") or 0)
        except (TypeError, ValueError): max_seconds = 0
        deadline = time.monotonic() + max_seconds if max_seconds > 0 else 0.0
        stopped = "done"
        # Where this turn starts in the record list: the result is what this turn
        # said, and after a failed request that is nothing -- not the last thing
        # the conversation said an hour ago.
        since = len(self.sess.records())

        def outcome(stop: str) -> dict:
            """This turn's result. Named apart from `result`, which the tool branch
            binds to a tool's own result: one assignment in a function makes the name
            local for all of it."""
            return self._result_of(stop, since)
        # Config is re-read every turn: the user edits it by hand, and a model changed
        # behind our back must not survive until restart.
        if self.settle():
            # The history was rendered for the old answer, so it is rebuilt before
            # anything is sent.
            self.messages = self.sess.messages()
            yield "status", self.settings_fields()
        # News from children this chat has, with the keys that say it was saved.
        carried = list(news)

        def take_news() -> str:
            if (family := self.children) is None: return ""
            said, keys = family.take_news()
            carried.extend(keys)
            return said

        def saved():
            """What this turn took is in the chat on disk, so the children need not say it again."""
            if carried: self.children.heard(carried)
            carried.clear()

        # A blocking inline command is the whole answer and stops the turn; a
        # read-only one is shown and the rest still goes. Neither reaches the model.
        # What a child reports is not a message, and no command in it is one.
        text, notices = (text, []) if woke else self.inline(text)
        for notice, tone in notices:
            # No run state claimed: nothing is generating, so a frontend timing this
            # would be timing a loop that does not exist.
            yield "token", {"state": "notice", "token": notice, "tone": tone}
        if text is None or not text.strip():
            # Nothing left to send, and nothing is generating or about to: that is the
            # whole answer. Run state goes in `status`, not `state` (what a payload
            # is). A read-only command typed on its own (`/version`) lands here, and
            # sending the empty remnant to the model was a turn nobody asked for.
            yield "status", {"status": "idle", "result": outcome("idle"),
                             **self.settings_fields()}
            return
        if any(name == "goal" for name, _ in inline.parse(text).parallel):
            yield "status", {"state": "goal", "goal": self.goals.fields()}
        self.goals.begin_turn()
        # An allowlist naming a tool that is not installed is a typo, not a request
        # for a smaller toolbox: an agent with no tools would spend a turn finding
        # out, and report it as the model's failure rather than the caller's.
        if allow is not None:
            known = set(registry())
            missing = [t for t in allow if t not in known]
            if missing:
                said = f"Nothing was run, because these tools are not installed: {', '.join(missing)}"
                # In `result.text` as well as in the event: a program reads the
                # result, and an empty one beside a reason it never saw is the exact
                # shape of a bug report that says "it returned nothing".
                yield "token", {"state": "error", "status": "error", "token": said, "short": "Tools not installed",
                                "result": {**outcome("error"), "text": said}}
                return
        # A model that cannot see is told, not sent an image it will 400 on, and the
        # attachment is dropped from the record, or it returns in the history forever.
        attached = [a for a in (attached or []) if isinstance(a, dict) and a.get("b64")]
        if attached and not config.can_see(self.settings["provider"]):
            names = ", ".join(a.get("name") or "image" for a in attached)
            yield "token", {"state": "notice", "status": "running",
                            "tone": "warn",
                            "token": f"{self.settings.get('model') or self.settings['provider']} cannot see images, so "
                                     f"{len(attached)} {'image was' if len(attached) == 1 else 'images were'} not sent: {names}"}
            attached = []
        # Asked before the record is written, because "is this the opening message"
        # stops being answerable the moment it is one.
        opening = not any(r.get("t") == "user" for r in self.sess.records())
        # Built by the provider adapter, the same call replay makes: a user turn with
        # a picture on it is three different shapes.
        turn = providers.get(self.sess.provider).user_message(store.said_by(store.spoken(text, voice), sender), [a["b64"] for a in attached])
        # The names ride in the message itself rather than as a record: derived from
        # the attachments, so replay rebuilds the same line.
        providers.append_user_text(turn, providers.attachment_note(attached))
        # Another agent's message says when it was sent, and news is from just now.
        clock = "" if peer_tag or woke else environment.clock() + self._on_screen()
        providers.append_user_text(turn, clock)
        self.messages.append(turn)
        # A peer's words are the peer's record and are not drawn as the person's line;
        # anything else here was typed by the person, so it is theirs.
        if woke:
            self.sess.add_user(text, note=True)
            yield "token", {"state": "notice", "token": text, "status": "running"}
        elif not peer_tag:
            self.sess.add_user(text, attached, clock=clock, voice=voice, sender=sender)
        # Set inside add_user, said now: the loop does not come back around until the
        # turn ends, and the title would be for the wrong thing.
        self.announce_title()
        # Where the turn is happening, set before recall runs and before the tool
        # descriptions are rebuilt, so the memory index is this project's.
        self.sess.set_cwd(self.ctx.get("cwd") or "")
        memory.set_cwd(self.ctx.get("cwd") or "")
        memory.set_apps([self.ctx.get("frontmost_app") or ""])
        # What the notes below are looked up by. A report from a child asks for none of them.
        asked = "" if woke else text
        # Notes ride beside the user's message, not as a second one: two in a row is a
        # 400 on anthropic. None of these may fail a turn -- but one that did is said
        # out loud, in the transcript and on stderr: a turn that goes without the
        # project's own notes is a different answer, not the same one quietly.
        try:
            notes = asked and recall.block(asked, sid=self.sess.id, path=self.ctx.get("cwd") or "",
                                 apps=[self.ctx.get("frontmost_app") or ""])
        except Exception as e:
            notes = []
            faults.note("recall", e, "this turn carries no recalled memories")
            yield "token", {"state": "notice", "status": "running",
                            "tone": "warn",
                            "token": "Memories could not be loaded for this reply. "
                                     f"The error was: {e}"}
        # Project documentation: names and sizes only, at most twice in a conversation.
        try:
            docs = asked and instructions.docs_block(asked, sid=self.sess.id, path=self.ctx.get("cwd") or "",
                                                     first=opening)
        except Exception as e:
            docs = ""
            faults.note("the docs block", e, "the model is not being pointed at this repo's docs")
            yield "token", {"state": "notice", "status": "running",
                            "tone": "warn",
                            "token": "This project's docs could not be listed for this reply. "
                                     f"The error was: {e}"}
        # A message that opens with /<skill> loads that skill's instructions.
        try:
            skill_block = skills.invocation(asked)
        except Exception as e:
            skill_block = ""
            faults.note("the skill block", e, "the skill this message names did not load")
            yield "token", {"state": "notice", "status": "running",
                            "tone": "warn",
                            "token": "The skills you named could not be loaded for this reply. "
                                     f"The error was: {e}"}
        # A peer message that started this turn: recorded as a peer's words rather than
        # as the person's, and drawn with the buddy mark. One place for both paths,
        # because a wake turn takes the same door a typed message does.
        if peer_tag:
            self.sess.add_peer(peer_tag.get("from", ""), peer_tag.get("name", ""),
                               peer_tag.get("from_cwd", ""), peer_tag.get("text", ""))
            shown = "Message from %s\n%s" % (peer_tag.get("name", "?"), peer_tag.get("body", ""))
            yield "token", {"state": "peer", "token": shown, "status": "running"}
        # The block itself still rides beside the message for the model; on a peer turn
        # the peer state already said all of it, and drawing it twice is a row nobody
        # can read.
        about = [] if peer_tag or woke else [computer.note(text, self.sess.records()), self.goals.note(text)]
        if self.shows_children and not self.parent:
            about += [subagents.changed(self.messages), "" if peer_tag or woke else subagents.note(text, self.sess.records())]
        for extra in (self.interrupted(), take_news(), *notes, docs, skill_block, *about):
            if not extra: continue
            self.sess.add_recall(extra)
            providers.append_user_text(self.messages[-1], extra)
            yield "token", {"state": "notice", "token": extra, "status": "running"}
        self.pending_note = ""
        # The rewind floor for this turn. commit() resets it to 0, so a failure
        # before the first round was reached would have rewound past the user's own
        # message: gone from the session, still in `messages`, and the next turn would
        # treat the conversation as unopened.
        self.sess.round_start()
        yield "status", {"type": "chat_received"}
        # Peer mail rides in as a chat envelope. The tag says who wrote it and what the
        # model was given, since the turn's own text carries the lead-in (which nobody
        # typed) rather than the block the provider saw. The record and the row are
        # already done above, so this only answers the mid-turn case.
        peer_from = (peer_tag or {}).get("from")
        # This turn's session goes in here: the turn is the only place a tool reads it.
        self.ctx["session_dir"] = str(self.sess.dir)
        # How hard this conversation is thinking, for anything that starts a model of
        # its own from inside a tool call.
        self.ctx["effort"] = self.sess.effort
        # The door ask_user opens. Per turn, not at boot, because it closes over this
        # process's ipc and nothing else; passed through ctx because a tool handler
        # gets ctx and cannot import the worker it is running inside.
        self.ctx["ask_user"] = self.ask_user
        # For a tool that asks something of its own: in bypass nobody wants to be asked.
        self.ctx["permissions"] = self.mode
        # For a call that waits for the person: something they say comes before that.
        self.ctx["message_waits"] = getattr(self.ipc, "message_waits", None)
        # Which window the agent has its hands in, for a frontend that shows it, and what the
        # Stop on the desktop does. See `tools/_mac.py`.
        self.ctx["screen_event"] = lambda fields: self.ipc.send("status", fields)
        self.ctx["stop_turn"] = getattr(self.ipc, "stop", lambda: None)
        # For what outlives the turn, such as a job in the background.
        over = self.ctx["turn_over"] = threading.Event()
        # How the `child` tool gets at this chat's children. There are none to get at in a child.
        self.ctx["children"] = self.raise_children if self.shows_children and not self.parent else None
        # Which of them it would be waiting for, for a tool that can only pass the time.
        self.ctx["owed"] = self.owed
        self.ctx["jobs_wake"] = self.jobs_wake
        # The session itself, so the round loop can fold the conversation it is about
        # to send. An object, not an import: generate() is also the subagent loop,
        # which runs for callers with no session at all.
        self.ctx["session"] = self.sess
        ipc = self.ipc
        ipc.begin_run()
        round_mark = len(self.messages)
        # Held until the assistant record it belongs to is written and cleared per
        # round, so a round the provider never reported on carries nothing.
        round_cost = {}
        rounds = 0

        def out_of_time() -> bool:
            return bool(deadline) and time.monotonic() > deadline

        def stop_now() -> bool:
            """Called all over generate(), so a deadline is a cancel that costs
            nothing to add: the loop already checks this between chunks, between
            calls and inside its waits."""
            return ipc.cancelled() or out_of_time() or self.goals.pausing

        # `None` until the loop object exists: everything from here to the first
        # chunk is inside the try, because beginning a run and then raising out of
        # argument evaluation would leave the run open for the rest of the process.
        gen = None
        try:
            ask, screen = self.gate()
            gen = generate(API_KEY=config.api_key(self.settings["provider"]),
                           messages=self.messages, ctx=self.ctx,
                           settings={**self.settings, "effort": self.sess.effort},
                           # One segment each: the shipped prefix stays stable, so the
                           # cache survives; machine facts last.
                           system=[s for s in (self.sess.system, instructions.user_block(),
                                               skills.always_block(),
                                               children.briefing(self.sess.meta) if self.parent else "",
                                               environment.block(self.ctx, self.settings, self.sess)) if s],
                           cancelled=stop_now,
                           # A callable, not a list: generate() asks at the one point a
                           # user message is legal.
                           steer=self.goals.steer, unfinished=self.goals.unfinished,
                           # Which mailbox the round seam drains. Not `ctx["session_dir"]`,
                           # which a subagent shares: a subagent is not the agent peers
                           # are talking to.
                           peer_sid=self.sess.id,
                           # The event itself: generate() clears it as it consumes it,
                           # one press one call.
                           detach=ipc.background,
                           # The allowlist a program asked for, or everything installed.
                           allow=allow,
                           hold=self.hold if self.parent else None, news=take_news,
                           # Who the calls that need asking go to, per mode.
                           ask=ask, auto=screen)
            def named(type_, data, *rest):
                # The same few words that name a thought in the chat are on the pill, for
                # somebody who is in another app.
                self._on_pill(data.get("token") if data.get("state") == "step_name" else "")
                return ipc.send(type_, data, *rest)
            live = stepname.Live(named, text)
            for chunk in gen:
                typ = chunk.get("type")
                if typ == "thinking": live.feed(chunk.get("text") or "")
                if typ == "round":
                    live.over()
                    # Yielded before the request is made, so stopping here spends
                    # nothing. A budget is in rounds because that is what costs money,
                    # and a round that never opened is not one.
                    rounds += 1
                    if max_rounds and rounds > max_rounds:
                        stopped = "max_rounds"
                        break
                    # generate() takes its own rollback mark right before yielding
                    # this, so the two stay in step.
                    round_mark = len(self.messages)
                    round_cost = {}
                    # Committed before the mark is taken: pending state is consistent
                    # here, so a force-kill loses only this round.
                    self.sess.commit()
                    saved()
                    self.sess.round_start()
                elif typ == "assistant":
                    self.sess.add_assistant(chunk.get("thinking", ""), chunk.get("content", ""),
                                            chunk.get("tool_calls") or [], usage=round_cost)
                    # A step just closed: its thought and the calls it made are the
                    # whole input a small model needs to name it, and the calls are
                    # about to run, which is the room the naming has.
                    self._on_pill(_first_words(chunk.get("content", "")))
                    stepname.maybe_name(named, chunk.get("thinking", ""),
                                        chunk.get("tool_calls") or [], text,
                                        keep=partial(self.sess.name_step, chunk.get("thinking", "")),
                                        called=live.over())
                elif typ == "cancelled":
                    # No rewind: the loop closed the round off and every tool_call has
                    # an interrupted result, so messages is resumable.
                    self.messages = chunk.get("messages", self.messages)
                    self.sess.commit()
                    self.pending_note = chunk.get("note", "")
                    stopped = "deadline" if out_of_time() and not ipc.cancelled() else "cancelled"
                    yield "token", {"state": "cancelled", "token": "cancelled",
                                    "status": "cancelled", "msg_count": len(self.messages),
                                    "result": outcome(stopped)}
                elif typ == "failed":
                    # A dropped connection, handled like a cancel: the round was closed
                    # off, so what streamed is kept.
                    self.messages = chunk.get("messages", self.messages)
                    self.sess.commit()
                    self.pending_note = chunk.get("note", "")
                    stopped = "error"
                    _, full = failure(chunk.get("error") or "The connection was lost")
                    yield "token", {"state": "error", "short": "Reply cut off", "status": "error", "kept": True,
                                    "token": f"{full}\nWhat had arrived was kept. Send another message to continue.",
                                    "msg_count": len(self.messages),
                                    "result": outcome("error")}
                elif typ == "compacting":
                    # A fold is a model call: the screen would otherwise sit on
                    # "thinking" for however long the summarizer takes, with nothing
                    # saying what the wait is for. Its own state, so the frontend can
                    # draw it quietly and differently.
                    yield "status", self.fold_fields(chunk)
                    # The history may be a new and shorter one, so an error later in this
                    # round goes back to its end and not to a place in the old one.
                    if chunk.get("stage") == "done": round_mark = len(self.messages)
                elif typ == "goal":
                    yield "status", {"state": "goal", "goal": self.goals.fields(bool(chunk.get("checking")))}
                elif typ == "retry":
                    # No "status" key, same as rate: a frontend must not be knocked off
                    # thinking or tooling by it.
                    yield "status", {"state": "retry", "attempt": chunk.get("attempt", 0),
                                     "of": chunk.get("of", 0), "secs": chunk.get("secs", 0),
                                     "error": chunk.get("error", "")}
                elif typ == "rate":
                    yield "status", {"state": "rate", **context.rate_fields(chunk)}
                elif typ == "usage":
                    # Its own status rather than a field on the next token: a tool loop
                    # can run for minutes without one.
                    fields = self.remember_turn(chunk)
                    # Kept for the assistant record about to be written: the counts
                    # arrive one yield before the turn they describe.
                    round_cost = usage.stamp(fields, self.settings["provider"],
                                             self.settings.get("model", ""))
                    out = {**self.context_fields(chunk.get("usage")), **fields}
                    if out:
                        yield "status", {"state": "usage", **out}
                elif typ == "done":
                    self.messages = chunk.get("messages", self.messages)
                    self.sess.commit()
                    # After the commit, so the namer reads a turn count that has
                    # happened. At most three times per session, own thread.
                    naming.maybe_start(self.sess)
                    yield "token", {"state": "done", "token": "done", "status": "done",
                                    "msg_count": len(self.messages),
                                    "result": outcome("done"),
                                    **self.context_fields(chunk.get("usage")), **self.remember_turn(chunk)}
                elif typ == "tool_calls":
                    yield "token", {"state": "tool_calls", "token": chunk.get("text"), "status": "tooling"}
                elif typ == "background":
                    # Its own state rather than folded into tool_output: one closes a
                    # row, this one says it will not close for a while.
                    job = chunk.get("job", {})
                    yield "token", {"state": "background", "token": job.get("job", ""),
                                    "result": job, "status": "tooling"}
                elif typ == "peer":
                    # Only a message that arrived is recorded. One that went out is not:
                    # the call that sent it is already on the record, and a second entry
                    # would double it. `peer_in` tells the two apart -- the other name on
                    # a sent row is the recipient's, so it cannot.
                    if chunk.get("peer_in"):
                        # From the chunk: a message that landed mid-turn has no
                        # `peer_tag` at all (a person started the turn), so reading
                        # the body from the tag recorded the peer's words as empty --
                        # and on a peer-started turn it recorded the *starting*
                        # message a second time under the wrong sender.
                        self.sess.add_peer(chunk.get("from_peer", ""), chunk.get("peer_name", ""),
                                           chunk.get("from_cwd", ""), chunk.get("body", ""))
                    shown = chunk.get("text", "")
                    if shown:
                        yield "token", {"state": "peer", "token": shown, "status": "running"}
                elif typ == "peer_waiting":
                    # A message that has landed but has not been handed to the model
                    # yet: the round it arrived in is still running, and the words
                    # themselves go in at that round's own seam. So there is nothing to
                    # record and nothing to draw as a line of the conversation -- the
                    # record happens once, when the message is delivered, and this only
                    # says the round that is running has something waiting behind it.
                    yield "token", {"state": "peer_waiting", "status": "tooling",
                                    "from_peer": chunk.get("from_peer", ""),
                                    "peer_name": chunk.get("peer_name", ""),
                                    "result": {"n": chunk.get("n", 1)}}
                elif typ == "notice":
                    # Recorded by the peer branch above, or as the user's turn below --
                    # marked as a note, so reopening the conversation draws runtime text
                    # as the notice it was and not as something the person typed. A
                    # `local` one is for the screen: the model was never told it. What a
                    # person typed is theirs whoever's message started the turn.
                    if not chunk.get("local") and (not peer_from or chunk.get("from_user") or chunk.get("goal") or carried):
                        self.sess.add_user(chunk.get("text", ""), chunk.get("images") or None,
                                           note=True, said=chunk.get("said"), show=chunk.get("show"))
                    # Only the runtime half goes to the frontend: it drew the user's
                    # line when they typed it.
                    shown = chunk.get("show", chunk.get("text", ""))
                    if shown:
                        yield "token", {"state": "notice", "token": shown, "status": "running",
                                        **({"tone": chunk["tone"]} if chunk.get("tone") else {}),
                                        **({"compacted": chunk["compacted"]} if chunk.get("compacted") else {})}
                elif typ == "tool_output":
                    result = chunk.get("result", {})
                    name = chunk.get("name")
                    self.goals.worked = True
                    # Taken before the record is added: this is the index the call is
                    # filed under, and what tool.detail is asked for.
                    idx = sum(1 for r in self.sess.history() if r.get("t") == "tool")
                    self.sess.add_tool(name, result)
                    # The row gets the tool's own brief; the body it leaves out is in
                    # the record and in `messages`, where the model reads it.
                    yield "token", {"state": "tool_output", "token": name,
                                    "result": chunk.get("wire", result),
                                    "index": idx, "status": "tooling"}
                else:
                    yield "token", {"state": typ, "token": chunk.get("text"), "status": "running"}
        except Exception as e:
            # A turn that dies mid-round leaves an assistant message whose tool_calls
            # have no results, which the provider rejects. Rewind both.
            del self.messages[round_mark:]
            self.sess.rewind()
            self.sess.commit()
            if carried: self.children.unheard(carried)
            carried.clear()
            stopped = "error"
            # Named: this is the row a person reads when a turn dies, and str(e)
            # alone is a sentence with no subject. The round was rewound, so the
            # note also says the conversation is intact.
            faults.note("the turn", e, "the round was rewound and the conversation is whole")
            short, full = failure(e)
            yield "token", {"state": "error", "short": short,
                            "token": f"{full}\nThe last step was not kept. Send another message to continue.",
                            "status": "error", "result": outcome("error")}
        finally:
            # Closed rather than dropped: a round budget stops in the middle of the
            # generator, and what ran on the way out (a stream's own cleanup, a
            # provider socket) has to run here and not at collection.
            # Its own guard: a generator whose cleanup raises must not be what decides
            # whether `end_run` happens, or a client waits on a turn that is over.
            if gen is not None:
                try: gen.close()
                except Exception as e:
                    # Its own guard so the cleanup below still runs; said, because a
                    # provider socket left open is a leak nobody would ever see.
                    faults.note("closing the turn's generator", e, "the run is still closed below")
            # Anything typed during the turn that the loop never reached goes back on
            # the inbox and is answered as an ordinary next message.
            ipc.end_run()
            # The agent has let go of the computer, and the desktop says so. Not imported for
            # it: a turn that used no app has nothing to let go of.
            over.set()
            mac = sys.modules.get("tools._mac")
            if mac: mac.release()
        # After everything the turn recorded, a rewound round included.
        self.sess.add_end(stopped)
        self.sess.commit()
        saved()
        if family := self.children: family.parent_done(failed=stopped == "error")
        cachelife.learn(self.sess.records(), began)
        cachelife.prepare(lambda: ipc.send("status", {"state": "cache", **cachelife.fields(self.sess)}))
        yield "status", {"state": "cache", **cachelife.fields(self.sess)}
        if stopped == "max_rounds":
            # Said as a done, with the reason: the rounds that ran are whole and the
            # conversation is resumable, so this is a ceiling reached, not a failure.
            # Emitted after the cleanup rather than inside it: a generator may not
            # yield while it is being closed.
            yield "token", {"state": "done", "token": "done", "status": "done",
                            "msg_count": len(self.messages),
                            "result": outcome("max_rounds"),
                            **self.settings_fields()}
