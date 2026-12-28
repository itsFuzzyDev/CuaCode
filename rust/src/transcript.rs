//! The conversation as rows, folded from the worker's events.
//!
//! Kept out of the drawing on purpose. The model can then be built and asserted
//! in a test with no terminal, no worker and no model call -- which is what the
//! fixture is for -- and a GUI frontend wanting the same shape does not have to
//! re-derive it from the wire.

use crate::attach::{Shown, Source};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::steps;
use crate::wire::{Compacted, Context, Event, Screen};

/// What kind of news a notice is, which is what its colour says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mood {
    /// Something that was asked for and was done.
    Good,
    #[default]
    Info,
    /// Something that did not work, or was left out.
    Warn,
}

/// One thing in the transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// What the user said, and what was with it. A replay says where a picture is and
    /// never sends it. `voice` is for words that were spoken, and `with` for what the model was
    /// told besides them.
    User { text: String, images: Vec<Shown>, voice: bool, with: Option<Box<Context>> },
    /// Runtime text the worker put in front of the model: recall pointers,
    /// project documentation, a finished background job, a skill body.
    /// Runtime text put in front of the model. A tagged block -- recall
    /// pointers, project docs, a skill body, the interrupt note -- keeps only
    /// its head line: the payload is for the model, not for the reader.
    Notice { head: String, hidden: usize, mood: Mood },
    /// Two agents talking: a message that arrived from a peer, or one that went out
    /// to one. Its own row because neither half is the person's: a peer's words drawn
    /// as the user's line would be a lie, and folded into a notice they would read as
    /// another note about this machine.
    Peer { head: String, text: String },
    /// Streamed text, and which assistant message it belongs to. The block is
    /// what stops a later answer being appended to an earlier one: two
    /// different blocks are two different rows, however little separates them
    /// on screen.
    Thinking { text: String, block: u64, name: Option<String> },
    Content { text: String, block: u64 },
    /// A call, and the result that came back against it. `result` is a summary,
    /// never a body: a shell result is kilobytes and a row is a line.
    ///
    /// `args` is a summary too, one key of it, and `call` is the arguments exactly
    /// as the wire sent them. Both are here on purpose: a frontend that draws a
    /// line wants the summary, and one that draws a call shape -- `write(path)` --
    /// or opens the call in full needs what the summary clipped away.
    Tool {
        name: String,
        args: String,
        call: Value,
        result: Option<String>,
        index: Option<i64>,
    },
    Error(String),
}

impl Row {
    /// A notice, collapsed to the line that says what it is.
    ///
    /// The worker prefixes a user turn with runtime text that is addressed to
    /// the model: recall pointers, project documentation, a skill body, the
    /// note left by an interrupt. All of it arrives as one blob wrapped in a
    /// `<tag>` block, and a chat log that prints the blob whole is a chat log
    /// nobody can read. The head line names the thing; a count says how much is
    /// behind it. The text itself is on the session's records, so nothing is
    /// lost by not drawing it.
    fn notice(text: String, mood: Mood) -> Row {
        let tagged = text.lines().any(|l| {
            let t = l.trim();
            t.starts_with('<') && t.ends_with('>') && t.len() > 2
        });
        let mut lines = text.lines();
        let head = lines.next().unwrap_or("").trim().to_string();
        let rest = lines.filter(|l| !l.trim().is_empty()).count();
        // A tagged block keeps its head and its count; an untagged one is a single
        // line of runtime words and is drawn as written.
        let (head, hidden) = if tagged {
            (head, rest)
        } else {
            (text.trim().to_string(), 0)
        };
        Row::Notice { head: reworded(&head).unwrap_or(head), hidden, mood }
    }

    /// A peer row, from the head line the worker sent and whatever it hid.
    ///
    /// The head is the whole point of it -- "agent x to y" -- so it is taken as
    /// written rather than re-derived here, and the body is whatever the worker put
    /// after the first newline.
    fn peer(text: String) -> Row {
        let mut lines = text.lines();
        let head = lines.next().unwrap_or("").trim().to_string();
        let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
        Row::Peer { head, text: body }
    }
}

/// How a call came out. Read off the result once, because the row keeps only words
/// and a frontend that has to say "failed" should not be reading them back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Why, in a few words: `exit 1`, `timed out`, or the tool's own sentence.
    Failed(String),
    /// A person, or the permission model, said no.
    Refused,
    /// Esc landed while it was running.
    Stopped,
    /// Esc landed before it started. The worker answers these so the round stays
    /// legal; nothing happened, so nothing is worth saying.
    NeverRan,
    Background,
}

/// What a result said that its row's one line does not keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub outcome: Outcome,
    pub created: bool,
    pub unchanged: bool,
    /// Lines, and only when every one of them was counted.
    pub added: Option<usize>,
    pub removed: Option<usize>,
    /// How much came back: `48 lines`, `4 matches`.
    pub found: Option<(usize, &'static str)>,
    /// What was done in an app, one for each step, as the Mac helper says it.
    pub did: Vec<String>,
}

/// How a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Done,
    Stopped,
    Failed,
    /// The message was only a command, so nothing ran.
    Command,
    /// A reopened conversation whose records do not say.
    Unknown,
}

/// What a turn cost, as far as anything measured it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct End {
    pub how: How,
    pub secs: Option<f64>,
    /// Billed output tokens, and whether any part of the figure is an estimate.
    pub tokens: Option<(i64, bool)>,
    /// When that was, in seconds since 1970, when it was seen or written down.
    pub at: Option<i64>,
}

/// One turn's stretch of rows.
#[derive(Debug, Clone)]
pub struct Span {
    /// The message it answers. Usually the row at `from`; earlier when the message
    /// was typed into the turn before and read only after that one ended.
    pub user: Option<usize>,
    pub from: usize,
    pub until: Option<usize>,
    pub end: Option<End>,
    /// Running here and now, rather than read back from a record.
    live: bool,
    started: Option<Instant>,
    billed: i64,
    /// The round in flight, estimated. The provider's own count replaces it.
    guess: i64,
}

impl Span {
    /// Seconds so far, or `None` when this screen did not see it start.
    pub fn secs(&self) -> Option<f64> {
        self.started.map(|at| at.elapsed().as_secs_f64())
    }

    pub fn tokens(&self) -> Option<(i64, bool)> {
        let n = self.billed + self.guess;
        (n > 0).then_some((n, self.guess > 0))
    }
}

