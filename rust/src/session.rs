//! One conversation's observable state, folded from the worker's events.
//!
//! A port of the Go frontends' session layer: it owns the worker process, keeps
//! what the last event said, and sends. A UI reads the snapshot and nothing
//! else, which is the point -- the second frontend (a GUI, one day) should not
//! have to re-derive any of this from the wire.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::attach;
use crate::wire::{Envelope, Event, Goal, State};
use crate::worker::{self, Target, Worker};

/// Everything a status line draws, as of the last event.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub state: State,
    pub session_id: String,
    pub mode: String,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
    /// Which of `provider`, `model`, `effort` and `mode` were set for this chat alone.
    pub own: Vec<String>,

    /// What has to be true before the agent stops, with no text when nothing has to.
    pub goal: Goal,

    pub msgs: i64,
    pub turns: i64,
    pub last_token: String,
    pub error: String,

    /// Another agent's message is in this worker's mailbox and the round in flight
    /// has not carried it into the model yet, or `None` when nothing is waiting.
    ///
    /// The name the worker put on the knock, which may be empty when it named
    /// nobody: what is waiting is a fact either way. This is *not* the message.
    /// Nothing about the conversation changes here -- the words arrive later as the
    /// `peer` event a frontend already draws -- and this is only what a status line
    /// may say while the round that has it waits.
    pub peer_waiting: Option<String>,

    /// What a fold is doing, while it is doing one: "start" when the conversation
    /// is being summarized and "done" when it is over. A fold is a model call, so
    /// the screen would otherwise sit on "thinking" with nothing saying what the
    /// wait is for. Empty when no fold is running.
    pub compacting: String,
    /// Records the fold is replacing, and characters it frees: what the status line
    /// can say about the job in progress.
    pub compact_folded: i64,
    pub compact_freed: i64,
    /// How many of its model calls have come back, and of how many. Zero of zero when the
    /// worker did not say.
    pub compact_step: i64,
    pub compact_steps: i64,
    /// What was going on when it started, which is going on again when it is over.
    pub compact_over: State,

    pub context_left: i64,
    pub context_used: i64,
    /// That is an estimate, until the next reply after a compaction.
    pub context_guess: bool,
    /// When the provider probably lets go of the prompt of a long chat, or 0. See [`crate::cache`].
    pub cache_ends: i64,
    /// When the last reply of a long chat was, or 0.
    pub replied: i64,
    pub context_max: i64,

    /// The round that is generating, or the last one that did. Live figures are
    /// estimated from characters and say so; the provider's own count replaces
    /// them when the round is billed.
    pub phase: String,
    pub out_tokens: i64,
    pub think_tokens: i64,
    pub reply_tokens: i64,
    pub think_est: bool,
    pub tps: f64,
    pub think_tps: f64,
    pub reply_tps: f64,
    pub tps_est: bool,
}

/// One row of `session.list`: what a picker draws and what it loads by.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SessionMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub updated: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub frontend: String,
    #[serde(default)]
    pub turns: i64,
    #[serde(default)]
    pub records: i64,
    #[serde(default)]
    pub pinned: Option<String>,
}

/// Where the frontend was launched from and what it is, sent to the worker the
/// moment it says it is ready.
///
/// The worker records the cwd on the session and reads `frontmost_app` for its
/// app-scoped memories, so this is not decoration: an empty probe makes a
/// session that cannot say where it happened.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TerminalInfo {
    pub term: String,
    #[serde(rename = "term_program", skip_serializing_if = "String::is_empty")]
    pub program: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tty: String,
    #[serde(rename = "frontmost_app", skip_serializing_if = "String::is_empty")]
    pub frontmost_app: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cwd: String,
}

impl TerminalInfo {
    pub fn is_empty(&self) -> bool {
        self.term.is_empty() && self.cwd.is_empty() && self.program.is_empty()
    }
}

