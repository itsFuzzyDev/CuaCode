//! Everything the screen knows, and what a key, a click or the worker does to it.

use std::collections::HashSet;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use cuacode::hosts::{self, Host};
use cuacode::cache::Cache;
use cuacode::models::Models;
use cuacode::session::{self, Session, Snapshot};
use cuacode::setting::{self, Setting, scoped};
use cuacode::steps;
use cuacode::transcript::{How, Mood, Row, Transcript};
use cuacode::version::{self, News};
use cuacode::wire::{Event, Screen};
use cuacode::{attach, wire};
use cuacode_term::ask::{ASK_AFTER, Ask, Press as Pressed};
use cuacode_term::call::{Opened, ask_body, call_detail, call_from_row, command_block};
use cuacode_term::input::{altgr, expand_tilde, shell_words};
use cuacode_term::launch::Start;
use cuacode::attach::Shown;
use cuacode_term::live::Live;
use cuacode_term::picture::{self, Pictures};
use cuacode_term::page::{Fresh, page};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::{Value, json};

use crate::chat::{Chat, Press, last_words, thought_key};
use crate::composer::{Unit, Chip, Draft, Fill, file_chip};
use crate::copy::{self, Select};
use crate::draw;
use crate::icons;
use crate::keys::{self, Action, Keymap};
use crate::kids::{Group, Kids, Pick};
use crate::menu::{self, About, Item, Kind, Menu, Recent};
use crate::notify::{self, News as Notice, Note, Notices};
use crate::pill::{Pill, Speed};
use crate::rail::Rail;
use crate::restart;
use crate::theme;
use crate::watch::Size;
use crate::when;
use crate::update::{self, Built, Restore, Running, Step};
use crate::voice::{self, Do, Heard, Voice};

/// How long the finished turn's figures stay in the pill before the chat has them.
const DONE_FOR: Duration = Duration::from_secs(3);
/// How long a word over the last row of the chat stays.
const FLASH_FOR: Duration = Duration::from_millis(1200);
/// How long there is to go to another app before the test notification.
const TEST_IN: Duration = Duration::from_secs(3);
/// The same for one that says what to do: how to get the live preview back, for example.
const HIDDEN_FOR: Duration = Duration::from_secs(8);
/// Enter or a click this soon after the last one in the list of apps is the same one: held
/// down, or a double click. The row it was for has gone and another is in its place.
const TWICE: Duration = Duration::from_millis(400);
/// How often the worker is asked whether its background commands are done, once an update
/// is waiting for them.
const JOBS_EVERY: Duration = Duration::from_secs(3);
/// How long the pointer rests on the rail before a preview, so that crossing it does not
/// flicker.
pub const REST: Duration = Duration::from_millis(80);
/// The live thought changes no faster than it can be read.
const THOUGHT_EVERY: Duration = Duration::from_millis(150);
/// One step of the spinner.
pub const SPIN_EVERY: Duration = Duration::from_millis(80);
/// How often the screen is drawn while something on it moves.
pub const FRAME: Duration = Duration::from_millis(40);
/// How long there is between two lights over an update that is on offer.
const CALLS_EVERY: Duration = Duration::from_secs(7);

/// Something on the screen a press does something to. Recorded where it is drawn, so
/// there is no second idea of the layout for a click to disagree with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Line(Press),
    /// What is copied whole, by its place in the chat, or the page that is open.
    Copy(Option<usize>),
    /// A link in the chat, by its place among them.
    Link(usize),
    Files,
    Model,
    Effort,
    /// The word that says that nothing is asked. A press opens the permissions.
    Yolo,
    Send,
    /// A mark of the rail, by its place in it.
    Rail(usize),
    Newest,
    /// What puts the marked words in the message, to be answered.
    Reply,
    /// The warning that the provider has let go of the chat. A press writes `/compact`.
    Cache,
    /// The goal over the chat. A press pauses or resumes it, and a drag moves it.
    Goal,
    /// The window being watched, or what the pill says about it.
    Watch,
    /// The newest message that has not been read, which comes back to be changed.
    Recall,
    /// The words that lead back from a worker, or from the board: to the chat, to the board.
    Leave,
    /// How many workers there are, by the model's name.
    Workers,
    /// A line of the board.
    Kid(usize),
    /// One of the chats the empty screen offers.
    Resume(usize),
    Row(usize),
    /// The rest of an open list, where a press does nothing but does not close it.
    List,
    /// What closes the panel that is open.
    Close,
    /// What adds to a page of figures, or takes that away again.
    More,
    /// The words beside the name, about an update.
    Update,
    Answer(usize),
    /// A row of the message, as the stretch of it that was drawn there.
    Text(usize, usize),
}

/// Where the chat is scrolled to: its end, or a row and how far into it, which is a place
/// that stays put when something above it opens.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    End,
    At(usize, usize),
}

/// What the screen is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Chat,
    /// The list of the workers.
    Board,
    /// One of them, by its id.
    Kid(String),
}

/// What belongs to one chat on the screen. The one that is not shown waits in here, and what
/// arrives for it is taken in there.
pub struct Room {
    log: Transcript,
    draft: Draft,
    chips: HashSet<String>,
    prompt: Option<Ask>,
    pending: Option<Ask>,
    open: HashSet<usize>,
    all: bool,
    after: Option<After>,
    stopping: bool,
    retry: Option<String>,
    speed: Speed,
    thought: String,
    place: Place,
    was_at: Option<Place>,
    seen: usize,
    railed: Option<(usize, usize)>,
    went: Option<(usize, usize, usize)>,
    aside: Option<Value>,
    chat: Chat,
    guest: Option<Snapshot>,
}

impl Room {
    fn new() -> Room {
        Room {
            log: Transcript::default(),
            draft: Draft::default(),
            chips: HashSet::new(),
            prompt: None,
            pending: None,
            open: HashSet::new(),
            all: false,
            after: None,
            stopping: false,
            retry: None,
            speed: Speed::default(),
            thought: String::new(),
            place: Place::End,
            was_at: None,
            seen: 0,
            railed: None,
            went: None,
            aside: None,
            chat: Chat::default(),
            guest: None,
        }
    }
}

/// What the pill says once nothing is running.
pub struct After {
    pub pill: Pill,
    pub cost: Vec<String>,
    pub since: Instant,
    until: Option<Instant>,
}

/// What a press on the warning about the cache writes.
const COMPACT: &str = "/compact";
/// How long without a key or the pointer counts as having been away.
const AWAY: Duration = Duration::from_secs(60);

/// The goal while it is held with the mouse.
#[derive(Clone, Copy)]
pub struct GoalDrag {
    /// The column of the goal that is under the pointer.
    pub column: u16,
    pub moved: bool,
}

pub struct App {
    pub sess: Option<Session>,
    /// What a replay said about itself, since it has no session to ask.
    pub still: Snapshot,
    pub view: View,
    /// The chat, while something else is on the screen.
    parked: Option<Room>,
    /// What is known of the worker on the screen, and none for the chat.
    guest: Option<Snapshot>,
    /// It was asked for and has not come.
    pub loading: bool,
    /// When the chat came back on the screen.
    came_back: Option<Instant>,
    pub kids: Kids,
    pub log: Transcript,
    pub draft: Draft,
    pub chips: HashSet<String>,
    pub menu: Option<Menu>,
    /// The word whose list was closed by hand, which stays closed while it is that word.
    dismissed: Option<usize>,
    pub prompt: Option<Ask>,
    pub pending: Option<Ask>,
    since_key: Instant,
    /// The key that answered the last question, and when the one that is open came up.
    pub answered: Option<Instant>,
    asked: Instant,
    /// Bytes for the terminal itself, written between two frames.
    pub mark: Vec<String>,
    /// What there is to tell somebody who is in another app.
    pub notices: Notices,
    /// When the test one is sent, once it was asked for.
    pub testing: Option<Instant>,
    pub opened: Option<Opened>,
    pub open: HashSet<usize>,
    pub all: bool,
    pub after: Option<After>,
    stopping: bool,
    pub retry: Option<String>,
    pub speed: Speed,
    pub thought: String,
    thought_at: Instant,

    pub place: Place,
    /// Where the chat was being read when every step was closed.
    was_at: Option<Place>,
    /// How much there was when the reader left the end, to know there is more now.
    pub seen: usize,
    pub hits: Vec<(Rect, Hit)>,
    pub hover: Option<Position>,
    pub rested: Instant,
    /// The rail mark pressed last and which of its messages that was.
    pub railed: Option<(usize, usize)>,
    /// The message last gone to, with the line at the top of the view and how many
    /// messages there were. It is the one being read until either changes, wherever in
    /// the view it had to stay.
    went: Option<(usize, usize, usize)>,
    pub rail: Rail,
    pub strips: icons::Strips,
    /// The pill has a box of its own where there is room, and not the edge of the message's.
    pub boxed: bool,
    /// What the screen last said about the cache, and since when a light goes over that.
    cached: Option<Cache>,
    lit: Option<Instant>,
    /// When the message first named computer use or subagents, while it does.
    pub named: Option<Instant>,
    /// When somebody last did anything here, the pointer too.
    here: Instant,
    /// The message that `/compact` was put in place of, until that is gone.
    aside: Option<Value>,
    pub pictures: Pictures,
    /// The window the agent is working in, and how large it was last asked to be.
    pub live: Live,
    pub size: Size,
    /// What listens, while voice is on.
    pub voice: Option<Voice>,
    /// How big a cell is in pixels, where the terminal says so.
    pub cell: Option<(u16, u16)>,
    pub flash: Option<(String, Instant)>,
    /// What was just copied by its button, which says so until then.
    pub copied: Option<(Option<usize>, Instant)>,
    /// What the pointer is on.
    pub over: Option<Hit>,
    pressed: Option<Position>,
    /// Every place the top left corner of the goal can have.
    pub goal_room: Rect,
    /// The goal while the button is down on it.
    pub goal_drag: Option<GoalDrag>,
    pub select: Option<Select>,
    /// The words of a selection that stays, for a key to copy, where letting go does not.
    pub held: Option<String>,
    quit_asked: Option<Instant>,
    pub quit: bool,

    // The last frame, which is what a click and a scroll are about.
    pub chat: Chat,
    pub top: usize,
    pub area: Rect,
    pub draft_width: usize,

    commands: Value,
    pub skills: Option<Vec<Item>>,
    files: Option<Vec<Item>>,
    /// The last chats, for the empty screen.
    pub recents: Vec<Item>,
    pub recent: Recent,
    keys: Keymap,
    pub host: Option<Host>,
    hosts: Vec<Host>,
    home: Option<PathBuf>,
    /// The launch asked which chat to open, and the list has not arrived.
    asking: bool,
    opening: Option<String>,
    pub news: Option<News>,
    /// The news, and which version a click would bring or why it would not.
    news_rx: Option<Receiver<(News, Result<String, String>)>>,
    pub update: Option<Step>,
    built_rx: Option<Receiver<Result<Built, String>>>,
    pub building: Running,
    /// An update was asked for before it was known whether there is one.
    wanted: bool,
    /// When the worker was last asked about its background commands.
    jobs_asked: Option<Instant>,
    /// The file that brings the next version back to here, once this one is to go.
    pub restart: Option<PathBuf>,
    /// The program `/restart` goes to. An update goes through `run.sh`.
    pub into: Option<PathBuf>,
    tried_rx: Option<Receiver<Result<PathBuf, String>>>,
    /// Where an update was before that, to go back to when it does not work out.
    before: Option<Step>,
    /// The same file, on the other side: to be removed once its message is on screen.
    pub restored: Option<PathBuf>,
    back_to: Option<Place>,
    /// When the open page of figures was asked for, and whether it has aged since.
    fresh: Fresh,
    /// The last answer for that page, and whether the rest of it is shown.
    report: Option<Value>,
    more: bool,
    /// Lines for the panel that is waiting for them.
    panel_rx: Option<Receiver<Vec<String>>>,
    /// Which model does each side job, as the worker last said.
    helpers: Value,
    /// When a chat is compacted by itself, as the worker last said. None where it does not say.
    compaction: Value,
    /// Whether old chats are cleaned down to their input and final answers, as the worker last said.
    retention: Value,
    /// The settings about subagents, as the worker last said them. Null from one that has none.
    agents: Value,
    /// The apps it can use for longer than one chat. None where the worker has no such list.
    apps: Value,
    /// The apps on this Mac that can be allowed or blocked. None until the worker has said.
    installed: Value,
    /// The id of the one that was taken back and what is said about it, once the worker says it is gone.
    forgot: Option<(String, String)>,
    /// When a row of that list was last pressed, or the one that opened it.
    pub took: Option<Instant>,
    /// The list the open one was opened from, which is where closing it goes.
    back: Option<Kind>,
    typing: cuacode::console::Typing,
    #[cfg(target_os = "windows")]
    pub paste_burst: bool,
    pub born: Instant,
}

/// Whether the worker's job list means it is still working: a running job, or one that
/// finished and has not yet been reported to the model. A list without `reported` is
/// from an older worker and counts only the running ones.
fn jobs_busy(data: &Value) -> bool {
    data["jobs"].as_array().is_some_and(|jobs| jobs.iter().any(|j| {
        matches!(j["state"].as_str(), Some("running" | "killing"))
            || (matches!(j["state"].as_str(), Some("done" | "error"))
                && j.get("reported").and_then(Value::as_bool) == Some(false))
    }))
}

/// Whether this says that there is no list of apps: from an older worker, or from one that is
/// not on a Mac. One app that could not be taken back is an error like any other.
fn no_apps(ev: &Event) -> bool {
    ev.env.kind == "status" && ev.state() == "error" && ev.env.data["action"] == "app.list" || unknown(ev, &["app.list", "app.forget"])
}

/// Whether it is a worker saying that it has never heard of one of these.
fn unknown(ev: &Event, actions: &[&str]) -> bool {
    let why = ev.payload.error.as_deref().unwrap_or("");
    ev.env.kind == "status" && ev.state() == "error" && actions.iter().any(|action| why == format!("unknown action: '{action}'"))
}

impl App {
    pub fn new(sess: Option<Session>) -> App {
        let now = Instant::now();
        App {
            sess,
            still: Snapshot::default(),
            view: View::Chat,
            parked: None,
            guest: None,
            loading: false,
            came_back: None,
            kids: Kids::default(),
            log: Transcript::default(),
            draft: Draft::default(),
            chips: HashSet::new(),
            menu: None,
            dismissed: None,
            prompt: None,
            pending: None,
            fresh: Fresh::default(),
            report: None,
            more: false,
            since_key: now,
            answered: None,
            asked: now,
            mark: Vec::new(),
            notices: Notices::default(),
            testing: None,
            opened: None,
            open: HashSet::new(),
            all: false,
            after: None,
            stopping: false,
            retry: None,
            speed: Speed::default(),
            thought: String::new(),
            thought_at: now,
            place: Place::End,
            was_at: None,
            seen: 0,
            hits: Vec::new(),
            hover: None,
            rested: now,
            railed: None,
            went: None,
            rail: Rail::default(),
            strips: icons::Strips::default(),
            boxed: false,
            cached: None,
            lit: None,
            named: None,
            here: now,
            aside: None,
            pictures: Pictures::default(),
            live: Live::default(),
            size: Size::default(),
            voice: None,
            cell: None,
            flash: None,
            copied: None,
            over: None,
            pressed: None,
            goal_room: Rect::default(),
            goal_drag: None,
            select: None,
            held: None,
            quit_asked: None,
            quit: false,
            chat: Chat::default(),
            top: 0,
            area: Rect::default(),
            draft_width: 80,
            commands: Value::Null,
            skills: None,
            files: None,
            recents: Vec::new(),
            recent: Recent::default(),
            keys: keys::defaults(),
            host: None,
            hosts: Vec::new(),
            home: None,
            asking: false,
            opening: None,
            news: None,
            news_rx: None,
            update: None,
            built_rx: None,
            building: Running::default(),
            wanted: false,
            jobs_asked: None,
            restart: None,
            into: None,
            tried_rx: None,
            before: None,
            restored: None,
            back_to: None,
            panel_rx: None,
            helpers: Value::Null,
            compaction: Value::Null,
            retention: Value::Null,
            agents: Value::Null,
            apps: Value::Null,
            forgot: None,
            installed: Value::Null,
            took: None,
            back: None,
            typing: cuacode::console::Typing::default(),
            #[cfg(target_os = "windows")]
            paste_burst: false,
            born: now,
        }
    }