#[derive(Debug, Default)]
pub struct Transcript {
    pub rows: Vec<Row>,
    /// The assistant message the next streamed text belongs to. Bumped when the
    /// model is asked again -- by a tool call, or by a turn ending -- so an
    /// answer can never be glued onto the one before it.
    block: u64,
    /// The row that message is still being written into. Its own identity rather
    /// than "the last row", because rows arrive under it while it streams: a line
    /// typed mid-turn, a peer's message, a notice. Text that is still arriving
    /// belongs to the row it started in, wherever that row now sits.
    open: Option<usize>,
    /// Rows before this one belong to turns that are over. A call there with no
    /// result never ran: esc or a dropped link landed while it was being written,
    /// and the worker threw it away without a word.
    settled: usize,
    /// Why the last turn that failed did, in a word or two, or empty when nobody said.
    pub trouble: String,
    /// Notes beside the rows rather than fields on them, because the frontends
    /// destructure a row exhaustively and most of them want none of this.
    facts: HashMap<usize, Fact>,
    /// The whole text of a notice that is drawn as its head.
    told: HashMap<usize, String>,
    /// The notices a compaction left, and what each one did.
    compacted: HashMap<usize, Compacted>,
    /// What somebody was asked and what they answered, by the row that says both. No answer is
    /// one that was turned down.
    questions: HashMap<usize, (String, Option<String>)>,
    /// When a thought began, and how long it had run at its last word.
    thoughts: HashMap<usize, (Option<Instant>, f64)>,
    spans: Vec<Span>,
    /// Messages typed into a running turn, by the id they went out under. One the
    /// turn never read comes back as a turn of its own, answered under that id.
    typed: Vec<(usize, String)>,
    /// What was sent while a turn ran and nobody has read yet, oldest first. No row until
    /// it is read: a line in the chat says the model saw it there.
    waiting: Vec<Waiting>,
    /// The messages another agent wrote, and not the person.
    from_agent: HashSet<usize>,
    /// The window the agent is working in, for as long as the turn that does it runs.
    watched: Option<Screen>,
    /// Where the newest round's calls start and how many there are. Two rounds with
    /// no words between them sit side by side in `rows` and are still two rounds.
    batch: (usize, usize),
}

/// A message or a command that was sent and has not been read.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub text: String,
    /// What is attached.
    pub images: Vec<Shown>,
    /// The id it went out under, empty until it has.
    pub id: String,
    /// Whether it waits for the turn to end rather than for the next step.
    pub command: bool,
    pub voice: bool,
    /// Another agent wrote it, and not the person.
    pub agent: bool,
}

/// An attachment as the worker tells of it. One without a name is not one.
fn shown(image: &crate::wire::ImageRef) -> Option<Shown> {
    let source = image.file.clone().map_or(Source::Unknown, Source::File);
    Some(Shown { name: image.name.clone()?, source })
}

impl Transcript {
    /// Fold one event in. Returns whether it drew anything.
    pub fn apply(&mut self, ev: &Event) -> bool {
        let moved = self.keep_waiting(ev);
        self.keep_time(ev);
        let told = self.keep_context(ev);
        let drew = self.fold(ev) || moved || told;
        match (ev.env.kind.as_str(), ev.state(), ev.status()) {
            ("token", "done", _) => self.close(How::Done),
            ("token", "cancelled", _) => self.close(How::Stopped),
            ("token", "error", "error") => self.close(How::Failed),
            ("status", _, "idle") => self.close(How::Command),
            _ if ev.env.id == "worker-exit" => self.close(How::Failed),
            _ => {}
        }
        drew
    }

    fn fold(&mut self, ev: &Event) -> bool {
        match (ev.env.kind.as_str(), ev.state()) {
            ("token", "user") => {
                let images = ev.payload.images.iter().filter_map(shown).collect();
                let agent = ev.env.data["sender"] == "agent";
                // One that a worker has been sent and has not read. The screen that sent it
                // has it already.
                if ev.env.data["waiting"] == true {
                    if !self.waiting.iter().any(|w| w.id == ev.env.id) {
                        self.waiting.push(Waiting { text: ev.token_text(), images, id: ev.env.id.clone(), command: false, voice: ev.payload.voice, agent });
                    }
                    return true;
                }
                if agent {
                    self.from_agent.insert(self.rows.len());
                }
                // One typed into a turn that was running, which is where it still belongs.
                if ev.env.data.get("mid").is_some() {
                    self.typed.push((self.rows.len(), String::new()));
                    self.rows.push(Row::User { text: ev.token_text(), images, voice: ev.payload.voice, with: ev.payload.context.clone().map(Box::new) });
                    return true;
                }
                self.next_block();
                self.close(How::Unknown);
                // Of a turn that is going on, it says since when and what that has cost.
                let running = ev.env.data["running"].as_f64().map(|secs| Instant::now().checked_sub(Duration::from_secs_f64(secs.max(0.0))));
                self.begin(Some(self.rows.len()), running.is_some(), running.flatten());
                if let (Some(span), Some(n)) = (self.spans.last_mut(), ev.env.data["tokens"].as_i64()) {
                    span.billed = n;
                }
                self.rows.push(Row::User { text: ev.token_text(), images, voice: ev.payload.voice, with: ev.payload.context.clone().map(Box::new) });
                true
            }
            ("token", "notice") => {
                // A todo note is the plan's own state said again: the plan is a row on
                // the screen already, on the `todo` call that made it, and a notice
                // here put a line between that call and the one after it. It stays on
                // the records, where the model reads it.
                let text = ev.token_text();
                let head = text.trim_start();
                // The second is how chats saved before the wording changed have it.
                if (head.starts_with("To-do list:") || head.starts_with("todo:")) && text.contains("<todo_status>") {
                    return false;
                }
                // Said the same way now and when the chat is opened again, by which time
                // the worker's own sentence about it is gone.
                if let Some(did) = &ev.payload.compacted {
                    self.compacted.insert(self.rows.len(), did.clone());
                    let short = did.stale || did.failed.is_some_and(|n| n > 0);
                    self.note(steps::compacted(did), if short { Mood::Warn } else { Mood::Good });
                    return true;
                }
                let mood = match ev.env.data.get("tone").and_then(Value::as_str) {
                    Some("good") => Mood::Good,
                    Some("warn") => Mood::Warn,
                    _ => Mood::Info,
                };
                let row = Row::notice(text.clone(), mood);
                if matches!(row, Row::Notice { hidden, .. } if hidden > 0) {
                    self.told.insert(self.rows.len(), text);
                }
                self.rows.push(row);
                true
            }
            ("token", "peer") => {
                self.rows.push(Row::peer(ev.token_text()));
                true
            }
            ("token", "thinking") => {
                self.push_text(ev.token_text(), true);
                if let (Some(at), Some(secs)) = (self.open, ev.env.data.get("secs").and_then(Value::as_f64)) {
                    self.thoughts.insert(at, (None, secs));
                }
                if let Some(at) = self.open.filter(|_| !ev.status().is_empty()) {
                    // To the last word of it, not to whatever comes next: a model
                    // writing out a whole file is silent for as long as it takes, and
                    // that is not thinking.
                    let (since, secs) = self.thoughts.entry(at).or_insert((Some(Instant::now()), 0.0));
                    // The first of it can be from before this screen looked.
                    *since = since.or_else(|| Instant::now().checked_sub(Duration::from_secs_f64(*secs)));
                    *secs = since.map_or(*secs, |since| since.elapsed().as_secs_f64());
                }
                true
            }
            ("token", "content") => {
                self.push_text(ev.token_text(), false);
                true
            }
            ("token", "tool_calls") => {
                // A new assistant message: text after this belongs to a
                // different block, whatever sits between them on screen.
                self.next_block();
                self.calls(ev.token_text());
                true
            }
            // A turn that ended is the seam the next answer cannot cross. The
            // user's own line used to be it, and that cut a thought in half the
            // moment it was typed mid-turn.
            ("token", "done" | "cancelled") => {
                self.next_block();
                // Also when no turn was being kept, which is how a replay ends.
                self.settled = self.rows.len();
                false
            }
            ("token", "tool_output") => {
                self.result(ev);
                true
            }
            // A reopened turn's ending, off its records: how, how long and how much, each
            // only when they say.
            ("token", "turn_end") => {
                self.next_block();
                let how = match ev.env.data.get("how").and_then(Value::as_str) {
                    Some("done" | "max_rounds") => How::Done,
                    Some("cancelled" | "deadline") => How::Stopped,
                    Some("error") => How::Failed,
                    _ => How::Unknown,
                };
                let secs = ev.env.data.get("secs").and_then(Value::as_f64);
                let tokens = ev.env.data.get("tokens").and_then(Value::as_i64).map(|n| (n, false));
                let until = self.rows.len();
                if let Some(span) = self.spans.last_mut().filter(|s| s.end.is_none()) {
                    let at = ev.env.data.get("at").and_then(Value::as_i64);
                    span.end = Some(End { how, secs, tokens, at });
                    span.until = Some(until);
                    self.settled = until;
                }
                false
            }
            // A name for a step, from the worker's small model. It arrives after
            // the step it names, which is why it carries the thought's opening
            // words rather than an id: the row is found by the words.
            ("token", "step_name") => {
                self.name_step(ev);
                true
            }
            ("token", "error") | ("status", "error") => {
                let text = ev.payload.error.clone().unwrap_or_else(|| ev.token_text());
                self.next_block();
                self.rows.push(Row::Error(text));
                // Only a turn's own failure ends it. A side command that failed says
                // so with no `status`, while the call in flight still owes a result.
                if ev.env.kind == "token" && ev.status() == "error" {
                    self.trouble = ev.payload.short.clone().unwrap_or_default();
                    self.settled = self.rows.len();
                }
                true
            }
            // Only of a turn that runs here. One that comes late is about nothing.
            ("status", "screen") => {
                self.watched = ev.data_as::<Screen>().filter(|s| s.on && self.running().is_some());
                true
            }
            _ => false,
        }
    }

