//! The lists: `/` commands, `$` skills, `@` files, and the pickers a command opens.
//!
//! A list a trigger opened has no filter of its own. It reads the word at the caret, so
//! what is typed and what is listed cannot disagree. A picker has no word on the line and
//! keeps what was typed at it itself.

use std::path::{Path, PathBuf};

use cuacode::hosts::Host;
use cuacode::models::{Can, Model, Models, readable};
use cuacode::session::Snapshot;
use cuacode::setting::{ALONE, Setting, mode_name};
use cuacode::steps;
use serde_json::{Value, json};

use crate::notify;
use crate::voice;
use crate::watch::Size;
use crate::when::{self, Style};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Commands,
    /// What can follow `/goal`.
    Goal,
    Skills,
    Files,
    Dirs,
    Providers,
    Models,
    Efforts,
    Sessions,
    Permissions,
    Hosts,
    Config,
    /// Who answers, how hard it thinks and what it may do.
    Setup,
    /// Which model does each side job.
    Helpers,
    /// When a chat is compacted by itself, and how much of it stays.
    Compaction,
    /// A size for one of those, from the list or typed.
    Size,
    /// Using apps: which ones, how the agent looks there, and how it is watched.
    Computer,
    /// The agents a chat starts: how readily, and how many.
    Agents,
    /// What they may do without asking.
    Trust,
    /// One of the models listed for subagents: which it is, how hard it thinks and what it is for.
    Listed,
    /// How hard that one thinks.
    Level,
    /// What that one is for. What is typed goes in a box in the list, and does not search it.
    Work,
    /// Talking to the chat.
    Voice,
    /// The apps it can use for longer than one chat, and the ones it never can.
    Apps,
    /// The apps on this Mac, to allow one of them for good.
    Allow,
    /// The same, to block one.
    Block,
    /// How long old chats stay whole.
    Retention,
    /// Whether the person is sure, before a choice there that deletes more.
    Sure,
    /// How the time and the date are written.
    Clock,
    /// When there is a notification, and what is in it.
    Notify,
}

impl Kind {
    pub fn of(trigger: char) -> Option<Kind> {
        match trigger {
            '/' => Some(Kind::Commands),
            '$' => Some(Kind::Skills),
            '@' => Some(Kind::Files),
            _ => None,
        }
    }

    /// What a picker is for, at the top of it.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Commands | Kind::Goal | Kind::Skills | Kind::Files => "",
            Kind::Dirs => "Choose a folder",
            Kind::Providers => "Choose a provider",
            Kind::Models => "Choose a model",
            Kind::Efforts => "Choose an effort",
            Kind::Sessions => "Resume a chat",
            Kind::Permissions => "Permissions",
            Kind::Hosts => "Choose a computer",
            Kind::Config => "Settings",
            Kind::Setup => "Model & permissions",
            Kind::Helpers => "Helper models",
            Kind::Compaction => "Compaction",
            Kind::Size => "Choose a size",
            Kind::Computer => "Computer use",
            Kind::Agents => "Subagents",
            Kind::Trust => "Permissions for subagents",
            Kind::Listed => "Model for subagents",
            Kind::Level => "Choose an effort",
            Kind::Work => "What is it for?",
            Kind::Voice => "Dictation",
            Kind::Apps => "Apps it can use",
            Kind::Allow => "Choose an app to allow",
            Kind::Block => "Choose an app to block",
            Kind::Retention => "Old chats",
            Kind::Sure => "Delete the work in old chats for good?",
            Kind::Clock => "Date & time",
            Kind::Notify => "Notifications",
        }
    }

    /// What stands before that.
    pub fn icon(self) -> Option<&'static str> {
        match self {
            Kind::Computer => Some("pointer"),
            Kind::Agents => Some("agents"),
            _ => None,
        }
    }

    /// The setting its rows are values of.
    pub fn setting(self) -> Option<Setting> {
        match self {
            Kind::Providers => Some(Setting::Provider),
            Kind::Models => Some(Setting::Model),
            Kind::Efforts => Some(Setting::Effort),
            Kind::Permissions => Some(Setting::Permissions),
            _ => None,
        }
    }

    /// Where choices are remembered, for the lists whose order means nothing. A list of
    /// chats is newest first already, and settings stay where they were.
    fn remembered(self) -> Option<&'static str> {
        match self {
            Kind::Commands => Some("commands"),
            Kind::Skills => Some("skills"),
            Kind::Files => Some("files"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Item {
    pub label: String,
    /// The other name it answers to.
    pub alias: String,
    /// What else it is found by, for a row that leads to several things.
    also: &'static str,
    pub hint: String,
    /// What it does, after the hint, for a row whose name and value do not say it.
    pub note: &'static str,
    /// What choosing it means, to whatever opened the list.
    pub value: String,
    /// The setting in use.
    pub now: bool,
    /// A model that takes no pictures.
    blind: bool,
    /// What a model can do. The first is none for a row that is no model, and the second for
    /// one nobody has described.
    pub can: Option<Option<Vec<Can>>>,
    /// The heading it goes under.
    group: &'static str,
    /// Something to know under the list, in gray and in no column.
    pub small: bool,
}

/// One row of a list as it is drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slot {
    Row(usize),
    Head(&'static str),
    Gap,
}

impl Item {
    pub fn new(label: impl Into<String>, hint: impl Into<String>, value: impl Into<String>) -> Item {
        Item { label: label.into(), hint: hint.into(), value: value.into(), ..Item::default() }
    }

    /// Whether it is an app that is never used.
    pub fn blocked(&self) -> bool {
        self.group == BLOCKED && self.value != BLOCK
    }

    fn current(mut self, now: bool) -> Item {
        self.now = now;
        self
    }

    /// The name as it is drawn: `/compact (compress)`.
    pub fn shown(&self) -> String {
        if self.alias.is_empty() { self.label.clone() } else { format!("{} ({})", self.label, self.alias) }
    }
}

pub struct Menu {
    pub kind: Kind,
    /// Where the word it reads starts on the line. `None` is a picker.
    pub anchor: Option<usize>,
    pub typed: String,
    pub items: Vec<Item>,
    /// The rows that match, best first, with the characters of each that did.
    pub shown: Vec<(usize, Vec<usize>)>,
    pub at: usize,
    /// The first of its slots that is drawn.
    pub top: usize,
    /// How many rows there was room for, the last time it was drawn.
    pub rows: usize,
    /// Whether its rows have arrived, so that an empty list is not called no matches
    /// before anyone has answered.
    pub ready: bool,
    pub error: String,
    /// What a list of models is made from, and the effort chosen with one.
    pub models: Models,
    /// Whether that effort is on the screen, and so whether the arrows change it.
    pub tuned: bool,
    /// The provider a list of models belongs to.
    pub provider: String,
    /// The side job a provider or a model is being chosen for, and none for the chat's own.
    pub role: Option<&'static Role>,
    /// The part of compaction a size is being chosen for.
    pub part: Option<&'static Part>,
    /// The line of the models for subagents it is about. A new one comes after the last.
    pub line: Option<usize>,
    /// How many of its rows it was given. The ones after them are made of what is typed.
    given: usize,
    /// The folder a list of folders was asked for.
    pub asked: Option<String>,
    /// Whether the effort picker was drawn as the dial the last time it was on screen.
    pub dial: bool,
}

/// The most rows a list shows at once.
pub const ROWS: usize = 8;

impl Menu {
    pub fn new(kind: Kind, anchor: Option<usize>) -> Menu {
        Menu {
            kind,
            anchor,
            typed: String::new(),
            items: Vec::new(),
            shown: Vec::new(),
            at: 0,
            top: 0,
            rows: ROWS,
            ready: false,
            error: String::new(),
            models: Models::default(),
            tuned: false,
            provider: String::new(),
            role: None,
            part: None,
            line: None,
            given: 0,
            asked: None,
            dial: false,
        }
    }

    pub fn fill(&mut self, items: Vec<Item>, recent: &Recent) {
        self.given = items.len();
        self.items = items;
        self.ready = true;
        self.sort(recent);
        // A picker opens on what is in use.
        if self.anchor.is_none() && self.typed.is_empty() {
            self.at = self.shown.iter().position(|&(i, _)| self.items[i].now).unwrap_or(0);
            self.keep_in_view();
        }
    }

    pub fn filter(&mut self, typed: &str, recent: &Recent) {
        if self.typed != typed {
            self.typed = typed.to_string();
            self.at = 0;
            self.top = 0;
            if let Some(part) = self.part {
                self.items.truncate(self.given);
                let new: Vec<_> = part.sizes(typed).into_iter().filter(|size| self.items.iter().all(|i| i.value != *size)).collect();
                self.items.extend(new.into_iter().map(|size| Item::new(part.name(&size), "", size)));
            }
            if self.kind == Kind::Work {
                self.items = works(typed);
            }
            self.sort(recent);
            if self.kind == Kind::Work {
                self.select(BOX);
            }
        }
    }

    /// What it is choosing, at the top of it.
    pub fn title(&self) -> &'static str {
        self.role.map(|role| role.label).or(self.part.map(|part| part.label)).unwrap_or(self.kind.title())
    }

    /// What is matched against: a path being walked has only its last part to match.
    fn needle(&self) -> &str {
        match self.kind {
            Kind::Dirs => self.typed.rsplit('/').next().unwrap_or(""),
            Kind::Work => "",
            _ => &self.typed,
        }
    }

    /// The folder being walked, for a list of folders.
    pub fn walked(&self) -> String {
        self.typed.rfind('/').map(|at| self.typed[..=at].to_string()).unwrap_or_default()
    }

    fn sort(&mut self, recent: &Recent) {
        let needle = self.needle().to_lowercase();
        let used = |item: &Item| recent.place(self.kind, &item.value);
        let mut found: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| found_by(self.kind, item, &needle).map(|(tier, cost, marks)| ((tier, cost, used(item), i), marks)))
            .collect();
        found.sort_by_key(|(key, _)| *key);
        self.shown = found.into_iter().map(|((.., i), marks)| (i, marks)).collect();
        self.at = self.at.min(self.shown.len().saturating_sub(1));
        self.keep_in_view();
    }

    pub fn step(&mut self, by: isize) {
        if !self.shown.is_empty() {
            self.at = (self.at as isize + by).rem_euclid(self.shown.len() as isize) as usize;
            self.keep_in_view();
        }
    }

    /// Move by `by` rows and stop at either end rather than wrapping.
    pub fn move_by(&mut self, by: isize) {
        if !self.shown.is_empty() {
            self.at = (self.at as isize + by).clamp(0, self.shown.len() as isize - 1) as usize;
            self.keep_in_view();
        }
    }

    /// Move to the first row whose name starts with this letter, whatever its case.
    pub fn jump(&mut self, letter: char) {
        let found = (0..self.shown.len()).find(|&n| {
            self.item(n).and_then(|i| i.label.chars().next()).is_some_and(|first| first.eq_ignore_ascii_case(&letter))
        });
        if let Some(at) = found {
            self.at = at;
            self.keep_in_view();
        }
    }

    /// Put the same list in again with what it says now, leaving the reader on the row they
    /// are on, wherever that is now. Where it is gone they are on the one that took its place.
    pub fn renew(&mut self, items: Vec<Item>, recent: &Recent) {
        let (at, top) = (self.at, self.top);
        let on = self.chosen().map(|item| item.value.clone());
        self.fill(items, recent);
        (self.at, self.top) = (at.min(self.shown.len().saturating_sub(1)), top);
        self.keep_in_view();
        on.into_iter().for_each(|value| self.select(&value));
    }

    /// Say how many rows there is room for, which a small window makes fewer.
    pub fn fit(&mut self, rows: usize) {
        self.rows = rows.max(1);
        self.keep_in_view();
    }

    /// How many rows there are before anything is typed.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The rows with their headings, which go once something is typed: then the best match
    /// is first, whatever its group.
    pub fn slots(&self) -> Vec<Slot> {
        let mut out = Vec::with_capacity(self.shown.len());
        let mut last = "";
        for n in 0..self.shown.len() {
            let group = self.item(n).filter(|_| self.needle().is_empty()).map_or("", |i| i.group);
            if group != last {
                out.extend((!out.is_empty()).then_some(Slot::Gap));
                out.extend((!group.is_empty()).then_some(Slot::Head(group)));
                last = group;
            }
            out.push(Slot::Row(n));
        }
        out
    }

    fn keep_in_view(&mut self) {
        let slots = self.slots();
        let at = slots.iter().position(|s| *s == Slot::Row(self.at)).unwrap_or(0);
        let least = (at + 1).saturating_sub(self.rows);
        // The first of a group comes with its heading.
        let most = if at > 0 && matches!(slots[at - 1], Slot::Head(_)) { at - 1 } else { at };
        self.top = self.top.clamp(least, most.max(least));
        // No empty rows under the end of a list that would fill them.
        self.top = self.top.min(slots.len().saturating_sub(self.rows));
    }

    /// Move to the row that means this.
    pub fn select(&mut self, value: &str) {
        if let Some(at) = (0..self.shown.len()).find(|&n| self.item(n).is_some_and(|i| i.value == value)) {
            self.at = at;
            self.keep_in_view();
        }
    }

    pub fn item(&self, shown: usize) -> Option<&Item> {
        self.shown.get(shown).map(|&(i, _)| &self.items[i])
    }

    pub fn chosen(&self) -> Option<&Item> {
        self.item(self.at)
    }

    /// Whether choosing this row sets something, for this chat or for all of them. A
    /// provider for a side job only leads on to its models.
    pub fn sets(&self) -> bool {
        let leads_on = self.role.is_some() && self.kind == Kind::Providers && self.chosen().is_some_and(|i| !i.value.is_empty());
        self.kind.setting().is_some() && !leads_on && self.line.is_none()
    }
}