pub struct Session {
    pub worker: Worker,
    pub snap: Snapshot,
    pub terminal: TerminalInfo,
    /// Sessions the worker last listed, newest first.
    pub sessions: Vec<SessionMeta>,
    /// Envelope types this frontend took no action on. Counted rather than
    /// silently dropped, so the UI can say what it is not drawing.
    pub unhandled: u64,
    /// The id the last message went out under. What answers it carries the same one,
    /// which is how a message typed into a running turn is known when the worker
    /// comes back to it afterwards.
    pub last_chat: String,
    /// What the worker has been asked and has not answered.
    due: Due,
    seq: u64,
    events: Receiver<Event>,
}

/// What a `compacting` envelope does to the snapshot.
///
/// One asked for at the prompt runs with no turn in flight, so the state is moved to
/// Running for the frame to have a reason to say anything. One inside a turn is a step of
/// it, and the turn is still going when it ends, so the state goes back to what it was.
///
/// Free, rather than a method, so it can be asserted without a spawned worker.
pub fn compact_state(snap: &mut Snapshot, stage: &str, folded: i64, freed: i64) {
    let on = snap.compacting == "start";
    match stage {
        "start" | "step" => {
            if !on {
                snap.compact_over = snap.state.clone();
            }
            snap.compacting = "start".into();
            snap.state = State::Running;
        }
        _ => {
            if on {
                snap.state = snap.compact_over.clone();
            }
            snap.compacting = stage.to_string();
        }
    }
    (snap.compact_folded, snap.compact_freed) = (folded, freed);
    (snap.compact_step, snap.compact_steps) = (0, 0);
}

impl Snapshot {
    /// How many tokens of the context the chat takes, and whether that is an estimate. `None` when
    /// nobody knows, which is not the same as the 0 of a chat that has had no answer yet.
    pub fn context(&self) -> Option<(i64, bool)> {
        (self.context_used > 0 || self.msgs <= 1).then_some((self.context_used.max(0), self.context_guess))
    }