    /// Streamed text lands in the row it belongs to, extending it while that
    /// row is still the one being written and starting a new one when the message
    /// changed under it. A round that thinks, answers, thinks again is two thinking
    /// rows, not one.
    fn push_text(&mut self, text: String, thinking: bool) {
        if text.is_empty() {
            return;
        }
        if let Some(t) = self.stream(thinking) {
            t.push_str(&text);
            return;
        }
        let block = self.block;
        self.rows.push(if thinking {
            Row::Thinking { text, block, name: None }
        } else {
            Row::Content { text, block }
        });
        self.open = Some(self.rows.len() - 1);
    }

    /// The row being written, if this token belongs to it: same kind, same message.
    fn stream(&mut self, thinking: bool) -> Option<&mut String> {
        let block = self.block;
        match self.rows.get_mut(self.open?)? {
            Row::Thinking { text, block: b, .. } if thinking && *b == block => Some(text),
            Row::Content { text, block: b } if !thinking && *b == block => Some(text),
            _ => None,
        }
    }

    /// Close the message being written and start the next one: whatever text
    /// comes now is a different answer, however little separates the two on screen.
    fn next_block(&mut self) {
        self.block += 1;
        self.open = None;
    }

    /// Put the worker's name on the step it names.
    ///
    /// The newest thought whose text starts with the words the event carries. A
    /// name that finds no row is dropped: the row is what it was for, and naming
    /// the wrong step is worse than leaving one unnamed.
    fn name_step(&mut self, ev: &Event) {
        let name = ev.token_text().trim().to_string();
        let of = ev.payload.of.clone().unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let at = self.rows.iter().rposition(|row| match row {
            Row::Thinking { text, .. } => {
                of.trim().is_empty() || text.trim_start().starts_with(of.trim())
            }
            _ => false,
        });
        if let Some(i) = at {
            if let Row::Thinking { name: slot, .. } = &mut self.rows[i] {
                *slot = Some(name);
            }
        }
    }

    /// Give the newest thought its name, for a frontend that was handed the two together.
    pub fn name_thought(&mut self, called: &str) {
        let newest = self.rows.iter_mut().rev().find_map(|row| match row {
            Row::Thinking { name, .. } => Some(name),
            _ => None,
        });
        if let Some(name) = newest {
            *name = Some(called.to_string());
        }
    }

    /// The row the worker is writing into right now, for a frontend drawing the
    /// live dot. Not the newest row: a line typed mid-turn sits below it.
    pub fn open_row(&self) -> Option<usize> {
        self.open
    }

    /// The user's own line, drawn by the frontend that sent it.
    ///
    /// The worker echoes a user turn when it *replays* a session and never when
    /// one is sent: a live turn's only answer to a chat is a `chat_received`
    /// acknowledgement that carries no text. So the line is the frontend's to
    /// draw, at the moment it is typed, or it does not appear at all.
    ///
    /// It does not close the message being written. A line typed while a turn is
    /// streaming is a message *to* that turn, not the end of it: bumping here
    /// stranded the thought in flight, which could no longer be extended and was
    /// redrawn as finished with a second one starting under it. The seam that
    /// stops two answers merging is the turn ending (`done`), and a replayed user
    /// turn still closes the message before it.
    pub fn say(&mut self, text: &str, images: Vec<Shown>) {
        self.say_as(text, images, false);
    }

    fn say_as(&mut self, text: &str, images: Vec<Shown>, voice: bool) {
        let at = self.rows.len();
        if self.running().is_some() {
            self.typed.push((at, String::new()));
        } else {
            self.close(How::Unknown);
            self.begin(Some(at), true, Some(Instant::now()));
        }
        self.rows.push(Row::User { text: text.to_string(), images, voice, with: None });
    }

    /// Draw what was just sent: a line of the chat, or something waiting when a turn is
    /// still running and has yet to read it.
    pub fn send(&mut self, text: &str, images: Vec<Shown>) {
        self.send_as(text, images, false);
    }

    /// The same for words that may have been spoken.
    pub fn send_as(&mut self, text: &str, images: Vec<Shown>, voice: bool) {
        if self.running().is_some() || !self.waiting.is_empty() {
            self.waiting.push(Waiting { text: text.to_string(), images, id: String::new(), command: false, voice, agent: false });
        } else {
            self.say_as(text, images, voice);
        }
    }

    /// Something this screen says for itself.
    pub fn note(&mut self, said: impl Into<String>, mood: Mood) {
        self.rows.push(Row::Notice { head: said.into(), hidden: 0, mood });
    }

    /// Write down a question and what was sent back for it, which is the reply to the worker.
    pub fn asked(&mut self, question: &str, reply: &Value) {
        let said = ["choice", "answer"].iter().find_map(|key| reply.get(key)?.as_str()).map(str::trim).filter(|said| !said.is_empty());
        self.questions.insert(self.rows.len(), (question.trim().to_string(), said.map(str::to_string)));
        self.note(format!("{} {}", question.trim(), said.unwrap_or("Not answered")).trim(), Mood::Info);
    }