/// The same as `rank`, but a model is found by its name as it is read and by its id.
fn found_by(kind: Kind, item: &Item, needle: &str) -> Option<(u8, usize, Vec<usize>)> {
    if kind != Kind::Models {
        return rank(item, needle);
    }
    let by_id = || rank(&Item::new(&item.value, "", ""), needle).map(|(tier, cost, _)| (tier, cost, Vec::new()));
    rank(item, &readable(needle)).or_else(by_id)
}

/// How well a row matches: its tier, how scattered the match is, and which characters of
/// the name as drawn were matched. Lower is better, and `None` is not at all.
fn rank(item: &Item, needle: &str) -> Option<(u8, usize, Vec<usize>)> {
    if needle.is_empty() {
        return Some((0, 0, Vec::new()));
    }
    let typed: Vec<char> = needle.chars().collect();
    let label: Vec<char> = item.label.to_lowercase().chars().collect();
    // A path starts where its file name does, as well as where it starts, and a command
    // after its slash.
    let name = label.iter().rposition(|&c| c == '/').filter(|&at| at + 1 < label.len()).map_or(0, |at| at + 1);
    for from in [0, name] {
        if label[from..].starts_with(&typed) {
            // The whole name typed comes before a longer one that starts the same.
            let rest = label.len() - from - typed.len();
            return Some((0, usize::from(rest > 0), (from..from + typed.len()).collect()));
        }
    }
    let alias: Vec<char> = item.alias.to_lowercase().chars().collect();
    if alias.starts_with(&typed) {
        let from = label.len() + 2;
        return Some((1, 0, (from..from + typed.len()).collect()));
    }
    if item.also.split(' ').any(|word| word.starts_with(needle)) {
        return Some((1, 1, Vec::new()));
    }
    // The best place to start from, rather than the first: `ew` in `new/view` is the end
    // of either, and only one of them is a run.
    let (cost, marks) = (0..label.len())
        .filter(|&at| label[at] == typed[0])
        .filter_map(|at| scattered(&label, &typed, at))
        .min_by_key(|(cost, _)| *cost)?;
    Some((2, cost, marks))
}

/// Match the letters in order from `from`, and say how far apart they landed. A letter
/// after the last one is free, one that starts a word is cheap, any other costs.
fn scattered(label: &[char], typed: &[char], from: usize) -> Option<(usize, Vec<usize>)> {
    let starts = |at: usize| at == 0 || !label[at - 1].is_alphanumeric();
    let mut cost = if starts(from) { 0 } else { 2 };
    let mut marks = vec![from];
    for c in &typed[1..] {
        let last = marks[marks.len() - 1];
        let next = (last + 1..label.len()).filter(|&at| label[at] == *c);
        let step = |at: usize| if at == last + 1 { 0 } else if starts(at) { 1 } else { 3 };
        // The nearest of the cheapest.
        let at = next.min_by_key(|&at| (step(at), at))?;
        cost += step(at);
        marks.push(at);
    }
    Some((cost, marks))
}

/// What was chosen lately, how times are written, whether voice is on and when there is a
/// notification, kept in `~/.cuacode/clovi.json` between runs.
pub struct Recent {
    path: Option<PathBuf>,
    lists: serde_json::Map<String, Value>,
    /// One of `when::HOURS` and one of `when::DATES`, or empty.
    hours: String,
    date: String,
    pub voice: bool,
    /// How talking works.
    pub dictation: voice::Settings,
    pub notify: notify::Settings,
    /// Whether letting go of a selection copies it.
    pub copy: bool,
    /// How large the window it works in is shown, until the key for it is pressed.
    pub preview: Size,
    /// Where the goal is, across and down, in thousandths of the room for it.
    pub goal: (u16, u16),
}

impl Default for Recent {
    fn default() -> Recent {
        Recent { path: None, lists: Default::default(), hours: String::new(), date: String::new(), voice: false, dictation: Default::default(), notify: Default::default(), copy: true, preview: Size::default(), goal: GOAL_AT }
    }
}

const REMEMBERED: usize = 50;
/// Where the goal starts: at the right end of the empty row under the name, where it covers nothing.
const GOAL_AT: (u16, u16) = (1000, 0);