    /// A screen with a worker behind it, on this machine or another.
    pub fn live(host: Option<Host>, home: Option<&Path>, start: Start, opening: Option<String>) -> Result<App, String> {
        let sess = match &host {
            Some(host) => Session::attach_on(host)?,
            None => Session::start(home, std::env::current_dir().ok().as_deref())?,
        };
        let root = cuacode::state_root();
        let mut app = App::new(Some(sess));
        app.host = host;
        // On trial: `CLOVI_PILL=box` has the pill the way it was.
        app.boxed = std::env::var("CLOVI_PILL").is_ok_and(|v| v == "box");
        app.hosts = hosts::load(&root);
        app.home = home.map(Path::to_path_buf);
        app.opening = opening;
        app.recent = Recent::load(&root.join("clovi.json"));
        app.size = app.recent.preview;
        let (map, complaints) = keys::load(&root.join(keys::FILE));
        app.keys = map;
        complaints.into_iter().for_each(|c| app.say(c));
        app.ask_news();
        // Asked for now so that `/` has its rows the first time it is typed.
        app.act("command.list", json!({}));
        match start {
            // For the empty screen, which offers to go on with one of them.
            Start::Fresh => app.act("session.list", json!({})),
            Start::Ask => {
                app.asking = true;
                app.act("session.list", json!({}));
            }
            Start::This(id) => app.act("session.load", json!({ "id": id })),
        }
        Ok(app)
    }

    /// A screen that carries on from the one an update replaced.
    pub fn resumed(file: PathBuf, home: Option<&Path>) -> Result<App, String> {
        let kept = Restore::read(&file)?;
        let host = hosts::load(&cuacode::state_root()).into_iter().find(|h| h.name == kept.host);
        let start = if kept.session.is_empty() { Start::Fresh } else { Start::This(kept.session.clone()) };
        let mut app = App::live(host, home, start, None)?;
        app.draft.restore(&kept.draft);
        app.back_to = kept.place.map(|(row, off)| Place::At(row, off));
        app.restored = Some(file);
        if !kept.broke.is_empty() {
            app.say(format!("The new version stopped working, so this is {} again. It said: {}", number(), kept.broke));
        } else if kept.from == version::ID {
            app.flash("✓ Restarted");
        } else {
            app.flash(format!("✓ Now on {}", number()));
        }
        Ok(app)
    }

    /// A recorded chat, with nothing behind it.
    pub fn replay(raw: &str) -> App {
        let mut app = App::new(None);
        for ev in raw.lines().filter_map(|line| wire::parse(line).ok()) {
            let (p, still) = (&ev.payload, &mut app.still);
            for (from, to) in [(&p.provider, &mut still.provider), (&p.model, &mut still.model), (&p.effort, &mut still.effort)] {
                if let Some(said) = from {
                    to.clone_from(said);
                }
            }
            if let Some(used) = p.context_used {
                (still.context_used, still.context_guess) = (used, p.context_guess);
            }
            still.context_max = p.context_max.unwrap_or(still.context_max);
            app.log.apply(&ev);
        }
        app
    }

    /// What is known of the chat on the screen.
    pub fn snap(&self) -> &Snapshot {
        self.guest.as_ref().unwrap_or(self.main_snap())
    }

    /// The same of the chat itself, whatever is on the screen.
    pub fn main_snap(&self) -> &Snapshot {
        self.sess.as_ref().map_or(&self.still, |s| &s.snap)
    }

    fn main_log(&self) -> &Transcript {
        self.parked.as_ref().map_or(&self.log, |room| &room.log)
    }

    /// Whether the agent of this chat is at work, whatever is on the screen.
    fn main_running(&self) -> bool {
        self.main_log().running().is_some()
    }

    pub fn running(&self) -> bool {
        self.log.running().is_some()
    }

    /// Where the conversation stands, on the machine it runs on. Empty when it is on
    /// another one that has not said.
    fn folder(&self) -> String {
        let listed = self.sess.as_ref().and_then(|s| s.sessions.iter().find(|m| m.id == s.snap.session_id));
        match (listed, &self.host) {
            (Some(meta), _) if !meta.cwd.is_empty() => meta.cwd.clone(),
            (_, Some(host)) => host.cwd().to_string(),
            _ => session::working_dir(),
        }
    }

    /// The same for a person: from home, and only its end when it is long.
    pub fn place_name(&self) -> String {
        let folder = self.folder();
        let home = std::env::var("HOME").unwrap_or_default();
        let said = match folder.strip_prefix(&home) {
            Some(rest) if !home.is_empty() && self.host.is_none() => format!("~{rest}"),
            _ => folder,
        };
        let parts: Vec<&str> = said.split('/').collect();
        if parts.len() > 4 { format!(".../{}", parts[parts.len() - 2..].join("/")) } else { said }
    }

    // ---- what the worker says

    /// Take in what has arrived and let what is due happen. Whether to draw.
    pub fn pump(&mut self) -> bool {
        let mut drew = self.pictures.arrived();
        if let Some(picture) = self.live.arrived() {
            // Ahead of the frame that shows it, so that no frame waits for it.
            self.mark.push(picture);
            drew = true;
        }
        drew |= self.updating();
        if let Some(lines) = self.panel_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.panel_rx = None;
            if let Some(open) = self.opened.as_mut().filter(|o| o.title == DOCTOR) {
                open.lines = lines.into_iter().map(|l| Line::styled(l, Style::new().fg(theme::text()))).collect();
                drew = true;
            }
        }
        let events = self.sess.as_mut().map(Session::drain).unwrap_or_default();
        drew |= !events.is_empty();
        events.into_iter().for_each(|ev| self.feed(ev));
        drew |= self.listen();
        if drew {
            self.relist();
        }

