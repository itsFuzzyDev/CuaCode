//! Everything the screen knows, and what a key, a click or the worker does to it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use cuacode::hosts::{self, Host};
use cuacode::session::{self, Session, Snapshot};
use cuacode::steps;
use cuacode::transcript::{How, Row, Transcript};
use cuacode::version::{self, News};
use cuacode::wire::Event;
use cuacode::{attach, wire};
use cuacode_term::ask::{ASK_AFTER, Ask, Press as Pressed, answered, needs_you};
use cuacode_term::call::{Opened, ask_body, call_detail, call_from_row, command_block};
use cuacode_term::input::{altgr, expand_tilde, shell_words};
use cuacode_term::launch::Start;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::{Value, json};

use crate::chat::{Chat, Press, last_words};
use crate::composer::{Chip, Draft, Fill, file_chip};
use crate::copy::{self, Select};
use crate::keys::{self, Action, Keymap};
use crate::menu::{self, Item, Kind, Menu, Recent};
use crate::pill::Pill;
use crate::theme;

/// How long the finished turn's figures stay in the pill before the chat has them.
const DONE_FOR: Duration = Duration::from_secs(3);
/// How long a word over the last row of the chat stays.
const FLASH_FOR: Duration = Duration::from_millis(1200);
/// How long the pointer rests on the rail before a preview, so that crossing it does not
/// flicker.
pub const REST: Duration = Duration::from_millis(80);
/// The live thought changes no faster than it can be read.
const THOUGHT_EVERY: Duration = Duration::from_millis(150);
/// One step of the spinner.
pub const SPIN_EVERY: Duration = Duration::from_millis(80);

/// Something on the screen a press does something to. Recorded where it is drawn, so
/// there is no second idea of the layout for a click to disagree with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Line(Press),
    Files,
    Model,
    Effort,
    Send,
    /// A mark of the rail, by its place in it.
    Rail(usize),
    Newest,
    /// One of the chats the empty screen offers.
    Resume(usize),
    Row(usize),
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

/// What the pill says once nothing is running.
pub struct After {
    pub pill: Pill,
    pub cost: Vec<String>,
    until: Option<Instant>,
}

pub struct App {
    pub sess: Option<Session>,
    /// What a replay said about itself, since it has no session to ask.
    pub still: Snapshot,
    pub log: Transcript,
    pub draft: Draft,
    pub chips: HashSet<String>,
    pub menu: Option<Menu>,
    /// The word whose list was closed by hand, which stays closed while it is that word.
    dismissed: Option<usize>,
    pub prompt: Option<Ask>,
    pub pending: Option<Ask>,
    since_key: Instant,
    /// Bytes for the terminal itself, written between two frames.
    pub mark: Vec<String>,
    pub opened: Option<Opened>,
    pub open: HashSet<usize>,
    pub all: bool,
    pub after: Option<After>,
    stopping: bool,
    pub retry: Option<String>,
    pub thought: String,
    thought_at: Instant,
    /// Commands typed while a turn ran. The worker reads no commands inside one.
    held: Vec<String>,

    pub place: Place,
    /// How much there was when the reader left the end, to know there is more now.
    pub seen: usize,
    pub hits: Vec<(Rect, Hit)>,
    pub hover: Option<Position>,
    pub rested: Instant,
    /// The rail mark pressed last and which of its messages that was.
    pub railed: Option<(usize, usize)>,
    pub flash: Option<(String, Instant)>,
    pressed: Option<Position>,
    pub select: Option<Select>,
    quit_asked: Option<Instant>,
    pub quit: bool,

    // The last frame, which is what a click and a scroll are about.
    pub chat: Chat,
    pub top: usize,
    pub area: Rect,
    pub draft_width: usize,

    commands: Value,
    skills: Option<Vec<Item>>,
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
    news_rx: Option<Receiver<News>>,
    typing: cuacode::console::Typing,
    #[cfg(target_os = "windows")]
    pub paste_burst: bool,
    pub born: Instant,
}