impl Recent {
    /// A file that is missing or unreadable is only a list with no order yet.
    pub fn load(path: &Path) -> Recent {
        let file = Value::Object(Recent::read(path));
        let lists = file.get("recent").and_then(Value::as_object).cloned().unwrap_or_default();
        let (hours, date) = (text(&file, "time").to_string(), text(&file, "date").to_string());
        let voice = file["voice"].as_bool().unwrap_or(false);
        Recent { path: Some(path.to_path_buf()), lists, hours, date, voice, dictation: voice::Settings::read(&file), notify: notify::Settings::read(&file), copy: file[COPY].as_bool().unwrap_or(true), preview: Size::of(text(&file, PREVIEW)), goal: serde_json::from_value(file["goal_at"].clone()).unwrap_or(GOAL_AT) }
    }

    fn read(path: &Path) -> serde_json::Map<String, Value> {
        let file = std::fs::read_to_string(path).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        file.and_then(|v| v.as_object().cloned()).unwrap_or_default()
    }

    /// Put one thing in the file and leave the rest, which another window may have written.
    fn save(&self, key: &str, value: Value) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let mut file = Recent::read(path);
        file.insert(key.to_string(), value);
        std::fs::write(path, Value::Object(file).to_string())
    }

    pub fn style(&self) -> Style {
        Style::of(&self.hours, &self.date, when::system())
    }

    /// Write times this way from now on, or dates: `time 24h`, as `ways` has it.
    pub fn write_as(&mut self, way: &str) -> std::io::Result<()> {
        let (key, name) = way.split_once(' ').unwrap_or((way, ""));
        let slot = if key == "time" { &mut self.hours } else { &mut self.date };
        *slot = name.to_string();
        self.save(key, json!(name))
    }

    /// Turn one of the settings about notifications on to its next choice.
    pub fn tell(&mut self, key: &str) -> std::io::Result<()> {
        let kept = self.notify.step(key);
        self.save(key, kept)
    }

    /// Have voice on from now on, or off.
    pub fn talk(&mut self, on: bool) -> std::io::Result<()> {
        self.voice = on;
        self.save("voice", json!(on))
    }

    /// Turn one of the settings about talking on to its next choice.
    pub fn dictate(&mut self, key: &str, mics: &[voice::Mic]) -> std::io::Result<()> {
        let kept = self.dictation.step(key, mics);
        self.save(key, kept)
    }

    /// Have a selection copied when it is let go, or only at a key.
    pub fn copies(&mut self, on: bool) -> std::io::Result<()> {
        self.copy = on;
        self.save(COPY, json!(on))
    }

    /// Keep the goal where it is now.
    pub fn put_goal(&self) -> std::io::Result<()> {
        self.save("goal_at", json!(self.goal))
    }

    /// Turn the size of the preview on to the next one.
    pub fn enlarge(&mut self) -> std::io::Result<()> {
        self.preview = self.preview.next();
        self.save(PREVIEW, json!(self.preview.name()))
    }

    /// The ways to write the time and a date, as this moment would be.
    pub fn ways(&self) -> Vec<Item> {
        let rows = |key: &'static str, group: &'static str, names: &'static [&'static str], on: &str| {
            let on = names.iter().copied().find(|name| *name == on).unwrap_or("auto");
            names.iter().map(move |&name| {
                let (time, date) = Style::of(name, name, when::system()).sample();
                let said = if key == "time" { time } else { date };
                let said = if name == "auto" { format!("{said}, from your system") } else { said };
                Item { group, ..Item::new(name, said, format!("{key} {name}")).current(name == on) }
            })
        };
        rows("time", "Time", &when::HOURS, &self.hours).chain(rows("date", "Date", &when::DATES, &self.date)).collect()
    }

    fn place(&self, kind: Kind, value: &str) -> usize {
        kind.remembered()
            .and_then(|name| self.lists.get(name)?.as_array()?.iter().position(|v| v.as_str() == Some(value)))
            .unwrap_or(usize::MAX)
    }

    pub fn used(&mut self, kind: Kind, value: &str) {
        let Some(name) = kind.remembered() else { return };
        let mut list = self.lists.get(name).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        list.retain(|v| v.as_str() != Some(value));
        list.insert(0, json!(value));
        list.truncate(REMEMBERED);
        self.lists.insert(name.to_string(), Value::Array(list));
        // Losing this costs an ordering, so a disk that will not take it is not news.
        let _ = self.save("recent", json!(self.lists));
    }
}

// ---- where the rows come from

/// The commands this screen answers itself, with the other name one may have.
pub const LOCAL: &[(&str, &str, &str)] = &[
    ("config", "settings", "Change the settings"),
    ("new", "clear", "Start a new chat"),
    ("resume", "", "Open an older chat"),
    ("permissions", "", "Choose when it asks for permission"),
    ("subagents", "agents", "See the subagents of this chat, or start one"),
    ("voice", "", "Turn dictation on or off"),
    ("update", "", "Update Clovi and restart it"),
    ("restart", "", "Restart into the newest version and stay in this chat"),
    ("doctor", "", "Check the install and the last update"),
    ("help", "", "Show the keys and commands"),
    ("quit", "", "Close Clovi"),
];

/// Whether this command is about the screen or opens a list, and is nothing to send to a worker.
pub fn own(name: &str) -> bool {
    LOCAL.iter().any(|(local, ..)| *local == name) || ["provider", "model", "effort", "permissions", "cwd", "config", "context", "usage", "goal"].contains(&name)
}

/// The worker's commands and this screen's own.
pub fn commands(reply: &Value) -> Vec<Item> {
    let mut out: Vec<Item> = rows(reply, "commands")
        .filter_map(|row| {
            let name = text(row, "name");
            // In the settings, with what else there is of their kind. Typed, they still work.
            if ["vision", "version"].contains(&name) {
                return None;
            }
            let alias = row.get("aliases").and_then(|a| a.get(0)).and_then(Value::as_str).unwrap_or("");
            let mut item = Item::new(format!("/{name}"), text(row, "description"), name);
            item.alias = alias.to_string();
            (!name.is_empty()).then_some(item)
        })
        .collect();
    for (name, alias, said) in LOCAL {
        if !out.iter().any(|item| item.value == *name) {
            out.push(Item { alias: alias.to_string(), ..Item::new(format!("/{name}"), *said, *name) });
        }
    }
    out
}

/// What each setting is on now, after what its command does.
pub fn currently(items: &mut [Item], snap: &Snapshot) {
    for item in items {
        let now = match item.value.as_str() {
            "provider" => Setting::Provider,
            "model" => Setting::Model,
            "effort" => Setting::Effort,
            "permissions" => Setting::Permissions,
            _ => continue,
        }
        .now(snap);
        if !now.is_empty() {
            // The choices are in the list it opens.
            let what = item.hint.split(':').next().unwrap_or("");
            item.hint = format!("{what} (now {now})");
        }
    }
}

/// Goals to choose from while there is none, to show what one looks like.
const EXAMPLE_GOALS: [&str; 3] =
    ["all tests pass", "the app builds and starts with no errors", "every page works on a phone, or stop after 10 tries"];

/// What can follow `/goal` and starts with `typed`: what can be done with the goal, the likeliest
/// first, or examples when there is none.
pub fn goals(goal: &cuacode::wire::Goal, running: bool, typed: &str) -> Vec<Item> {
    let mut out = Vec::new();
    if goal.text.is_empty() {
        for (n, text) in EXAMPLE_GOALS.into_iter().enumerate() {
            out.push(Item::new(text, if n == 0 { "an example, or type your own" } else { "" }, text));
        }
    } else {
        let paused = goal.paused > 0;
        if paused || !running {
            out.push(Item::new("resume", "Go on with the goal", "resume"));
        }
        if !paused {
            let hint = if running { "Stop after this step and keep the goal" } else { "Keep the goal, and only chat until you resume it" };
            out.push(Item::new("pause", hint, "pause"));
        }
        out.push(Item::new("status", "Show the goal and what is still missing", "status"));
        out.push(Item::new("clear", "End the goal", "clear"));
    }
    let typed = typed.to_lowercase();
    out.retain(|item| item.value.starts_with(&typed));
    out
}