    /// Fold one event in.
    pub fn apply(&mut self, ev: &Event) {
        let p = &ev.payload;

        // The coarse state is `status` when the envelope carries one, and the
        // two that end a run otherwise. `tooling` is the same state as running,
        // named for what the run is doing; `State::from` settles that.
        let status = ev.status();
        if !status.is_empty() {
            self.state = State::from(status);
        } else {
            match ev.state() {
                "error" => self.state = State::Error,
                "done" => {
                    self.state = State::Done;
                    self.turns += 1;
                }
                _ => {}
            }
        }

        if let Some(s) = &p.session_id {
            self.session_id = s.clone();
        }
        if let Some(s) = &p.mode {
            self.mode = s.clone();
        }
        if let Some(s) = &p.title {
            self.title = s.clone();
        }
        if let Some(s) = &p.effort {
            self.effort = s.clone();
        }
        if let Some(own) = &p.own {
            self.own = own.clone();
        }
        if let Some(goal) = &p.goal {
            self.goal = goal.clone();
        }
        if let Some(s) = &p.provider {
            self.provider = s.clone();
        }
        if let Some(s) = &p.model {
            self.model = s.clone();
        }
        if let Some(n) = p.msg_count {
            self.msgs = n;
        }
        if let Some(n) = p.context_left {
            self.context_left = n;
        }
        if let Some(n) = p.context_used {
            (self.context_used, self.context_guess) = (n, p.context_guess);
        }
        if let Some(n) = p.context_max {
            self.context_max = n;
        }
        if let Some(n) = p.cache_ends {
            self.cache_ends = n;
        }
        if let Some(n) = p.replied {
            self.replied = n;
        }
        if let Some(s) = &p.phase {
            self.phase = s.clone();
        }
        if let Some(n) = p.out_tokens {
            self.out_tokens = n;
        }
        if let Some(n) = p.think_tokens {
            self.think_tokens = n;
            self.think_est = p.think_est.unwrap_or(false);
        }
        if let Some(n) = p.reply_tokens {
            self.reply_tokens = n;
        }
        if let Some(v) = p.tps {
            self.tps = v;
            self.tps_est = p.tps_est.unwrap_or(false);
        }
        if let Some(v) = p.think_tps {
            self.think_tps = v;
        }
        if let Some(v) = p.reply_tps {
            self.reply_tps = v;
        }

        // A knock from another agent. It says a message is waiting behind the round
        // in flight; it is not the message, so no row is added for it and the words
        // themselves still arrive as the `peer` event. Cleared the moment they land,
        // and at every end of a turn: a knock nobody delivered is not a reason for
        // the screen to go on announcing it.
        if ev.state() == "peer_waiting" {
            self.peer_waiting = Some(p.peer_name.clone().unwrap_or_default());
        } else if ev.state() == "peer" {
            self.peer_waiting = None;
        }
        if matches!(self.state, State::Done | State::Cancelled | State::Error) {
            self.peer_waiting = None;
        }

        // A fold in progress. Its own field rather than part of `state`, because a
        // fold is not the turn changing what it is doing: the turn is still running
        // and will carry on being one when the fold is over.
        if ev.state() == "compacting" {
            compact_state(self, p.stage.as_deref().unwrap_or(""),
                          p.folded.unwrap_or(0), p.freed.unwrap_or(0));
            (self.compact_step, self.compact_steps) = (p.step.unwrap_or(0), p.steps.unwrap_or(0));
            // It ended with every call answered, so the chat is a new and shorter one. The size
            // it had is wrong now, also where the worker does not say what the new one is.
            if p.context_used.is_none() && self.compacting == "done" && self.compact_steps > 0 && self.compact_step == self.compact_steps {
                (self.context_used, self.context_left, self.context_guess) = (0, 0, false);
            }
        }
        // Cleared by any state that says a turn ended, like the knock above: a
        // fold that never reported its end must not leave the screen saying it.
        if matches!(self.state, State::Done | State::Cancelled | State::Error) {
            self.compacting.clear();
            self.goal.checking = false;
        }

        let token = ev.token_text();
        if !token.is_empty() {
            self.last_token = token;
        }
        // The error text of a failed turn arrives as the token on the events
        // that carry one, and as `error` on the ones that do not.
        if let Some(e) = p.short.as_ref().or(p.error.as_ref()) {
            self.error = e.clone();
        } else if ev.state() == "error" && !self.last_token.is_empty() {
            self.error = self.last_token.clone();
        }

        if ev.state() == "ready" {
            if let Some(p) = &p.provider {
                self.provider = p.clone();
            }
            if let Some(m) = &p.model {
                self.model = m.clone();
            }
        }
    }

    /// `Compacting the chat, 3 of 14`, while one is going on.
    pub fn compacting_words(&self) -> Option<String> {
        (self.compacting == "start").then(|| match (self.compact_step, self.compact_steps) {
            (step, steps) if step > 0 && steps > 0 => format!("Compacting the chat, {step} of {steps}"),
            _ => "Compacting the chat".to_string(),
        })
    }
}

/// This worker now holds a different conversation: everything the last one measured
/// goes, and the one thing that is the worker's rather than a conversation's stays.
///
/// Called on the `status {state:"session"}` envelope the worker sends *before* it
/// replays, which is what makes a status row belong to one conversation: the gauge,
/// the rate and the counts of the one just left would otherwise be read against the
/// next one's. `session_id`, the provider, the model and the effort are written by
/// that same envelope a moment later, so they are not carried across here. `mode` is,
/// because it is the process's permission mode and no session owns it.
///
/// Free, rather than a method, so it can be asserted without a spawned worker.
pub fn rehomed(snap: &mut Snapshot) {
    let mode = std::mem::take(&mut snap.mode);
    *snap = Snapshot::default();
    snap.mode = mode;
}

impl Session {
    pub fn start(home: Option<&Path>, cwd: Option<&Path>) -> Result<Session, String> {
        Session::start_on(&Target::Local, home, cwd)
    }

    /// Attach to the worker hosted on `host`, starting one there if there is none.
    ///
    /// The **detachable** half of a box: the worker is a child of a pane on that machine,
    /// so this session is a client of it rather than its parent. Dropping the session ends
    /// the view, not the work, and a turn in flight keeps going with this machine off.
    pub fn attach_on(host: &crate::hosts::Host) -> Result<Session, String> {
        let (worker, events) = Worker::attach(host)?;
        Ok(Session {
            worker,
            snap: Snapshot::default(),
            terminal: terminal_for(&Target::Remote(host.clone())),
            sessions: Vec::new(),
            unhandled: 0,
            last_chat: String::new(),
            due: Due::starting(),
            seq: 0,
            events,
        })
    }