        let now = Instant::now();
        if self.after.as_ref().and_then(|a| a.until).is_some_and(|at| at <= now) {
            self.after = None;
            drew = true;
        }
        if self.copied.is_some_and(|(_, at)| at <= now) {
            self.copied = None;
            drew = true;
        }
        if self.flash.as_ref().is_some_and(|(_, at)| *at <= now) {
            self.flash = None;
            drew = true;
        }
        if self.prompt.is_none() && self.pending.is_some() && (self.since_key.elapsed() >= ASK_AFTER || self.goes_on()) {
            self.ask_now();
            drew = true;
        }
        if self.fresh.due().is_some_and(|at| at <= Instant::now()) {
            self.ask_figures();
        }
        if self.notices.waiting() {
            let title = self.main_snap().title.clone();
            self.notices.look(now, self.unfinished(), &title, &self.recent.notify);
        }
        if let Some(at) = self.testing {
            if at <= now {
                self.testing = None;
                self.notices.out.push(Note::test());
                self.flash = Some((notify::tested(notify::way(self.host.is_none())).into(), now + HIDDEN_FOR));
            }
            // The row counts down.
            self.relist();
            drew = true;
        }
        let cached = self.cache().0;
        if cached != self.cached {
            // Not for another hour of the same.
            let same = matches!((cached, self.cached), (Some(Cache::Stale(_)), Some(Cache::Stale(_))));
            if cached.is_some_and(Cache::is_missed) && !same {
                self.lit = Some(now);
            }
            self.cached = cached;
            drew = true;
        }
        self.unaside();
        self.think();
        drew
    }

    /// Have the open list say what is so now, where it is one of what the worker last said.
    pub fn relist(&mut self) {
        let items = match self.menu.as_ref().map(|m| m.kind) {
            Some(Kind::Config) => self.settings(),
            Some(Kind::Setup) => menu::setup(self.snap(), &self.helpers),
            Some(Kind::Helpers) => menu::helpers(&self.helpers),
            Some(Kind::Compaction) => menu::compaction(&self.compaction),
            Some(Kind::Computer) => menu::computer(&self.apps, self.recent.preview, self.pointing()),
            Some(Kind::Agents) => menu::agents(&self.agents),
            Some(Kind::Trust) => menu::trust(&self.agents),
            Some(Kind::Retention) => menu::retention(&self.retention),
            // Nothing until the worker has the line that was added.
            Some(Kind::Listed) => match menu::listed(&self.agents, self.menu.as_ref().and_then(|m| m.line).unwrap_or(0)) {
                items if items.is_empty() => return,
                items => items,
            },
            Some(Kind::Voice) => menu::dictation(self.voice_said(), &self.recent.dictation, self.voice.as_ref()),
            Some(Kind::Apps) => menu::apps(&self.apps),
            Some(kind @ (Kind::Allow | Kind::Block)) if !self.installed.is_null() => menu::installed(kind, &self.installed, &self.apps),
            Some(Kind::Clock) => self.recent.ways(),
            Some(Kind::Notify) => menu::notify(&self.recent.notify, self.test_in()),
            _ => return,
        };
        if let Some(m) = &mut self.menu {
            // One that was just added has its model, so the effort is next.
            let added = m.kind == Kind::Listed && !m.ready;
            m.renew(items.clone(), &self.recent);
            if added {
                m.select("effort");
            }
        }
    }

    /// When something will happen on its own next, if nothing else does.
    pub fn due(&self) -> Option<Instant> {
        [
            self.after.as_ref().and_then(|a| a.until),
            self.flash.as_ref().map(|(_, at)| *at),
            self.copied.map(|(_, at)| at),
            self.fresh.due().filter(|_| self.figures_open().is_some()),
            // An ending on the screen that is about to be old enough for its date.
            self.chat.dated.map(|at| at - when::now()).filter(|&left| left > 0).map(|left| Instant::now() + Duration::from_secs(left as u64)),
            self.cache().1.map(|left| Instant::now() + Duration::from_secs(left as u64)),
            self.pending.as_ref().map(|_| if self.goes_on() { Instant::now() } else { self.since_key + ASK_AFTER }),
            self.notices.due(self.unfinished()),
            // The next whole second of it.
            self.testing.zip(self.test_in()).map(|(at, left)| at - Duration::from_secs(left - 1)),
            self.hover.map(|_| self.rested + REST).filter(|at| *at > Instant::now()),
            // The board says how long ago each one ended.
            (self.view == View::Board).then(|| Instant::now() + Duration::from_secs(30)),
            matches!(self.update, Some(Step::Offered(_))).then(|| {
                let into = Duration::from_millis((self.born.elapsed().as_millis() % CALLS_EVERY.as_millis()) as u64);
                Instant::now() + CALLS_EVERY - into
            }),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn think(&mut self) {
        let live = self.log.open_row().map(|row| &self.log.rows[row]);
        match live {
            Some(Row::Thinking { text, .. }) if self.running() => {
                if self.thought.is_empty() || self.thought_at.elapsed() >= THOUGHT_EVERY {
                    self.thought = last_words(text, (self.area.width as usize).saturating_sub(4).max(20));
                    self.thought_at = Instant::now();
                }
            }
            _ => self.thought.clear(),
        }
    }

    pub fn feed(&mut self, ev: Event) {
        match ev.env.kind.as_str() {
            "children" => return self.renew_kids(&ev.env.data),
            "child" => return self.hear_kid(&ev.env.data),
            _ if unknown(&ev, &["child.list"]) => return,
            "status" if ev.env.data["type"] == "child_started" => {
                self.kids.at = Pick::Kid(ev.env.data["child_id"].as_str().unwrap_or("").to_string());
                return;
            }
            // Nothing was started, so what it was to do is not lost.
            "status" if ev.state() == "error" && ev.env.data["action"] == "child.new" => {
                self.flash(ev.payload.error.clone().unwrap_or_default());
                if self.view == View::Board && self.draft.is_empty() {
                    self.draft.take_back();
                }
                return;
            }
            // Another chat takes its place, and there is nothing to go back from.
            "status" if ev.state() == "session" => self.show(View::Chat),
            _ => {}
        }
        // An answer to what was done to a worker is said where that was done.
        let about_kid = ev.env.data["action"].as_str().is_some_and(|action| action.starts_with("child."));
        if about_kid || !matches!(ev.env.kind.as_str(), "permission" | "token" | "status") {
            self.take_in(ev);
        } else {
            self.parked(|app| app.take_in(ev));
        }
    }

    /// Do something to the chat while something else can be on the screen.
    fn parked(&mut self, to: impl FnOnce(&mut App)) {
        let Some(mut room) = self.parked.take() else { return to(self) };
        self.swap(&mut room);
        let view = mem::take(&mut self.view);
        to(self);
        self.swap(&mut room);
        (self.view, self.parked) = (view, Some(room));
    }

    fn swap(&mut self, room: &mut Room) {
        mem::swap(&mut self.log, &mut room.log);
        mem::swap(&mut self.draft, &mut room.draft);
        mem::swap(&mut self.chips, &mut room.chips);
        mem::swap(&mut self.prompt, &mut room.prompt);
        mem::swap(&mut self.pending, &mut room.pending);
        mem::swap(&mut self.open, &mut room.open);
        mem::swap(&mut self.all, &mut room.all);
        mem::swap(&mut self.after, &mut room.after);
        mem::swap(&mut self.stopping, &mut room.stopping);
        mem::swap(&mut self.retry, &mut room.retry);
        mem::swap(&mut self.speed, &mut room.speed);
        mem::swap(&mut self.thought, &mut room.thought);
        mem::swap(&mut self.place, &mut room.place);
        mem::swap(&mut self.was_at, &mut room.was_at);
        mem::swap(&mut self.seen, &mut room.seen);
        mem::swap(&mut self.railed, &mut room.railed);
        mem::swap(&mut self.went, &mut room.went);
        mem::swap(&mut self.aside, &mut room.aside);
        mem::swap(&mut self.chat, &mut room.chat);
        mem::swap(&mut self.guest, &mut room.guest);
    }

    fn take_in(&mut self, ev: Event) {
        if ev.env.kind == "permission" {
            // The worker is stopped until this is answered. The pill says so now, and the
            // panel waits for the hands to rest, so that an enter meant for the message
            // cannot allow a command.
            let mut ask = Ask::from_event(&ev);
            as_typed(&mut ask, &ev.env.data);
            // Of a worker's the list says that it waits, whether or not it is on the screen.
            if self.guest.is_none() {
                let news = if ask.is_question() { Notice::Question(ask.question.clone()) } else { Notice::Permission(ask.name.clone()) };
                self.notices.asked(&ask.id, news, Instant::now());
            }
            self.pending = Some(ask);
            return;
        }
        if let Some((kind, items)) = menu::from_reply(&ev.env.kind, &ev.env.data, self.recent.style()) {
            self.listed(kind, items, &ev);
            return;
        }
        if ev.env.kind == "helpers" {
            self.helpers = ev.env.data.clone();
            return;
        }
        if ev.env.kind == "compaction" {
            self.compaction = ev.env.data.clone();
            return;
        }
        if unknown(&ev, &["compact.list"]) {
            self.compaction = Value::Null;
            return;
        }
        if ev.env.kind == "retention" {
            self.retention = ev.env.data.clone();
            return self.relist();
        }
        if unknown(&ev, &["retention.list"]) {
            self.retention = Value::Null;
            return;
        }
        if ev.env.kind == "status" && ev.state() == "subagents" {
            self.agents = ev.env.data.clone();
            return self.relist();
        }
        if unknown(&ev, &["subagents.list"]) {
            self.agents = Value::Null;
            return;
        }
        if ev.env.kind == "status" && ev.state() == "apps" {
            self.apps = ev.env.data.clone();
            let left = menu::apps(&self.apps);
            if let Some((_, said)) = self.forgot.take_if(|(id, _)| !left.iter().any(|app| app.value == *id)) {
                self.flash(said);
            }
            return;
        }
        if ev.env.kind == "status" && ev.state() == "installed" {
            self.installed = ev.env.data.clone();
            return self.relist();
        }
        if no_apps(&ev) {
            (self.apps, self.forgot) = (Value::Null, None);
            return;
        }
        if ev.state() == "error" && ev.env.data["action"] == "app.forget" {
            self.forgot = None;
        }
        if ev.env.kind == "jobs" && matches!(self.update, Some(Step::Ready(_) | Step::Tried(_))) {
            if !jobs_busy(&ev.env.data) && self.at_rest() {
                self.go_on();
            }
            return;
        }
        if ev.env.kind == "detail" {
            let mut panel = call_detail(&ev.env.data, self.panel_room());
            // The answer to a panel that is still open, under the name it has there.
            if let Some(open) = &self.opened {
                panel.title.clone_from(&open.title);
                self.opened = Some(panel);
            }
            return;
        }
        if matches!(ev.env.kind.as_str(), "context" | "usage") {
            // For the page that asked, if it is still open.
            if self.figures_open() == Some(ev.env.kind.as_str()) {
                self.report = Some(ev.env.data.clone());
                self.show_figures();
            }
            return;
        }
        // The worker saying which chat it holds now, which it does before replaying it.
        // The screen changes here and nowhere else, so a chat that would not open leaves
        // the one being looked at alone.
        if ev.env.kind == "status" && ev.state() == "session" && self.guest.is_none() {
            self.leave();
        }
        if let Some(guest) = &mut self.guest {
            guest.apply(&ev);
            return self.hear(ev);
        }
        if let Some(sess) = &mut self.sess {
            sess.on_event(&ev);
        }
        // Asking is what tells the worker that this screen can show the agents it starts.
        if ev.state() == "ready" && self.sess.is_some() {
            self.act("child.list", json!({}));
        }
        // The lists for `$` and `@`, so that they are here the first time one is typed. A
        // chat that was opened can be in another folder, which has other files. Not from
        // another computer, where asking is a connection of its own and holds the screen.
        if self.host.is_none() && self.sess.is_some() && ev.env.kind == "status" && matches!(ev.state(), "ready" | "session") {
            self.act("fs.find", json!({ "ahead": true }));
            if self.skills.is_none() {
                self.act("skill.list", json!({}));
            }
        }
        // Not before `ready`: only then does the worker know which folder this is.
        if ev.state() == "ready" && let Some(text) = self.opening.take() {
            self.draft.set(&text);
            self.send();
        }
        self.hear(ev);
    }

    /// Take in what happened in the chat this room is about.
    fn hear(&mut self, ev: Event) {
        if ev.env.data["type"] == "answered" && self.prompt.as_ref().or(self.pending.as_ref()).is_some_and(|ask| ask.id == ev.env.id) {
            // Somebody else did, the agent that started this one.
            self.unask();
        }
        if ev.state() == "retry" {
            let of = |key: &str| ev.env.data.get(key).and_then(Value::as_i64).unwrap_or(0);
            self.retry = Some(format!("Request failed, retry {} of {}", of("attempt"), of("of")));
        } else if ev.env.kind == "token" {
            self.retry = None;
        }
        if let Some(text) = self.log.recalled(&ev) {
            // Before what has been typed since, which is kept.
            let since = self.draft.save();
            if self.draft.is_empty() {
                self.draft.set(&text);
            } else {
                let mut units = since["units"].as_array().cloned().unwrap_or_default();
                units.insert(0, json!(format!("{text}\n")));
                self.draft.restore(&json!({ "units": units }));
            }
            return;
        }
        let was = self.running();
        self.fresh.hear(&ev);
        self.log.apply(&ev);
        // A chat that is opened again has its names with the thoughts they were given for.
        if ev.state() == "thinking" && let Some(name) = ev.env.data["name"].as_str() {
            self.log.name_thought(name);
        }
        match ev.state() {
            "rate" => {
                let tokens = self.log.running().and_then(|s| s.tokens()).map_or(0, |(n, _)| n);
                self.speed.count(Instant::now(), tokens, ev.payload.tps.unwrap_or(0.0));
            }
            "usage" => self.speed.next(),
            _ => {}
        }
        // The chat an update left is all here again, so its place in it is too.
        if ev.state() == "done" && let Some(place) = self.back_to.take() {
            self.place = place;
            self.seen = self.log.rows.len();
        }
        match (was, self.running()) {
            (false, true) => self.after = None,
            (true, false) => self.ended(&ev),
            _ => {}
        }
    }

    fn ended(&mut self, ev: &Event) {
        let stopped = std::mem::take(&mut self.stopping);
        self.retry = None;
        self.unask();
        let Some(span) = self.log.spans().last() else { return };
        let Some(end) = span.end else { return };
        // A turn that began without somebody here is told of too: it can be what came of a
        // command that was left running. One that was only a command is not a turn.
        let news = match end.how {
            How::Done => {
                let answer = self.log.rows[span.from..].iter().rev().find_map(|row| match row {
                    Row::Content { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                    _ => None,
                });
                Some(Notice::Done(answer.unwrap_or_default()))
            }
            How::Failed => {
                // A worker that is gone says why at length, and leaves what the last trouble was.
                let short = Some(&self.log.trouble).filter(|why| !why.is_empty() && ev.env.kind == "token").cloned();
                let whole = || ev.payload.error.clone().unwrap_or_else(|| ev.token_text());
                Some(Notice::Failed(short.unwrap_or_else(|| whole().lines().next().unwrap_or("").to_string())))
            }
            _ => None,
        };
        if end.how != How::Command && self.guest.is_none() {
            self.notices.ended(news.filter(|_| !stopped), Instant::now());
        }
        self.after = match end.how {
            How::Done => {
                let tools = steps::turns_from(&self.log, span.from).first().map_or(0, |t| t.tools);
                let cost = steps::cost(end.secs, tools, end.tokens);
                let until = Some(Instant::now() + DONE_FOR);
                (!cost.is_empty()).then_some(After { pill: Pill::Done, cost, since: Instant::now(), until })
            }
            How::Failed => {
                // The chat has the whole of it.
                let why = if self.log.trouble.is_empty() { "Reply failed" } else { &self.log.trouble }.to_string();
                Some(After { pill: Pill::Failed(why), cost: Vec::new(), since: Instant::now(), until: None })
            }
            _ => None,
        };
    }

    /// Whether the question that waits goes on from the one just answered. The last key was the
    /// answer to that, and no word of a message is on its way. Never so for a permission: those
    /// always wait for the hands to rest.
    fn goes_on(&self) -> bool {
        self.pending.as_ref().is_some_and(|ask| ask.is_question() && !ask.words) && self.answered == Some(self.since_key)
    }

    fn ask_now(&mut self) {
        self.prompt = self.pending.take();
        self.asked = Instant::now();
    }

    /// Somebody came to the chat that asks, and no word of a message is on its way.
    fn ask_here(&mut self) {
        if self.prompt.is_none() && self.pending.is_some() && self.draft.is_empty() {
            self.ask_now();
        }
    }

    /// Take a question down without an answer: what asked it is gone.
    fn unask(&mut self) {
        (self.prompt, self.pending) = (None, None);
        if self.guest.is_none() {
            self.notices.unasked();
        }
    }

    /// Everything that was about the chat being left. The message stays.
    fn leave(&mut self) {
        self.unask();
        self.notices.clear();
        self.log = Transcript::default();
        self.chat = Chat::default();
        self.open.clear();
        self.chips.clear();
        self.menu = None;
        self.opened = None;
        self.after = None;
        self.stopping = false;
        self.retry = None;
        self.follow();
        (self.railed, self.went) = (None, None);
        (self.select, self.held) = (None, None);
        self.files = None;
        self.kids = Kids { known: self.kids.known, ..Kids::default() };
        if let Some(sess) = &mut self.sess {
            session::rehomed(&mut sess.snap);
        }
    }

    // ---- the workers

    /// Put the chat, the board or a worker on the screen. What was being written in the one
    /// that goes stays with it.
    fn show(&mut self, view: View) {
        if view == self.view {
            return;
        }
        self.back = None;
        self.close_menu();
        (self.opened, self.dismissed, self.select, self.held) = (None, None, None, None);
        self.pictures.shut();
        if let Some(key) = self.draft_key() {
            self.kids.drafts.insert(key, self.draft.save());
            if let View::Kid(_) = self.view {
                self.act_quiet("child.watch", json!({}));
            }
        }
        let mut room = if view == View::Chat { self.parked.take() } else { None }.unwrap_or_else(Room::new);
        self.swap(&mut room);
        if self.view == View::Chat {
            self.parked = Some(room);
        }
        self.came_back = (view == View::Chat).then(Instant::now);
        (self.view, self.loading) = (view, false);
        if let Some(draft) = self.draft_key().and_then(|key| self.kids.drafts.remove(&key)) {
            self.draft.restore(&draft);
        }
        self.ask_here();
    }

    /// What the draft of this view is kept under. The chat keeps its own.
    fn draft_key(&self) -> Option<String> {
        match &self.view {
            View::Chat => None,
            View::Board => Some(String::new()),
            View::Kid(id) => Some(id.clone()),
        }
    }

    /// Put a worker on the screen. Its chat comes from the worker process, and nothing is shown
    /// as empty before it has.
    fn show_kid(&mut self, id: &str) {
        let Some(kid) = self.kids.get(id).cloned() else { return };
        self.kids.at = Pick::Kid(kid.id.clone());
        self.show(View::Kid(kid.id.clone()));
        self.guest = Some(Snapshot { title: kid.title, model: kid.model, ..Snapshot::default() });
        self.loading = self.sess.is_some();
        self.act_quiet("child.watch", json!({ "child_id": kid.id }));
    }

    /// The board, or back to the chat from it.
    fn show_board(&mut self) {
        if self.sess.is_some() && !self.kids.known {
            return self.flash("The CuaCode this chat runs on is too old for subagents");
        }
        let to = if self.view == View::Board { View::Chat } else { View::Board };
        if self.view == View::Chat && let Some(kid) = self.kids.list.iter().find(|kid| kid.group() == Group::Needs) {
            self.kids.at = Pick::Kid(kid.id.clone());
        }
        self.show(to);
    }

    fn go_back(&mut self) {
        self.show(if self.view == View::Board { View::Chat } else { View::Board });
    }

    fn renew_kids(&mut self, data: &Value) {
        let was: Vec<_> = self.kids.list.iter().filter_map(|kid| kid.ask.clone()).collect();
        let parent = self.main_title();
        for kid in self.kids.renew(data) {
            if let Some(ask) = &kid.ask {
                self.notices.asked(&ask.id, Notice::Worker(format!("{}: {}", kid.title, kid.activity(&parent))), Instant::now());
            }
        }
        for ask in was.iter().filter(|ask| !self.kids.list.iter().any(|kid| kid.ask.as_ref().is_some_and(|now| now.id == ask.id))) {
            self.notices.answered(&ask.id);
        }
    }

    /// Something from the worker on the screen: first its chat so far, and then what it does.
    fn hear_kid(&mut self, data: &Value) {
        if !matches!(&self.view, View::Kid(id) if data["child_id"] == id.as_str()) {
            return;
        }
        if let Some(why) = data["error"].as_str() {
            self.loading = false;
            self.say(why);
        } else if data["opened"] == true {
            (self.log, self.chat) = (Transcript::default(), Chat::default());
            self.unask();
        } else if data["ready"] == true {
            self.loading = false;
            self.ask_here();
        } else if let Ok(ev) = wire::parse(&data["event"].to_string()) {
            self.take_in(ev);
        }
    }

    /// What the chat that started the workers is called here.
    pub fn main_title(&self) -> String {
        let title = &self.main_snap().title;
        if title.is_empty() { "This chat".into() } else { title.clone() }
    }

    /// Where that chat stands among them, and what it is doing.
    pub fn main_state(&self) -> (Group, String) {
        let (ask, log, retry) = match &self.parked {
            Some(room) => (room.prompt.as_ref().or(room.pending.as_ref()), &room.log, &room.retry),
            None => (self.prompt.as_ref().or(self.pending.as_ref()), &self.log, &self.retry),
        };
        match ask {
            Some(ask) if ask.is_question() => (Group::Needs, "Waiting for your answer".into()),
            Some(ask) => (Group::Needs, format!("Asking permission to {}", ask.call)),
            None if log.running().is_some() => (Group::Working, crate::pill::doing(log, Some(self.main_snap()), retry.as_deref())),
            None if log.spans().is_empty() => (Group::Over, "Nothing asked yet".into()),
            None => (Group::Over, "Ready for your next message".into()),
        }
    }

    /// How long its turn has run.
    pub fn main_secs(&self) -> Option<f64> {
        self.main_log().running().and_then(|span| span.secs())
    }

    fn open_pick(&mut self, pick: Pick) {
        match pick {
            Pick::Parent => self.show(View::Chat),
            Pick::Kid(id) => self.show_kid(&id),
            Pick::More => self.kids.fold(self.main_state().0),
        }
    }

    /// Stop the worker on the screen, or the one chosen on the board.
    fn stop_kid(&mut self) {
        let id = match (&self.view, &self.kids.at) {
            (View::Kid(id), _) | (View::Board, Pick::Kid(id)) => id.clone(),
            (View::Board, _) => return self.flash("Choose a subagent to stop"),
            (View::Chat, _) => return,
        };
        match self.kids.get(&id) {
            Some(kid) if !kid.over() => self.act("child.cancel", json!({ "child_id": id })),
            _ => self.flash("It is not running"),
        }
    }

    /// The keys that are the board's while nothing is written there.
    fn board_key(&mut self, k: KeyEvent) -> bool {
        if self.view != View::Board || !self.draft.is_empty() || !k.modifiers.is_empty() {
            return false;
        }
        let parent = self.main_state().0;
        match k.code {
            KeyCode::Up => self.kids.step(-1, parent),
            KeyCode::Down => self.kids.step(1, parent),
            KeyCode::Home => self.kids.step(isize::MIN, parent),
            KeyCode::End => self.kids.step(isize::MAX, parent),
            KeyCode::Enter => self.open_pick(self.kids.at.clone()),
            _ => return false,
        }
        true
    }

    pub fn pill(&self) -> Option<Pill> {
        if self.loading {
            return None;
        }
        if let Some(ask) = self.prompt.as_ref().or(self.pending.as_ref()) {
            return Some(Pill::Needs(if ask.is_question() { "Has a question" } else { "Needs your OK" }));
        }
        if self.running() {
            return Some(if self.stopping { Pill::Stopping } else { Pill::Working });
        }
        if self.snap().compacting == "start" {
            return Some(Pill::Working);
        }
        self.after.as_ref().map(|a| a.pill.clone())
    }

    /// Whether the provider still has this chat, and the seconds until that changes. A reply
    /// that is running is using it.
    pub fn cache(&self) -> (Option<Cache>, Option<i64>) {
        if self.running() { (None, None) } else { cuacode::cache::at(self.snap().cache_ends, self.snap().replied, when::now()) }
    }

    /// Whether something was asked for and is on its way.
    pub fn expecting(&self) -> bool {
        self.pictures.busy() || self.sess.as_ref().is_some_and(Session::expecting)
    }

    /// Whether a turn runs, or something that was sent has not been read or run yet.
    fn unfinished(&self) -> bool {
        // What the workers it has started come back with is another turn of the same work.
        self.main_running() || !self.main_log().waiting().is_empty() || self.kids.owed()
    }

    /// The terminal says that it is the window somebody is in, or no longer.
    pub fn focus(&mut self, here: bool) {
        if here {
            self.notices.back(&self.recent.notify);
            self.voice.iter_mut().for_each(Voice::claim);
            // They can come from System Settings, where they allowed what a row here says is missing.
            if self.menu.as_ref().is_some_and(|m| matches!(m.kind, Kind::Config | Kind::Computer)) && !self.apps.is_null() && self.sess.is_some() && self.host.is_none() {
                self.act("app.list", json!({}));
            }
        } else {
            self.notices.left();
        }
    }

    /// The pictures in the message being written.
    fn attached(&self) -> Vec<Shown> {
        self.draft.images().map(|(_, image)| image).collect()
    }

    /// The one of them the caret is by.
    pub fn beside(&self) -> Option<Shown> {
        picture::beside(self.draft.images(), self.draft.caret())
    }

    /// The window there is a picture of here. A file on another computer is not one.
    pub fn watched(&self) -> Option<&Screen> {
        self.log.watched().filter(|_| self.pictures.on() && self.host.is_none())
    }

    /// The next size for the window being watched, which stays for as long as Clovi runs.
    fn resize(&mut self) {
        if self.watched().is_none() {
            return match (self.log.watched(), &self.host) {
                (None, _) => self.flash("There is no window to watch now"),
                (_, Some(host)) => self.flash(format!("The window is on {}, so it cannot be shown here", host.name)),
                _ => self.flash("This terminal cannot show pictures"),
            };
        }
        self.size = self.size.next();
        if self.size == Size::Hidden {
            // It is the only thing that says how to get the picture back, so there is time to read it.
            let word = match self.key_of(Action::Watch) {
                Some(key) => format!("Live preview hidden, {key} brings it back"),
                None => "Live preview hidden".into(),
            };
            self.flash = Some((word, Instant::now() + HIDDEN_FOR));
        } else {
            self.flash = None;
        }
    }

    // ---- talking

    /// Start listening, where that was left on.
    pub fn wake_voice(&mut self) {
        if self.recent.voice && self.mute().is_none() {
            self.start_voice(false);
        }
    }

    /// Why this chat cannot be talked to, if it cannot.
    fn mute(&self) -> Option<&'static str> {
        if !cfg!(target_os = "macos") {
            Some("Voice works only on a Mac.")
        } else if self.host.is_some() || self.sess.is_none() {
            Some("Voice works only for a chat on this computer.")
        } else {
            None
        }
    }

    fn start_voice(&mut self, asked: bool) {
        match cuacode::worker::worker_path() {
            Ok(main) => self.voice = Some(Voice::start(main.with_file_name(voice::BUILD), cuacode::state_root(), asked)),
            Err(why) => self.say(why),
        }
    }

    /// `/voice`: on, or off again.
    fn turn_voice(&mut self) {
        if self.voice.take().is_some() {
            self.keep_voice(false);
            self.flash("Dictation is off");
        } else if let Some(why) = self.mute() {
            self.say(why);
        } else {
            self.start_voice(true);
        }
    }

    fn keep_voice(&mut self, on: bool) {
        if let Err(why) = self.recent.talk(on) {
            self.say(format!("This is not kept for the next time: {why}."));
        }
    }

    /// Whether a chat here could be talked to, also in the moment before there is one.
    fn has_voice(&self) -> bool {
        cfg!(target_os = "macos") && self.host.is_none()
    }

    /// Whether it is on, for the settings.
    fn voice_said(&self) -> &'static str {
        match &self.voice {
            Some(voice) if voice.ready => "on",
            Some(_) => "starting",
            None => "off",
        }
    }

    /// Whether what the mouse is on goes along, where somebody can talk to this chat at all.
    fn pointing(&self) -> Option<bool> {
        self.has_voice().then_some(self.recent.dictation.point)
    }

    /// Whether somebody is talking now.
    pub fn talking(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| v.words.is_some())
    }

    /// What the message's box says about voice: the words so far, or that it is about to start.
    pub fn hearing(&self) -> Option<&str> {
        let voice = self.voice.as_ref()?;
        match voice.words.as_deref() {
            Some("") => Some("Listening"),
            None if voice.asked && !voice.ready => Some("Starting voice"),
            words => words,
        }
    }

    /// Take in what the helper has heard. Whether to draw.
    fn listen(&mut self) -> bool {
        let heard = self.voice.as_mut().map(Voice::hear).unwrap_or_default();
        let drew = !heard.is_empty();
        for one in heard {
            if one == Heard::Ready {
                self.voice.iter().for_each(|v| v.set(self.recent.dictation.clone()));
            }
            match one {
                // Kept only once it has worked, or every start would say why it does not.
                Heard::Ready if self.voice.as_ref().is_some_and(|v| v.asked) => {
                    self.keep_voice(true);
                    self.log.note(self.recent.dictation.how(), Mood::Good);
                }
                Heard::Said(said, send) => self.said(&said, send),
                Heard::Broke(why) => {
                    // Turning it on by hand did not work, so it is off, also where it was left
                    // on from before. That would say this at every start, for good.
                    let failed = self.voice.take().is_some_and(|v| v.asked && !v.ready);
                    if failed && self.recent.voice {
                        self.keep_voice(false);
                    }
                    self.say(why);
                }
                Heard::Listening => {
                    let open = self.prompt.as_ref().map(|ask| ask.id.clone());
                    self.voice.iter_mut().for_each(|v| v.about.clone_from(&open));
                }
                Heard::Ready | Heard::Words(_) | Heard::Dropped | Heard::Pointed(_) | Heard::Mics(..) => {}
            }
        }
        if drew && self.menu.as_ref().is_some_and(|m| matches!(m.kind, Kind::Voice | Kind::Config)) {
            self.relist();
        }
        if self.voice.as_ref().is_some_and(|v| v.ready) {
            let folder = self.folder();
            self.voice.iter_mut().for_each(|v| v.names_in(folder.clone()));
        }
        drew
    }

    /// Do what was said.
    fn said(&mut self, said: &str, send: bool) {
        // Something to answer that is not on the screen yet has not been seen either.
        let busy = !self.draft.is_empty() || self.menu.is_some() || self.opened.is_some() || self.pending.is_some();
        let newer = self.prompt.as_ref().map(|ask| &ask.id) != self.voice.as_ref().and_then(|v| v.about.as_ref());
        let does = voice::decide(said, send, &voice::Now { ask: self.prompt.as_ref(), newer, running: self.running(), busy });
        match (&does, &mut self.prompt) {
            (Do::Pick(_) | Do::Answer | Do::Refuse, Some(ask)) => {
                if let Some(body) = voice::answer(ask, &does, said) {
                    self.answer(body);
                }
                return;
            }
            (Do::Stop, _) => return self.stop(),
            (Do::Send, _) => {
                self.draft.set(&voice::plain(said));
                let pointed = self.voice.as_mut().and_then(|v| v.pointed.take());
                return self.send_as(true, pointed);
            }
            (Do::Leave, _) => {}
            _ => {
                self.draft.add(&voice::plain(said));
                self.follow_word();
            }
        }
        if !send {
            return;
        }
        // They can be in another app, where the pill is all they see.
        self.voice.iter().for_each(|v| v.show(match &self.prompt {
            Some(ask) if !ask.is_question() => "Approve this one in the chat",
            Some(_) => "Not sent. There is a question in the chat",
            None => "Not sent. It is in the message box",
        }));
        let why = match &self.prompt {
            Some(ask) if ask.is_question() => "What you said is in your message. The question is still open.",
            Some(_) => "Approve this one in the chat. By voice you can only say no.",
            None => return self.flash("Added to your message, not sent"),
        };
        // Said again, it is still the same news.
        if !matches!(self.log.rows.last(), Some(Row::Notice { head, .. }) if head == why) {
            self.log.note(why, Mood::Info);
        }
    }

    /// Whether anything moves by itself.
    pub fn moving(&self) -> bool {
        matches!(self.pill(), Some(Pill::Working | Pill::Stopping | Pill::Needs(_)))
            || self.after.as_ref().is_some_and(|a| a.pill == Pill::Done && a.since.elapsed() < Duration::from_secs(3))
            || self.kids.busy()
            || self.menu.as_ref().is_some_and(|m| m.dial)
            || matches!(self.update, Some(Step::Building | Step::Installing | Step::Trying))
            || self.rail.moving
            || self.live.size().is_some()
            || self.greeting()
            || self.calling().is_some()
            || self.warning().is_some()
            // A screen nobody is at stays still.
            || self.named.is_some() && self.here.elapsed() < AWAY
    }

    /// Whether there is a skill called this, as far as the worker has said. It is asked once
    /// somebody types a `$`.
    pub fn is_skill(&self, name: &str) -> bool {
        self.skills.iter().flatten().any(|item| item.value == name)
    }

    /// How long ago words that name computer use or subagents were written, for as long as they are in the message.
    pub fn naming(&mut self) -> Option<Duration> {
        self.named = self.draft.names().then(|| self.named.unwrap_or_else(Instant::now));
        self.named.map(|at| at.elapsed())
    }

    /// How long the light over the warning about the cache has been going, while it is. It
    /// goes over it once when it comes up, and once when somebody is back: a screen nobody is
    /// at stays still.
    pub fn warning(&self) -> Option<Duration> {
        self.lit.map(|at| at.elapsed()).filter(|since| *since < draw::crossing(draw::WARNING))
    }

    /// Somebody did something.
    fn back_here(&mut self) {
        if self.here.elapsed() >= AWAY && self.cached.is_some_and(Cache::is_missed) {
            self.lit = Some(Instant::now());
        }
        self.here = Instant::now();
    }

    /// Bring back what was being written, once the command that took its place is gone.
    fn unaside(&mut self) {
        if self.draft.is_empty() && let Some(kept) = self.aside.take() {
            self.draft.restore(&kept);
        }
    }

    /// The name is lit once, when the screen opens.
    pub fn greeting(&self) -> bool {
        self.born.elapsed() < draw::crossing(12)
    }

    /// How long the light over an update on offer has been going, while it is.
    pub fn calling(&self) -> Option<Duration> {
        let since = Duration::from_millis((self.born.elapsed().as_millis() % CALLS_EVERY.as_millis()) as u64);
        (matches!(self.update, Some(Step::Offered(_))) && since < draw::crossing(30)).then_some(since)
    }

    /// A line in the chat from this screen rather than the worker.
    pub fn say(&mut self, note: impl Into<String>) {
        self.log.note(note, Mood::Warn);
    }

    pub fn flash(&mut self, word: impl Into<String>) {
        self.flash = Some((word.into(), Instant::now() + FLASH_FOR));
    }

    /// Tell the worker process something, where there is one.
    fn act_quiet(&mut self, action: &str, fields: Value) {
        if self.sess.is_some() {
            self.act(action, fields);
        }
    }

    fn act(&mut self, action: &str, fields: Value) {
        match self.sess.as_mut().map(|s| s.command(action, fields)) {
            Some(Err(e)) => self.say(e),
            None => self.say("No chat is open here. Press ctrl+g to choose a computer."),
            Some(Ok(())) => {}
        }
    }

    // ---- sending

    fn send(&mut self) {
        self.send_as(false, None);
    }

    /// Send the message, with whether it was spoken and what the mouse was on meanwhile.
    fn send_as(&mut self, voice: bool, pointed: Option<Value>) {
        if self.draft.is_empty() || self.draft.plain().is_some_and(|t| t.trim().is_empty()) {
            return;
        }
        // A command is only ever typed words, and only at the start.
        if let Some(text) = self.draft.plain() && let Some(rest) = text.trim().strip_prefix('/') {
            let (name, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let known = menu::commands(&self.commands).into_iter().find(|c| c.value == name || c.alias.eq_ignore_ascii_case(name));
            if self.view != View::Chat && (self.view == View::Board || known.as_ref().is_some_and(|known| menu::own(&known.value))) {
                return self.flash("Commands are for the chat, ctrl+p goes there");
            }
            if let Some(known) = known.filter(|_| self.view == View::Chat) {
                let arg = arg.trim().to_string();
                self.draft.take();
                self.menu = None;
                self.command(&known.value, &arg);
                return;
            }
        }
        if self.sess.is_none() {
            self.say("No chat is open here. Press ctrl+g to choose a computer.");
            return;
        }
        if self.loading {
            return self.flash("Still opening");
        }
        let sent = self.draft.take();
        self.menu = None;
        if self.view == View::Board {
            let sess = self.sess.as_mut().map(|sess| sess.child_as(None, &sent.text, &sent.images, voice, pointed));
            if let Some(Err(e)) = sess {
                self.draft.take_back();
                self.flash(e);
            }
            return;
        }
        self.after = None;
        self.chips.extend(sent.chips);
        self.log.send_as(&sent.text, sent.images.iter().map(Shown::from).collect(), voice);
        self.follow();
        let Some(sess) = &mut self.sess else { return };
        let went = match &self.view {
            View::Kid(id) => sess.child_as(Some(id), &sent.text, &sent.images, voice, pointed),
            _ => sess.chat_as(&sent.text, &sent.images, voice, pointed),
        };
        if let Err(e) = went {
            self.draft.take_back();
            self.log.unsent();
            self.say(e);
            return;
        }
        let id = sess.last_chat.clone();
        self.log.sent_as(&id);
    }

    /// A command's own line, sent as if it had been typed, leaving the message alone.
    fn send_text(&mut self, text: &str) {
        self.after = None;
        self.follow();
        self.log.send(text, Vec::new());
        let Some(sess) = &mut self.sess else { return };
        if let Err(e) = sess.chat(text, &[]) {
            self.log.unsent();
            self.say(e);
            return;
        }
        let id = sess.last_chat.clone();
        self.log.sent_as(&id);
    }

    /// Ask for the newest message that is still waiting, to change it or to drop it. It
    /// comes back as an event, or it was read first and does not.
    fn recall(&mut self) {
        let Some(id) = self.log.recallable().map(|w| w.id.clone()) else { return };
        if let View::Kid(child) = &self.view {
            let fields = json!({ "child_id": child, "id": id });
            return self.act("child.recall", fields);
        }
        if let Some(sess) = &mut self.sess && let Err(e) = sess.recall(&id) {
            self.say(e);
        }
    }

    fn command(&mut self, name: &str, arg: &str) {
        match (name, arg) {
            ("config", _) => self.pick(Kind::Config),
            ("resume", _) => self.pick(Kind::Sessions),
            ("help", _) => self.opened = Some(self.help()),
            ("update", _) => self.ask_update(),
            ("restart", _) => self.ask_restart(),
            ("doctor", _) => self.doctor(),
            ("subagents", _) => self.show_board(),
            ("voice", _) => self.turn_voice(),
            ("context" | "usage", "") if self.sess.is_some() => self.figures(name),
            ("quit", _) => self.quit = true,
            ("new", _) => {
                if self.idle() {
                    self.act("session.new", json!({}));
                }
            }
            ("permissions", _) => match scoped(arg) {
                (typed, here) if let Some(mode) = setting::mode(typed) => self.set(Setting::Permissions, mode, "", here),
                _ => self.pick(Kind::Permissions),
            },
            ("provider", "") => self.pick(Kind::Providers),
            ("model", "") => self.pick(Kind::Models),
            ("effort", "") => self.pick(Kind::Efforts),
            ("cwd", "") => self.pick(Kind::Dirs),
            _ => {
                let line = format!("/{name} {arg}").trim().to_string();
                if self.sess.is_none() {
                    self.say("No chat is open here. Press ctrl+g to choose a computer.");
                } else {
                    self.send_text(&line);
                }
            }
        }
    }

    fn set(&mut self, setting: Setting, value: &str, provider: &str, here: bool) {
        let (action, fields) = setting.choose(value, provider, here);
        self.act(action, fields);
    }

    /// Whether the chat can be left. Says why not.
    fn idle(&mut self) -> bool {
        if self.main_running() {
            self.flash("Still running, esc stops it");
        }
        !self.main_running()
    }

    // ---- menus

    fn pick(&mut self, kind: Kind) {
        if matches!(self.view, View::Kid(_)) {
            return self.flash("A subagent keeps the settings it was started with");
        }
        let mut menu = Menu::new(kind, None);
        let snap = self.snap();
        let here = match kind {
            Kind::Config => Some(self.settings()),
            Kind::Setup => Some(menu::setup(snap, &self.helpers)),
            Kind::Helpers => Some(menu::helpers(&self.helpers)),
            Kind::Compaction => Some(menu::compaction(&self.compaction)),
            Kind::Computer => Some(menu::computer(&self.apps, self.recent.preview, self.pointing())),
            Kind::Agents => Some(menu::agents(&self.agents)),
            Kind::Trust => Some(menu::trust(&self.agents)),
            Kind::Retention => Some(menu::retention(&self.retention)),
            Kind::Voice => Some(menu::dictation(self.voice_said(), &self.recent.dictation, self.voice.as_ref())),
            Kind::Apps => Some(menu::apps(&self.apps)),
            Kind::Clock => Some(self.recent.ways()),
            Kind::Notify => Some(menu::notify(&self.recent.notify, self.test_in())),
            Kind::Permissions => Some(menu::permissions(&snap.mode)),
            Kind::Efforts => Some(menu::efforts(&menu::choices(&self.commands, "effort"), &snap.effort)),
            Kind::Hosts => Some(menu::hosts(&self.hosts, self.host.as_ref().map(|h| h.name.as_str()))),
            _ => None,
        };
        if let Some(items) = here {
            menu.fill(items, &self.recent);
        }
        self.menu = Some(menu);
        self.back = match kind {
            Kind::Helpers => Some(Kind::Setup),
            Kind::Setup | Kind::Computer | Kind::Compaction | Kind::Agents | Kind::Retention => Some(Kind::Config),
            Kind::Apps => Some(Kind::Computer),
            Kind::Trust => Some(Kind::Agents),
            Kind::Allow | Kind::Block => Some(Kind::Apps),
            _ => None,
        };
        self.ask_rows();
        if kind == Kind::Config {
            self.act("helper.list", json!({}));
        }
        // Again for the list itself, which can be opened long after the settings were. Not from
        // another computer: nobody is asked about an app there, and each command holds the screen.
        if matches!(kind, Kind::Config | Kind::Computer | Kind::Apps) && self.sess.is_some() && self.host.is_none() {
            self.act("app.list", json!({}));
        }
        if matches!(kind, Kind::Config | Kind::Agents) {
            self.act_quiet("subagents.list", json!({}));
        }
        // What it comes to is another number with another model.
        if matches!(kind, Kind::Config | Kind::Compaction) && self.sess.is_some() && self.host.is_none() {
            self.act("compact.list", json!({}));
        }
        if matches!(kind, Kind::Config | Kind::Retention) && self.sess.is_some() && self.host.is_none() {
            self.act("retention.list", json!({}));
        }
    }

    fn settings(&self) -> Vec<Item> {
        let news = match (&self.update, &self.news) {
            (Some(Step::Offered(to)), _) => format!(", v{to} is ready"),
            (Some(Step::Building | Step::Installing), _) => ", updating...".into(),
            (Some(Step::Ready(_)), _) => ", updates when this finishes".into(),
            (Some(Step::Trying), _) => ", restarting...".into(),
            (Some(Step::Tried(_)), _) => ", restarts when this finishes".into(),
            (Some(Step::Failed), _) => ", the update failed".into(),
            (None, Some(News::Current)) => ", up to date".into(),
            (None, Some(News::Behind(_))) => ", there is a newer one".into(),
            _ => String::new(),
        };
        let does = if matches!(self.update, Some(Step::Offered(_))) { "update" } else { "doctor" };
        menu::config(self.snap(), &self.place_name(), &self.compaction, &self.retention, &self.apps, &self.agents, &About { version: format!("{}{news}", number()), does, style: self.recent.style(), notify: self.recent.notify, copy: self.recent.copy, voice: self.has_voice().then(|| self.voice_said()) })
    }

    /// Choose who does one of the side jobs: a provider, then one of its models.
    fn pick_helper(&mut self, role: &'static menu::Role) {
        self.pick(Kind::Providers);
        self.menu.iter_mut().for_each(|m| m.role = Some(role));
        self.back = Some(Kind::Helpers);
    }

    /// Choose a size for one part of compaction.
    fn pick_size(&mut self, part: &'static menu::Part) {
        let mut sizes = Menu::new(Kind::Size, None);
        sizes.part = Some(part);
        sizes.fill(part.choices(&self.compaction), &self.recent);
        self.menu = Some(sizes);
        self.back = Some(Kind::Compaction);
    }

    /// Open one line of the models for subagents, on this row of it.
    fn pick_line(&mut self, line: usize, on: &str) {
        let mut parts = Menu::new(Kind::Listed, None);
        parts.line = Some(line);
        self.menu = Some(parts);
        self.back = None;
        self.relist();
        self.menu.iter_mut().for_each(|m| m.select(on));
    }

    /// Open a list to choose one part of that line from.
    fn pick_for_line(&mut self, kind: Kind, line: usize, provider: &str) {
        let mut parts = Menu::new(kind, None);
        (parts.line, parts.provider) = (Some(line), provider.to_string());
        match kind {
            Kind::Level => parts.fill(menu::levels(&menu::choices(&self.commands, "effort"), &self.agents, line), &self.recent),
            Kind::Work => {
                let there = menu::work(&self.agents, line);
                parts.fill(menu::works(""), &self.recent);
                parts.select(menu::BOX);
                parts.filter(there, &self.recent);
            }
            _ => {}
        }
        self.menu = Some(parts);
        self.back = None;
        self.ask_rows();
    }

    /// Take a choice about that line. The worker keeps the list and says what is so after.
    fn choose_for_line(&mut self, line: usize, kind: Kind, provider: &str, value: &str) {
        let new = menu::listed(&self.agents, line).is_empty();
        let typed = self.menu.as_ref().map(|m| m.typed.clone()).unwrap_or_default();
        let mut set = |fields: Value| {
            let mut fields = fields;
            if !new {
                fields["line"] = json!(line);
            }
            self.act("subagents.model", fields);
        };
        match (kind, value) {
            (Kind::Providers, _) => self.pick_for_line(Kind::Models, line, value),
            (Kind::Models, _) => {
                set(json!({ "provider": provider, "model": value }));
                self.pick_line(line, "model");
            }
            (Kind::Level, _) => {
                set(json!({ "effort": value }));
                self.pick_line(line, "effort");
            }
            (Kind::Work, menu::BOX | menu::SAVE) => {
                set(json!({ "for": typed.trim() }));
                self.pick_line(line, "for");
            }
            (Kind::Work, _) => {
                if let Some(m) = &mut self.menu {
                    m.filter(&menu::with_work(&typed, value), &self.recent);
                    m.select(menu::BOX);
                }
            }
            (_, "model") => self.pick_for_line(Kind::Providers, line, ""),
            (_, "effort") => self.pick_for_line(Kind::Level, line, ""),
            (_, "for") => self.pick_for_line(Kind::Work, line, ""),
            _ => {
                set(json!({ "remove": true }));
                self.pick(Kind::Agents);
            }
        }
    }

    /// Close the open list. One that was opened from another goes back to that.
    fn close_menu(&mut self) {
        let Some(menu) = self.menu.take() else { return };
        self.dismissed = menu.anchor;
        if let Some(line) = menu.line {
            let there = !menu::listed(&self.agents, line).is_empty();
            if there && menu.kind != Kind::Listed {
                let on = match menu.kind {
                    Kind::Level => "effort",
                    Kind::Work => "for",
                    _ => "model",
                };
                return self.pick_line(line, on);
            }
            self.pick(Kind::Agents);
            let on = if there { menu::line(line) } else { menu::ADD.into() };
            self.menu.iter_mut().for_each(|m| m.select(&on));
            return;
        }
        if let Some(kind) = self.back.take() {
            self.pick(kind);
            // On the row it was opened from.
            let value = match (menu.role, menu.kind) {
                (Some(role), _) => role.key,
                (_, Kind::Size) => menu.part.map_or("", |part| part.key),
                (_, Kind::Compaction) => "compaction",
                (_, Kind::Models) => "model",
                (_, Kind::Efforts) => "effort",
                (_, Kind::Permissions) => "permissions",
                (_, Kind::Dirs) => "cwd",
                (_, Kind::Helpers) => "helpers",
                (_, Kind::Setup) => "setup",
                (_, Kind::Computer) => "computer",
                (_, Kind::Agents) => "agents",
                (_, Kind::Trust) => menu::TRUST,
                (_, Kind::Retention | Kind::Sure) => menu::RETENTION,
                (_, Kind::Voice) => "dictation",
                (_, Kind::Apps) => "apps",
                (_, Kind::Allow) => menu::ALLOW,
                (_, Kind::Block) => menu::BLOCK,
                (_, Kind::Clock) => "clock",
                (_, Kind::Notify) => "notify",
                _ => "provider",
            };
            self.menu.iter_mut().for_each(|m| m.select(value));
        }
    }

    /// Ask the worker for the open list's rows, showing the last ones it gave meanwhile.
    fn ask_rows(&mut self) {
        let Some(menu) = &mut self.menu else { return };
        let (action, fields) = match menu.kind {
            Kind::Commands => {
                let mut items = menu::commands(&self.commands);
                if let Some(sess) = &self.sess {
                    menu::currently(&mut items, &sess.snap);
                }
                menu.fill(items, &self.recent);
                return;
            }
            Kind::Skills => {
                if let Some(items) = self.skills.clone() {
                    menu.fill(items, &self.recent);
                }
                ("skill.list", json!({}))
            }
            Kind::Files => {
                if let Some(items) = self.files.clone() {
                    menu.fill(items, &self.recent);
                }
                ("fs.find", json!({}))
            }
            Kind::Dirs => {
                let dir = menu.walked();
                if menu.asked.as_ref() == Some(&dir) {
                    return;
                }
                menu.asked = Some(dir.clone());
                ("dir.list", json!({ "dir": dir }))
            }
            Kind::Providers => ("provider.list", json!({})),
            // The provider being chosen from, or with no name the one in use.
            Kind::Models => ("model.list", if menu.provider.is_empty() { json!({}) } else { json!({ "name": menu.provider }) }),
            Kind::Sessions => ("session.list", json!({})),
            Kind::Allow | Kind::Block => {
                if !self.installed.is_null() {
                    menu.fill(menu::installed(menu.kind, &self.installed, &self.apps), &self.recent);
                }
                ("app.installed", json!({}))
            }
            Kind::Goal | Kind::Efforts | Kind::Permissions | Kind::Hosts | Kind::Config | Kind::Setup | Kind::Helpers | Kind::Compaction | Kind::Size | Kind::Computer | Kind::Agents | Kind::Trust | Kind::Listed | Kind::Level | Kind::Work | Kind::Voice | Kind::Apps | Kind::Retention | Kind::Sure | Kind::Clock | Kind::Notify => return,
        };
        self.act(action, fields);
    }

    fn listed(&mut self, kind: Kind, items: Vec<Item>, ev: &Event) {
        let data = &ev.env.data;
        match kind {
            Kind::Commands => self.commands = data.clone(),
            Kind::Skills => self.skills = Some(items.clone()),
            // An empty one is a folder nobody has looked through yet.
            Kind::Files => self.files = Some(items.clone()).filter(|items| !items.is_empty()),
            // The worker's list of its chats is also where a chat's folder is read from.
            Kind::Sessions => {
                // One without a title is nothing to choose by.
                self.recents = items.iter().filter(|i| !i.now && i.label != menu::UNTITLED).cloned().collect();
                if let Some(sess) = &mut self.sess {
                    sess.on_event(ev);
                }
                if std::mem::take(&mut self.asking) {
                    self.menu = Some(Menu::new(Kind::Sessions, None));
                }
            }
            _ => {}
        }
        let effort = self.snap().effort.clone();
        if let Some(menu) = self.menu.as_mut().filter(|m| m.kind == kind) {
            let said = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            // A list that was asked for before another provider was chosen.
            if kind == Kind::Models && (menu.role.is_some() || menu.line.is_some()) && menu.provider != said("provider") {
                return;
            }
            menu.provider = said("provider");
            menu.error = said("error");
            let items = match (menu.role, menu.line) {
                (Some(role), _) => role.choices(kind, &menu.provider, items, &self.helpers),
                (_, Some(line)) => menu::for_line(kind, &menu.provider, items, &self.agents, line),
                _ => items,
            };
            if kind == Kind::Models {
                menu.models.renew(Models::of(data, &effort));
            }
            // It can come again, by when somebody may have moved.
            let on = menu.chosen().filter(|_| menu.anchor.is_none()).map(|item| item.value.clone());
            menu.fill(items, &self.recent);
            on.into_iter().for_each(|value| menu.select(&value));
        }
    }

    /// Open, filter or close the list for the word being typed.
    fn follow_word(&mut self) {
        let (from, word) = self.draft.word();
        if let Some(typed) = self.after_goal() {
            return self.offer_goals(from, &typed);
        }
        let mut chars = word.chars();
        let kind = chars.next().and_then(Kind::of);
        let typed = chars.as_str();
        // A path and an amount of money are words, not lists.
        let kind = kind.filter(|kind| match kind {
            Kind::Commands => from == 0 && !typed.contains('/') && self.view == View::Chat,
            Kind::Skills => !typed.starts_with(|c: char| c.is_ascii_digit()),
            _ => true,
        });
        let open = self.menu.as_ref().is_some_and(|m| m.anchor.is_none());
        let Some(kind) = kind.filter(|_| !open) else {
            if !open {
                self.menu = None;
                self.dismissed = None;
            }
            return;
        };
        if self.dismissed == Some(from) {
            return;
        }
        if !self.menu.as_ref().is_some_and(|m| m.kind == kind && m.anchor == Some(from)) {
            self.menu = Some(Menu::new(kind, Some(from)));
            self.ask_rows();
        }
        if let Some(menu) = &mut self.menu {
            menu.filter(typed, &self.recent);
        }
    }

    /// Show what can follow `/goal` in place of the word at `from`, which has `typed` so far. With
    /// nothing that fits, the word is the goal itself and there is no list.
    fn offer_goals(&mut self, from: usize, typed: &str) {
        let rows = menu::goals(&self.snap().goal, self.running(), typed);
        let keep = self.menu.as_ref().is_some_and(|m| m.anchor.is_none() || (m.kind == Kind::Goal && m.items == rows));
        if keep || self.dismissed == Some(from) {
            return;
        }
        self.menu = None;
        if !rows.is_empty() {
            let mut menu = Menu::new(Kind::Goal, Some(from));
            menu.fill(rows, &self.recent);
            self.menu = Some(menu);
        }
    }

    /// The first word after `/goal `, while the caret is at its end.
    fn after_goal(&self) -> Option<String> {
        let said = self.draft.plain().filter(|said| said.chars().count() == self.draft.caret())?;
        let typed = said.strip_prefix("/goal ")?.trim_start_matches(' ');
        (!typed.contains(char::is_whitespace)).then(|| typed.to_string())
    }

    /// Take the row the list is on. `run` is enter, and without it, which is tab, a command
    /// is only written out, ready for what follows it, and a setting is for this chat only.
    fn choose(&mut self, run: bool) {
        let Some(menu) = &self.menu else { return };
        let (kind, anchor, provider) = (menu.kind, menu.anchor, menu.provider.clone());
        let Some(value) = menu.chosen().map(|item| item.value.clone()) else {
            // Nothing matches, so it is not one of ours and enter is about the message.
            if anchor.is_some() {
                self.menu = None;
                if run {
                    self.send();
                }
            }
            return;
        };
        let level = menu.tuned.then(|| menu.models.new_level(&value).map(str::to_string)).flatten();
        if kind == Kind::Dirs && value.ends_with('/') {
            if let Some(menu) = &mut self.menu {
                menu.filter(&value, &self.recent);
            }
            self.ask_rows();
            return;
        }
        if let Some(line) = menu.line {
            // Held down, enter is one.
            if value == menu::REMOVE && self.took.replace(Instant::now()).is_some_and(|at| at.elapsed() < TWICE) {
                return;
            }
            return self.choose_for_line(line, kind, &provider, &value);
        }
        if let Some(role) = self.menu.as_ref().and_then(|m| m.role) {
            if kind == Kind::Providers && !value.is_empty() {
                let mut models = Menu::new(Kind::Models, None);
                (models.role, models.provider) = (Some(role), value);
                self.menu = Some(models);
                self.ask_rows();
                return;
            }
            let (name, model) = if kind == Kind::Models { (provider, value) } else { (String::new(), String::new()) };
            let roles: Vec<_> = role.keys().collect();
            self.act("helper.use", json!({ "roles": roles, "name": name, "model": model, "scope": setting::scope(!run) }));
            self.close_menu();
            return;
        }
        if let Some(part) = self.menu.as_ref().and_then(|m| m.part) {
            self.act("compact.set", json!({ "key": part.key, "value": value }));
            self.close_menu();
            return;
        }
        if matches!(kind, Kind::Apps | Kind::Allow | Kind::Block) {
            // Held down, enter is one.
            if self.took.replace(Instant::now()).is_some_and(|at| at.elapsed() < TWICE) {
                return;
            }
            if value == menu::BYPASS {
                let to = if self.apps["bypass"] == "ask" { "all" } else { "ask" };
                return self.act("app.bypass", json!({ "apps": to }));
            }
            if value == menu::ALLOW || value == menu::BLOCK {
                return self.pick(if value == menu::ALLOW { Kind::Allow } else { Kind::Block });
            }
            let (name, blocked) = menu.chosen().map(|item| (item.label.clone(), item.blocked())).unwrap_or_default();
            if kind != Kind::Apps {
                self.act(if kind == Kind::Allow { menu::ALLOW } else { menu::BLOCK }, json!({ "id": value, "name": name }));
                return self.close_menu();
            }
            // The list stays, and the row goes once the worker has done it.
            self.forgot = Some((value.clone(), if blocked { format!("{name} is not blocked any more") } else { format!("{name} has to ask again") }));
            self.act("app.forget", json!({ "id": value }));
            return;
        }
        if kind == Kind::Config && value == menu::COPY {
            if let Err(why) = self.recent.copies(!self.recent.copy) {
                self.say(format!("This is not kept for the next time: {why}."));
            }
            return self.relist();
        }
        if kind == Kind::Config && value == menu::RETENTION {
            return self.pick(Kind::Retention);
        }
        if matches!(kind, Kind::Retention | Kind::Sure) {
            if let Ok(days) = value.parse::<i64>() {
                // What it deletes is gone, so a choice that deletes more is asked about first.
                if kind == Kind::Retention && menu::deletes_more(&self.retention, days) {
                    let mut sure = Menu::new(Kind::Sure, None);
                    sure.fill(menu::sure(days), &self.recent);
                    self.menu = Some(sure);
                    self.back = Some(Kind::Retention);
                    return;
                }
                if days != menu::retention_days(&self.retention) {
                    self.act("retention.set", json!({ "days": days }));
                }
                self.back = Some(Kind::Config);
            }
            return self.close_menu();
        }
        if kind == Kind::Voice || kind == Kind::Computer && value == voice::POINT {
            // The list stays, for the other things in it.
            if value == "voice" {
                // Held down, enter is one.
                if self.took.replace(Instant::now()).is_none_or(|at| at.elapsed() >= TWICE) {
                    self.turn_voice();
                }
                return self.relist();
            }
            // Only the helper knows which there are.
            let mics = self.voice.as_ref().map(|v| v.mics.clone()).unwrap_or_default();
            if value == voice::MIC && mics.is_empty() {
                return self.flash("Turn dictation on to choose a microphone");
            }
            if let Err(why) = self.recent.dictate(&value, &mics) {
                self.say(format!("This is not kept for the next time: {why}."));
            }
            self.voice.iter().for_each(|v| v.set(self.recent.dictation.clone()));
            return self.relist();
        }
        if kind == Kind::Computer && value != "apps" {
            // The list stays, and says what is so once the worker has done it.
            if value == menu::USE {
                // Held down, enter is one.
                if self.took.replace(Instant::now()).is_some_and(|at| at.elapsed() < TWICE) {
                    return;
                }
                return self.act("app.use", json!({ "on": self.apps["use"]["on"] != true }));
            }
            if value != menu::PREVIEW {
                return self.act("app.look", json!({ "key": value }));
            }
            let kept = self.recent.enlarge();
            self.size = self.recent.preview;
            if let Err(why) = kept {
                self.say(format!("This is not kept for the next time: {why}."));
            }
            return self.relist();
        }
        if kind == Kind::Agents {
            if let Some(line) = menu::line_of(&value, &self.agents) {
                self.took = Some(Instant::now());
                return if value == menu::ADD { self.pick_for_line(Kind::Providers, line, "") } else { self.pick_line(line, "model") };
            }
            if value == menu::TRUST {
                return self.pick(Kind::Trust);
            }
            // The list stays, and says what is so once the worker has done it.
            return self.act("subagents.step", json!({ "key": value }));
        }
        if kind == Kind::Trust {
            self.act("subagents.mode", json!({ "mode": value }));
            return self.close_menu();
        }
        if matches!(kind, Kind::Clock | Kind::Notify) {
            // The list stays, for the other things in it.
            if value == menu::TEST {
                return self.test_notice();
            }
            let kept = if kind == Kind::Clock { self.recent.write_as(&value) } else { self.recent.tell(&value) };
            if let Err(why) = kept {
                self.say(format!("This is not kept for the next time: {why}."));
            }
            self.relist();
            if kind == Kind::Clock && self.sess.is_some() {
                // The chats on the empty screen have dates too.
                self.act("session.list", json!({}));
            }
            return;
        }
        self.recent.used(kind, &value);
        if matches!(kind, Kind::Helpers | Kind::Setup | Kind::Computer | Kind::Compaction) {
            self.menu = None;
        } else if self.back.is_some() {
            self.close_menu();
        } else {
            self.menu = None;
        }
        if let Some(setting) = kind.setting() {
            self.set(setting, &value, &provider, !run);
            // After the model, which may be the one that can take it.
            level.into_iter().for_each(|level| self.set(Setting::Effort, &level, "", !run));
            return;
        }
        let from = anchor.unwrap_or(0);
        // `/goal` is written out and not run, because its own list comes next.
        let run = run && !(kind == Kind::Commands && value == "goal");
        match kind {
            // Only when it is all there is: with a message under it, enter would take a
            // whole message for a command.
            Kind::Commands if run && self.draft.word().1.chars().count() == self.draft.units().len() => {
                self.draft.set("");
                self.command(&value, "");
            }
            Kind::Commands => {
                self.draft.finish_word(from, Fill::Text(format!("/{value} ")));
                if value == "goal" {
                    self.follow_word();
                }
            }
            Kind::Goal if run && !self.snap().goal.text.is_empty() => {
                self.draft.set("");
                self.send_text(&format!("/goal {value}"));
            }
            Kind::Goal => self.draft.finish_word(from, Fill::Text(value)),
            Kind::Skills => self.draft.finish_word(from, Fill::Text(format!("${value} "))),
            Kind::Files => {
                let folder = self.folder();
                let whole = Path::new(&folder).join(&value);
                let chip = if self.host.is_none() && attach::looks_like_image(&value) {
                    file_chip(&whole.display().to_string(), &folder).0
                } else {
                    Chip::File(value)
                };
                self.draft.finish_word(from, Fill::Chip(chip));
            }
            Kind::Dirs => self.act("session.cwd", json!({ "path": value })),
            Kind::Providers | Kind::Models | Kind::Efforts | Kind::Permissions | Kind::Size | Kind::Agents | Kind::Trust | Kind::Listed | Kind::Level | Kind::Work | Kind::Voice | Kind::Apps | Kind::Allow | Kind::Block | Kind::Retention | Kind::Sure | Kind::Clock | Kind::Notify => {}
            Kind::Computer => {
                self.took = Some(Instant::now());
                self.pick(Kind::Apps);
            }
            Kind::Setup => {
                match value.as_str() {
                    "helpers" => self.pick(Kind::Helpers),
                    _ => self.command(&value, ""),
                }
                self.back = self.menu.as_ref().map(|_| Kind::Setup);
            }
            Kind::Config => {
                match value.as_str() {
                    "setup" => self.pick(Kind::Setup),
                    "compaction" => self.pick(Kind::Compaction),
                    "computer" => self.pick(Kind::Computer),
                    "agents" => self.pick(Kind::Agents),
                    "dictation" => self.pick(Kind::Voice),
                    "clock" => self.pick(Kind::Clock),
                    "notify" => self.pick(Kind::Notify),
                    _ => self.command(&value, ""),
                }
                self.back = self.menu.as_ref().map(|_| Kind::Config);
            }
            Kind::Helpers => menu::Role::of(&value).into_iter().for_each(|role| self.pick_helper(role)),
            Kind::Compaction => menu::Part::of(&value).into_iter().for_each(|part| self.pick_size(part)),
            Kind::Sessions => {
                if value != self.snap().session_id && self.idle() {
                    self.act("session.load", json!({ "id": value }));
                }
            }
            Kind::Hosts => self.move_to(&value),
        }
    }

    /// The seconds until the test one, while it is on its way.
    fn test_in(&self) -> Option<u64> {
        let left = self.testing?.saturating_duration_since(Instant::now());
        Some(left.as_millis().div_ceil(1000).max(1) as u64)
    }

    /// Send a notification to see whether they come through, whatever the settings are. A
    /// moment later, since a terminal can keep quiet about the window somebody is in.
    fn test_notice(&mut self) {
        // Held down, enter is one.
        if self.took.replace(Instant::now()).is_some_and(|at| at.elapsed() < TWICE) {
            return;
        }
        if self.testing.is_none() {
            self.testing = Some(Instant::now() + TEST_IN);
            self.relist();
        }
    }

    /// Put this screen on another machine. The chat belongs to the worker that wrote it,
    /// so this is a new screen and not this one carried over; the message comes along.
    fn move_to(&mut self, name: &str) {
        if self.host.as_ref().map_or("", |h| h.name.as_str()) == name && self.sess.is_some() {
            return;
        }
        if self.host.is_none() && !self.idle() {
            return;
        }
        let host = self.hosts.iter().find(|h| h.name == name).cloned();
        match App::live(host, self.home.as_deref(), Start::Ask, None) {
            Ok(mut next) => {
                next.draft = std::mem::take(&mut self.draft);
                // The terminal is the same one, with what it was given.
                next.pictures = std::mem::take(&mut self.pictures);
                next.live = std::mem::take(&mut self.live);
                next.size = self.size;
                *self = next;
                self.wake_voice();
            }
            Err(e) => self.say(format!("Could not start CuaCode on that computer: {e}")),
        }
    }

    /// Stop looking at another machine. Its worker is no child of this screen, so what it
    /// is doing goes on.
    fn detach(&mut self) {
        let Some(host) = self.host.take() else {
            self.flash("This chat runs on this computer, so there is nothing to disconnect from");
            return;
        };
        self.leave();
        self.sess = None;
        self.log.note(format!("Disconnected from {}. It keeps working there. Press ctrl+g to come back to it.", host.name), Mood::Info);
    }

    // ---- files and pictures

    pub fn paste(&mut self, text: &str) {
        self.since_key = Instant::now();
        if let Some(menu) = self.menu.as_mut().filter(|m| m.anchor.is_none()) {
            if menu.kind == Kind::Efforts {
                // Nothing is searched here, so pasted letters are only a jump.
                text.chars().find(|c| c.is_alphabetic()).into_iter().for_each(|c| menu.jump(c));
                return;
            }
            let typed = format!("{}{}", menu.typed, text.lines().next().unwrap_or(""));
            menu.filter(&typed, &self.recent);
            self.ask_rows();
            return;
        }
        if let Some(ask) = &mut self.prompt {
            if ask.is_question() {
                ask.picked = ask.options.len();
                ask.typed.push_str(text);
            }
            return;
        }
        // A dropped file is its path, typed by the terminal. Only whole paths that exist:
        // anything less sure is words.
        let paths: Vec<String> = shell_words(text).iter().map(|p| expand_tilde(p)).collect();
        if !paths.is_empty() && paths.iter().all(|p| Path::new(p).is_absolute() && Path::new(p).exists()) {
            paths.iter().for_each(|p| self.attach(p));
        } else {
            self.draft.paste(text);
        }
        self.follow_word();
    }

    fn attach(&mut self, path: &str) {
        let folder = if self.host.is_some() { String::new() } else { self.folder() };
        let (chip, trouble) = file_chip(path, &folder);
        if let Some(host) = &self.host {
            // A picture travels as its bytes. Anything else is a path, and the path is on
            // the wrong computer.
            match chip {
                Chip::Image(image, _) => self.draft.chip(Chip::Image(image, None)),
                _ => {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    self.say(format!("{name} was not attached. It is on this computer, and this chat runs on {}.", host.name));
                }
            }
            return;
        }
        if let Some(why) = trouble {
            self.say(why);
        }
        self.draft.chip(chip);
    }

    // ---- keys

    pub fn key(&mut self, k: KeyEvent) {
        self.since_key = Instant::now();
        self.back_here();
        self.voice.iter_mut().for_each(Voice::key);
        let gr = altgr(k);
        let action = if gr { None } else { self.keys.action(k.code, k.modifiers) };
        // What is marked goes before leaving, as it does wherever ctrl+c copies.
        let copies = k.code == KeyCode::Char('c') && k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
        // Esc lets go of what is marked first, and stops nothing.
        if k.code == KeyCode::Esc && self.select.is_some() && self.held.is_some() {
            (self.select, self.held) = (None, None);
            return;
        }
        if let Some(text) = self.held.take().filter(|_| copies && !gr) {
            self.select = None;
            self.mark.extend(copy::copy(&text));
            return self.flash("Copied");
        }
        if action == Some(Action::Quit) {
            return self.leave_or_clear();
        }
        self.quit_asked = None;
        // A button let go outside the window is never heard of, and what it was selecting
        // would hold the chat still for good.
        (self.pressed, self.select) = (None, None);
        // Reading what led to a question is part of answering it.
        if let Some(action @ (Action::Steps | Action::Watch | Action::Workers | Action::StopWorker)) = action.filter(|_| self.opened.is_none()) {
            return self.perform(action);
        }
        if let Some(ask) = &mut self.prompt {
            // The enter that answered the one before it or opened this chat, held down or
            // pressed twice. An answer in words can be as short as it likes.
            let written = ask.is_question() && ask.words;
            if k.code == KeyCode::Enter && !written && self.asked.elapsed() < TWICE {
                return;
            }
            match ask.key(k) {
                // Going back answers nothing: the worker waits until somebody does.
                Pressed::Answer(_) if k.code == KeyCode::Esc && self.view != View::Chat => self.go_back(),
                Pressed::Answer(body) => self.answer(body),
                _ => {}
            }
            return;
        }
        if self.pictures.key(k.code) {
            return;
        }
        if self.opened.is_some() {
            return self.panel_key(k);
        }
        if self.menu.is_some() && self.menu_key(k) {
            return;
        }
        if self.board_key(k) {
            return;
        }
        #[cfg(target_os = "windows")]
        if self.paste_burst && k.code == KeyCode::Enter {
            self.draft.insert('\n');
            return;
        }
        match (action, k.code) {
            (Some(action), _) => self.perform(action),
            (None, KeyCode::Char(c)) if gr || !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) => {
                if let Some(c) = self.typing.keep(c) {
                    self.draft.insert(c);
                    self.follow_word();
                }
            }
            _ => {}
        }
    }

    fn answer(&mut self, body: Value) {
        let Some(ask) = self.prompt.take() else { return };
        self.answered = Some(self.since_key);
        self.notices.answered(&ask.id);
        // The question goes with its panel, so what was said is written down. A command
        // that was allowed has a line of its own coming.
        if ask.is_question() {
            self.log.asked(&ask.question, &body);
        }
        if let View::Kid(child) = &self.view {
            let fields = json!({ "child_id": child, "id": ask.id, "reply": body });
            return self.act("child.answer", fields);
        }
        if let Some(Err(e)) = self.sess.as_mut().map(|s| s.reply(&ask.id, "permission", body)) {
            self.say(e);
        }
    }

    fn panel_key(&mut self, k: KeyEvent) {
        let page = self.area.height.saturating_sub(4).max(1);
        if k.code == KeyCode::Char('d') && self.more_hint().is_some() {
            return self.turn_figures();
        }
        let Some(open) = &mut self.opened else { return };
        open.scroll = match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => {
                self.opened = None;
                return;
            }
            KeyCode::Up => open.scroll.saturating_sub(1),
            KeyCode::Down => open.scroll.saturating_add(1),
            KeyCode::PageUp => open.scroll.saturating_sub(page),
            KeyCode::PageDown => open.scroll.saturating_add(page),
            KeyCode::Home => 0,
            KeyCode::End => u16::MAX,
            _ => open.scroll,
        };
    }

    /// Whether the key was the list's. One that was not is typed, and the list follows.
    fn menu_key(&mut self, k: KeyEvent) -> bool {
        let Some(menu) = &mut self.menu else { return false };
        let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER | KeyModifiers::SHIFT);
        // The effort picker is a ladder of levels, not a list to search. On the dial up
        // climbs toward max; on the plain list up is the row above, toward off.
        let effort = menu.kind == Kind::Efforts;
        let dial = menu.dial;
        match k.code {
            KeyCode::Esc => self.close_menu(),
            KeyCode::Up if plain && effort => menu.move_by(if dial { 1 } else { -1 }),
            KeyCode::Down if plain && effort => menu.move_by(if dial { -1 } else { 1 }),
            KeyCode::Left if plain && effort => menu.move_by(-1),
            KeyCode::Right if plain && effort => menu.move_by(1),
            KeyCode::Left if plain && menu.tuned => menu.models.slide(-1),
            KeyCode::Right if plain && menu.tuned => menu.models.slide(1),
            KeyCode::Up if plain => menu.step(-1),
            KeyCode::Down if plain => menu.step(1),
            KeyCode::Enter if plain => self.choose(true),
            KeyCode::Tab => self.choose(false),
            _ if menu.anchor.is_some() => return false,
            KeyCode::Backspace if !effort => {
                let mut typed = menu.typed.clone();
                typed.pop();
                // A folder is left whole, the way it was entered.
                if menu.kind == Kind::Dirs && menu.typed.ends_with('/') {
                    typed.truncate(typed.rfind('/').map_or(0, |at| at + 1));
                }
                menu.filter(&typed, &self.recent);
                self.ask_rows();
            }
            KeyCode::Char(c) if effort && (plain || altgr(k) || k.modifiers == KeyModifiers::SHIFT) => menu.jump(c),
            KeyCode::Char(c) if plain || altgr(k) || k.modifiers == KeyModifiers::SHIFT => {
                let typed = format!("{}{c}", menu.typed);
                menu.filter(&typed, &self.recent);
                if menu.kind == Kind::Dirs {
                    self.ask_rows();
                }
            }
            _ => {}
        }
        true
    }

    fn leave_or_clear(&mut self) {
        if self.prompt.is_none() && !self.draft.is_empty() {
            self.draft.clear();
            self.menu = None;
            return;
        }
        // Closing the screen ends a turn that runs here, so that takes saying it twice.
        let sure = self.quit_asked.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        if sure || self.host.is_some() || !(self.main_running() || self.kids.busy()) {
            self.quit = true;
        } else {
            self.quit_asked = Some(Instant::now());
            self.flash(if self.main_running() { "Still running, ctrl+c again to quit" } else { "The subagents are still running, ctrl+c again to quit" });
        }
    }

    fn perform(&mut self, action: Action) {
        let width = self.draft_width;
        let page = self.area.height.saturating_sub(2).max(1) as isize;
        // Which of these change the words, and so what the list is about.
        let mut typed = false;
        let running = self.running();
        let draft = &mut self.draft;
        match action {
            Action::Send => self.send(),
            Action::Newline => draft.insert('\n'),
            Action::Picture => match attach::clipboard() {
                Ok(image) => draft.chip(Chip::Image(image, None)),
                Err(e) => self.flash(e),
            },
            // Going back stops nothing.
            Action::Stop if self.view == View::Board && !draft.is_empty() => draft.clear(),
            Action::Stop if self.view != View::Chat => self.go_back(),
            // One esc too many on the way back is not meant for the chat.
            Action::Stop if self.came_back.is_some_and(|at| at.elapsed() < TWICE) => {}
            Action::Workers => self.show_board(),
            Action::StopWorker => self.stop_kid(),
            Action::Stop => {
                if running {
                    self.stop();
                } else {
                    draft.clear();
                }
            }
            Action::Steps => {
                self.all = !self.all;
                self.open.clear();
                // Closed, a short chat is all in view and so at its end. Opened again, it
                // is back where it was being read.
                match self.was_at.take() {
                    Some(place) if self.place == Place::End => self.place = place,
                    _ => self.was_at = Some(self.place).filter(|&place| place != Place::End),
                }
            }
            Action::Background if let View::Kid(id) = &self.view => {
                let fields = json!({ "child_id": id });
                self.act("child.background", fields);
            }
            Action::Background => {
                if let Some(Err(e)) = self.sess.as_mut().map(Session::background) {
                    self.say(e);
                }
            }
            Action::Watch => self.resize(),
            Action::Host => self.pick(Kind::Hosts),
            Action::Detach => self.detach(),
            Action::Quit => self.leave_or_clear(),
            Action::AskUp => self.ask_step(-1),
            Action::AskDown => self.ask_step(1),
            Action::PageUp => self.scroll(-page),
            Action::PageDown => self.scroll(page),
            Action::Up if draft.is_empty() && self.log.recallable().is_some() => self.recall(),
            Action::Up => {
                if !draft.step(-1, width) {
                    draft.recall(-1);
                }
            }
            Action::Down => {
                if !draft.step(1, width) {
                    draft.recall(1);
                }
            }
            Action::Home if draft.is_empty() => self.scroll(isize::MIN),
            Action::End if draft.is_empty() => self.follow(),
            Action::Home | Action::LineStart => draft.home(),
            Action::End | Action::LineEnd => draft.end(),
            Action::Left => draft.left(),
            Action::Right => draft.right(),
            Action::WordLeft => draft.word_left(),
            Action::WordRight => draft.word_right(),
            Action::Backspace | Action::Delete | Action::WordBack | Action::WordDelete | Action::KillStart | Action::KillEnd | Action::Undo => {
                typed = true;
                match action {
                    Action::Backspace => draft.backspace(),
                    Action::Delete => draft.delete(),
                    Action::WordBack => draft.word_back(),
                    Action::WordDelete => draft.word_delete(),
                    Action::KillStart => draft.kill_start(),
                    Action::KillEnd => draft.kill_end(),
                    _ => draft.undo(),
                }
            }
        }
        if typed {
            self.follow_word();
        } else if self.menu.as_ref().is_some_and(|m| m.anchor.is_some_and(|at| self.draft.caret <= at || self.draft.word().0 != at)) {
            // The caret has left the word the list was about.
            self.menu = None;
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.unask();
        if let Some(Err(e)) = self.sess.as_mut().map(Session::cancel) {
            self.say(e);
        }
    }

    // ---- moving through the chat

    fn bottom(&self) -> usize {
        self.chat.lines.len().saturating_sub(self.area.height as usize)
    }

    pub fn scroll(&mut self, by: isize) {
        self.go(self.top.saturating_add_signed(by));
    }

    /// Put this line at the top of the view, or the end of the chat at the bottom of it.
    fn go(&mut self, line: usize) {
        if line >= self.bottom() {
            self.follow();
            self.top = self.bottom();
            return;
        }
        // Several turns of the wheel can come between two frames, and each goes on from
        // the one before.
        (self.top, self.was_at) = (line, None);
        if self.place == Place::End {
            self.seen = self.log.rows.len();
        }
        let row = self.chat.lines[line].row;
        let first = self.chat.lines.iter().position(|l| l.row == row).unwrap_or(line);
        self.place = Place::At(row, line - first);
    }

    /// Go to the end and stay there as it grows.
    fn follow(&mut self) {
        (self.place, self.was_at, self.went) = (Place::End, None, None);
    }

    /// The line at the top of the view, in the chat as it is laid out now.
    pub fn find(&self) -> usize {
        let Place::At(row, off) = self.place else { return self.bottom() };
        let at = |row: usize| self.chat.lines.iter().position(|l| l.row == row);
        let Some(first) = at(row) else {
            // A step that was closed is under the line of its run, which is the one before.
            let line = self.chat.lines.iter().rev().find(|l| l.row < row).and_then(|l| at(l.row));
            return line.unwrap_or(0).min(self.bottom());
        };
        let rows = self.chat.lines[first..].iter().take_while(|l| l.row == row).count();
        (first + off.min(rows.saturating_sub(1))).min(self.bottom())
    }

    /// Jump to one of the messages you sent.
    pub fn go_ask(&mut self, n: usize) {
        if let Some(&(_, line)) = self.chat.asks.get(n) {
            self.go(line);
            self.went = Some((n, self.top, self.chat.asks.len()));
        }
    }

    /// The message last gone to, for as long as nothing has moved since.
    pub fn went(&self) -> Option<usize> {
        self.went.filter(|&(_, top, asks)| (top, asks) == (self.top, self.chat.asks.len())).map(|(n, ..)| n)
    }

    fn ask_step(&mut self, by: isize) {
        let asks = &self.chat.asks;
        // Several can be on the last screen of the chat, where the view stays put.
        let to = match (self.went(), by < 0) {
            (Some(n), true) => n.checked_sub(1),
            (Some(n), false) => Some(n + 1).filter(|&n| n < asks.len()),
            (None, true) => asks.iter().rposition(|&(_, line)| line < self.top),
            (None, false) => asks.iter().position(|&(_, line)| line > self.top),
        };
        match to {
            Some(n) => self.go_ask(n),
            None if by > 0 => self.follow(),
            None => {}
        }
    }

    // ---- the mouse

    pub fn hit(&self, at: Position) -> Option<Hit> {
        // The last one drawn is the one on top.
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, hit)| hit)
    }

    /// The rail mark the pointer has rested on.
    pub fn railing(&self) -> Option<usize> {
        match self.hover.and_then(|at| self.hit(at)) {
            Some(Hit::Rail(n)) if !self.selecting() => Some(n),
            _ => None,
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        let before = self.railing();
        self.back_here();
        self.hover = Some(at);
        if self.railing() != before {
            self.rested = Instant::now();
        }
        // In a list the pointer is what chooses, the way the arrows are.
        if m.kind == MouseEventKind::Moved && let (Some(Hit::Row(n)), Some(menu)) = (self.hit(at), &mut self.menu) {
            menu.at = n;
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.wheel(-3, at),
            MouseEventKind::ScrollDown => self.wheel(3, at),
            MouseEventKind::Down(MouseButton::Left) => {
                self.since_key = Instant::now();
                self.pressed = Some(at);
                let top = self.hits.iter().rev().find(|(rect, _)| rect.contains(at));
                self.goal_drag = top.filter(|(_, hit)| *hit == Hit::Goal).map(|(rect, _)| GoalDrag { column: at.x - rect.x, moved: false });
                if self.held.is_some() && self.hit(at) != Some(Hit::Reply) {
                    (self.select, self.held) = (None, None);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag(at),
            MouseEventKind::Up(MouseButton::Left) => {
                let pressed = self.pressed.take();
                if self.goal_drag.take().is_some_and(|drag| drag.moved) {
                    if let Err(e) = self.recent.put_goal() {
                        self.say(format!("Where the goal is could not be saved. The error was: {e}"));
                    }
                    return;
                }
                // Words are only still marked here when the press was on what answers them.
                if self.held.is_some() {
                    if self.hit(at) == Some(Hit::Reply) {
                        self.reply();
                    }
                } else if let Some(select) = self.select.take() {
                    let text = select.text(&self.chat.lines);
                    if text.is_empty() {
                        // Nothing but air.
                    } else {
                        if self.recent.copy {
                            self.mark.extend(copy::copy(&text));
                        }
                        self.flash(if self.recent.copy { "Copied" } else { "ctrl+c to copy" });
                        // It stays marked, for the button that answers it.
                        (self.select, self.held) = (Some(select), Some(text));
                    }
                } else if pressed == Some(at) && self.pictures.press(at, &self.log, &self.attached()) {
                    // It has been dealt with.
                } else if pressed == Some(at) {
                    let hit = self.hit(at);
                    // A press anywhere else closes a list, and is still that press.
                    if self.menu.is_some() && !matches!(hit, Some(Hit::Row(_) | Hit::List | Hit::Send | Hit::Text(..))) {
                        self.back = None;
                        self.close_menu();
                    }
                    if let Some(hit) = hit {
                        self.click(hit, at);
                    }
                }
            }
            _ => {}
        }
    }

    fn wheel(&mut self, by: i16, at: Position) {
        if let Some(open) = &mut self.opened {
            open.scroll = open.scroll.saturating_add_signed(by);
        } else if let Some(ask) = &mut self.prompt {
            ask.scroll = ask.scroll.saturating_add_signed(by.into());
        } else if matches!(self.hit(at), Some(Hit::Row(_) | Hit::List)) {
            self.menu.iter_mut().for_each(|m| {
                let by = isize::from(by.signum());
                if m.kind == Kind::Efforts {
                    // The wheel climbs the dial: up is more. It stops at both ends.
                    m.move_by(if m.dial { -by } else { by });
                } else {
                    m.step(by);
                }
            });
        } else {
            self.scroll(by.into());
        }
    }

    /// Put the marked words in the message, where what is written next is about them.
    fn reply(&mut self) {
        self.select = None;
        let Some(text) = self.held.take() else { return };
        self.back = None;
        self.close_menu();
        self.draft.chip(Chip::Quote(text));
    }

    /// Whether text is being selected right now, and not only marked.
    pub fn selecting(&self) -> bool {
        self.select.is_some() && self.held.is_none()
    }

    /// Text being selected. The chat stays as it was drawn until the button comes up, so
    /// what is under the pointer does not move out from under it.
    fn drag(&mut self, at: Position) {
        let Some(from) = self.pressed else { return };
        if let Some(drag) = &mut self.goal_drag {
            drag.moved |= from != at;
            if drag.moved {
                let corner = Position::new(at.x.saturating_sub(drag.column), at.y);
                self.recent.goal = crate::draw::share_of(self.goal_room, corner);
            }
            return;
        }
        if self.held.is_some() || self.opened.is_some() || !self.area.contains(from) || (self.select.is_none() && from == at) {
            return;
        }
        let area = self.area;
        // Past an edge, the view goes on in that direction.
        if at.y < area.y {
            self.top = self.top.saturating_sub(1);
        } else if at.y >= area.bottom() {
            self.top = (self.top + 1).min(self.bottom());
        }
        let place = |top: usize, at: Position| {
            let y = at.y.clamp(area.y, area.bottom().saturating_sub(1)) - area.y;
            (top + y as usize, at.x.saturating_sub(area.x) as usize)
        };
        let from = self.select.map_or_else(|| place(self.top, from), |s| s.from);
        self.select = Some(Select { from, to: place(self.top, at) });
    }

    /// Where the link under the pointer goes.
    pub fn pointed(&self) -> Option<&str> {
        match self.over {
            Some(Hit::Link(n)) => self.chat.links.get(n).map(|l| l.url.as_str()),
            _ => None,
        }
    }

    /// How the copy button of this one looks now.
    pub fn copying(&self, which: Option<usize>) -> icons::Copy {
        if self.copied.is_some_and(|(n, _)| n == which) {
            icons::Copy::Done
        } else if self.over == Some(Hit::Copy(which)) {
            icons::Copy::Pointed
        } else {
            icons::Copy::Resting
        }
    }

    /// Open an address in the browser. A file is only named, since opening one can run it,
    /// and so is anything when the screen is on another machine than the reader.
    fn follow_link(&mut self, url: &str) {
        let web = url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:");
        let away = ["SSH_TTY", "SSH_CONNECTION"].iter().any(|v| std::env::var_os(v).is_some());
        if web && !away && copy::browse(url) {
            return self.flash("Opened in the browser");
        }
        self.mark.extend(copy::copy(url));
        self.flash(if web { "Copied the link" } else { "Copied the path" });
    }

    fn click(&mut self, hit: Hit, at: Position) {
        match hit {
            Hit::Recall => self.recall(),
            Hit::Leave => self.go_back(),
            Hit::Workers => self.show_board(),
            Hit::Kid(n) => {
                let parent = self.main_state().0;
                if let Some(pick) = self.kids.lines(parent).get(n).and_then(|line| line.pick()) {
                    self.open_pick(pick);
                }
            }
            Hit::Reply => self.reply(),
            Hit::Watch => self.resize(),
            Hit::Copy(which) => {
                let page = |open: &Opened| open.lines.iter().map(Line::to_string).collect::<Vec<_>>().join("\n");
                let text = match which {
                    Some(n) => self.chat.copies.get(n).map(|c| c.text.clone()),
                    None => self.opened.as_ref().map(page),
                };
                if let Some(text) = text {
                    self.mark.extend(copy::copy(&text));
                    self.copied = Some((which, Instant::now() + FLASH_FOR));
                }
            }
            Hit::Link(n) => {
                if let Some(url) = self.chat.links.get(n).map(|l| l.url.clone()) {
                    self.follow_link(&url);
                }
            }
            Hit::Line(Press::Toggle(row)) => {
                // What was pressed stays where it is, so the view stops following.
                if self.place == Place::End && self.bottom() > 0 {
                    let line = self.chat.lines[self.top].row;
                    let first = self.chat.lines.iter().position(|l| l.row == line).unwrap_or(self.top);
                    self.seen = self.log.rows.len();
                    self.place = Place::At(line, self.top - first);
                }
                if !self.open.remove(&row) {
                    self.open.insert(row);
                }
            }
            // Unlike `Toggle`, this keeps following the end, where the new words come in.
            Hit::Line(Press::Live(row, above)) => {
                let key = thought_key(row);
                if !self.open.remove(&key) {
                    self.open.insert(key);
                    // When the thought ends it moves into one of these lines. Open them too, or
                    // it would disappear while somebody reads it.
                    for line in above.into_iter().chain([row]) {
                        if self.all {
                            self.open.remove(&line);
                        } else {
                            self.open.insert(line);
                        }
                    }
                }
            }
            Hit::Line(Press::Call(row)) => self.open_call(row),
            Hit::Resume(n) => {
                if let Some(chat) = self.recents.get(n) {
                    let id = chat.value.clone();
                    self.act("session.load", json!({ "id": id }));
                }
            }
            Hit::Files => {
                if self.draft.word().1.is_empty() {
                    self.draft.insert('@');
                    self.dismissed = None;
                    self.follow_word();
                }
            }
            Hit::Model => self.pick(Kind::Models),
            Hit::Effort => self.pick(Kind::Efforts),
            Hit::Yolo => self.pick(Kind::Permissions),
            Hit::Send if self.draft.is_empty() && self.running() && self.view != View::Chat => self.stop_kid(),
            Hit::Send if self.draft.is_empty() && self.running() => self.stop(),
            Hit::Send => self.send(),
            Hit::Rail(n) => {
                let Some(&(_, (from, until))) = self.rail.rows.get(n) else { return };
                // Again on the same mark is the next of the messages that share it.
                let ask = match self.railed {
                    Some((mark, ask)) if mark == n && ask + 1 < until => ask + 1,
                    _ => from,
                };
                self.railed = Some((n, ask));
                self.go_ask(ask);
            }
            Hit::Newest => self.follow(),
            Hit::Goal => {
                // The worker reads it between two steps, so an earlier press can still be waiting.
                if !steps::waiting(&self.log).iter().any(|(said, _)| said.starts_with("/goal")) {
                    let pause = self.running() && self.snap().goal.paused == 0;
                    self.send_text(if pause { "/goal pause" } else { "/goal resume" });
                }
            }
            Hit::Cache => {
                // What was being written waits, or it would be taken for a part of the command.
                if !self.draft.is_empty() && self.draft.plain().as_deref() != Some(COMPACT) {
                    self.aside = Some(self.draft.save());
                }
                self.draft.set(COMPACT);
            }
            Hit::List => {}
            Hit::Close => self.opened = None,
            Hit::More => self.turn_figures(),
            Hit::Update => match self.update {
                Some(Step::Failed) => self.doctor(),
                _ => self.ask_update(),
            },
            Hit::Row(n) => {
                if let Some(menu) = &mut self.menu {
                    menu.at = n;
                    self.choose(true);
                }
            }
            Hit::Answer(n) => {
                let Some(ask) = &mut self.prompt else { return };
                ask.picked = n;
                if let Pressed::Answer(body) = ask.key(KeyCode::Enter.into()) {
                    self.answer(body);
                }
            }
            Hit::Text(from, to) => {
                let left = self.hits.iter().rev().find(|(r, h)| r.contains(at) && *h == hit).map_or(0, |(r, _)| r.x);
                let unit = self.draft.unit_at((from, to), (at.x - left) as usize);
                self.draft.go(unit);
                if let Some(Unit::Chip(Chip::Image(image, _))) = self.draft.units().get(unit).filter(|_| self.pictures.on()) {
                    self.pictures.enlarge(&Shown::from(image), &self.log, &self.attached());
                }
            }
        }
    }

    // ---- panels

    pub fn panel_room(&self) -> usize {
        (self.area.width as usize).saturating_sub(4).max(8)
    }

    fn open_call(&mut self, row: usize) {
        let Some(Row::Tool { name, args, call, result, index }) = self.log.rows.get(row) else { return };
        // What the wire carried, at once. The worker keeps the whole of it and answers
        // with that when there is a worker.
        self.opened = Some(call_from_row(name, args, call, result.as_deref(), self.panel_room()));
        if let Some(index) = *index {
            match &self.view {
                View::Kid(id) => {
                    let fields = json!({ "child_id": id, "index": index });
                    self.act_quiet("child.detail", fields);
                }
                _ => self.act_quiet("tool.detail", json!({ "index": index })),
            }
        }
    }

    /// The key that does this now, which the reader may have changed.
    fn key_of(&self, action: Action) -> Option<String> {
        self.keys.bound.iter().find(|b| b.action == action).and_then(|b| b.chords.first()).map(|c| c.to_string())
    }

    /// What there is to know, on one page: the keys worth knowing, and every command.
    fn help(&self) -> Opened {
        let (bold, text, gray) = (Style::new().fg(theme::bright()).add_modifier(Modifier::BOLD), Style::new().fg(theme::text()), Style::new().fg(theme::gray()));
        let keys = |rows: &[(Action, &str)]| rows.iter().filter_map(|&(a, what)| Some((self.key_of(a)?, what.to_string()))).collect::<Vec<_>>();
        let plain = |rows: &[(&str, &str)]| rows.iter().map(|&(k, what)| (k.to_string(), what.to_string())).collect::<Vec<_>>();
        let mut writing = plain(&[("@", "add a file or a folder"), ("$", "use a skill"), ("/", "run a command")]);
        writing.extend(keys(&[
            (Action::Newline, "start a new line"),
            (Action::Picture, "paste an image"),
            (Action::Up, "bring back an older message"),
            (Action::Undo, "undo a deletion"),
        ]));
        if cfg!(target_os = "macos") {
            writing.extend(plain(&[("right opt", "hold, talk, let go")]));
        }
        let chat = keys(&[
            (Action::Stop, "stop, or clear the message"),
            (Action::Quit, "clear the message, then quit"),
            (Action::Steps, "open or close every step"),
            (Action::Background, "move a command to the background"),
            (Action::Watch, "resize or hide the app it works in"),
            (Action::Workers, "see the subagents, or start one"),
            (Action::AskUp, "go to the message before"),
            (Action::PageUp, "scroll up"),
            (Action::Host, "switch to another computer"),
        ]);
        let mouse = plain(&[("click", "open a step, or change the model or effort"), ("drag", "select text to copy or reply to"), ("right edge", "jump to one of your messages")]);
        let commands: Vec<_> = menu::commands(&self.commands).iter().map(|c| (c.shown(), c.hint.split([':', ',']).next().unwrap_or("").to_string())).collect();

        type Rows = [(String, String)];
        let wide = |rows: &Rows| rows.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0) + 3;
        let row = |rows: &Rows, n: usize, wide: usize| match rows.get(n) {
            Some((k, what)) => vec![Span::styled(format!("{k:<wide$}"), text), Span::styled(what.clone(), gray)],
            None => Vec::new(),
        };
        let mut lines = Vec::new();
        let section = |lines: &mut Vec<Line<'static>>, title: &'static str, rows: &Rows| {
            lines.push(Line::styled(title, bold));
            lines.extend((0..rows.len()).map(|n| Line::from(row(rows, n, wide(rows)))));
            lines.push(Line::default());
        };
        // The two lists of keys side by side, where that fits.
        let half = 42;
        if self.panel_room() >= 2 * half {
            lines.push(Line::from(vec![Span::styled(format!("{:<half$}", "Writing"), bold), Span::styled("The chat", bold)]));
            for n in 0..writing.len().max(chat.len()) {
                let mut left = row(&writing, n, wide(&writing));
                let used: usize = left.iter().map(Span::width).sum();
                left.push(Span::raw(" ".repeat(half.saturating_sub(used))));
                left.extend(row(&chat, n, wide(&chat)));
                lines.push(Line::from(left));
            }
            lines.push(Line::default());
        } else {
            section(&mut lines, "Writing", &writing);
            section(&mut lines, "The chat", &chat);
        }
        section(&mut lines, "Mouse", &mouse);
        section(&mut lines, "Commands", &commands);
        lines.push(Line::styled(format!("Keys can be changed in {}", cuacode::state_root().join(keys::FILE).display()), gray));
        Opened { title: "Help".into(), lines, scroll: 0 }
    }

    // ---- updates

    fn ask_news(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let news = version::check();
            let offer = match &news {
                News::Behind(_) => update::offer(),
                News::Current => Err("you already have the newest version".into()),
                News::Unknown(why) => Err(why.clone()),
            };
            let _ = tx.send((news, offer));
        });
        self.news_rx = Some(rx);
    }

    /// Update now, or as soon as it is known whether there is anything to update to.
    fn ask_update(&mut self) {
        match self.update {
            Some(Step::Offered(_)) => self.start_update(),
            // Asked for again while it waits for the turn: not waiting is what is meant.
            Some(Step::Ready(_) | Step::Tried(_)) => self.go_on(),
            Some(Step::Building | Step::Installing | Step::Trying) => {}
            Some(Step::Failed) | None => {
                self.wanted = true;
                self.flash("Checking for an update");
                if self.news_rx.is_none() {
                    self.ask_news();
                }
            }
        }
    }

    /// Restart into the newest version there is here, once it is known to open this chat and
    /// nothing is running.
    fn ask_restart(&mut self) {
        match self.update {
            _ if cfg!(windows) => return self.say("Clovi cannot restart itself on Windows. Close it and start it again."),
            Some(Step::Ready(_) | Step::Tried(_)) => return self.go_on(),
            Some(Step::Building | Step::Installing | Step::Trying) => return,
            Some(Step::Offered(_) | Step::Failed) | None => {}
        }
        let (tx, rx) = mpsc::channel();
        let (running, home, kept) = (self.building.clone(), self.home.clone(), self.kept());
        // One on another machine is not here to be copied, so it is tried with a new chat.
        let session = if kept.host.is_empty() { kept.session } else { String::new() };
        std::thread::spawn(move || {
            let _ = tx.send(restart::newest(&session, home.as_deref(), &running));
        });
        self.tried_rx = Some(rx);
        self.before = self.update.replace(Step::Trying);
    }

    fn start_update(&mut self) {
        let (tx, rx) = mpsc::channel();
        let running = self.building.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::build(&running));
        });
        self.built_rx = Some(rx);
        self.update = Some(Step::Building);
    }

    /// Take in what has happened to an update since the last look. Whether to draw.
    fn updating(&mut self) -> bool {
        let mut drew = false;
        if let Some((news, offer)) = self.news_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.news, self.news_rx) = (Some(news), None);
            let wanted = std::mem::take(&mut self.wanted);
            match offer {
                Ok(to) => {
                    self.update = Some(Step::Offered(to));
                    if wanted {
                        self.start_update();
                    }
                }
                Err(why) if wanted => self.say(format!("Clovi could not be updated: {}.", why.trim_end_matches('.'))),
                Err(_) => {}
            }
            drew = true;
        }
        if let Some(built) = self.built_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.built_rx = None;
            self.jobs_asked = None;
            self.update = Some(built.map_or(Step::Failed, Step::Ready));
            drew = true;
        }
        if let Some(tried) = self.tried_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.tried_rx, self.jobs_asked) = (None, None);
            self.update = match tried {
                Ok(binary) => Some(Step::Tried(binary)),
                Err(why) => {
                    self.say(format!("Clovi did not restart: {}. This is still the version you had.", why.trim_end_matches('.')));
                    self.before.take()
                }
            };
            drew = true;
        }
        if matches!(self.update, Some(Step::Ready(_) | Step::Tried(_))) && self.at_rest() && self.jobs_asked.is_none_or(|at| at.elapsed() >= JOBS_EVERY) {
            self.jobs_asked = Some(Instant::now());
            // Closing the worker ends the commands it left running, so it is asked first. One
            // on another machine stays where it is.
            if self.sess.is_some() && self.host.is_none() {
                self.act("background.list", json!({}));
            } else {
                self.go_on();
            }
            drew = true;
        }
        drew
    }

    /// Whether restarting now would interrupt nobody.
    fn at_rest(&self) -> bool {
        let busy = self.host.is_none() && (self.main_running() || self.main_snap().compacting == "start" || self.kids.busy());
        !busy && !self.talking() && !self.notices.waiting() && self.main_state().0 != Group::Needs && self.main_log().waiting().is_empty() && self.since_key.elapsed() >= Duration::from_secs(1)
    }

    /// Put a version that is ready in place, and leave for it.
    fn go_on(&mut self) {
        let built = match self.update.take() {
            Some(Step::Ready(built)) => built,
            Some(Step::Tried(binary)) => {
                match self.kept().write() {
                    Ok(file) => {
                        (self.restart, self.into) = (Some(file), Some(binary));
                        self.quit = true;
                    }
                    Err(why) => self.say(format!("Clovi did not restart: {why}.")),
                }
                return;
            }
            other => {
                self.update = other;
                return;
            }
        };
        if built.needs {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(update::install(built));
            });
            self.built_rx = Some(rx);
            self.update = Some(Step::Installing);
            return;
        }
        // What is needed to come back is written first: nothing has moved if it cannot be.
        let file = self.kept().write();
        match file.and_then(|file| update::swap(&built).map(|()| file.clone()).inspect_err(|_| drop(std::fs::remove_file(&file)))) {
            Ok(file) => {
                self.restart = Some(file);
                self.quit = true;
            }
            Err(why) => {
                self.update = Some(Step::Failed);
                self.say(format!("The update could not be installed: {}.", why.trim_end_matches('.')));
            }
        }
    }

    pub fn kept(&self) -> Restore {
        // A chat nobody has written in is not on the disk to go back to.
        // One with only workers is.
        let empty = self.main_log().spans().is_empty() && self.kids.list.is_empty();
        let session = if empty { String::new() } else { self.main_snap().session_id.clone() };
        let (aside, draft, place) = match &self.parked {
            Some(room) => (&room.aside, &room.draft, room.place),
            None => (&self.aside, &self.draft, self.place),
        };
        Restore {
            session,
            draft: aside.clone().unwrap_or_else(|| draft.save()),
            place: if let Place::At(row, off) = place { Some((row, off)) } else { None },
            host: self.host.as_ref().map(|h| h.name.clone()).unwrap_or_default(),
            ..Restore::default()
        }
    }

    /// Open the page of `/context` or `/usage`, which the worker answers during a reply too.
    fn figures(&mut self, name: &str) {
        self.opened = Some(Opened { title: figures_title(name).into(), lines: vec![Line::styled("Looking...", Style::new().fg(theme::gray()))], scroll: 0 });
        (self.report, self.more) = (None, false);
        self.ask_figures();
    }

    /// Lay out the last answer, and the rest of it under that when it was asked for. Each has
    /// columns of its own, so nothing above moves when the rest comes.
    fn show_figures(&mut self) {
        let room = self.panel_room();
        let (Some(open), Some(report)) = (&mut self.opened, &self.report) else { return };
        open.lines = page(report, "page", room).unwrap_or_else(|| vec![Line::raw("The CuaCode on that computer is too old to show this. Update it there.")]);
        if let Some(rest) = page(report, "more", room).filter(|_| self.more) {
            open.lines.push(Line::default());
            open.lines.extend(rest);
        }
    }

    fn turn_figures(&mut self) {
        self.more = !self.more;
        self.show_figures();
    }

    /// What `d` does on the open page. None where there is nothing more to show, which is
    /// any other panel and a worker from before there was more.
    pub fn more_hint(&self) -> Option<&'static str> {
        self.figures_open()?;
        self.report.as_ref()?.get("more")?.as_array().filter(|rows| !rows.is_empty())?;
        Some(if self.more { "d for less" } else { "d for more" })
    }

    /// The page of figures that is open, by the name of its command.
    fn figures_open(&self) -> Option<&'static str> {
        let open = self.opened.as_ref()?;
        ["context", "usage"].into_iter().find(|name| figures_title(name) == open.title)
    }

    /// Ask for what it says now. Nothing is asked for a page that has been closed.
    fn ask_figures(&mut self) {
        self.fresh = Fresh::default();
        if let Some(name) = self.figures_open() {
            self.fresh.asked();
            self.act(&format!("{name}.report"), json!({}));
        }
    }

    fn doctor(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(update::doctor());
        });
        self.panel_rx = Some(rx);
        self.opened = Some(Opened { title: DOCTOR.into(), lines: vec![Line::styled("Looking...", Style::new().fg(theme::gray()))], scroll: 0 });
    }
}