    /// The question a row is about, and the answer to it.
    pub fn question(&self, row: usize) -> Option<(&str, Option<&str>)> {
        self.questions.get(&row).map(|(question, said)| (question.as_str(), said.as_deref()))
    }

    pub fn waiting(&self) -> &[Waiting] {
        &self.waiting
    }

    /// The newest thing waiting, when it can be taken back into the message. One with an
    /// image cannot: only the image's name is kept here.
    pub fn recallable(&self) -> Option<&Waiting> {
        self.waiting.last().filter(|w| w.images.is_empty() && !w.id.is_empty() && !w.agent)
    }

    /// The words of a message the worker says it has given back, which stops it waiting.
    pub fn recalled(&mut self, ev: &Event) -> Option<String> {
        if ev.env.data.get("type").and_then(Value::as_str) != Some("chat_recalled") {
            return None;
        }
        let at = self.waiting.iter().position(|w| w.id == ev.env.id)?;
        Some(self.waiting.remove(at).text)
    }

    /// The last `send` did not go out.
    pub fn unsent(&mut self) {
        self.waiting.retain(|w| !w.id.is_empty());
    }

    /// What the worker says about the messages that are waiting. Returns whether one moved.
    fn keep_waiting(&mut self, ev: &Event) -> bool {
        if ev.env.id == "worker-exit" {
            // Nobody is left to read them, and the words should not go with it.
            let any = !self.waiting.is_empty();
            while !self.waiting.is_empty() {
                self.arrive(0);
            }
            return any;
        }
        let Some(at) = self.waiting.iter().position(|w| !w.id.is_empty() && w.id == ev.env.id) else { return false };
        match ev.env.data.get("type").and_then(Value::as_str) {
            Some("chat_queued") => match ev.env.data.get("command").and_then(Value::as_bool) {
                Some(command) => self.waiting[at].command = command,
                // An older worker on another computer, which never says when it reads one.
                None => self.arrive(at),
            },
            Some("chat_read") => self.arrive(at),
            _ if matches!(ev.status(), "running" | "tooling") => self.arrive(at),
            _ => return false,
        }
        true
    }

    /// What the model got along with a message that was just read. Never guessed at here: it is the
    /// worker's to know, down to whether that model takes pictures.
    fn keep_context(&mut self, ev: &Event) -> bool {
        if ev.env.data.get("type").and_then(Value::as_str) != Some("chat_read") {
            return false;
        }
        let Some(context) = &ev.payload.context else { return false };
        let at = self.typed.iter().rev().find(|(_, id)| *id == ev.env.id).map(|(row, _)| *row);
        let at = at.or_else(|| self.rows.iter().rposition(|row| matches!(row, Row::User { .. })));
        let Some(Row::User { images, voice: true, with, .. }) = at.and_then(|at| self.rows.get_mut(at)) else { return false };
        if let (Some(name), Some(b64)) = (context.picture["name"].as_str(), context.picture["b64"].as_str()) {
            images.push(Shown { name: name.into(), source: Source::Held(b64.into()) });
        }
        // The bytes are with the pictures now.
        let picture = Value::Bool(!context.picture.is_null());
        *with = Some(Box::new(Context { picture, ..context.clone() }));
        true
    }

    /// Put a waiting message in the chat, where it was read.
    fn arrive(&mut self, at: usize) {
        let Waiting { text, images, id, voice, agent, .. } = self.waiting.remove(at);
        if agent {
            self.from_agent.insert(self.rows.len());
        }
        self.say_as(&text, images, voice);
        self.sent_as(&id);
    }

    /// The id the last `send` or `say` went to the worker under.
    pub fn sent_as(&mut self, id: &str) {
        if let Some(last) = self.waiting.last_mut() && last.id.is_empty() {
            last.id = id.to_string();
            return;
        }
        let last = self.rows.len().checked_sub(1);
        if let Some((row, slot)) = self.typed.last_mut() && Some(*row) == last {
            *slot = id.to_string();
        }
    }

    /// The turns, oldest first.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// The turn running now.
    pub fn running(&self) -> Option<&Span> {
        self.spans.last().filter(|s| s.live && s.end.is_none())
    }

    /// The window the agent is working in now, which is what there is to watch.
    pub fn watched(&self) -> Option<&Screen> {
        self.watched.as_ref()
    }

    /// Whether this message was typed into a turn that was already running, and is
    /// still part of it.
    pub fn said_mid_turn(&self, row: usize) -> bool {
        self.typed.iter().any(|(at, _)| *at == row)
    }

    /// Whether another agent wrote this message, and not the person.
    pub fn from_agent(&self, row: usize) -> bool {
        self.from_agent.contains(&row)
    }

    /// All of a notice whose row keeps only the head of it.
    pub fn told(&self, row: usize) -> &str {
        self.told.get(&row).map_or("", String::as_str)
    }

    /// What the compaction this notice is about did.
    pub fn compacted(&self, row: usize) -> Option<&Compacted> {
        self.compacted.get(&row)
    }

    pub fn fact(&self, row: usize) -> Option<&Fact> {
        self.facts.get(&row)
    }

    /// How long a thought ran, when anything measured it.
    pub fn thought_secs(&self, row: usize) -> Option<f64> {
        self.thoughts.get(&row).map(|(_, secs)| *secs)
    }

    /// The call running now, and its place in the round: `(row, 2, 3)`.
    pub fn calling(&self) -> Option<(usize, usize, usize)> {
        self.running()?;
        let (from, of) = self.batch;
        (from.max(self.settled)..(from + of).min(self.rows.len()))
            .find(|&i| matches!(self.rows[i], Row::Tool { result: None, .. }))
            .map(|i| (i, i - from + 1, of))
    }

    fn begin(&mut self, user: Option<usize>, live: bool, started: Option<Instant>) {
        let from = self.rows.len();
        self.spans.push(Span { user, from, until: None, end: None, live, started, billed: 0, guess: 0 });
    }

    /// End the open turn, if there is one. A turn read back from a record has no
    /// ending here: the worker's `done` after a replay is about the replay.
    fn close(&mut self, how: How) {
        let until = self.rows.len();
        let Some(span) = self.spans.last_mut().filter(|s| s.end.is_none()) else { return };
        let how = if span.live { how } else { How::Unknown };
        let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
        span.end = Some(End { how, secs: span.secs(), tokens: span.tokens(), at: span.live.then(now).flatten() });
        span.until = Some(until);
        self.settled = until;
        // The worker says when it stops, but not when it dies.
        self.watched = None;
    }