/// The fixed values a command takes, as the worker's list gives them.
pub fn choices(reply: &Value, name: &str) -> Vec<String> {
    rows(reply, "commands")
        .find(|row| text(row, "name") == name)
        .and_then(|row| row.get("choices")?.as_array())
        .map(|all| all.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// The rows in a reply to one of the list commands, and which list it answers.
pub fn from_reply(kind: &str, data: &Value, style: Style) -> Option<(Kind, Vec<Item>)> {
    let active = text(data, "active");
    let now = crate::when::now();
    Some(match kind {
        "commands" => (Kind::Commands, commands(data)),
        "skills" => (
            Kind::Skills,
            rows(data, "skills")
                .map(|r| Item::new(text(r, "name"), first_sentence(text(r, "description")), text(r, "name")))
                .collect(),
        ),
        "found" => (
            Kind::Files,
            rows(data, "paths").filter_map(|p| p.as_str()).map(|p| Item::new(p, "", p)).collect(),
        ),
        "dirs" => {
            let mut out = Vec::new();
            let here = text(data, "dir");
            if !here.is_empty() {
                out.push(Item::new("Use this folder", here, here));
            }
            let up = text(data, "parent");
            if !up.is_empty() {
                out.push(Item::new("..", up, format!("{up}/")));
            }
            out.extend(rows(data, "entries").map(|r| Item::new(format!("{}/", text(r, "name")), "", format!("{}/", text(r, "path")))));
            (Kind::Dirs, out)
        }
        "providers" => (
            Kind::Providers,
            rows(data, "providers")
                .map(|r| Item::new(text(r, "name"), readable(text(r, "model")), text(r, "name")).current(r.get("active") == Some(&json!(true))))
                .collect(),
        ),
        "models" => {
            let row = |m: Model| Item { blind: m.blind, can: Some(m.can), group: m.group, ..Item::new(readable(&m.id), m.context, &m.id).current(m.now) };
            (Kind::Models, Models::of(data, "").all.into_iter().map(row).collect())
        }
        "sessions" => (
            Kind::Sessions,
            rows(data, "sessions")
                // One that was opened and never written in has nothing to go back to.
                .filter(|r| !text(r, "title").trim().is_empty() || r.get("records").and_then(Value::as_i64) != Some(0) || r.get("pruned").is_some_and(|v| !v.is_null()) || text(r, "id") == active)
                .map(|r| {
                    let (id, title) = (text(r, "id"), text(r, "title").trim());
                    let folder = text(r, "cwd").trim_end_matches('/').rsplit('/').next().unwrap_or("");
                    let when = ago(text(r, "updated"), now, style);
                    let label = if title.is_empty() { UNTITLED } else { title };
                    Item::new(label, format!("{when:<12}{folder}").trim_end(), id).current(id == active)
                })
                .collect(),
        ),
        _ => return None,
    })
}

/// The effort levels from lowest to highest, each with what choosing it means. A level
/// the worker names that is not here has nothing to say about it.
pub const EFFORTS: [(&str, &str); 5] = [
    ("off", "Answers right away, without thinking first."),
    ("low", "Thinks briefly. Good for quick questions and small edits."),
    ("medium", "Thinks a fair amount. A good middle for most work."),
    ("high", "Thinks hard before it answers. Slower, and uses more tokens."),
    ("max", "Thinks as much as the model can. The slowest, and uses the most tokens."),
];

pub fn efforts(all: &[String], now: &str) -> Vec<Item> {
    all.iter()
        .map(|e| {
            let said = EFFORTS.iter().find(|(name, _)| name.eq_ignore_ascii_case(e)).map_or("", |(_, said)| *said);
            Item::new(e, said, e).current(e.eq_ignore_ascii_case(now))
        })
        .collect()
}

pub fn permissions(now: &str) -> Vec<Item> {
    [
        ("ask", "Asks before it changes anything"),
        ("auto", "A model approves what is safe and asks about the rest"),
        ("bypass", "Asks only before a delete that looks wrong"),
        ("off", "Never asks"),
    ]
    .iter()
    .map(|(mode, said)| Item { also: if *mode == "off" { "off" } else { "" }, ..Item::new(mode_name(mode), *said, *mode).current(*mode == now) })
    .collect()
}

pub fn hosts(all: &[Host], now: Option<&str>) -> Vec<Item> {
    let here = Item::new("This computer", "", "").current(now.is_none());
    let rest = all.iter().map(|h| Item::new(&h.name, &h.ssh, &h.name).current(now == Some(h.name.as_str())));
    std::iter::once(here).chain(rest).collect()
}

/// A job another model can do beside the chat, by the worker's name for it.
#[derive(Debug, PartialEq)]
pub struct Role {
    pub key: &'static str,
    pub label: &'static str,
    /// Who does it when nobody is named.
    unset: &'static str,
}

pub const ROLES: [Role; 5] = [
    Role { key: "vision", label: "Images", unset: "any model that can see" },
    Role { key: "steps", label: "Step names", unset: "same as for images" },
    Role { key: "compactor", label: "Chat summaries", unset: "same as the chat" },
    Role { key: "permission", label: "Auto approvals", unset: "same as the chat" },
    Role { key: "goal", label: "Goal checks", unset: "same as the chat" },
];

/// One model for all of them.
pub const EVERY: Role = Role { key: "every", label: "All five", unset: "the default for each" };

impl Role {
    pub fn of(key: &str) -> Option<&'static Role> {
        ROLES.iter().chain([&EVERY]).find(|role| role.key == key)
    }

    /// The jobs a choice for this one is about.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> {
        ROLES.iter().map(|role| role.key).filter(|key| self.key == EVERY.key || *key == self.key)
    }

    /// The provider and the model named for it, in the worker's list of helpers.
    pub fn named<'a>(&self, helpers: &'a Value) -> (&'a str, &'a str) {
        if self.key == EVERY.key {
            let first = ROLES[0].named(helpers);
            return if ROLES.iter().all(|role| role.named(helpers) == first) { first } else { ("", "") };
        }
        let row = self.row(helpers);
        (text(row, "provider"), text(row, "model"))
    }

    fn row<'a>(&self, helpers: &'a Value) -> &'a Value {
        rows(helpers, "helpers").find(|r| text(r, "role") == self.key).unwrap_or(&Value::Null)
    }

    /// A list made for the chat, as the choice this job has.
    pub fn choices(&self, kind: Kind, provider: &str, items: Vec<Item>, helpers: &Value) -> Vec<Item> {
        let (who, model) = self.named(helpers);
        let mut out = Vec::new();
        if kind == Kind::Providers {
            out.push(Item::new("Automatic", self.unset, "").current(who.is_empty()));
        }
        let now = if kind == Kind::Providers { who } else if who == provider { model } else { "" };
        // One that cannot see is no choice for looking at pictures.
        let fits = |i: &Item| !(self.keys().any(|key| key == "vision") && kind == Kind::Models && i.blind);
        out.extend(items.into_iter().filter(fits).map(|i| {
            let now = !now.is_empty() && i.value == now;
            i.current(now)
        }));
        out
    }
}

/// One of the settings about compaction, by the worker's name for it.
#[derive(Debug, PartialEq)]
pub struct Part {
    pub key: &'static str,
    pub label: &'static str,
    note: &'static str,
    /// A size somebody could type for it.
    pub like: &'static str,
}

const PARTS: [Part; 3] = [
    Part { key: "first", label: "First compaction", note: "", like: "400k" },
    Part { key: "again", label: "Later compactions", note: "", like: "475k" },
    Part { key: "keep", label: "Recent messages to keep", note: "Everything older is summarized", like: "50k" },
];

impl Part {
    pub fn of(key: &str) -> Option<&'static Part> {
        PARTS.iter().find(|part| part.key == key)
    }

    fn row<'a>(&self, set: &'a Value) -> &'a Value {
        rows(set, "rows").find(|r| text(r, "key") == self.key).unwrap_or(&Value::Null)
    }

    /// One of its values in words. A size is as somebody would type it: `475k` or `40%`.
    fn name(&self, value: &str) -> String {
        match value {
            "auto" => "Automatic".into(),
            "same" => "Same as the first".into(),
            "off" => "Never".into(),
            share if share.ends_with('%') => format!("{share} of the context"),
            size => format!("{size} tokens"),
        }
    }

    /// What was typed as the sizes it can mean. A small number with nothing after it can be
    /// thousands or a share, so both are offered. Whether one will do is the worker's to say.
    fn sizes(&self, typed: &str) -> Vec<String> {
        let typed = typed.to_lowercase();
        let digits = typed.trim_end_matches(['k', 'm', '%']);
        let Some(n) = digits.parse::<f64>().ok().filter(|n| *n > 0.0 && digits.starts_with(|c: char| c.is_ascii_digit())) else { return Vec::new() };
        let share = self.key != "keep" && n < 100.0;
        match &typed[digits.len()..] {
            "" if n >= 1000.0 => vec![typed],
            "" => [Some(format!("{digits}k")), share.then(|| format!("{digits}%"))].into_iter().flatten().collect(),
            "k" | "m" => vec![typed],
            "%" if share => vec![typed],
            _ => Vec::new(),
        }
    }

    /// What it is set to, and what that comes to where it says something else.
    fn said(&self, set: &Value) -> String {
        let row = self.row(set);
        let (value, at) = (text(row, "value"), row["at"].as_i64().unwrap_or(0));
        let name = match value {
            size if size.starts_with(|c: char| c.is_ascii_digit()) => self.name(size),
            other => self.name(other).to_lowercase(),
        };
        let window = set["window"].as_i64().unwrap_or(0);
        let tokens = steps::amount(at);
        match value {
            "same" => name,
            _ if at == 0 => name,
            _ if self.key == "keep" && value == "auto" => format!("{name}, ~{tokens} tokens"),
            _ if self.key == "keep" && value != tokens => format!("{name}, but only ~{tokens} fits"),
            _ if self.key == "keep" => name,
            _ if window > 0 && at >= window => format!("{name}, more than the {} this model has", steps::amount(window)),
            _ if value == tokens => name,
            _ => format!("{name}, {tokens} tokens with this model"),
        }
    }

    /// What there is to choose from.
    pub fn choices(&self, set: &Value) -> Vec<Item> {
        let row = self.row(set);
        let now = text(row, "value");
        let hint = |value: &str| match (value, self.key) {
            ("auto", "keep") => "about a quarter of the limit",
            ("auto", _) => "at 40% to 70% of the context, by how large it is",
            ("off", "again") => "only the first time",
            ("off", _) => "only when you run /compact",
            _ => "",
        };
        let choices = row["choices"].as_array().into_iter().flatten().filter_map(Value::as_str);
        choices.map(|value| Item::new(self.name(value), hint(value), value).current(value == now)).collect()
    }
}