impl App {
    pub fn new(sess: Option<Session>) -> App {
        let now = Instant::now();
        App {
            sess,
            still: Snapshot::default(),
            log: Transcript::default(),
            draft: Draft::default(),
            chips: HashSet::new(),
            menu: None,
            dismissed: None,
            prompt: None,
            pending: None,
            since_key: now,
            mark: Vec::new(),
            opened: None,
            open: HashSet::new(),
            all: false,
            after: None,
            stopping: false,
            retry: None,
            thought: String::new(),
            thought_at: now,
            held: Vec::new(),
            place: Place::End,
            seen: 0,
            hits: Vec::new(),
            hover: None,
            rested: now,
            railed: None,
            flash: None,
            pressed: None,
            select: None,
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
        app.hosts = hosts::load(&root);
        app.home = home.map(Path::to_path_buf);
        app.opening = opening;
        app.recent = Recent::load(&root.join("clovi.json"));
        let (map, complaints) = keys::load(&root.join(keys::FILE));
        app.keys = map;
        complaints.into_iter().for_each(|c| app.say(c));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(version::check());
        });
        app.news_rx = Some(rx);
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
            still.context_used = p.context_used.unwrap_or(still.context_used);
            still.context_max = p.context_max.unwrap_or(still.context_max);
            app.log.apply(&ev);
        }
        app
    }

    pub fn snap(&self) -> &Snapshot {
        self.sess.as_ref().map_or(&self.still, |s| &s.snap)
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
        let mut drew = false;
        if let Some(news) = self.news_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.news = Some(news);
            self.news_rx = None;
            drew = true;
        }
        let events = self.sess.as_mut().map(Session::drain).unwrap_or_default();
        drew |= !events.is_empty();
        events.into_iter().for_each(|ev| self.feed(ev));

        let now = Instant::now();
        if self.after.as_ref().and_then(|a| a.until).is_some_and(|at| at <= now) {
            self.after = None;
            drew = true;
        }
        if self.flash.as_ref().is_some_and(|(_, at)| *at <= now) {
            self.flash = None;
            drew = true;
        }
        if self.prompt.is_none() && self.pending.is_some() && self.since_key.elapsed() >= ASK_AFTER {
            self.prompt = self.pending.take();
            drew = true;
        }
        self.think();
        drew
    }

    /// When something will happen on its own next, if nothing else does.
    pub fn due(&self) -> Option<Instant> {
        [
            self.after.as_ref().and_then(|a| a.until),
            self.flash.as_ref().map(|(_, at)| *at),
            self.pending.as_ref().map(|_| self.since_key + ASK_AFTER),
            self.hover.map(|_| self.rested + REST).filter(|at| *at > Instant::now()),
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
        if ev.env.kind == "permission" {
            // The worker is stopped until this is answered. The pill says so now, and the
            // panel waits for the hands to rest, so that an enter meant for the message
            // cannot allow a command.
            let mut ask = Ask::from_event(&ev);
            as_typed(&mut ask, &ev.env.data);
            self.pending = Some(ask);
            self.mark.push(needs_you().to_string());
            return;
        }
        if let Some((kind, items)) = menu::from_reply(&ev.env.kind, &ev.env.data) {
            self.listed(kind, items, &ev);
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
        // The worker saying which chat it holds now, which it does before replaying it.
        // The screen changes here and nowhere else, so a chat that would not open leaves
        // the one being looked at alone.
        if ev.env.kind == "status" && ev.state() == "session" {
            self.leave();
        }
        if let Some(sess) = &mut self.sess {
            sess.on_event(&ev);
        }
        // Not before `ready`: only then does the worker know which folder this is.
        if ev.state() == "ready" && let Some(text) = self.opening.take() {
            self.draft.set(&text);
            self.send();
        }
        if ev.state() == "retry" {
            let of = |key: &str| ev.env.data.get(key).and_then(Value::as_i64).unwrap_or(0);
            self.retry = Some(format!("Request failed, retry {} of {}", of("attempt"), of("of")));
        } else if ev.env.kind == "token" {
            self.retry = None;
        }
        let was = self.running();
        self.log.apply(&ev);
        match (was, self.running()) {
            (false, true) => self.after = None,
            (true, false) => self.ended(),
            _ => {}
        }
    }

    fn ended(&mut self) {
        self.stopping = false;
        self.retry = None;
        self.unask();
        let Some(span) = self.log.spans().last() else { return };
        let Some(end) = span.end else { return };
        self.after = match end.how {
            How::Done => {
                let tools = steps::turns_from(&self.log, span.from).first().map_or(0, |t| t.tools);
                let cost = steps::cost(end.secs, tools, end.tokens);
                let until = Some(Instant::now() + DONE_FOR);
                (!cost.is_empty()).then_some(After { pill: Pill::Done, cost, until })
            }
            How::Failed => {
                let said = self.log.rows.iter().rev().find_map(|r| if let Row::Error(e) = r { Some(e.as_str()) } else { None });
                let why = said.and_then(|e| e.lines().next()).unwrap_or("The turn failed").to_string();
                Some(After { pill: Pill::Failed(why), cost: Vec::new(), until: None })
            }
            _ => None,
        };
        if !self.held.is_empty() {
            let next = self.held.remove(0);
            self.send_text(&next);
        }
    }

    /// Take a question down without an answer: what asked it is gone.
    fn unask(&mut self) {
        if self.prompt.take().is_some() | self.pending.take().is_some() {
            self.mark.push(answered().to_string());
        }
    }

    /// Everything that was about the chat being left. The message stays.
    fn leave(&mut self) {
        self.unask();
        self.log = Transcript::default();
        self.chat = Chat::default();
        self.open.clear();
        self.chips.clear();
        self.menu = None;
        self.opened = None;
        self.after = None;
        self.stopping = false;
        self.retry = None;
        self.held.clear();
        self.place = Place::End;
        self.railed = None;
        self.select = None;
        self.files = None;
        if let Some(sess) = &mut self.sess {
            session::rehomed(&mut sess.snap);
        }
    }

    pub fn pill(&self) -> Option<Pill> {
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

    /// Whether anything moves by itself.
    pub fn moving(&self) -> bool {
        matches!(self.pill(), Some(Pill::Working | Pill::Stopping | Pill::Needs(_)))
    }

    /// A line in the chat from this screen rather than the worker.
    pub fn say(&mut self, note: impl Into<String>) {
        self.log.rows.push(Row::Notice { head: note.into(), hidden: 0 });
    }

    pub fn flash(&mut self, word: impl Into<String>) {
        self.flash = Some((word.into(), Instant::now() + FLASH_FOR));
    }

    fn act(&mut self, action: &str, fields: Value) {
        match self.sess.as_mut().map(|s| s.command(action, fields)) {
            Some(Err(e)) => self.say(e),
            None => self.say("There is no worker behind this screen."),
            Some(Ok(())) => {}
        }
    }

    // ---- sending

    fn send(&mut self) {
        if self.draft.is_empty() || self.draft.plain().is_some_and(|t| t.trim().is_empty()) {
            return;
        }
        // A command is only ever typed words, and only at the start.
        if let Some(text) = self.draft.plain() && let Some(rest) = text.trim().strip_prefix('/') {
            let (name, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let known = menu::commands(&self.commands).iter().any(|c| c.value == name || c.alias.eq_ignore_ascii_case(name));
            if known {
                self.draft.take();
                self.menu = None;
                self.command(name, arg.trim());
                return;
            }
        }
        if self.sess.is_none() {
            self.say("There is no worker behind this screen.");
            return;
        }
        let sent = self.draft.take();
        self.menu = None;
        self.after = None;
        self.chips.extend(sent.chips);
        self.log.say(&sent.text, sent.images.iter().map(|i| i.name.clone()).collect());
        self.place = Place::End;
        let Some(sess) = &mut self.sess else { return };
        if let Err(e) = sess.chat(&sent.text, &sent.images) {
            self.draft.take_back();
            self.say(e);
            return;
        }
        let id = sess.last_chat.clone();
        self.log.sent_as(&id);
    }

    /// A command's own line, sent as if it had been typed, leaving the message alone.
    fn send_text(&mut self, text: &str) {
        self.after = None;
        self.place = Place::End;
        self.log.say(text, Vec::new());
        if let Some(Err(e)) = self.sess.as_mut().map(|s| s.chat(text, &[])) {
            self.say(e);
        }
    }

    fn command(&mut self, name: &str, arg: &str) {
        match (name, arg) {
            ("config", _) => self.pick(Kind::Config),
            ("resume", _) => self.pick(Kind::Sessions),
            ("help", _) => self.opened = Some(self.help()),
            ("quit", _) => self.quit = true,
            ("new", _) => {
                if self.idle() {
                    self.act("session.new", json!({}));
                }
            }
            ("permissions", "ask" | "auto" | "bypass" | "off") => self.act("permission.mode", json!({ "mode": arg })),
            ("permissions", _) => self.pick(Kind::Permissions),
            ("provider", "") => self.pick(Kind::Providers),
            ("model", "") => self.pick(Kind::Models),
            ("effort", "") => self.pick(Kind::Efforts),
            ("cwd", "") => self.pick(Kind::Dirs),
            _ => {
                let line = format!("/{name} {arg}").trim().to_string();
                if self.sess.is_none() {
                    self.say("There is no worker behind this screen.");
                } else if self.running() {
                    // The model would be handed it as words.
                    self.say(format!("{line} runs when this turn ends"));
                    self.held.push(line);
                } else {
                    self.send_text(&line);
                }
            }
        }
    }

    /// Whether the chat can be left. Says why not.
    fn idle(&mut self) -> bool {
        if self.running() {
            self.flash("Still running, esc stops it");
        }
        !self.running()
    }

    // ---- menus

    fn pick(&mut self, kind: Kind) {
        let mut menu = Menu::new(kind, None);
        let snap = self.snap();
        let here = match kind {
            Kind::Config => Some(menu::config(snap, &self.folder())),
            Kind::Permissions => Some(menu::permissions(&snap.mode)),
            Kind::Efforts => Some(menu::efforts(&menu::choices(&self.commands, "effort"), &snap.effort)),
            Kind::Hosts => Some(menu::hosts(&self.hosts, self.host.as_ref().map(|h| h.name.as_str()))),
            _ => None,
        };
        if let Some(items) = here {
            menu.fill(items, &self.recent);
        }
        self.menu = Some(menu);
        self.ask_rows();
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
            Kind::Models => ("model.list", json!({})),
            Kind::Sessions => ("session.list", json!({})),
            Kind::Efforts | Kind::Permissions | Kind::Hosts | Kind::Config => return,
        };
        self.act(action, fields);
    }

    fn listed(&mut self, kind: Kind, items: Vec<Item>, ev: &Event) {
        let data = &ev.env.data;
        match kind {
            Kind::Commands => self.commands = data.clone(),
            Kind::Skills => self.skills = Some(items.clone()),
            Kind::Files => self.files = Some(items.clone()),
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
        if let Some(menu) = self.menu.as_mut().filter(|m| m.kind == kind) {
            let said = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            menu.provider = said("provider");
            menu.error = said("error");
            menu.fill(items, &self.recent);
        }
    }

    /// Open, filter or close the list for the word being typed.
    fn follow_word(&mut self) {
        let (from, word) = self.draft.word();
        let mut chars = word.chars();
        let kind = chars.next().and_then(Kind::of);
        let typed = chars.as_str();
        // A path and an amount of money are words, not lists.
        let kind = kind.filter(|kind| match kind {
            Kind::Commands => from == 0 && !typed.contains('/'),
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

    /// Take the row the list is on. `run` is enter, and without it a command is only
    /// written out, ready for what follows it.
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
        if kind == Kind::Dirs && value.ends_with('/') {
            if let Some(menu) = &mut self.menu {
                menu.filter(&value, &self.recent);
            }
            self.ask_rows();
            return;
        }
        self.recent.used(kind, &value);
        self.menu = None;
        let from = anchor.unwrap_or(0);
        match kind {
            // Only when it is all there is: with a message under it, enter would take a
            // whole message for a command.
            Kind::Commands if run && self.draft.word().1.chars().count() == self.draft.units().len() => {
                self.draft.set("");
                self.command(&value, "");
            }
            Kind::Commands => self.draft.finish_word(from, Fill::Text(format!("/{value} "))),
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
            Kind::Providers => self.act("provider.use", json!({ "name": value })),
            Kind::Models => self.act("provider.set", json!({ "name": provider, "model": value })),
            Kind::Efforts => self.act("session.effort", json!({ "effort": value })),
            Kind::Permissions => self.act("permission.mode", json!({ "mode": value })),
            Kind::Config => self.command(&value, ""),
            Kind::Sessions => {
                if value != self.snap().session_id && self.idle() {
                    self.act("session.load", json!({ "id": value }));
                }
            }
            Kind::Hosts => self.move_to(&value),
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
                *self = next;
            }
            Err(e) => self.say(format!("Could not start a worker there: {e}")),
        }
    }

    /// Stop looking at another machine. Its worker is no child of this screen, so what it
    /// is doing goes on.
    fn detach(&mut self) {
        let Some(host) = self.host.take() else {
            self.flash("Nothing to detach: this chat runs on this computer");
            return;
        };
        self.leave();
        self.sess = None;
        self.say(format!("Detached. {} carries on, ctrl+g to come back.", host.name));
    }

    // ---- files and pictures

    pub fn paste(&mut self, text: &str) {
        self.since_key = Instant::now();
        if let Some(menu) = self.menu.as_mut().filter(|m| m.anchor.is_none()) {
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
                    self.say(format!("{name} is on this computer, not on {}", host.name));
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
        let gr = altgr(k);
        let action = if gr { None } else { self.keys.action(k.code, k.modifiers) };
        if action == Some(Action::Quit) {
            return self.leave_or_clear();
        }
        self.quit_asked = None;
        if let Some(ask) = &mut self.prompt {
            if let Pressed::Answer(body) = ask.key(k) {
                self.answer(body);
            }
            return;
        }
        if self.opened.is_some() {
            return self.panel_key(k);
        }
        if self.menu.is_some() && self.menu_key(k) {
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
        if let Some(Err(e)) = self.sess.as_mut().map(|s| s.reply(&ask.id, "permission", body)) {
            self.say(e);
        }
        // The question goes with its panel, so what was said is written down. A command
        // that was allowed has a line of its own coming.
        if ask.is_question() {
            self.say(format!("{} {}", ask.question, ask.answer()).trim());
        }
        self.mark.push(answered().to_string());
    }

    fn panel_key(&mut self, k: KeyEvent) {
        let page = self.area.height.saturating_sub(4).max(1);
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
        match k.code {
            KeyCode::Esc => {
                self.dismissed = menu.anchor;
                self.menu = None;
            }
            KeyCode::Up if plain => menu.step(-1),
            KeyCode::Down if plain => menu.step(1),
            KeyCode::Enter if plain => self.choose(true),
            KeyCode::Tab => self.choose(false),
            _ if menu.anchor.is_some() => return false,
            KeyCode::Backspace => {
                let mut typed = menu.typed.clone();
                typed.pop();
                // A folder is left whole, the way it was entered.
                if menu.kind == Kind::Dirs && menu.typed.ends_with('/') {
                    typed.truncate(typed.rfind('/').map_or(0, |at| at + 1));
                }
                menu.filter(&typed, &self.recent);
                self.ask_rows();
            }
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
        if sure || self.host.is_some() || !self.running() {
            self.quit = true;
        } else {
            self.quit_asked = Some(Instant::now());
            self.flash("Still running, ctrl+c again to quit");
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
            }
            Action::Background => {
                if let Some(Err(e)) = self.sess.as_mut().map(Session::background) {
                    self.say(e);
                }
            }
            Action::Host => self.pick(Kind::Hosts),
            Action::Detach => self.detach(),
            Action::Quit => self.leave_or_clear(),
            Action::AskUp => self.ask_step(-1),
            Action::AskDown => self.ask_step(1),
            Action::PageUp => self.scroll(-page),
            Action::PageDown => self.scroll(page),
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
            Action::End if draft.is_empty() => self.place = Place::End,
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
            self.place = Place::End;
            return;
        }
        if self.place == Place::End {
            self.seen = self.log.rows.len();
        }
        let row = self.chat.lines[line].row;
        let first = self.chat.lines.iter().position(|l| l.row == row).unwrap_or(line);
        self.place = Place::At(row, line - first);
    }

    /// The line at the top of the view, in the chat as it is laid out now.
    pub fn find(&self) -> usize {
        let Place::At(row, off) = self.place else { return self.bottom() };
        let at = |test: &dyn Fn(usize) -> bool| self.chat.lines.iter().position(|l| test(l.row));
        let first = at(&|r| r == row).or_else(|| at(&|r| r >= row)).unwrap_or(0);
        let rows = self.chat.lines[first..].iter().take_while(|l| l.row == row).count();
        (first + off.min(rows.saturating_sub(1))).min(self.bottom())
    }

    /// Jump to one of the messages you sent.
    pub fn go_ask(&mut self, n: usize) {
        if let Some(&(_, line)) = self.chat.asks.get(n) {
            self.go(line);
        }
    }

    fn ask_step(&mut self, by: isize) {
        let starts = self.chat.asks.iter().map(|&(_, line)| line);
        let to = if by < 0 { starts.rev().find(|&l| l < self.top) } else { starts.clone().find(|&l| l > self.top) };
        match to {
            Some(line) => self.go(line),
            None if by > 0 => self.place = Place::End,
            None => {}
        }
    }

    // ---- the mouse

    fn hit(&self, at: Position) -> Option<Hit> {
        // The last one drawn is the one on top.
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, hit)| hit)
    }

    /// The rail mark the pointer has rested on.
    pub fn railing(&self) -> Option<usize> {
        match self.hover.and_then(|at| self.hit(at)) {
            Some(Hit::Rail(n)) if self.select.is_none() => Some(n),
            _ => None,
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        let before = self.railing();
        self.hover = Some(at);
        if self.railing() != before {
            self.rested = Instant::now();
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.wheel(-3, at),
            MouseEventKind::ScrollDown => self.wheel(3, at),
            MouseEventKind::Down(MouseButton::Left) => {
                self.since_key = Instant::now();
                self.pressed = Some(at);
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag(at),
            MouseEventKind::Up(MouseButton::Left) => {
                let pressed = self.pressed.take();
                if let Some(select) = self.select.take() {
                    let text = select.text(&self.chat.lines);
                    if !text.is_empty() {
                        self.mark.extend(copy::copy(&text));
                        self.flash("Copied");
                    }
                } else if pressed == Some(at) && let Some(hit) = self.hit(at) {
                    self.click(hit, at);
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
        } else if matches!(self.hit(at), Some(Hit::Row(_))) {
            self.menu.iter_mut().for_each(|m| m.step(by.signum().into()));
        } else {
            self.scroll(by.into());
        }
    }

    /// Text being selected. The chat stays as it was drawn until the button comes up, so
    /// what is under the pointer does not move out from under it.
    fn drag(&mut self, at: Position) {
        let Some(from) = self.pressed else { return };
        if self.opened.is_some() || !self.area.contains(from) || (self.select.is_none() && from == at) {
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

    fn click(&mut self, hit: Hit, at: Position) {
        match hit {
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
            Hit::Send if self.draft.is_empty() && self.running() => self.stop(),
            Hit::Send => self.send(),
            Hit::Rail(n) => {
                let marks = crate::rail::marks(self.chat.asks.len(), self.area.height as usize);
                let Some(&(from, until)) = marks.get(n) else { return };
                // Again on the same mark is the next of the messages that share it.
                let ask = match self.railed {
                    Some((mark, ask)) if mark == n && ask + 1 < until => ask + 1,
                    _ => from,
                };
                self.railed = Some((n, ask));
                self.go_ask(ask);
            }
            Hit::Newest => self.place = Place::End,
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
        if let Some(index) = *index && self.sess.is_some() {
            self.act("tool.detail", json!({ "index": index }));
        }
    }

    fn help(&self) -> Opened {
        let rows = self.keys.rows();
        let wide = rows.iter().map(|r| r.key.chars().count()).max().unwrap_or(0) + 3;
        let (bright, gray) = (Style::new().fg(theme::text()), Style::new().fg(theme::gray()));
        let mut lines = Vec::new();
        let mut group = "";
        for row in &rows {
            if row.group != group {
                if !group.is_empty() {
                    lines.push(Line::default());
                }
                group = row.group;
                lines.push(Line::styled(group, gray));
            }
            let also = if row.also.is_empty() { String::new() } else { format!("  (also {})", row.also) };
            lines.push(Line::from(vec![
                Span::styled(format!("  {:<wide$}", row.key), bright),
                Span::styled(row.what, bright),
                Span::styled(also, gray),
            ]));
        }
        lines.push(Line::default());
        lines.push(Line::styled(format!("Change them in {}", cuacode::state_root().join(keys::FILE).display()), gray));
        Opened { title: "Keys".into(), lines, scroll: 0 }
    }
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