    /// The clock and the token count of the turn an event belongs to, opening one
    /// when the worker started it without this screen: a message it had queued, a
    /// peer's, or a box that was already at work.
    fn keep_time(&mut self, ev: &Event) {
        if ev.env.kind == "token"
            && matches!(ev.status(), "running" | "tooling")
            && self.running().is_none()
        {
            self.close(How::Unknown);
            let queued = self.typed.iter().position(|(_, id)| !id.is_empty() && *id == ev.env.id);
            let user = queued.map(|i| self.typed.remove(i).0);
            // Words or a call out of nowhere is a turn joined halfway, and its start
            // is not known.
            let seen = user.is_some() || matches!(ev.state(), "peer" | "notice");
            self.begin(user, true, seen.then(Instant::now));
        }
        let Some(span) = self.spans.last_mut().filter(|s| s.live && s.end.is_none()) else { return };
        // The provider's count arrives once a round. `done` says the last one again,
        // so it is not read.
        match (ev.env.kind.as_str(), ev.state()) {
            ("status", "usage") => {
                if let Some(n) = ev.payload.out_tokens {
                    span.billed += n;
                    span.guess = 0;
                }
            }
            ("status", "rate") => {
                let halves = [ev.payload.think_tokens, ev.payload.reply_tokens].into_iter().flatten().sum();
                let n = ev.payload.out_tokens.unwrap_or(halves);
                if n > 0 {
                    span.guess = n;
                }
            }
            _ => {}
        }
    }

    /// The tool_calls token is the one payload that is not a string, and its
    /// shape is the provider's rather than the worker's: the canonical
    /// `{name, args}`, openai's and ollama's `{function: {name, arguments}}`,
    /// anthropic's `{type: tool_use, name, input}` block. All three reach a
    /// frontend, because the worker rebuilds a replayed round in whichever
    /// dialect recorded it.
    fn calls(&mut self, raw: String) {
        let calls = serde_json::from_str::<Vec<Value>>(&raw).unwrap_or_default();
        if calls.is_empty() {
            if !raw.trim().is_empty() {
                self.rows.push(Row::Tool {
                    name: "?".into(),
                    args: raw,
                    call: Value::Null,
                    result: None,
                    index: None,
                });
            }
            return;
        }
        self.batch = (self.rows.len(), calls.len());
        for call in calls {
            let parsed = call_args(&call);
            let args = parsed.as_ref().map(describe_args).unwrap_or_default();
            self.rows.push(Row::Tool {
                name: call_name(&call),
                args,
                call: parsed.unwrap_or(Value::Null),
                result: None,
                index: None,
            });
        }
    }

    /// The result lands on the call it answers: the oldest unanswered one of
    /// the same name, which is what makes a replayed round read in the order it
    /// happened rather than as a pile of results at the end.
    ///
    /// Of this turn's calls only. An unanswered call from a turn that was stopped
    /// is never going to be answered, and it used to take the next turn's result.
    fn result(&mut self, ev: &Event) {
        let name = ev.token_text();
        let index = ev.payload.index;
        let summary = ev.payload.result.as_ref().map(brief).unwrap_or_default();
        let fact = ev.payload.result.as_ref().map(|r| read_fact(&name, r));
        let live = &self.rows[self.settled..];
        let slot = live
            .iter()
            .position(|row| matches!(row, Row::Tool { name: n, result: None, .. } if *n == name))
            .or_else(|| live.iter().position(|row| matches!(row, Row::Tool { result: None, .. })))
            .map(|i| i + self.settled);
        if let Some(fact) = fact {
            self.facts.insert(slot.unwrap_or(self.rows.len()), fact);
        }
        match slot {
            Some(i) => {
                if let Row::Tool { result, index: slot_index, .. } = &mut self.rows[i] {
                    *result = Some(summary);
                    *slot_index = index;
                }
            }
            None => self.rows.push(Row::Tool {
                name,
                args: String::new(),
                call: Value::Null,
                result: Some(summary),
                index,
            }),
        }
    }

    pub fn last_result_index(&self) -> Option<i64> {
        self.rows.iter().rev().find_map(|r| match r {
            Row::Tool { index, .. } => *index,
            _ => None,
        })
    }
}

/// The head of a notice in a chat saved before the worker's wording changed, said the way
/// the worker says it now. None for a head that is already that.
fn reworded(head: &str) -> Option<String> {
    let (kind, rest) = head.split_once(": ").unwrap_or((head, ""));
    let n = rest.split(' ').next().unwrap_or("");
    let many = |one: &str, more: &str| if n == "1" { one.to_string() } else { more.to_string() };
    Some(match kind {
        "recall" if rest.contains("memor") => format!("{n} related {} found", many("memory", "memories")),
        "recall" => format!("{n} related {} found", many("chat", "chats")),
        "project docs" => format!("{n} project {} not read yet", many("doc", "docs")),
        "skill loaded" => format!("Loaded the skill {rest}"),
        "todo" => format!("To-do list: {rest}"),
        "the user sent this while you were working" => "Message sent while the agent was working".into(),
        "stopped -- the partial turn above was kept" => "The last reply was stopped, and what it had done so far was kept".into(),
        _ => return None,
    })
}

/// A result read for what a frontend decides on, whichever shape it came in.
///
/// Tools answer one level down, as `{"result": {...}}`, and report their own errors
/// down there too, so a failure is looked for in both places. The worker's own two
/// sentences for a call that esc cut off are the only thing that tells them apart.
fn read_fact(name: &str, result: &Value) -> Fact {
    let inner = result.get("result").filter(|v| v.is_object()).unwrap_or(result);
    let word = |v: &Value| v.get("error").and_then(Value::as_str).map(str::to_string);
    let yes = |key: &str| inner.get(key) == Some(&Value::Bool(true));
    let code = inner.get("exit_code").or_else(|| inner.get("code")).and_then(Value::as_i64);
    let outcome = match word(result).or_else(|| word(inner)) {
        Some(e) if e.starts_with("denied by the user") => Outcome::Refused,
        Some(e) if e.contains("while this call was running") => Outcome::Stopped,
        Some(e) if e.contains("before this call ran") => Outcome::NeverRan,
        Some(e) => Outcome::Failed(first_line(&e)),
        None if yes("timeout") => Outcome::Failed("timed out".into()),
        None if yes("cancelled") => Outcome::Stopped,
        None if code.is_some_and(|c| c != 0) => Outcome::Failed(format!("exit {}", code.unwrap_or(0))),
        // The `background` tool answers with a job too, and that one moved nothing.
        None if name != "background"
            && inner.get("job").is_some()
            && inner.get("state").and_then(Value::as_str) == Some("running") =>
        {
            Outcome::Background
        }
        None => Outcome::Ok,
    };
    let number = |key: &str| inner.get(key).and_then(Value::as_u64).map(|n| n as usize);
    let (added, removed) = match (number("added"), number("removed")) {
        (Some(a), Some(r)) => (Some(a), Some(r)),
        _ => inner.get("diff").and_then(Value::as_str).and_then(count_diff).unzip(),
    };
    let length = |key: &str| inner.get(key).and_then(Value::as_array).map(Vec::len);
    let found = if let Some(n) = length("matches") {
        Some((n, "match"))
    } else if let Some(n) = number("count") {
        Some((n, "match"))
    } else if let Some(n) = length("entries") {
        Some((n, "entry"))
    } else if let Some(n) = number("lines") {
        Some((n, "line"))
    } else {
        inner.get("content").and_then(Value::as_str).map(|c| (c.lines().count(), "line"))
    };
    let did = inner.get("did").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    Fact { outcome, created: yes("created"), unchanged: yes("unchanged"), added, removed, found, did }
}