    /// Start on one machine. `cwd` is a path on *that* machine and is ignored for
    /// a remote worker, whose own entry names where it starts; `home` is only the
    /// local one, for the same reason.
    pub fn start_on(
        target: &Target,
        home: Option<&Path>,
        cwd: Option<&Path>,
    ) -> Result<Session, String> {
        let script = worker::worker_path()?;
        let python = worker::python(&script)?;
        let (worker, events) = Worker::spawn(target, &python, &script, home, cwd)?;
        Ok(Session {
            worker,
            snap: Snapshot::default(),
            terminal: terminal_for(target),
            sessions: Vec::new(),
            unhandled: 0,
            last_chat: String::new(),
            due: Due::starting(),
            seq: 0,
            events,
        })
    }

    /// Everything that has arrived since the last call. Returned as an owned
    /// list so the caller can hold the session mutably while it reads them.
    pub fn drain(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            self.due.hear(&ev);
            out.push(ev);
        }
        out
    }

    /// Fold one event in, and answer it if it was a request: the worker asks
    /// for the terminal envelope whenever it comes up, echoing the id it asked
    /// under.
    pub fn on_event(&mut self, ev: &Event) {
        if matches!(ev.state(), "ready" | "startup") && !self.terminal.is_empty() {
            let data = serde_json::to_value(&self.terminal).unwrap_or(Value::Null);
            let _ = self.worker.send(&Envelope::new("terminal", ev.env.id.clone(), data));
        }
        self.apply(ev);
    }

    fn apply(&mut self, ev: &Event) {
        self.snap.apply(ev);
        if ev.env.kind == "sessions" && let Some(list) = ev.env.data.get("sessions") {
            self.sessions = serde_json::from_value(list.clone()).unwrap_or_default();
        }
    }

    /// A session id, short enough to read on a status line.
    pub fn short_id(&self) -> String {
        self.snap.session_id.chars().take(15).collect()
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.seq += 1;
        let id = format!("{prefix}-{}", self.seq);
        self.due.0.insert(id.clone(), Instant::now());
        id
    }

    /// Whether an answer is on its way, which is when to look for one often. A loop that
    /// waits on the keyboard does not hear the worker, and most answers take milliseconds.
    pub fn expecting(&self) -> bool {
        self.due.any()
    }

    /// Send a user message, with whatever pictures were attached to it.
    ///
    /// The worker takes them as `[{"name", "b64"}]` on the same envelope as the
    /// text (see `main.py`'s `chat` action): only the payload reaches the model,
    /// and the name is what `attachment_note` tells it the picture was called.
    pub fn chat(&mut self, text: &str, images: &[attach::Image]) -> Result<(), String> {
        self.chat_as(text, images, false, None)
    }

    /// The same, with whether the words were spoken, which the model is told, and what the
    /// person pointed at meanwhile, as the voice helper gave it.
    pub fn chat_as(&mut self, text: &str, images: &[attach::Image], voice: bool, pointed: Option<serde_json::Value>) -> Result<(), String> {
        // Only when this message starts a run. Sent into one already going, it
        // is a mid-turn message and the readouts belong to the round in flight:
        // clearing them there would blank a live rate every time you typed.
        //
        // The state set here is a claim, not a measurement: nothing here knows
        // what the text is, and a message that is only a command starts no loop
        // at all. The worker is the side that knows, and it takes the claim back
        // with an `idle` when there is nothing to run -- so a frontend draws a
        // spinner the instant it sends, and it goes away when it should.
        if !self.snap.state.busy() {
            self.snap.peer_waiting = None;
            self.snap.phase.clear();
            self.snap.tps = 0.0;
            self.snap.think_tps = 0.0;
            self.snap.reply_tps = 0.0;
            self.snap.out_tokens = 0;
            self.snap.think_tokens = 0;
            self.snap.reply_tokens = 0;
            self.snap.state = State::Running;
        }
        self.snap.msgs += 1;
        self.message("chat", json!({}), text, images, voice, pointed)
    }

    /// Write to an agent this chat has started, or start one with `child.new` in place of
    /// `child.input`. The figures here are the chat's own, so they stay as they are.
    pub fn child_as(&mut self, child: Option<&str>, text: &str, images: &[attach::Image], voice: bool, pointed: Option<Value>) -> Result<(), String> {
        match child {
            Some(id) => self.message("child.input", json!({ "child_id": id }), text, images, voice, pointed),
            None => self.message("child.new", json!({}), text, images, voice, pointed),
        }
    }

    fn message(&mut self, action: &str, mut data: Value, text: &str, images: &[attach::Image], voice: bool, pointed: Option<Value>) -> Result<(), String> {
        let id = self.next_id("msg");
        self.last_chat = id.clone();
        data["text"] = text.into();
        data["images"] = images.iter().enumerate().map(|(i, image)| image.json(i + 1)).collect();
        if voice {
            data["voice"] = true.into();
        }
        if let Some(at) = pointed {
            data["pointed"] = at;
        }
        self.worker.send(&Envelope::cmd(id, action, data))
    }

    /// Abandon the run in flight, leaving the worker alive. It lands wherever
    /// the run is: opening the request, between chunks, between tool calls, and
    /// inside one.
    pub fn cancel(&mut self) -> Result<(), String> {
        let id = self.next_id("cancel");
        self.worker.send(&Envelope::cmd(id, "cancel", json!({})))
    }

    /// Push the running call into the background. Discarded by the worker when
    /// nothing is in flight, so it is only worth offering while a tool runs.
    pub fn background(&mut self) -> Result<(), String> {
        let id = self.next_id("bg");
        self.worker.send(&Envelope::cmd(id, "background", json!({})))
    }

    /// Ask for a message back that is still waiting to be read.
    pub fn recall(&mut self, chat: &str) -> Result<(), String> {
        let id = self.next_id("recall");
        self.worker.send(&Envelope::cmd(id, "chat.recall", json!({ "id": chat })))
    }

    /// Any other worker command: `session.list`, `session.load`, `session.new`,
    /// `provider.use`, `context.report`, `usage.report`.
    pub fn command(&mut self, action: &str, fields: Value) -> Result<(), String> {
        let id = self.next_id("cmd");
        self.worker.send(&Envelope::cmd(id, action, fields))
    }

    /// Answer a request the worker made of this frontend, echoing its id. The
    /// worker blocks until it arrives, which is why a permission prompt left
    /// unanswered stays open rather than being dropped.
    pub fn reply(&mut self, id: &str, kind: &str, fields: Value) -> Result<(), String> {
        self.worker.send(&Envelope::new(kind, id, fields))
    }

    /// Done -> Idle, for a UI that wants the spinner to stop after a while.
    pub fn mark_idle(&mut self) -> bool {
        if !matches!(self.snap.state, State::Done | State::Cancelled) {
            return false;
        }
        self.snap.state = State::Idle;
        true
    }

    pub fn close(&mut self) {
        let _ = self.worker.close();
    }
}