/// When a chat is compacted by itself and how much of it stays, as the worker says it.
pub fn compaction(set: &Value) -> Vec<Item> {
    let there = |part: &&Part| !part.row(set).is_null();
    PARTS.iter().filter(there).map(|part| Item { note: part.note, ..Item::new(part.label, part.said(set), part.key) }).collect()
}

/// All of that in a few words.
fn compacts(set: &Value) -> String {
    let at = |key: &str| Part::of(key).map(|part| part.row(set)).map_or((0, ""), |row| (row["at"].as_i64().unwrap_or(0), text(row, "value")));
    let ((first, value), (later, _)) = (at("first"), at("again"));
    match (first, later) {
        (0, _) if value == "off" => "never".into(),
        (0, _) => "automatic".into(),
        (first, 0) => format!("at {} tokens, only once", steps::amount(first)),
        (first, later) if first == later => format!("at {} tokens", steps::amount(first)),
        (first, later) => format!("at {} tokens, then at {}", steps::amount(first), steps::amount(later)),
    }
}

/// What there is to say about this build: its number and its news, and what enter does.
pub struct About {
    pub version: String,
    pub does: &'static str,
    pub style: Style,
    pub notify: notify::Settings,
    pub copy: bool,
    /// Whether dictation is on. None where nobody can talk to this chat.
    pub voice: Option<&'static str>,
}

/// The setting for what a selection does, in the file and on its row.
pub const COPY: &str = "copy_select";

/// The setting that cleans old chats down to their input and final answers.
pub const RETENTION: &str = "retention";

/// What old chats keep, in the worker's words. None where that worker does not know the setting.
fn retention_said(set: &Value) -> Option<String> {
    if set.is_null() { return None; }
    Some(match retention_days(set) {
        0 => "keep everything".into(),
        days => format!("clean after {}, keep prompts and final answers", spell(days)),
    })
}

fn spell(days: i64) -> String {
    if days == 90 { "3 months".into() } else { format!("{days} days") }
}

/// How many days old chats stay whole now.
pub fn retention_days(set: &Value) -> i64 {
    set["days"].as_i64().unwrap_or(0)
}