/// Lines added and removed in a unified diff, or nothing when the worker cut it:
/// half a count reads as a whole one.
fn count_diff(diff: &str) -> Option<(usize, usize)> {
    if diff.lines().last().is_some_and(|l| l.starts_with("... ")) {
        return None;
    }
    // The first two lines are the file names, which open with the same marks.
    let body = diff.lines().skip(2);
    let count = |mark: char| body.clone().filter(|l| l.starts_with(mark)).count();
    Some((count('+'), count('-')))
}

/// A call's name, whichever dialect spelled it.
fn call_name(call: &Value) -> String {
    if let Some(n) = call.get("name").and_then(Value::as_str) {
        return n.to_string();
    }
    call.get("function").and_then(|f| f.get("name")).and_then(Value::as_str).unwrap_or("?").to_string()
}

/// A call's arguments. openai and ollama hand them over as a JSON string
/// inside the call, which is the one shape that has to be parsed again.
fn call_args(call: &Value) -> Option<Value> {
    if let Some(v) = call.get("args").or_else(|| call.get("input")) {
        return Some(v.clone());
    }
    match call.get("function")?.get("arguments")? {
        Value::String(s) => Some(serde_json::from_str(s).unwrap_or(Value::String(s.clone()))),
        v => Some(v.clone()),
    }
}

/// The one argument that says what a call *was*, in a few words.
///
/// A row is a line, and every argument belongs to the reader a keystroke away
/// in `tool.detail`. Listing them all here turns a conversation into a request
/// log: `command=mdfind ... timeout=60` tells a person nothing that
/// `command=mdfind -name adb` does not.
pub fn describe_args(args: &Value) -> String {
    /// The keys that name the work, in the order they name it best.
    const SAYS_WHAT: [&str; 6] = ["command", "path", "name", "query", "action", "url"];
    let Value::Object(map) = args else {
        return short(args);
    };
    let pick = SAYS_WHAT
        .iter()
        .find_map(|key| map.get(*key).map(|value| (*key, value)))
        .or_else(|| map.iter().find(|(key, _)| !is_bulky(key)).map(|(key, value)| (key.as_str(), value)));
    match pick {
        Some((key, value)) => format!("{key}={}", short(value)),
        None => String::new(),
    }
}

/// A result, one line.
///
/// Every tool wraps what it returns one level down, as `{"result": {...}}`, so
/// the shape worth describing is inside that key and not the wrapper. A failing
/// command is quoted instead: its own words are the most useful thing a row can
/// carry. Bulky values are measured, never quoted.
fn brief(result: &Value) -> String {
    // A plan is the one result that is not a result to summarise. It is the state
    // of the work -- which steps exist, which is being worked, what each turned up
    // -- and a line of `current:{3} \u{b7} next:{3} \u{b7} open 4 \u{b7} summary 0/4
    // done \u{b7} +1` is the wall a checklist replaces. So the payload travels whole
    // and the frontend that draws a plan reads the items out of it.
    //
    // ponytail: it rides the row's one result string as JSON, because `Row::Tool`
    // has no field for a value and adding one breaks the frontends' own exhaustive
    // destructuring of the row. Give it `result_value: Option<Value>` once those
    // change; `view::plan` is the only reader, and it parses defensively.
    if let Some(plan) = plan(result) {
        return plan.to_string();
    }
    let Value::Object(map) = result else {
        return short(result);
    };
    if let Some(Value::String(e)) = map.get("error") {
        return format!("error: {}", truncate(&first_line(e), 70));
    }
    let inner = match map.get("result") {
        Some(Value::Object(inner)) => inner,
        _ => map,
    };
    if let Some(code) = inner.get("exit_code").and_then(Value::as_i64) {
        if code != 0 {
            if let Some(Value::String(err)) = inner.get("stderr") {
                if !err.trim().is_empty() {
                    return format!("exit {code}: {}", truncate(&first_line(err), 80));
                }
            }
            return format!("exit {code}");
        }
    }
    let mut parts = Vec::new();
    let mut skipped = 0;
    for (k, v) in inner {
        if parts.len() == 4 {
            skipped += 1;
            continue;
        }
        match phrase(k, v) {
            Some(t) => parts.push(t),
            None => skipped += 1,
        }
    }
    if skipped > 0 {
        parts.push(format!("+{skipped}"));
    }
    if parts.is_empty() {
        return format!("{{{}}}", inner.len());
    }
    truncate(&parts.join(" · "), 150)
}

/// The plan inside a `todo` result, if that is what this is: the list the tool
/// keeps, with the summary and the step it is on. Every shape else -- another
/// tool's result, an error, the wrapper the worker puts every answer in -- is not
/// a plan, and says so rather than being guessed at.
fn plan(result: &Value) -> Option<&Value> {
    let inner = match result.get("result") {
        Some(inner @ Value::Object(_)) => inner,
        _ => result,
    };
    let is_plan = inner.get("todo").is_some_and(Value::is_array)
        && inner.get("summary").is_some_and(Value::is_string);
    is_plan.then_some(inner)
}

/// One key of a result as a phrase. `None` means nothing worth saying.
fn phrase(key: &str, v: &Value) -> Option<String> {
    match key {
        "exit_code" => return None, // 0 is not news, and a failure is quoted above
        "duration" => return v.as_f64().map(|s| format!("{s:.1}s")),
        "images" => return v.as_array().map(|a| format!("{} image(s)", a.len())),
        _ => {}
    }
    match v {
        Value::String(s) => {
            if is_bulky(key) {
                if s.trim().is_empty() {
                    None
                } else {
                    Some(format!("{key}:{}B", s.len()))
                }
            } else {
                Some(format!("{key} {}", truncate(&first_line(s), 34)))
            }
        }
        Value::Bool(true) => Some(key.to_string()),
        Value::Bool(false) => Some(format!("{key}=false")),
        Value::Number(n) => Some(format!("{key} {n}")),
        Value::Array(a) => Some(format!("{key}:{}", a.len())),
        Value::Object(o) => Some(format!("{key}:{{{}}}", o.len())),
        Value::Null => None,
    }
}

/// Keys whose value is a document rather than a fact. Never printed, always
/// measured.
///
/// ponytail: a hand-listed set. A tool returning a new kind of body leaks a
/// line of it into a row; the fix then is another key here, not a new rule. A
/// diff is here because its first line is `--- a/name`, which is a file name and
/// not news; the diff itself is what a detail is for.
///
/// Public because the GUI's detail pane asks the same question of a result, and
/// a second copy of this list is how the two answers drift.
pub fn is_bulky(key: &str) -> bool {
    matches!(key,
        "stdout" | "stderr" | "output" | "log" | "text" | "instructions"
            | "description" | "image_base64" | "content" | "diff")
}