/// The terminal facts to send to a worker on `target`.
///
/// The cwd is where **this** machine was standing, and the worker stamps it on the
/// session it holds, which is the fact recall matches on. A worker on another box
/// holds a session whose folder is over there, so a path from here names nothing
/// when it arrives: it is dropped rather than written down, and that box's own
/// `hosts.json` entry says where the worker stands instead. The rest of the probe
/// (which terminal, which app was in front) is true from either end of the pipe.
pub fn terminal_for(target: &Target) -> TerminalInfo {
    let mut t = probe_terminal();
    if matches!(target, Target::Remote(_)) {
        t.cwd.clear();
    }
    t
}

/// The terminal facts the worker records on a session: where this was run from,
/// and which app was in front of it.
pub fn probe_terminal() -> TerminalInfo {
    let mut t = TerminalInfo {
        term: std::env::var("TERM").unwrap_or_default(),
        program: std::env::var("TERM_PROGRAM").unwrap_or_default(),
        ..Default::default()
    };
    t.tty = run("tty").unwrap_or_default();
    t.frontmost_app = frontmost_app();
    t.cwd = working_dir();
    t
}

/// The directory the user was standing in, which is not always this process's.
/// `CUACODE_CWD` wins: run.sh launches a frontend from the repo root so the
/// worker can be found, and the session should still say where you were.
pub fn working_dir() -> String {
    if let Ok(dir) = std::env::var("CUACODE_CWD") {
        if !dir.is_empty() {
            return dir;
        }
    }
    std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| ".".into())
}