/// How long old chats can stay whole. The worker owns the list, and these three are for one that
/// left it out.
pub fn retention(set: &Value) -> Vec<Item> {
    let now = retention_days(set);
    let offered: Vec<i64> = set["choices"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    let choices = if offered.is_empty() { vec![0, 30, 90] } else { offered };
    let row = |days: i64| {
        let (said, note) = match days {
            0 => ("keep everything".into(), "Every chat stays whole"),
            _ => (format!("clean after {}", spell(days)), "Keeps your messages and the final answers, and deletes the rest"),
        };
        Item::new(said, note, days.to_string()).current(days == now)
    };
    choices.into_iter().map(row).collect()
}

/// Whether this choice deletes something that what is set now keeps.
pub fn deletes_more(set: &Value, days: i64) -> bool {
    let now = retention_days(set);
    days > 0 && (now == 0 || days < now)
}

/// The question before that. The first row, which the list opens on, changes nothing.
pub fn sure(days: i64) -> Vec<Item> {
    vec![
        Item::new("No, change nothing", "", ""),
        Item::new(format!("Yes, clean after {}", spell(days)), "Starts now, and nothing brings it back", days.to_string()),
    ]
}

pub fn config(snap: &Snapshot, folder: &str, compaction: &Value, retention: &Value, apps: &Value, agents: &Value, about: &About) -> Vec<Item> {
    let group = "Agent";
    let mut out = vec![Item { group, also: "provider effort permissions helper models", ..Item::new(Kind::Setup.title(), said(snap), "setup") }];
    if !agents.is_null() {
        let said = format!("{}, maximum {}", eager(agents).0, maximum(agents));
        out.push(Item { group, also: "child agents workers parallel delegate", ..Item::new(Kind::Agents.title(), said, "agents") });
    }
    if !apps.is_null() {
        let said = match rows(apps, "apps").count() {
            _ if apps["use"]["on"] == false => "off".to_string(),
            0 => "apps, cursor, preview".to_string(),
            1 => "1 app allowed".to_string(),
            n => format!("{n} apps allowed"),
        };
        out.push(Item { group, also: "apps cursor preview accessibility screen recording allow block blacklist", ..Item::new(Kind::Computer.title(), said, "computer") });
    }
    if !compaction.is_null() {
        out.push(Item { group, also: "compress summarize limit tokens", ..Item::new(Kind::Compaction.title(), compacts(compaction), "compaction") });
    }
    let group = "App";
    if let Some(said) = retention_said(retention) {
        out.push(Item { group, also: "auto delete clean prune old history storage", ..Item::new("Old chats", said, RETENTION) });
    }
    out.push(Item { group, ..Item::new(Kind::Notify.title(), about.notify.said(), "notify") });
    let (time, date) = about.style.sample();
    out.push(Item { group, ..Item::new(Kind::Clock.title(), format!("{date}, {time}"), "clock") });
    if let Some(on) = about.voice {
        out.push(Item { group, also: "voice microphone", ..Item::new(Kind::Voice.title(), on, "dictation") });
    }
    out.push(Item { group, ..Item::new("Copy what I select", if about.copy { "on" } else { "off, ctrl+c to copy" }, COPY) });
    let group = "This chat";
    out.push(Item { group, ..Item::new("Folder", folder, "cwd") });
    if snap.context_max > 0 {
        let most = steps::amount(snap.context_max);
        let said = match snap.context() {
            Some((used, guess)) => format!("{}{} of {most} used", if guess { "~" } else { "" }, steps::amount(used)),
            None => format!("holds {most}"),
        };
        out.push(Item { group, ..Item::new("Context", said, "context") });
    }
    out.push(Item { small: true, also: "update", ..Item::new(format!("Version {}", about.version), "", about.does) });
    out
}

/// The side jobs and who does each.
pub fn helpers(helpers: &Value) -> Vec<Item> {
    let row = |role: &Role| {
        let mut hint = match role.named(helpers) {
            _ if role.key == EVERY.key => "use one model for all five".to_string(),
            ("", _) => format!("automatic, {}", role.unset),
            (who, "") => who.to_string(),
            (who, model) => format!("{} ({who})", readable(model)),
        };
        if role.row(helpers).get("own") == Some(&json!(true)) {
            hint = format!("{hint}, {ALONE}");
        }
        Item::new(role.label, hint, role.key)
    };
    ROLES.iter().chain([&EVERY]).map(row).collect()
}

/// The row that sends a notification.
pub const TEST: &str = "test";

/// When there is a notification, and what is in it. Enter turns a row on to its next choice.
/// `test` is the seconds until the one that was asked for.
pub fn notify(now: &notify::Settings, test: Option<u64>) -> Vec<Item> {
    let test = test.map_or("3 seconds after enter".into(), |left| format!("in {left}, go to another app"));
    vec![
        Item::new("When it is done", now.done.said(), notify::DONE),
        Item::new("When it needs you", now.needs.said(), notify::NEEDS),
        Item::new("Show what it says", if now.words { "on" } else { "off" }, notify::WORDS),
        Item::new("Send a test", &test, TEST),
    ]
}

/// The setting for how large the window it works in is shown, in the file and on its row.
pub const PREVIEW: &str = "preview";
/// The row that turns computer use on and off.
pub const USE: &str = "use";
/// The worker's name for the cursor's colour, which has that colour beside it.
pub const COLOR: &str = "cursor_color";

/// The settings about using apps. How it looks on the screen is the worker's to keep, since the
/// cursor is not drawn here. A worker that says nothing of one has no row for it.
pub fn computer(apps: &Value, preview: Size, point: Option<bool>) -> Vec<Item> {
    let count = rows(apps, "apps").count();
    let mut out = Vec::new();
    if let Some(on) = apps["use"]["on"].as_bool() {
        // One thing at a time, which is also the page that enter opens.
        let said = match apps["use"]["missing"].as_array().and_then(|all| all.first()).and_then(Value::as_str) {
            Some(first) => format!("off, allow {} in {first} first", text(&apps["use"], "who")),
            None => if on { "on" } else { "off" }.to_string(),
        };
        out.push(Item::new(Kind::Computer.title(), said, USE));
    }
    let said = if count == 0 { "none".to_string() } else { count.to_string() };
    let said = match rows(apps, "blocked").count() {
        0 => said,
        n => format!("{said}, {n} blocked"),
    };
    out.push(Item { also: "allow block blacklist", ..Item::new(Kind::Apps.title(), said, "apps") });
    for (label, key) in [("Cursor size", "cursor_size"), ("Cursor color", COLOR), ("Announce on start", "announce")] {
        let said = text(&apps["looks"], key);
        let said = if (key, said) == ("announce", "off") { "off, only the small pill" } else { said };
        if !said.is_empty() {
            out.push(Item { group: "On the screen", ..Item::new(label, said, key) });
        }
    }
    let group = "In the chat";
    out.push(Item { group, ..Item::new("In chat preview", preview.name(), PREVIEW) });
    if let Some(point) = point {
        out.push(Item { group, also: "voice dictation mouse circle point", note: "Sends what you point at while dictating", ..Item::new("Show screen context", if point { "on" } else { "off" }, voice::POINT) });
    }
    out
}

/// How much the agent uses subagents, and what that means.
fn eager(agents: &Value) -> (&'static str, &'static str) {
    match text(agents, "use") {
        "asked" => ("only when I ask", "Tells you when one would help"),
        "often" => ("often", "Splits a task whenever it can"),
        "most" => ("as much as possible", "Splits everything and checks the results. Uses the most tokens"),
        _ => ("when it helps", "For long tasks and separate parts"),
    }
}

/// How many it is told to run at the same time at most.
fn maximum(agents: &Value) -> String {
    match agents["maximum"].as_i64() {
        Some(most) if most > 0 => most.to_string(),
        _ => "none".into(),
    }
}

/// The row that adds a model for subagents, and the one that takes one away.
pub const ADD: &str = "add";
pub const REMOVE: &str = "remove";

/// What the row of a line in that list means.
pub fn line(n: usize) -> String {
    format!("line.{n}")
}

/// The line a row of the settings about subagents leads to.
pub fn line_of(value: &str, agents: &Value) -> Option<usize> {
    if value == ADD {
        return Some(rows(agents, "models").count());
    }
    value.strip_prefix("line.")?.parse().ok()
}

/// One of its lines, once the worker has it.
fn listed_at(agents: &Value, line: usize) -> Option<&Value> {
    rows(agents, "models").nth(line)
}

/// The parts of one line, and none while the worker does not have it yet.
pub fn listed(agents: &Value, line: usize) -> Vec<Item> {
    let Some(row) = listed_at(agents, line) else { return Vec::new() };
    let or = |said: &str, none: &str| if said.is_empty() { none.to_string() } else { said.to_string() };
    let model = match (text(row, "model"), text(row, "provider")) {
        (model, "") => readable(model),
        (model, who) => format!("{} ({who})", readable(model)),
    };
    vec![
        Item { also: "provider", ..Item::new("Model", model, "model") },
        Item::new("Effort", or(text(row, "effort"), SAME), "effort"),
        Item::new("What it is for", or(text(row, "for"), "not said"), "for"),
        Item { also: "delete", ..Item::new("Remove from the list", "", REMOVE) },
    ]
}

/// The effort of a subagent when its line names none.
const SAME: &str = "same as the chat";

/// The efforts for a line.
pub fn levels(all: &[String], agents: &Value, line: usize) -> Vec<Item> {
    let now = listed_at(agents, line).map_or("", |row| text(row, "effort"));
    let mut out = vec![Item::new("same", "As hard as the chat that starts it.", "").current(now.is_empty())];
    out.extend(efforts(all, now));
    out
}

/// The row that is the box for what a model is for, and the one that keeps what is in it.
pub const BOX: &str = "box";
pub const SAVE: &str = "save";

/// What a model could be for, to put in the box, and the box with what is `typed` in it.
pub fn works(typed: &str) -> Vec<Item> {
    let mut out: Vec<Item> = ["search and reading", "hard coding", "small edits and tests", "images and charts"]
        .map(|work| Item { group: "Recommended", ..Item::new(work, "", work) })
        .to_vec();
    let group = "In your own words";
    out.push(Item { group, ..Item::new(typed, "", BOX) });
    let save = if typed.trim().is_empty() { "Leave blank and let the agent decide" } else { "Save" };
    out.push(Item { group, ..Item::new(save, "", SAVE) });
    out
}

/// What is in the box once one of those is put in it, after the words that are there.
pub fn with_work(typed: &str, work: &str) -> String {
    match typed.trim() {
        "" => work.to_string(),
        there if there.contains(work) => there.to_string(),
        there => format!("{there}, {work}"),
    }
}

/// What is written there now.
pub fn work(agents: &Value, line: usize) -> &str {
    listed_at(agents, line).map_or("", |row| text(row, "for"))
}

/// A list made for the chat, with the mark on what this line has.
pub fn for_line(kind: Kind, provider: &str, items: Vec<Item>, agents: &Value, line: usize) -> Vec<Item> {
    let (who, model) = listed_at(agents, line).map_or(("", ""), |row| (text(row, "provider"), text(row, "model")));
    let now = if kind == Kind::Providers { who } else if who == provider { model } else { "" };
    let mark = |i: Item| {
        let on = !now.is_empty() && i.value == now;
        i.current(on)
    };
    items.into_iter().map(mark).collect()
}

/// The row for what they may do without asking.
pub const TRUST: &str = "permission";

/// Their permission mode while none is chosen, with what that comes to in this chat.
fn untrusted(agents: &Value) -> String {
    match text(agents, "default") {
        "" => "default".into(),
        mode => format!("default ({})", mode_name(mode)),
    }
}

/// What they may do without asking. There is no yolo, which is the most only for the chat itself.
pub fn trust(agents: &Value) -> Vec<Item> {
    let now = text(agents, "permission");
    let mut out = vec![Item::new(untrusted(agents), "Same as the chat, but never more than bypass", "").current(now.is_empty())];
    out.extend(permissions(now).into_iter().filter(|i| i.value != "off"));
    out
}

/// The settings about subagents, as the worker says them.
pub fn agents(agents: &Value) -> Vec<Item> {
    let (much, note) = eager(agents);
    let mut out = vec![
        Item { also: "eager delegate", note, ..Item::new("Use them", much, "use") },
        Item { also: "count limit parallel", note: "It can go over this when a task needs more", ..Item::new("Recommended maximum", maximum(agents), "maximum") },
    ];
    if agents["permission"].is_string() {
        let said = Some(text(agents, "permission")).filter(|m| !m.is_empty()).map_or_else(|| untrusted(agents), |m| mode_name(m).to_string());
        out.push(Item { also: "ask auto bypass trust", note: "What they may do without asking you", ..Item::new("Permissions", said, TRUST) });
    }
    if agents["models"].is_array() {
        let group = "Models it can choose for them";
        out.extend(rows(agents, "models").enumerate().map(|(n, row)| {
            let effort = Some(text(row, "effort")).filter(|e| !e.is_empty()).map(|e| format!("{e} effort"));
            let said: Vec<String> = effort.into_iter().chain(Some(text(row, "for").to_string()).filter(|s| !s.is_empty())).collect();
            Item { group, ..Item::new(readable(text(row, "model")), said.join(", "), line(n)) }
        }));
        out.push(Item { group, also: "new", ..Item::new("Add a model...", "", ADD) });
    }
    out
}

/// The settings about talking to the chat. `there` is it while it is on, and knows the microphones.
pub fn dictation(on: &str, set: &voice::Settings, there: Option<&voice::Voice>) -> Vec<Item> {
    let there = there.filter(|voice| voice.ready);
    let system = there.map(|voice| voice.system.as_str()).filter(|name| !name.is_empty());
    let mic = match &set.mic {
        Some(mic) if there.is_some_and(|voice| voice.mics.iter().all(|one| one.id != mic.id)) => format!("{}, not connected, using {}", mic.name, system.unwrap_or("system default")),
        Some(mic) => mic.name.clone(),
        None => system.map_or("system default".into(), |name| format!("system default, {name}")),
    };
    let background = match set.background {
        "mute" => "mute while I talk",
        "pause" => "pause while I talk, then resume",
        _ => "keep playing",
    };
    vec![
        Item::new("Dictation", on, "voice"),
        Item { also: "voice input", ..Item::new("Microphone", mic, voice::MIC) },
        Item { also: "music sound", ..Item::new("Background audio", background, voice::BACKGROUND) },
        Item::new("Key", set.key, voice::KEY),
        Item::new("How it works", if set.press { "press to start, press to stop" } else { "hold to talk" }, voice::HOW),
        Item::new("After talking", if set.send { "send" } else { "put in the message box" }, voice::SEND),
    ]
}

/// The row for what bypass mode does about an app that is not allowed. No app is called this.
pub const BYPASS: &str = "app.bypass";

/// The rows that lead to the apps there are, to allow one or to block one.
pub const ALLOW: &str = "app.allow";
pub const BLOCK: &str = "app.block";
/// The heading over the apps that are never used.
const BLOCKED: &str = "Blocked";

/// The apps it can use for longer than one chat, each with how long that still is, and the ones it
/// never can. Over them is what bypass mode does. A worker that says nothing of one has no row for it.
pub fn apps(apps: &Value) -> Vec<Item> {
    let bypass = match text(apps, "bypass") {
        "" => None,
        "ask" => Some("ask about each app"),
        _ => Some("use all apps"),
    };
    let blocks = apps["blocked"].is_array();
    let group = if bypass.is_some() || blocks { "Allowed" } else { "" };
    let mut out: Vec<Item> = bypass.map(|said| Item::new("In bypass mode", said, BYPASS)).into_iter().collect();
    out.extend(blocks.then(|| Item { group, also: "add", ..Item::new("Allow an app...", "", ALLOW) }));
    out.extend(rows(apps, "apps").map(|r| Item { group, ..Item::new(text(r, "name"), text(r, "left"), text(r, "id")) }));
    let group = BLOCKED;
    out.extend(blocks.then(|| Item { group, also: "add blacklist", ..Item::new("Block an app...", "", BLOCK) }));
    out.extend(rows(apps, "blocked").map(|r| Item { group, ..Item::new(text(r, "name"), "never used", text(r, "id")) }));
    out
}

/// The apps on this Mac that can be allowed, or blocked: not the ones that are already. A blocked
/// one is unblocked before it is allowed, and some are asked about in every chat.
pub fn installed(kind: Kind, installed: &Value, apps: &Value) -> Vec<Item> {
    let blocked = |id: &str| rows(apps, "blocked").any(|r| text(r, "id").eq_ignore_ascii_case(id));
    let always = |id: &str| rows(apps, "apps").any(|r| text(r, "id") == id && text(r, "left") == "always");
    rows(installed, "apps")
        .filter(|r| !blocked(text(r, "id")) && (kind == Kind::Block || r["longer"] == true && !always(text(r, "id"))))
        .map(|r| Item::new(text(r, "name"), "", text(r, "id")))
        .collect()
}

/// Those four in a few words. Which of them is this chat's alone is said in the list itself.
fn said(snap: &Snapshot) -> String {
    let mut out: Vec<String> = Vec::new();
    out.extend(Some(readable(&snap.model)).filter(|m| !m.is_empty()));
    out.extend(Some(&snap.effort).filter(|e| !e.is_empty()).map(|e| format!("{} effort", e.to_lowercase())));
    out.extend(Some(&snap.mode).filter(|m| !m.is_empty()).map(|m| format!("permissions {}", mode_name(m))));
    out.join(", ")
}

pub fn setup(snap: &Snapshot, helpers: &Value) -> Vec<Item> {
    let mut out = vec![
        Item::new("Provider", Setting::Provider.now(snap), "provider"),
        Item::new("Model", Setting::Model.now(snap), "model"),
        Item::new("Effort", Setting::Effort.now(snap), "effort"),
        Item::new("Permissions", Setting::Permissions.now(snap), "permissions"),
    ];
    if !helpers.is_null() {
        // Which models those are, each of them once.
        let mut said: Vec<String> = Vec::new();
        for role in &ROLES {
            let (who, model) = role.named(helpers);
            let name = if who.is_empty() { "automatic".into() } else if model.is_empty() { who.to_string() } else { readable(model) };
            if !said.contains(&name) {
                said.push(name);
            }
        }
        out.push(Item::new(Kind::Helpers.title(), said.join(", "), "helpers"));
    }
    out
}

fn rows<'a>(data: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    data.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn first_sentence(said: &str) -> &str {
    said.split(". ").next().unwrap_or(said).lines().next().unwrap_or("")
}