fn short(v: &Value) -> String {
    match v {
        Value::String(s) => truncate(&first_line(s), 40),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => format!("[{}]", a.len()),
        Value::Object(o) => format!("{{{}}}", o.len()),
    }
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

/// What a thought is called: the first sentence of the model's own words, cut to a
/// head line's length on a word boundary.
///
/// A thinking row is a name and not a paragraph. The whole thought is what opening the
/// row is for; the head has to be the one clause that says what the step is doing, and
/// the model's own opening sentence is the best name there is - an invented label
/// (`Working`, `Thinking about the file`) reads as a summary of a summary.
///
/// The rules, and why each is one:
///
/// - **The first non-empty line**, with its markdown marks stripped: a thought often
///   opens with a heading or a bullet, and `## ` is not part of the name.
/// - **A whole sentence if it fits**, else the clause before the first `, `, `: ` or
///   `; `. A name that stops mid-clause reads as a bug; one that stops at a clause mark
///   still says what the step is. The colon is here because a model opening with `The
///   user is asking a simple question: what's the difference` is naming itself after the
///   colon, and cutting it at 54 bytes instead gave `... a simple question: what's the`.
/// - **`Thinking` when there is nothing to cut**, because an empty row is not a row.
///
/// Lives here rather than in a frontend because both of them name a thought, and two
/// copies of a cutting rule is how a terminal and a window end up disagreeing about the
/// same run (this was `quik`'s own `view::thought_name`; the GUI wanted the same thing).
pub fn thought_name(text: &str) -> String {
    /// Where a name stops being a name and becomes a sentence again.
    const MAX: usize = 54;
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '#' | '*' | '-' | '>' | '`' | '+')
        })
        .replace("**", "");
    let line = line.trim();
    if line.is_empty() {
        return "Thinking".to_string();
    }
    let end = line
        .find(['.', '!', '?'])
        .filter(|&e| e <= MAX)
        // A clause mark: a comma, a colon or a semicolon, whatever comes first.
        .or_else(|| line.find([',', ':', ';']).filter(|&e| e >= 12 && e <= MAX))
        .unwrap_or_else(|| cut_word(line, MAX));
    let name = line[..end].trim().trim_end_matches('.').trim();
    if name.is_empty() {
        "Thinking".to_string()
    } else {
        name.to_string()
    }
}

/// How much of `text` fits before `max` bytes, cut at the last space, and never
/// inside a character.
fn cut_word(text: &str, max: usize) -> usize {
    if text.len() <= max {
        return text.len();
    }
    // `max` is a byte budget, and a slice may not land inside a character: an em
    // dash straddling byte 54 panicked the frontend off the transcript, and off
    // the same transcript again on every resume. Step back to the last boundary
    // at or before the budget.
    let max = (0..=max).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    match text[..max].rfind(' ') {
        Some(at) => at,
        None => max,
    }
}

/// Wrap one row to `width` columns, on words.
///
/// Here rather than in a widget, because it is what makes a scroll offset
/// exact: a wrapped row *is* a row, and the UI's offset counts rows. A word
/// longer than the row is split rather than allowed to run off the edge.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    text.split('\n').flat_map(|segment| wrap_one(segment, width)).collect()
}