fn figures_title(name: &str) -> &'static str {
    if name == "usage" { "Usage" } else { "Context" }
}

const DOCTOR: &str = "Doctor";

/// This build's number, as people are shown it.
pub fn number() -> String {
    format!("v{}", version::ID.split('.').next().unwrap_or(version::ID))
}

/// A shell command the way it would be typed, `$ npm test`, in place of the shared
/// panel's name for the call.
fn as_typed(ask: &mut Ask, data: &Value) {
    let args = data.get("args").cloned().unwrap_or(Value::Null);
    let Some(command) = args.get("command").and_then(Value::as_str).filter(|_| ask.name == "shell") else { return };
    let named = ask_body(&ask.name, &json!({ "args": args })).len();
    let mut lines = command_block(command);
    if let Some(mark) = lines.first_mut().and_then(|l| l.spans.first_mut()) {
        *mark = Span::styled("$ ", Style::new().fg(theme::gray()));
    }
    ask.body.splice(..named, lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_job_the_model_has_not_been_told_about_keeps_an_update_waiting() {
        assert!(jobs_busy(&json!({ "jobs": [{ "state": "done", "reported": false }] })));
        assert!(jobs_busy(&json!({ "jobs": [{ "state": "error", "reported": false }] })));
        assert!(jobs_busy(&json!({ "jobs": [{ "state": "running", "reported": false }] })));
        assert!(jobs_busy(&json!({ "jobs": [{ "state": "killing" }] })));
        assert!(!jobs_busy(&json!({ "jobs": [{ "state": "done", "reported": true }] })));
        assert!(!jobs_busy(&json!({ "jobs": [{ "state": "done" }] })), "no reported key means not busy");
        assert!(!jobs_busy(&json!({ "jobs": [] })));
        assert!(!jobs_busy(&json!({})));
    }
}