/// What a chat nothing has named yet is called.
pub const UNTITLED: &str = "Untitled";

/// So many minutes ago.
pub fn lately(minutes: i64) -> String {
    match minutes {
        ..1 => "just now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1_440 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1_440),
    }
}

/// How long ago an ISO time in UTC was, or its date once that says more.
fn ago(iso: &str, now: i64, style: Style) -> String {
    let part = |from: usize, to: usize| iso.get(from..to).and_then(|s| s.parse::<i64>().ok());
    let (Some(year), Some(month @ 1..=12), Some(day), Some(hour), Some(minute)) = (part(0, 4), part(5, 7), part(8, 10), part(11, 13), part(14, 16)) else {
        return String::new();
    };
    // Days since 1970, counting years from March so that a leap day is the last of one.
    let days = |year: i64, month: i64, day: i64| {
        let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
        365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 719_469
    };
    let gone = (now - ((days(year, month, day) * 24 + hour) * 60 + minute) * 60) / 60;
    match gone {
        ..10_080 => lately(gone),
        _ if days(year, month, day) > now / 86_400 - 300 => style.day(year, month as usize, day, false),
        _ => style.long_ago(year, month as usize, day),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(names: &[(&str, &str)], typed: &str, recent: &Recent) -> Vec<String> {
        let mut menu = Menu::new(Kind::Commands, Some(0));
        let item = |(name, alias): &(&str, &str)| Item { alias: alias.to_string(), ..Item::new(*name, "", *name) };
        menu.fill(names.iter().map(item).collect(), recent);
        menu.filter(typed, recent);
        (0..menu.shown.len()).map(|i| menu.item(i).unwrap().label.clone()).collect()
    }

    #[test]
    fn a_name_then_an_alias_then_letters_in_order() {
        let all = [("Discover", ""), ("Compact", "Compress"), ("Config", ""), ("Shrink", "Condense"), ("Usage", "")];
        let none = Recent::default();
        assert_eq!(menu(&all, "co", &none), ["Compact", "Config", "Shrink", "Discover"]);
        assert_eq!(menu(&all, "comp", &none), ["Compact"]);
        assert_eq!(menu(&all, "CONF", &none), ["Config"]);
        assert_eq!(menu(&all, "zz", &none), [""; 0]);
        // A run beats scattered letters, and the start of a word beats the middle of one.
        assert_eq!(menu(&[("a-x-b", ""), ("xab", "")], "ab", &none), ["a-x-b", "xab"]);
        assert_eq!(menu(&[("faxbx", ""), ("xxabx", "")], "ab", &none), ["xxabx", "faxbx"]);
    }

    #[test]
    fn a_file_is_found_by_its_own_name_and_a_whole_name_comes_first() {
        let all = [("view.rs.bak", ""), ("src/view.rs", ""), ("src/view/", ""), ("review.md", "")];
        assert_eq!(menu(&all, "view.rs", &Recent::default()), ["src/view.rs", "view.rs.bak"]);
        assert_eq!(menu(&all, "view", &Recent::default())[3], "review.md");
    }

    #[test]
    fn what_was_used_last_wins_a_tie_and_nothing_else() {
        let all = [("Compact", ""), ("Config", ""), ("Discover", "")];
        let mut recent = Recent::default();
        recent.used(Kind::Commands, "Discover");
        recent.used(Kind::Commands, "Config");
        assert_eq!(menu(&all, "", &recent), ["Config", "Discover", "Compact"]);
        assert_eq!(menu(&all, "co", &recent), ["Config", "Compact", "Discover"]);
    }

    #[test]
    fn the_marks_are_on_the_letters_that_matched() {
        let item = Item { alias: "Compress".into(), ..Item::new("Compact", "", "") };
        assert_eq!(rank(&item, "compr"), Some((1, 0, vec![9, 10, 11, 12, 13])));
        assert_eq!(item.shown().chars().skip(9).take(5).collect::<String>(), "Compr");
    }

    #[test]
    fn a_cleaned_chat_stays_in_the_resume_list_even_with_no_title_or_records_left() {
        let rows = json!({ "active": "now", "sessions": [
            { "id": "old", "title": "", "records": 0, "updated": "2026-11-01T10:00:00+00:00", "pruned": { "at": "2026-12-31T19:00:00+00:00", "days": 30 } },
            { "id": "empty", "title": "", "records": 0, "updated": "2026-11-02T10:00:00+00:00" },
            { "id": "named", "title": "Normal chat", "records": 5, "updated": "2026-12-30T10:00:00+00:00" },
        ] });
        let (kind, items) = from_reply("sessions", &rows, Recent::default().style()).unwrap();
        assert_eq!(kind, Kind::Sessions);
        let ids: Vec<&str> = items.iter().map(|i| i.value.as_str()).collect();
        assert!(ids.contains(&"old") && ids.contains(&"named") && !ids.contains(&"empty"), "{ids:?}");
    }

    #[test]
    fn old_chats_cycle_from_off_to_30_days_to_3_months_and_back() {
        let set = |days: i64| json!({ "days": days, "choices": [0, 30, 90] });
        let values = |set: &Value| retention(set).into_iter().map(|i| (i.value, i.now)).collect::<Vec<_>>();
        let row = |days: &str, now: bool| (days.to_string(), now);
        assert_eq!(values(&set(30)), [row("0", false), row("30", true), row("90", false)]);
        for (now, days, more) in [(0, 30, true), (0, 90, true), (90, 30, true), (30, 90, false), (30, 30, false), (30, 0, false), (0, 0, false)] {
            assert_eq!(deletes_more(&set(now), days), more, "{now} to {days}");
        }
        // A number somebody wrote by hand stays until the next offered one.
        assert_eq!(values(&json!({ "days": 14, "choices": [0, 14, 30, 90] }))[1], row("14", true));
        assert_eq!(values(&json!({ "days": 0 })), [row("0", true), row("30", false), row("90", false)]);
        assert_eq!(retention_said(&set(0)).as_deref(), Some("keep everything"));
        assert_eq!(retention_said(&set(30)).as_deref(), Some("clean after 30 days, keep prompts and final answers"));
        assert_eq!(retention_said(&set(90)).as_deref(), Some("clean after 3 months, keep prompts and final answers"));
    }

    #[test]
    fn a_side_job_is_chosen_from_the_same_lists_with_its_own_mark() {
        let helpers = json!({ "helpers": [{ "role": "vision", "provider": "ollama", "model": "sees" }, { "role": "steps", "provider": "", "model": "" }] });
        let [images, steps, ..] = &ROLES;
        let providers = || vec![Item::new("openai", "", "openai").current(true), Item::new("ollama", "", "ollama")];
        let marked = |items: Vec<Item>| items.into_iter().map(|i| (i.label, i.now)).collect::<Vec<_>>();
        let row = |label: &str, now| (label.to_string(), now);
        assert_eq!(marked(images.choices(Kind::Providers, "", providers(), &helpers)), [row("Automatic", false), row("openai", false), row("ollama", true)]);
        assert_eq!(marked(steps.choices(Kind::Providers, "", providers(), &helpers)), [row("Automatic", true), row("openai", false), row("ollama", false)]);
        // The model named for it belongs to one provider, and one that is blind is no choice.
        let models = || vec![Item::new("sees", "", "sees"), Item { blind: true, ..Item::new("text", "", "text") }];
        assert_eq!(marked(images.choices(Kind::Models, "ollama", models(), &helpers)), [row("sees", true)]);
        assert_eq!(marked(images.choices(Kind::Models, "openai", models(), &helpers)), [row("sees", false)]);
        assert_eq!(steps.choices(Kind::Models, "ollama", models(), &helpers).len(), 2);
    }

    #[test]
    fn a_model_is_found_by_either_name_and_chosen_by_its_id() {
        let data = json!({ "models": ["claude-opus-5-6", "kimi-k3.2-flash", "gemma4:31b"], "active": "" });
        let (_, items) = from_reply("models", &data, Recent::default().style()).unwrap();
        for (typed, id) in [("kimi-k3", "kimi-k3.2-flash"), ("kimi k3.2 fl", "kimi-k3.2-flash"), ("opus-5-", "claude-opus-5-6"), ("opus 5.6", "claude-opus-5-6"), ("4:31", "gemma4:31b")] {
            let mut menu = Menu::new(Kind::Models, None);
            menu.fill(items.clone(), &Recent::default());
            menu.filter(typed, &Recent::default());
            assert_eq!(menu.chosen().map(|i| i.value.as_str()), Some(id), "{typed}");
        }
    }

    #[test]
    fn the_effort_rows_say_what_each_level_does() {
        let all: Vec<String> = ["off", "low", "medium", "high", "max", "turbo"].map(String::from).to_vec();
        let items = efforts(&all, "High");
        let said: Vec<(&str, &str)> = items.iter().map(|i| (i.value.as_str(), i.hint.as_str())).collect();
        assert_eq!(
            said,
            [
                ("off", "Answers right away, without thinking first."),
                ("low", "Thinks briefly. Good for quick questions and small edits."),
                ("medium", "Thinks a fair amount. A good middle for most work."),
                ("high", "Thinks hard before it answers. Slower, and uses more tokens."),
                ("max", "Thinks as much as the model can. The slowest, and uses the most tokens."),
                ("turbo", ""),
            ]
        );
        let used: Vec<&str> = items.iter().filter(|i| i.now).map(|i| i.value.as_str()).collect();
        assert_eq!(used, ["high"]);
    }

    #[test]
    fn effort_steps_stop_at_the_ends_and_a_letter_jumps_to_its_level() {
        let all: Vec<String> = ["off", "low", "medium", "high", "max"].map(String::from).to_vec();
        let mut menu = Menu::new(Kind::Efforts, None);
        menu.fill(efforts(&all, "high"), &Recent::default());
        assert_eq!(menu.at, 3);
        menu.move_by(1);
        assert_eq!(menu.at, 4);
        menu.move_by(1);
        assert_eq!(menu.at, 4);
        menu.move_by(-9);
        assert_eq!(menu.at, 0);
        menu.move_by(-1);
        assert_eq!(menu.at, 0);
        menu.jump('m');
        assert_eq!(menu.chosen().unwrap().value, "medium");
        menu.jump('x');
        assert_eq!(menu.chosen().unwrap().value, "medium");
        menu.jump('M');
        assert_eq!(menu.chosen().unwrap().value, "medium");
        menu.jump('H');
        assert_eq!(menu.chosen().unwrap().value, "high");
    }

    #[test]
    fn a_time_is_how_long_ago_it_was() {
        let now = 1798230000; // 2026-12-25T20:20:00Z
        for (iso, said) in [
            ("2026-12-25T20:20:10+00:00", "just now"),
            ("2026-12-25T20:15:32+00:00", "5m ago"),
            ("2026-12-25T17:00:00+00:00", "3h ago"),
            ("2026-12-23T20:00:00+00:00", "2d ago"),
            ("2026-11-02T20:00:00+00:00", "Nov 2"),
            ("2025-11-02T20:00:00+00:00", "Nov 2025"),
            ("", ""),
            ("soon", ""),
        ] {
            assert_eq!(ago(iso, now, Style::default()), said, "{iso}");
        }
        let slashes = Style { date: when::Date::DaySlash, ..Style::default() };
        assert_eq!(ago("2026-11-02T20:00:00+00:00", now, slashes), "2/11");
        assert_eq!(ago("2025-11-02T20:00:00+00:00", now, slashes), "2/11/2025");
    }

    #[test]
    fn how_times_are_written_is_kept_beside_what_was_used() {
        let path = std::env::temp_dir().join(format!("clovi-{}-ways.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut one, mut two) = (Recent::load(&path), Recent::load(&path));
        assert_eq!(one.style(), when::system());
        one.write_as("time 24h").unwrap();
        one.write_as("date year-month-day").unwrap();
        one.tell(notify::NEEDS).unwrap();
        // Another window, which read the file before that, does not put it back.
        two.used(Kind::Skills, "ship");
        assert!(!one.voice, "off until it is turned on");
        one.talk(true).unwrap();
        let read = Recent::load(&path);
        assert!(read.voice);
        assert_eq!(read.dictation, voice::Settings::default(), "what it does until it is changed");
        [voice::KEY, voice::HOW, voice::SEND, voice::POINT, voice::BACKGROUND].iter().for_each(|key| one.dictate(key, &[]).unwrap());
        assert_eq!(Recent::load(&path).dictation, voice::Settings { key: "right command", press: true, send: false, point: false, mic: None, background: "mute" });
        assert_eq!(read.style(), Style { full: true, date: when::Date::Iso });
        assert_eq!(read.place(Kind::Skills, "ship"), 0);
        let on: Vec<String> = read.ways().into_iter().filter(|i| i.now).map(|i| i.value).collect();
        assert_eq!(on, ["time 24h", "date year-month-day"]);
        assert_eq!(read.notify, notify::Settings { needs: notify::When::Always, ..Default::default() });
        // Under the names they have always had.
        let file: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((&file["time"], &file["date"]), (&json!("24h"), &json!("year-month-day")));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_command_is_found_with_its_slash_on() {
        let reply = json!({ "commands": [{ "name": "compact", "aliases": ["compress"], "description": "Summarize" }] });
        let mut menu = Menu::new(Kind::Commands, Some(0));
        menu.fill(commands(&reply), &Recent::default());
        menu.filter("comp", &Recent::default());
        assert_eq!((menu.chosen().unwrap().shown().as_str(), menu.shown[0].1.as_slice()), ("/compact (compress)", &[1, 2, 3, 4][..]));
    }

    #[test]
    fn clear_starts_a_new_chat() {
        let mut menu = Menu::new(Kind::Commands, Some(0));
        menu.fill(commands(&json!({})), &Recent::default());
        menu.filter("clear", &Recent::default());
        assert_eq!(menu.chosen().unwrap().value, "new");
    }

    #[test]
    fn moving_wraps_and_the_window_follows() {
        let mut menu = Menu::new(Kind::Models, None);
        menu.fill((0..10).map(|i| Item::new(i.to_string(), "", "")).collect(), &Recent::default());
        menu.step(-1);
        assert_eq!((menu.at, menu.top), (9, 2));
        // Fewer rows than that, and the one chosen is still among them.
        menu.fit(3);
        assert_eq!((menu.at, menu.top), (9, 7));
        menu.step(1);
        assert_eq!((menu.at, menu.top), (0, 0));
    }
}