fn wrap_one(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut line = String::new();
    let mut owe_space = false;
    for word in text.split(' ') {
        let extra = usize::from(owe_space);
        if !line.is_empty() && line.chars().count() + extra + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
            owe_space = false;
        }
        if owe_space && !line.is_empty() {
            line.push(' ');
        }
        for c in word.chars() {
            if line.chars().count() == width {
                out.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
        owe_space = true;
    }
    out.push(line);
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    fn ev(line: &str) -> Event {
        wire::parse(line).unwrap()
    }

    #[test]
    fn a_window_is_watched_until_the_worker_or_the_end_of_the_turn_says_otherwise() {
        let on = |app: &str| ev(&format!(r#"{{"type":"status","id":"m","data":{{"state":"screen","on":true,"app":"{app}","window":"Start","file":"/x/screen.jpg","w":900,"h":620}}}}"#));
        let app = |t: &Transcript| t.watched().map(|s| s.app.clone());
        let mut t = Transcript::default();
        t.apply(&on("Safari"));
        assert_eq!(app(&t), None, "no turn runs here, as in a chat that is opened again");
        for end in [
            r#"{"type":"status","id":"m","data":{"state":"screen","on":false}}"#,
            r#"{"type":"token","id":"m","data":{"state":"done","status":"done","token":"done"}}"#,
            r#"{"type":"token","id":"m","data":{"state":"cancelled","status":"cancelled"}}"#,
            r#"{"type":"token","id":"m","data":{"state":"error","status":"error","token":"no"}}"#,
            r#"{"type":"status","id":"worker-exit","data":{"state":"error","error":"gone"}}"#,
        ] {
            t.say("go", Vec::new());
            assert_eq!(app(&t), None);
            t.apply(&on("Safari"));
            t.apply(&on("Notes"));
            // Neither the work in it nor an error beside it is the end of it.
            t.apply(&ev(r#"{"type":"token","id":"m","data":{"state":"thinking","status":"running","token":"hm"}}"#));
            t.apply(&ev(r#"{"type":"status","id":"x","data":{"state":"error","error":"no such session"}}"#));
            assert_eq!(app(&t).as_deref(), Some("Notes"), "{end}");
            assert_eq!(t.watched().unwrap().file.as_deref(), Some(std::path::Path::new("/x/screen.jpg")));
            t.apply(&ev(end));
            assert_eq!(app(&t), None, "{end}");
            t.apply(&ev(r#"{"type":"token","id":"m","data":{"state":"done","status":"done","token":"done"}}"#));
            t.apply(&on("Safari"));
            assert_eq!(app(&t), None, "it came after the turn, {end}");
        }
    }

    /// A step name arrives after the step and is put on the thought it names. The
    /// handle is the thought's own opening words, because a block id belongs to the
    /// frontend's fold and the worker has never seen one.
    #[test]
    fn a_step_name_lands_on_the_thought_it_names() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"thinking","token":"The router needs pattern segments. Let me look at the app."}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"step_name","token":"Tracing router callers","of":"The router needs pattern"}}"#));
        match &t.rows[0] {
            Row::Thinking { name, .. } => assert_eq!(name.as_deref(), Some("Tracing router callers")),
            other => panic!("{other:?}"),
        }
        // A name that matches no row is dropped rather than hung on whichever
        // thought happens to be last: a wrong name is worse than none.
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"step_name","token":"Something else","of":"nothing said this"}}"#));
        match &t.rows[0] {
            Row::Thinking { name, .. } => assert_eq!(name.as_deref(), Some("Tracing router callers")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn streamed_text_extends_its_row_then_starts_a_new_one() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"Hel"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"lo"}}"#));
        assert_eq!(t.rows, vec![Row::Content { text: "Hello".into(), block: 0 }]);
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"thinking","token":"hm"}}"#));
        assert_eq!(t.rows.len(), 2);
    }

    #[test]
    fn a_result_lands_on_the_call_it_answers() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"pwd"}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":0,"result":{"exit":0}}}"#));
        match &t.rows[0] {
            Row::Tool { args, result, index, .. } => {
                assert!(args.contains("command=ls"));
                assert!(result.is_some());
                assert_eq!(*index, Some(0));
            }
            other => panic!("expected a tool row, got {other:?}"),
        }
        assert!(matches!(&t.rows[1], Row::Tool { result: None, .. }));
    }

    #[test]
    fn a_call_from_a_stopped_turn_does_not_take_the_next_turns_result() {
        let call = r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#;
        let answer = r#"{"type":"token","id":"b","data":{"state":"tool_output","token":"shell","index":0,"result":{"result":{"exit_code":0}}}}"#;
        for end in [
            r#"{"type":"token","id":"a","data":{"state":"cancelled","status":"cancelled","token":"cancelled"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"error","status":"error","token":"connection lost"}}"#,
        ] {
            let mut t = Transcript::default();
            for line in [call, end, call, answer] {
                t.apply(&ev(line));
            }
            let answered: Vec<bool> = t
                .rows
                .iter()
                .filter_map(|r| match r {
                    Row::Tool { result, .. } => Some(result.is_some()),
                    _ => None,
                })
                .collect();
            assert_eq!(answered, vec![false, true], "after {end}");
        }
        // A side command that fails mid-turn ends nothing: the call still gets its own.
        let mut t = Transcript::default();
        for line in [call, r#"{"type":"status","id":"c","data":{"state":"error","error":"no such session"}}"#, answer] {
            t.apply(&ev(line));
        }
        assert!(matches!(&t.rows[0], Row::Tool { result: Some(_), .. }));
        assert_eq!(t.rows.len(), 2);
    }

    #[test]
    fn a_bulky_result_is_measured_not_printed() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"exit":0,"stdout":"line\nline\nline"}}}"#));
        let Row::Tool { result: Some(r), .. } = &t.rows[0] else { panic!("no result") };
        assert!(r.contains("stdout:14B"), "{r}");
        assert!(!r.contains("line"), "the body must not reach a row: {r}");
    }

    #[test]
    fn an_error_row_carries_the_text_of_a_failed_turn() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"error","token":"boom","status":"error"}}"#));
        assert_eq!(t.rows, vec![Row::Error("boom".into())]);
    }

    #[test]
    fn a_runtime_block_collapses_to_its_head_line() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"notice","token":"recall: 3 memories outside this scope\n\n<recall-memories>\na\nb\nc\n</recall-memories>"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"notice","token":"provider -> ollama"}}"#));
        assert_eq!(
            t.rows,
            vec![
                Row::Notice { head: "3 related memories found".into(), hidden: 5, mood: Mood::Info },
                Row::Notice { head: "provider -> ollama".into(), hidden: 0, mood: Mood::Info },
            ]
        );
    }

    /// The todo note is the plan's own state, and the plan is already a row on the
    /// screen: the `todo` call it came from. Drawing it again put a line between that
    /// call and the one after it.
    #[test]
    fn the_todo_note_is_not_a_row_of_its_own() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"notice","token":"todo: 2/7 done, 5 open, in progress: Improve the namer's input\n\n<todo_status>\n2/7 done, 5 open, in progress: Improve the namer's input.\nYou have not touched the list in a while. Update it with the todo tool if you have\nmoved on, or clear it if it no longer describes what you are doing.\n</todo_status>"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"notice","token":"To-do list: 2 of 7 done, in progress: Improve the input\n\n<todo_status>\n2/7 done\n</todo_status>"}}"#));
        assert!(t.rows.is_empty(), "{:?}", t.rows);
    }

    #[test]
    fn a_failing_command_is_quoted_rather_than_measured() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"adb devices"}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":127,"stderr":"zsh:1: command not found: adb\n","stdout":"","duration":0.39}}}}"#));
        let Row::Tool { result: Some(r), .. } = &t.rows[0] else { panic!("no result") };
        assert_eq!(r, "exit 127: zsh:1: command not found: adb");
    }

    #[test]
    fn a_wrapped_result_describes_what_is_inside_the_wrapper() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"file","result":{"result":{"created":true,"path":"/tmp/x.py","written":6542}}}}"#));
        let Row::Tool { result: Some(r), .. } = &t.rows[0] else { panic!("no result") };
        assert!(r.contains("created"), "{r}");
        assert!(r.contains("written 6542"), "{r}");
        assert!(r.contains("/tmp/x.py"), "{r}");
    }

    #[test]
    fn the_frontends_own_line_is_drawn_when_it_is_sent() {
        // A live turn is never echoed by the worker, so if the frontend does
        // not draw this, what was asked is simply absent from the screen.
        let mut t = Transcript::default();
        t.say("what is on my screen?", Vec::new());
        assert!(
            matches!(t.rows.first(), Some(Row::User { text, .. }) if text == "what is on my screen?")
        );
        // And the answer that follows is its own row, not an appendage.
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"hi"}}"#));
        assert_eq!(t.rows.len(), 2);
        assert!(matches!(t.rows[1], Row::Content { .. }));
    }

    #[test]
    fn a_line_typed_mid_turn_does_not_cut_the_thought_in_half() {
        // The reported bug: say() bumped the block, so the next thinking token
        // could not extend the row already in flight and opened a second one
        // under the user's line -- the first stranded mid-sentence, still
        // counting tokens, and drawn as finished.
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"thinking","token":"the reason "}}"#));
        t.say("wait, check the tests too", Vec::new());
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"thinking","token":"is in the fold"}}"#));
        let thoughts: Vec<&str> = t
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Thinking { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(thoughts, vec!["the reason is in the fold"]);
        // And the dot stays on that row: it is still the one being written.
        assert_eq!(t.open_row(), Some(0));
    }

    #[test]
    fn a_turn_ending_is_what_separates_two_answers() {
        // Requirement the user's line used to carry, now carried by the seam that
        // is actually a seam: a second turn cannot be appended to the first's answer.
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"first"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"done","token":"done","status":"done"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"second"}}"#));
        let answers: Vec<&str> = t
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Content { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(answers, vec!["first", "second"]);
        assert_eq!(t.open_row(), Some(1));
    }

    #[test]
    fn a_second_answer_never_merges_into_the_first() {
        // The reported bug: a round that produced no thinking pushed its text
        // onto the previous round's, so two answers read as one paragraph.
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"first"}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0}}}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"second"}}"#));
        let answers: Vec<&str> = t
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Content { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(answers, vec!["first", "second"]);
    }

    #[test]
    fn an_answer_after_a_tool_result_is_its_own_row() {
        let mut t = Transcript::default();
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{}}]}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0}}}}"#));
        t.apply(&ev(r#"{"type":"token","id":"a","data":{"state":"content","token":"done"}}"#));
        assert!(matches!(t.rows.last(), Some(Row::Content { .. })));
    }

    /// A name is cut on a character boundary. The byte budget is 54, and a
    /// thought whose first line has an em dash straddling that byte used to
    /// panic the frontend off the transcript, and off it again on every
    /// resume. This is that line.
    #[test]
    fn a_name_never_cuts_inside_a_character() {
        let said = "Now: what does the app do when a machine is switched \u{2014} sel stays.";
        assert_eq!(
            thought_name(said),
            "Now: what does the app do when a machine is switched"
        );
        // No space to cut at before the budget, and a four-byte character on it.
        let solid = format!("{}\u{1F600}{}", "a".repeat(52), "b".repeat(9));
        assert!(thought_name(&solid).len() <= 54 * 4);
    }
}