fn frontmost_app() -> String {
    #[cfg(target_os = "macos")]
    {
        run_with("osascript", &["-e",
            "tell application \"System Events\" to get name of first process whose frontmost is true"])
        .unwrap_or_default()
    }
    #[cfg(not(target_os = "macos"))]
    {
        String::new()
    }
}

fn run(cmd: &str) -> Option<String> {
    run_with(cmd, &[])
}

fn run_with(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

/// What has been asked for, by id, and when.
struct Due(HashMap<String, Instant>);

impl Due {
    /// Some things are never answered, and this is long enough for the ones that are.
    const PATIENCE: Duration = Duration::from_secs(10);
    const READY: &'static str = "ready";

    /// A worker coming up owes its first word.
    fn starting() -> Due {
        Due(HashMap::from([(Due::READY.to_string(), Instant::now())]))
    }

    fn hear(&mut self, ev: &Event) {
        self.0.remove(&ev.env.id);
        if ev.state() == Due::READY || ev.env.id == "worker-exit" {
            self.0.remove(Due::READY);
        }
    }

    fn any(&self) -> bool {
        self.0.values().any(|at| at.elapsed() < Due::PATIENCE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_expected_until_it_comes_or_never_will() {
        let ev = |id: &str, state: &str| crate::wire::parse(&format!(r#"{{"type":"status","id":"{id}","data":{{"state":"{state}"}}}}"#)).unwrap();
        let mut due = Due::starting();
        assert!(due.any());
        due.hear(&ev("x", "startup"));
        assert!(due.any(), "it is not up yet");
        due.hear(&ev("x", "ready"));
        assert!(!due.any());
        due.0.insert("cmd-1".into(), Instant::now());
        due.hear(&ev("cmd-2", ""));
        assert!(due.any(), "that was the answer to something else");
        due.hear(&ev("cmd-1", ""));
        assert!(!due.any());
        if let Some(long_ago) = Instant::now().checked_sub(Due::PATIENCE) {
            due.0.insert("cmd-3".into(), long_ago);
            assert!(!due.any(), "nobody is looked for forever");
        }
    }

    #[test]
    fn the_terminal_probe_says_where_this_is() {
        let t = probe_terminal();
        assert!(!t.cwd.is_empty(), "a session with no cwd cannot be recalled by directory");
        assert!(!t.is_empty());
    }

    /// The bug this pins: a session opened on another box recorded this machine's
    /// directory, because the terminal envelope carried it and the worker stamped
    /// it. One of `fuzzy`'s sessions said `/Users/.../personal` while its folder was
    /// on that box, so the rail, the location and recall all pointed at a path that
    /// does not exist there.
    #[test]
    fn a_remote_worker_is_not_told_where_this_one_stands() {
        let host = crate::hosts::Host {
            name: "box".into(),
            ssh: "box".into(),
            dir: "/srv/cuacode".into(),
            ..Default::default()
        };
        let here = terminal_for(&Target::Local);
        let there = terminal_for(&Target::Remote(host));
        assert!(!here.cwd.is_empty(), "this machine's own worker is told where it stands");
        assert!(there.cwd.is_empty(), "a path from here names nothing over there");
        assert_eq!(there.term, here.term, "the rest of the probe is true either way");
    }

    /// A fold typed at the prompt is visible while it runs, and gone after.
    ///
    /// The bug this pins: the session was Idle during a manual fold, so the frame
    /// reserved no status row and the worker sat in a model call with a screen that
    /// looked hung.
    #[test]
    fn a_fold_makes_the_screen_busy_and_then_lets_it_go() {
        let mut snap = Snapshot::default();
        assert_eq!(snap.state, State::Idle);

        compact_state(&mut snap, "start", 24, 18_000);
        assert_eq!(snap.compacting, "start");
        assert_eq!(snap.state, State::Running, "a fold with nothing else running must still show");
        assert_eq!((snap.compact_folded, snap.compact_freed), (24, 18_000));

        compact_state(&mut snap, "done", 0, 0);
        assert_eq!(snap.compacting, "done");
        assert_eq!(snap.state, State::Idle, "a finished fold did not finish a turn");
    }

    /// A turn that was already running is not knocked to Idle by a fold ending:
    /// an automatic fold happens mid-round, and the round carries on.
    #[test]
    fn a_fold_inside_a_turn_leaves_the_turn_alone() {
        let mut snap = Snapshot { state: State::Tools, ..Snapshot::default() };
        compact_state(&mut snap, "start", 2, 100);
        compact_state(&mut snap, "step", 2, 100);
        (snap.compact_step, snap.compact_steps) = (3, 14);
        assert_eq!(snap.compacting_words().as_deref(), Some("Compacting the chat, 3 of 14"));
        compact_state(&mut snap, "done", 0, 0);
        assert_eq!(snap.state, State::Tools);
        assert_eq!(snap.compacting_words(), None);
    }

    /// The next conversation's status row is its own: the figures of the one just
    /// left go, and the permission mode, which is the worker's, stays.
    #[test]
    fn a_rehomed_snapshot_keeps_only_what_is_not_the_conversation() {
        let mut snap = Snapshot {
            state: State::Done,
            session_id: "old".into(),
            mode: "bypass".into(),
            model: "old-model".into(),
            msgs: 12,
            turns: 3,
            context_used: 40_000,
            context_max: 200_000,
            tps: 61.5,
            error: "boom".into(),
            peer_waiting: Some("someone".into()),
            ..Snapshot::default()
        };
        rehomed(&mut snap);
        assert_eq!(snap.mode, "bypass", "the permission mode is the worker's, not a session's");
        assert_eq!(snap.state, State::Idle);
        assert!(snap.session_id.is_empty());
        assert_eq!((snap.msgs, snap.turns), (0, 0));
        assert_eq!((snap.context_used, snap.context_max), (0, 0));
        assert_eq!(snap.tps, 0.0);
        assert!(snap.error.is_empty() && snap.peer_waiting.is_none());
    }

    /// The size from before a compaction never stays, and the new one is an estimate until the
    /// next reply is counted.
    #[test]
    fn a_compaction_changes_how_full_the_context_is() {
        let mut snap = Snapshot::default();
        assert_eq!(snap.context(), Some((0, false)), "an empty chat");
        let mut hear = |data: &str| {
            snap.apply(&crate::wire::parse(&format!(r#"{{"type":"status","id":"a","data":{data}}}"#)).unwrap());
            snap.context()
        };
        assert_eq!(hear(r#"{"state":"session","context_used":239000,"msg_count":40}"#), Some((239_000, false)));
        assert_eq!(hear(r#"{"state":"compacting","stage":"done","step":0,"steps":3}"#), Some((239_000, false)), "it was stopped");
        assert_eq!(hear(r#"{"state":"compacting","stage":"done","step":3,"steps":3,"context_used":85000,"context_guess":true}"#), Some((85_000, true)));
        assert_eq!(hear(r#"{"state":"usage","context_used":80000,"context_guess":false}"#), Some((80_000, false)));
        assert_eq!(hear(r#"{"state":"compacting","stage":"done","step":3,"steps":3}"#), None, "a worker that does not say");
    }

    #[test]
    fn a_busy_state_is_running_or_tools() {
        assert!(State::from("running").busy());
        assert!(State::from("tooling").busy());
        assert!(!State::from("done").busy());
    }
}
