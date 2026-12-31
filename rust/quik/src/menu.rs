//! The `/`, `$` and `@` menus: one list over the field, filtered as it is typed.
//!
//! The three work the same way and differ only in where the rows come from and
//! what choosing one writes. A command and a skill are named, a file is
//! path'd, and the worker parses the finished line rather than being told what
//! was chosen: `/name` by `handler/agent/inline.py`, `$name` by
//! `integrations/skills/loader.py`, a path as prose for the model to read.
//!
//! That is the point of writing text instead of sending a command -- the worker
//! already knows which commands it routes and which skills exist, so a menu
//! that only writes what it was handed cannot fall out of step with it.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use cuacode::hosts::Host;
use cuacode::models::{Model, Models, UNKNOWN};
use cuacode::session::Snapshot;
use cuacode::setting::{KEYS, Setting, mode_name};
use cuacode::transcript::{Row, Transcript};

use crate::view::{call_ink, call_lead, call_result, clip, clip_runs, columns, ink, runs_width, thought_name, Run};

/// How many rows a menu shows at once. Past this the window follows the
/// selection rather than the menu growing: the field it sits above has to stay
/// on screen, and the row the cursor is on is the one worth seeing.
const ROWS: usize = 8;

/// The `/` menu draws all of itself: three group names, the two blank rows that
/// separate them, and eleven commands. It is the only command surface on this
/// screen, and a command you cannot see is a command you have to know the name of.
/// Every other list is one you filter.
const ROWS_ALL: usize = 16;

/// The widest a label column gets before it is cut, and the narrowest it is
/// allowed to be: the column is what lines a menu up with itself.
const LABEL_W: usize = 28;
const LABEL_MIN: usize = 8;

/// Which list a menu is showing, and so what choosing a row writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The worker's inline commands, written as `/name `.
    Commands,
    /// The skills a user may invoke by name, written as `$name `.
    Skills,
    /// One directory of the conversation's own tree, written as its path.
    Files,
    /// A directory anywhere on the worker's machine, written as its path. The
    /// list behind `/cwd`: where the conversation stands is a place on a disk,
    /// and a path is picked from what is there rather than spelled from memory.
    Dirs,
    /// The configured providers. A picker rather than a word: choosing one
    /// switches, and nothing goes on the line.
    Providers,
    /// The models the current provider offers. A picker too.
    Models,
    /// The conversations already on disk. Opened by the launch rather than by a
    /// trigger, and the only menu with nothing on the line behind it.
    Sessions,
    /// The permission modes. A picker too, and the frontend's own list: the
    /// worker holds the mode, not a table of them.
    Permissions,
    /// The calls this conversation has made, newest first. A picker, and one the
    /// frontend fills itself: the rows are already in the transcript, and the
    /// worker has no list of them to ask for.
    Calls,
    /// The machines a conversation can run on. A picker, and the only one that
    /// replaces the worker rather than talking to it: choosing a row starts a
    /// new conversation over there, because a conversation belongs to the machine
    /// its worker runs on.
    Hosts,
}

impl Kind {
    /// The menu a trigger character opens, or nothing when it opens none.
    pub fn of(c: char) -> Option<Kind> {
        match c {
            '/' => Some(Kind::Commands),
            '$' => Some(Kind::Skills),
            '@' => Some(Kind::Files),
            _ => None,
        }
    }
}

/// Which of the `/` menu's three groups a row belongs to.
///
/// The grouping is this frontend's, not the worker's: `inline.py` sends a name
/// and one line about it, and no more, because a command's group is a question
/// about this screen and not about what the command does. A name this table does
/// not know lands in Actions, so a command added down there still reaches the
/// menu in the same edit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    None,
    Settings,
    Actions,
    Info,
    /// A list of models has its own, by the names the worker's groups go by.
    Models(&'static str),
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Section::None => "",
            Section::Settings => "Settings",
            Section::Actions => "Actions",
            Section::Info => "Info",
            Section::Models(name) => name,
        }
    }

    fn rank(self) -> u8 {
        match self {
            Section::None => 0,
            Section::Settings => 1,
            Section::Actions => 2,
            Section::Info | Section::Models(_) => 3,
        }
    }
}

/// One row of a menu: what it says, the second column beside it, and what
/// choosing it writes onto the message.
///
/// The second column is **one** text, never two: the row's current value when
/// this frontend can read it, and the one line that describes it when it cannot.
/// A command set to something does not also get a sentence about itself -- the
/// value is the answer to the only question the row is asking.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub hint: String,
    pub value: String,
    /// Whether this row is the setting already in use. A picker that only lists
    /// is one you have to leave to find out where you are, and the mark is drawn
    /// in the row's own gutter: said in words at the end of the help, it reads as
    /// a dot-separated label and it travels with the help wherever that goes.
    pub now: bool,
    /// The label cut into the runs it is drawn in, when it is more than one
    /// colour. Empty for every row that is drawn as one string, which is all of
    /// them but a call: a call's mark, the verb it ran and what it ran on are
    /// three things, and the conversation's own row says so in colour already.
    runs: Vec<Run>,
    /// The tone the help beside it is drawn in, when the row's own state has one.
    /// `None` for the rows whose help is only a description, which is all of them
    /// but a call: a call that failed says so in red here the way its row in the
    /// conversation does, and one grey help line for every outcome is what makes a
    /// list of calls read as one colour.
    hint_ink: Option<Color>,
    section: Section,
}

impl Item {
    pub fn new(label: impl Into<String>, hint: impl Into<String>, value: impl Into<String>) -> Item {
        Item {
            label: label.into(),
            hint: hint.into(),
            value: value.into(),
            now: false,
            runs: Vec::new(),
            hint_ink: None,
            section: Section::None,
        }
    }

    /// A row whose own text is drawn in more than one colour. The label is that
    /// same text as one string, built here rather than passed in, so what the
    /// filter reads and what the screen draws cannot drift apart.
    fn painted(lead: String, lead_style: Style, said: Vec<Run>, hint: String, value: String) -> Item {
        let mut runs = vec![(lead, lead_style)];
        runs.extend(said);
        let label = runs.iter().map(|(text, _)| text.as_str()).collect();
        Item { label, hint, value, now: false, runs, hint_ink: None, section: Section::None }
    }

    /// The same row with its help line in a state's own colour.
    fn tinted(mut self, colour: Color) -> Item {
        self.hint_ink = Some(colour);
        self
    }

    /// The same row, marked as the setting in use.
    fn current(mut self, yes: bool) -> Item {
        self.now = yes;
        self
    }

    /// The row's own text as the spans it is drawn in, and how wide what is left
    /// comes to, which is what leaves room for the second column beside it.
    ///
    /// A row that arrived with colours keeps them; one drawn as a single string
    /// takes the row's own white. Either way the row the cursor is on is bold,
    /// because the cursor is what says which row a keystroke is about.
    fn cell(&self, selected: bool, room: usize, band: Option<Color>) -> (Vec<Span<'static>>, usize) {
        let paint = |style: Style| {
            let style = if selected { style.add_modifier(Modifier::BOLD) } else { style };
            match band {
                Some(bg) => style.bg(bg),
                None => style,
            }
        };
        let runs = if self.runs.is_empty() {
            vec![(self.label.clone(), Style::new().fg(ink::text()))]
        } else {
            self.runs.clone()
        };
        let cut = clip_runs(&runs, room);
        let wide = runs_width(&cut);
        (
            cut.into_iter().map(|(text, style)| Span::styled(text, paint(style))).collect(),
            wide,
        )
    }
}

/// What the `/` menu's rows are set to, read when the menu opens.
///
/// A row that shows its value has to read it from the session rather than carry
/// it, or `/provider` says what was true when the command list arrived. The two
/// facts that are not on a [`Snapshot`] are the directory (which the App knows,
/// because on a box it is the worker's and not this machine's) and the build.
#[derive(Clone, Debug, Default)]
pub struct Now {
    provider: String,
    model: String,
    effort: String,
    mode: String,
    used: i64,
    max: i64,
    compacting: String,
    cwd: String,
}

impl Now {
    /// The session's own state, or nothing when no session is up yet: a replay,
    /// or the first frame before the worker has said anything.
    pub fn of(snap: Option<&Snapshot>) -> Now {
        let Some(snap) = snap else { return Now::default() };
        Now {
            provider: Setting::Provider.now(snap),
            model: Setting::Model.now(snap),
            effort: Setting::Effort.now(snap),
            mode: Setting::Permissions.now(snap),
            used: snap.context_used,
            max: snap.context_max,
            compacting: snap.compacting.clone(),
            cwd: String::new(),
        }
    }

    /// Where the next message would run. The App answers it rather than the
    /// snapshot, because a session on a box stands in that box's directory.
    pub fn at(mut self, dir: impl Into<String>) -> Now {
        self.cwd = dir.into();
        self
    }
}

/// The verbs the frontend answers itself.
///
/// The `/` menu is the worker's own list, read off the parser that routes it, so
/// there is one owner of what the commands are. `/help` is not down there: no
/// worker command is called help (it is the keys, and the frontend is the side
/// that knows them), and a `/help` that went to the model as prose would be worse
/// than one row kept here.
pub fn local() -> Vec<Item> {
    vec![
        Item::new("help", "show the keys", "/help"),
        Item::new("permissions", "choose when it asks for permission", "/permissions"),
    ]
}

/// The machines a conversation can run on, this one first.
///
/// The rows are `hosts.json` read once rather than a list kept here, and the
/// empty value is this machine: every install without that file has exactly one
/// row, which is the way this screen has always looked. The column beside a row is
/// the `ssh` destination, because that string is the whole answer to "how does it
/// get there" and a person debugging one should not have to open the file to see
/// what was used. Which machine is in use is the gutter's mark, not a sentence.
pub fn hosts(list: &[Host], now: Option<&str>) -> Vec<Item> {
    let mut rows = vec![Item::new("this computer", "", "").current(now.is_none())];
    for host in list {
        rows.push(
            Item::new(host.name.clone(), host.ssh.clone(), host.name.clone())
                .current(now == Some(host.name.as_str())),
        );
    }
    rows
}

/// The conversation list, with the row that is not a conversation on top: a new
/// one, standing in `where_new`.
///
/// It leads because that is the row someone who has just moved to a box wants, and
/// the list under it is that box's own. The value is empty, which is not a session
/// id and cannot be: `session.new` is the command behind that row, and the worker
/// creates the folder with its first record, in the directory its own entry put it
/// in. `where_new` is that directory, said out loud, because a new session on a
/// machine you are not sitting at is a location before it is anything else.
pub fn sessions(where_new: &str, items: Vec<Item>) -> Vec<Item> {
    let mut rows = vec![Item::new("new chat", where_new.to_string(), String::new())];
    rows.extend(items);
    rows
}

/// The value of the row a **typed path** adds to a conversation picker. Not a
/// session id and not a value one could be: the rows are `new chat` for the
/// empty value and a session's id for everything else.
pub const NEW_IN: &str = "\u{0}new-in";

/// The permission modes as a picker draws them: the four the worker knows, in
/// the order it takes them, each saying what it does in the worker's own words
/// (`handler/config.py:203-206`) and the one in use marked in its gutter. A
/// picker that only lists is one you have to leave to find out where you are, and
/// four bare words are four words you have to have been told.
pub fn modes(now: &str) -> Vec<Item> {
    [
        ("ask", "asks before it changes anything"),
        ("auto", "a model approves what is safe and asks about the rest"),
        ("bypass", "asks only before a delete that looks wrong"),
        ("off", "never asks"),
    ]
    .iter()
    .map(|(mode, said)| Item::new(mode_name(mode), *said, *mode).current(*mode == now))
    .collect()
}

/// The conversation's own calls as a picker's rows, newest first.
///
/// The list is the transcript read back, not a second record of it: a call is
/// named by the same head its row carries and led by the same mark, and the value
/// is the row's index, which is what opening one is asked for by. Newest first,
/// because the call just watched go past is the one usually wanted.
///
/// The head is drawn by `view::call_lead`, the same function the row in the
/// conversation is drawn by, colours and all: a list of calls that read one way
/// here and another way in the transcript would be two ideas of what a call is.
pub fn calls(log: &Transcript) -> Vec<Item> {
    log.rows.iter()
        .enumerate()
        .rev()
        .filter_map(|(i, row)| match row {
            Row::Tool { name, args, call, result, .. } => {
                // Nothing here is live: the list is the conversation read back,
                // so no row blinks and no row is "the one being written".
                let (lead, lead_style, said) = call_lead(name, args, call, result.as_deref(), false, false);
                // The column beside a call is what came back, without the one thing
                // the head already said: a row that names the file twice has room
                // for nothing else. It is drawn in the tone the call's own mark is,
                // so a failure is red here too and the list says at a glance which
                // of these rows is the one that went wrong.
                let help = result.as_deref().map(|r| call_result(args, r)).unwrap_or_default();
                Some(
                    Item::painted(lead, lead_style, said, help, i.to_string())
                        .tinted(call_ink(result.as_deref())),
                )
            }
            // A thought is in the list too, because a step with its thinking opened
            // is a thing you want to close again, and hunting for the row on the
            // screen to double-click is not a way to close anything.
            Row::Thinking { text, .. } => {
                let said = vec![(thought_name(text), Style::new().fg(ink::text()))];
                Some(Item::painted(format!("\u{25cf} "), Style::new().fg(ink::done()), said,
                                   "thinking".to_string(), i.to_string())
                    .tinted(ink::done()))
            }
            Row::Notice { head, .. } if log.compacted(i).is_some() => {
                let (what, bought) = head.split_once(", ").unwrap_or((head, ""));
                let said = vec![(what.to_string(), Style::new().fg(ink::quiet()))];
                Some(Item::painted("\u{25cf} ".to_string(), Style::new().fg(ink::quiet()), said, bought.to_string(), i.to_string()))
            }
            _ => None,
        })
        .collect()
}

/// Where a name sits in the `/` menu: which group, and which rung inside it.
///
/// The order is this screen's, not the worker's table order, because the table is
/// ordered for a parser and a menu is ordered for a person: the four that choose
/// who answers come first, the ones that do something come next, the ones that
/// only report come last. A name this table has never heard of is an Action, so a
/// command added to `inline.py` still draws, and draws after the ones that are
/// known.
fn order(name: &str) -> (Section, usize) {
    const ORDER: &[(&str, Section)] = &[
        ("provider", Section::Settings),
        ("model", Section::Settings),
        ("vision", Section::Settings),
        ("effort", Section::Settings),
        ("permissions", Section::Settings),
        ("cwd", Section::Settings),
        ("goal", Section::Actions),
        ("compact", Section::Actions),
        ("help", Section::Actions),
        ("context", Section::Info),
        ("usage", Section::Info),
        ("version", Section::Info),
    ];
    match ORDER.iter().position(|(known, _)| *known == name) {
        Some(at) => (ORDER[at].1, at),
        // After every action the table knows, and in the worker's own order among
        // themselves, because `sort_by_key` is stable.
        None => (Section::Actions, ORDER.len()),
    }
}

/// The worker's rows with the local ones in front, any name the worker sent for
/// itself kept as the worker sent it rather than doubled, and every row carrying
/// the value it is set to.
///
/// `now` is read when the menu opens rather than held with the command list: the
/// list is the worker's and lives for the whole session, and what it is set to
/// changes under it.
pub fn with_local(items: Vec<Item>, now: &Now) -> Vec<Item> {
    let mut out = local();
    for item in items {
        if !out.iter().any(|l| l.label == item.label) {
            out.push(item);
        }
    }
    for item in &mut out {
        let (section, _) = order(&item.label);
        item.section = section;
        value(item, now);
    }
    out.sort_by_key(|item| {
        let (section, at) = order(&item.label);
        (section.rank(), at)
    });
    out
}

/// Put the value a command is set to in its second column, and nothing at all
/// when this screen cannot read it.
///
/// The worker sends one line describing what each command does, and that line was
/// landing in this column: `version` with `which build of cuacode this worker is
/// running` beside it. A description is not a value, and a sentence where every
/// other row has one is what makes the menu read as a brochure. So the column holds
/// a value this screen read, or it is empty.
fn value(item: &mut Item, now: &Now) {
    let said = match item.label.as_str() {
        "provider" => Some(now.provider.clone()),
        "model" => Some(now.model.clone()),
        "effort" => Some(now.effort.to_lowercase()),
        "permissions" => Some(mode_name(&now.mode).to_string()),
        "cwd" => Some(now.cwd.clone()),
        "context" => context(now),
        "help" => Some("show the keys".to_string()),
        // `version` is the worker's build, not this screen's: the header already says
        // which frontend this is, and the two are not always one number.
        "compact" if !now.compacting.is_empty() => Some("compacting".to_string()),
        _ => {
            item.hint.clear();
            None
        }
    };
    if let Some(said) = said.filter(|said| !said.is_empty()) {
        item.hint = said;
    }
    if item.label == "compact" && !now.compacting.is_empty() {
        item.hint_ink = Some(ink::warn());
    }
}

/// How much of the context window the conversation fills, the way the figures
/// beside it are quoted: `12k of 200k`, or the used count alone when the window
/// is not known yet.
fn context(now: &Now) -> Option<String> {
    match (now.used, now.max) {
        (0, _) => None,
        (used, max) if max > 0 => Some(format!("{} of {}", plenty(used), plenty(max))),
        (used, _) => Some(plenty(used)),
    }
}

/// A count quoted the way a context window is: `12k`, `200k`, `1m`.
///
/// ponytail: `main.rs` has the same six lines for the status row's figure. It
/// cannot be shared while both files are being written at once, and the two must
/// agree -- when this pass settles, one of them moves into `view` and both call
/// it.
fn plenty(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{}m", n / 1_000_000)
    } else if n >= 1_000 {
        format!("{}k", n / 1_000)
    } else {
        n.to_string()
    }
}

/// A path shown by its tail: the leaf, and as much of what it hangs from as fits,
/// with a leading `.../` when the head was dropped. The leaf is the part that
/// names the directory, and a clip that keeps the head turns `~/work/x` into
/// `~/work...` -- a row that no longer says where you are. The room is the row's
/// own, answered where the row is drawn: a path shortened before the width is
/// known drops its head for nothing.
fn tail_path(path: &str, room: usize) -> String {
    let cut = path.trim_end_matches('/');
    if cut.is_empty() {
        // Nothing at all, or the root: two different answers, and the root is not
        // nothing.
        return match path.is_empty() {
            true => String::new(),
            false => "/".to_string(),
        };
    }
    if columns(cut) <= room {
        return cut.to_string();
    }
    let mut out = String::new();
    for part in cut.rsplit('/') {
        let next = match out.is_empty() {
            true => part.to_string(),
            false => format!("{part}/{out}"),
        };
        // Two cells for the `\u{2026}/` that says the head is gone.
        if columns(&next) + 2 > room {
            break;
        }
        out = next;
    }
    match out.is_empty() {
        // The leaf alone does not fit: cut it, and say that it was cut.
        true => format!("\u{2026}/{}", clip(cut.rsplit('/').next().unwrap_or(cut), room.saturating_sub(2))),
        false => format!("\u{2026}/{out}"),
    }
}

/// A menu's rows, as the worker sent them: which list they are, the rows, and
/// for a model catalog the provider it was asked of, or for a directory why it
/// could not be read.
pub struct Reply {
    pub kind: Kind,
    pub items: Vec<Item>,
    pub provider: String,
    pub error: String,
}

/// The rows a menu reply carries, or nothing when the event was not one.
///
/// The worker answers each list request with an envelope named for it, and the
/// field names are those names -- `command.list` with `commands`, `fs.list`
/// with `entries`, and so on. One reader for all five, so a frontend never
/// carries a second idea of what a list looks like.
pub fn from_reply(kind: &str, data: &serde_json::Value) -> Option<Reply> {
    let (key, kind) = match kind {
        "commands" => ("commands", Kind::Commands),
        "skills" => ("skills", Kind::Skills),
        "files" => ("entries", Kind::Files),
        "dirs" => ("entries", Kind::Dirs),
        "providers" => ("providers", Kind::Providers),
        "models" => ("models", Kind::Models),
        "sessions" => ("sessions", Kind::Sessions),
        _ => return None,
    };
    let rows = data.get(key)?.as_array()?;
    let items = match kind {
        Kind::Commands => rows
            .iter()
            .filter_map(|row| {
                let name = row.get("name")?.as_str()?;
                let hint = row.get("description").and_then(|d| d.as_str()).unwrap_or("");
                Some(Item::new(name, hint, format!("/{name}")))
            })
            .collect(),
        Kind::Skills => rows
            .iter()
            .filter_map(|row| {
                let name = row.get("name")?.as_str()?;
                let hint = brief(row.get("description").and_then(|d| d.as_str()).unwrap_or(""));
                Some(Item::new(name, hint, format!("${name}")))
            })
            .collect(),
        Kind::Files => rows
            .iter()
            .filter_map(|row| {
                let path = row.get("path")?.as_str()?;
                let name = row.get("name").and_then(|n| n.as_str()).unwrap_or(path);
                // A directory keeps its slash, on the value and on the label both:
                // the value's slash means "walking in carries on", and the label's
                // is the only thing telling a folder from a file before you open
                // it. One without the other is a row that lies about what it is.
                let dir = row.get("dir").and_then(|d| d.as_bool()).unwrap_or(false);
                let (label, value) = match dir {
                    true => (format!("{name}/"), format!("{path}/")),
                    false => (name.to_string(), path.to_string()),
                };
                Some(Item::new(label, "", value))
            })
            .collect(),
        // A directory anywhere on that machine, which is what `/cwd`'s argument
        // is. The row that finishes is the directory being listed -- choosing
        // it is the answer, and it carries no trailing slash for exactly that
        // reason -- and every other row is a way in, so it does.
        Kind::Dirs => {
            let here = data.get("dir").and_then(|d| d.as_str()).unwrap_or("");
            let mut items: Vec<Item> = Vec::with_capacity(rows.len() + 2);
            if !here.is_empty() {
                items.push(Item::new("use this folder", here.to_string(), here.to_string()));
            }
            if let Some(up) = data.get("parent").and_then(|p| p.as_str()).filter(|p| !p.is_empty()) {
                items.push(Item::new("..", up.to_string(), format!("{up}/")));
            }
            items.extend(rows.iter().filter_map(|row| {
                let path = row.get("path")?.as_str()?;
                let name = row.get("name").and_then(|n| n.as_str()).unwrap_or(path);
                Some(Item::new(format!("{name}/"), "", format!("{path}/")))
            }));
            items
        }
        Kind::Providers => rows
            .iter()
            .filter_map(|row| {
                let name = row.get("name")?.as_str()?;
                let model = row.get("model").and_then(|m| m.as_str()).unwrap_or("");
                let now = row.get("active").and_then(|a| a.as_bool()).unwrap_or(false);
                Some(Item::new(name, model, name).current(now))
            })
            .collect(),
        Kind::Models => {
            let models = Models::of(data, "");
            let looking = models.looking;
            models.all.into_iter().map(|m| model(m, looking)).collect()
        }
        // A conversation on disk. The name when it has one and its own id when
        // it does not: an unnamed session showing its id is telling the truth
        // about itself, where a label made from "hi" would not be.
        Kind::Sessions => {
            let now = data.get("active").and_then(|a| a.as_str()).unwrap_or("");
            rows.iter()
                .filter_map(|row| {
                    let id = row.get("id")?.as_str()?;
                    let title = row.get("title").and_then(|t| t.as_str()).unwrap_or("").trim();
                    let label = if title.is_empty() { id } else { title };
                    let when = stamp(row.get("updated").and_then(|u| u.as_str()).unwrap_or(""));
                    let there = base(row.get("cwd").and_then(|c| c.as_str()).unwrap_or(""));
                    let hint = format!("{when}  {there}").trim().to_string();
                    Some(Item::new(label, hint, id).current(id == now))
                })
                .collect()
        }
        // Never arrives: the four permission modes are the frontend's own, the
        // calls are read off the transcript, and the machines are a file. Here so
        // the match stays exhaustive over what a menu can be.
        Kind::Permissions | Kind::Calls | Kind::Hosts => Vec::new(),
    };
    let provider = data.get("provider").and_then(|p| p.as_str()).unwrap_or("").to_string();
    let error = data.get("error").and_then(|e| e.as_str()).unwrap_or("").to_string();
    Some(Reply { kind, items, provider, error })
}

/// A model's row: its context size, and what it can do as far as anybody says.
fn model(m: Model, looking: bool) -> Item {
    let can = match &m.can {
        None if looking => String::new(),
        None => UNKNOWN.to_lowercase(),
        Some(can) if can.is_empty() => "text only".to_string(),
        Some(can) => can.iter().map(|c| c.word().to_lowercase()).collect::<Vec<_>>().join("  "),
    };
    let mut said = vec![m.context, can];
    said.extend(m.default.then(|| "your default".to_string()));
    said.retain(|part| !part.is_empty());
    let mut item = Item::new(&m.id, said.join("  "), &m.id).current(m.now);
    item.section = Section::Models(m.group);
    item
}

/// The date and time out of an ISO stamp, as a picker reads it: `10-03 08:54`.
/// Nothing at all when the stamp is not the shape it should be, rather than a
/// slice of whatever happened to be there.
fn stamp(iso: &str) -> String {
    match iso.get(0..16) {
        Some(s) if s.as_bytes().get(10) == Some(&b'T') => format!("{} {}", &s[5..10], &s[11..16]),
        _ => String::new(),
    }
}

/// The last piece of a path, which is what names a directory to a person.
fn base(path: &str) -> String {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// A description cut at its first sentence: a row has one line for help, and a
/// skill's first sentence is the one saying when it applies.
fn brief(description: &str) -> String {
    match description.split_once(['.', '\n']) {
        Some((head, _)) if !head.is_empty() => head.to_string(),
        _ => description.to_string(),
    }
}

/// An open menu. The filter is not a buffer of its own: it is the tail of the
/// message, from the trigger on, read back.
pub struct Menu {
    pub kind: Kind,
    /// The trigger's index in the message, counted in characters. Choosing a
    /// row replaces everything from here on.
    pub anchor: usize,
    /// What has been typed after the trigger, and so what the rows are filtered
    /// by.
    pub filter: String,
    /// Files only: the directory the rows on hand came from, and `None` until
    /// one has been asked for. A directory rather than a plain string, because
    /// the root's own name is the empty string and a menu that starts out
    /// "already at the root" would never ask for it.
    pub dir: Option<String>,
    /// Models only: what the list is made from, and the effort chosen with one.
    pub models: Models,
    /// Models only: the provider the catalog came from, as the worker echoed
    /// it. What a chosen model is set on, rather than whatever the frontend
    /// believes is current.
    pub provider: String,
    /// Directories only: why the worker could not read the one asked for, in its
    /// own words. Empty when it could. A menu that drew an empty frame for both
    /// an empty directory and a path that is not there is a menu telling the
    /// reader nothing about the thing it was asked for.
    pub error: String,
    /// Whether the filter is also the tail of the message, and so whether a
    /// keystroke is a keystroke in the field.
    ///
    /// True for a menu a trigger opened: the trigger and everything after it
    /// are on the line, and the menu is a view of them. False for a picker,
    /// which was opened by a command or by the launch and has no trigger on the
    /// line to type after -- a filter that wrote itself into the message there
    /// would be editing something the user never asked it to touch.
    on_line: bool,
    /// Whether a list has ever landed here. A menu with no rows and no answer yet
    /// draws nothing at all, where one that was told there is nothing draws a row
    /// saying so: the two are different facts and the same empty frame used to
    /// say both.
    filled: bool,
    all: Vec<Item>,
    shown: Vec<usize>,
    sel: usize,
}

impl Menu {
    pub fn open(kind: Kind, anchor: usize) -> Menu {
        Menu {
            kind,
            anchor,
            filter: String::new(),
            dir: None,
            models: Models::default(),
            provider: String::new(),
            error: String::new(),
            on_line: true,
            filled: false,
            all: Vec::new(),
            shown: Vec::new(),
            sel: 0,
        }
    }

    /// A menu opened by something other than a trigger: a picker, or the
    /// question the launch asks. Nothing on the line belongs to it, so its
    /// filter is its own and typing at it types nothing into the message.
    pub fn open_apart(kind: Kind) -> Menu {
        Menu { on_line: false, ..Menu::open(kind, 0) }
    }

    /// Whether typing at this menu also types into the field.
    pub fn on_line(&self) -> bool {
        self.on_line
    }

    /// Whether any rows are in hand at all. A picker asks once and a list of
    /// providers is a network question, so this is what keeps a keystroke from
    /// asking it again.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Take the rows that arrived. The selection is kept where it is rather
    /// than reset: a list landing under a cursor already moving should not jump.
    pub fn fill(&mut self, items: Vec<Item>) {
        self.all = items;
        self.filled = true;
        self.refilter();
    }

    /// A file filter is a path, and only its last part names an entry: what has
    /// been typed after the last `/`, and the directory walked to get there. A
    /// filter that begins at the root walks from `/` rather than from the
    /// conversation, which is the difference between `/cwd /etc` and `/cwd etc`.
    pub fn walked(&self) -> (&str, &str) {
        match self.filter.rsplit_once('/') {
            Some(("", name)) if self.filter.starts_with('/') => ("/", name),
            Some((dir, name)) => (dir, name),
            None => ("", self.filter.as_str()),
        }
    }

    /// Put the cursor back on a row after the list came again.
    pub fn select(&mut self, value: &str) {
        self.sel = self.shown.iter().position(|i| self.all[*i].value == value).unwrap_or(self.sel);
    }

    pub fn chosen(&self) -> Option<&Item> {
        self.shown.get(self.sel).map(|i| &self.all[*i])
    }

    /// Move the selection, wrapping at both ends: the list is short, and the
    /// keyboard should not have to be told where it stops.
    pub fn move_sel(&mut self, by: isize) {
        if self.shown.is_empty() {
            return;
        }
        let n = self.shown.len() as isize;
        self.sel = (((self.sel as isize + by) % n + n) % n) as usize;
    }

    /// One more letter to look for, with the cursor on the best match.
    pub fn push(&mut self, c: char) {
        self.filter.push(c);
        self.sel = 0;
        self.refilter();
    }

    /// Keep the rows the filter names, best match first.
    ///
    /// Ranked rather than merely kept: a prefix beats a word inside the name
    /// beats the letters being in it in order. Within a rank the list's own
    /// order stands, so rows do not shuffle under the cursor as characters
    /// arrive.
    pub fn refilter(&mut self) {
        let needle = match self.kind {
            Kind::Files | Kind::Dirs => self.walked().1,
            _ => self.filter.as_str(),
        }
        .to_lowercase();
        // A path typed into a conversation picker is not a filter, it is where the new
        // conversation should stand: a row appears for it, so the choice is a row like
        // every other one and enter takes it. Without this the picker only knew how to
        // open what was already on that disk.
        self.all.retain(|item| item.value != NEW_IN);
        let typed = self.filter.trim().to_string();
        if self.kind == Kind::Sessions && (typed.starts_with('/') || typed.starts_with('~')) {
            self.all
                .insert(0, Item::new("new chat here", typed, NEW_IN));
        }
        let mut ranked: Vec<(u8, usize)> = Vec::new();
        for (i, item) in self.all.iter().enumerate() {
            let hay = item.label.to_lowercase();
            // The row a typed path adds is the path itself, said back: it is never
            // filtered out, because the thing typed is what it is.
            let rank = if item.value == NEW_IN {
                0
            } else if needle.is_empty() || hay.starts_with(&needle) {
                0
            } else if hay.contains(&needle) {
                1
            } else if subsequence(&hay, &needle) {
                2
            } else {
                continue;
            };
            ranked.push((rank, i));
        }
        ranked.sort_by_key(|(rank, _)| *rank);
        self.shown = ranked.into_iter().map(|(_, i)| i).collect();
        self.sel = self.sel.min(self.shown.len().saturating_sub(1));
    }

    /// How many rows are on screen at once: the `/` menu's whole list, or the
    /// window every other list scrolls in.
    fn rows(&self) -> usize {
        match self.kind {
            Kind::Commands | Kind::Models if self.filter.is_empty() => ROWS_ALL,
            _ => ROWS,
        }
    }

    /// How wide the label column is: the widest label in the **unfiltered** list,
    /// so the column does not jump while a filter is typed, inside a cap and a
    /// floor, and never so wide that the second column has nothing left.
    fn label_w(&self, width: usize) -> usize {
        let widest = self.all.iter().map(|item| columns(&item.label)).max().unwrap_or(0);
        widest.clamp(LABEL_MIN, LABEL_W).min(width.saturating_sub(12)).max(1)
    }

    /// The menu as the lines a screen draws: the rows that matched, under the name
    /// of the group they belong to.
    ///
    /// `width` is the whole row, gutter and padding included: the selected row is a
    /// band, and a band that stopped at the last glyph would read as a bug. Every
    /// row of the list comes back exactly that wide, which is also why the popup is
    /// a fixed width rather than the width of its longest row.
    #[cfg(test)]
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        self.lines_in(width, usize::MAX)
    }

    /// The menu in this many lines at most, with the row under the cursor among them.
    pub fn lines_in(&self, width: usize, height: usize) -> Vec<Line<'static>> {
        let width = width.max(8);
        let mut out = Vec::new();
        // Why a list is short, when the worker said why, on top of what it did send.
        // A directory that is not there still answers with a row or two (`..`, the
        // directory it was asked for), so an error drawn only when the list is empty
        // is an error nobody reads.
        if !self.error.is_empty() {
            out.push(alone(&self.error, ink::warn(), width));
        }
        if self.shown.is_empty() {
            // Nothing but the error while a list is on its way; otherwise which of the
            // two nothings this is.
            if self.filled && self.error.is_empty() {
                let said = match self.filter.is_empty() {
                    true => "nothing here",
                    false => "no matches",
                };
                out.push(alone(said, ink::quiet(), width));
            }
            return out;
        }
        let labelw = self.label_w(width);
        let room = width.saturating_sub(2 + labelw + 2).max(1);
        // Group names belong to the list in its own order. A filtered list has no
        // groups left to name: it is the matches, wherever they came from.
        let named = matches!(self.kind, Kind::Commands | Kind::Models) && self.filter.is_empty();
        // The names are lines too, with a blank one before every name but the first: air
        // above a group, not under it. The window is over all of these lines, so the menu
        // keeps its height whatever is in it.
        let mut body: Vec<(usize, Line)> = Vec::with_capacity(self.shown.len());
        let mut said = Section::None;
        let mut on = 0;
        for (k, i) in self.shown.iter().enumerate() {
            let item = &self.all[*i];
            if named && item.section != said {
                said = item.section;
                if !body.is_empty() {
                    body.push((k, Line::default()));
                }
                body.push((k, Line::from(Span::styled(said.name(), Style::new().fg(ink::quiet())))));
            }
            if k == self.sel {
                on = body.len();
            }
            body.push((k, row(item, k == self.sel, labelw, room)));
        }
        // What is under the list, and the two lines that count what is out of the window.
        let keys = match self.kind {
            Kind::Models if self.models.tunes() => 3,
            Kind::Providers | Kind::Models | Kind::Permissions => 2,
            _ => 0,
        };
        let spare = height.saturating_sub(out.len() + keys);
        let most = if body.len() <= spare { spare } else { spare.saturating_sub(2) };
        let n = body.len().min(self.rows()).min(most).max(1);
        let start = (on + 1).saturating_sub(n);
        // Rows the window is not showing, and which side they are on. A count at the
        // bottom alone reads as "this many below" even when every one of them is above.
        let above = body[start].0;
        let below = self.shown.len() - 1 - body[start + n - 1].0;
        if above > 0 {
            out.push(Line::from(Span::styled(
                format!("  {above} above"),
                Style::new().fg(ink::quiet()),
            )));
        }
        out.extend(body.drain(start..start + n).map(|(_, line)| line));
        // How much of the list is below the window. A list that says nothing about
        // its own length is one you have to walk to the end to measure.
        if below > 0 {
            out.push(Line::from(Span::styled(
                format!("  {below} more"),
                Style::new().fg(ink::quiet()),
            )));
        }
        // Enter and tab differ in these lists.
        if matches!(self.kind, Kind::Providers | Kind::Models | Kind::Permissions) {
            out.push(Line::default());
            if self.models.tunes() {
                let lost = self.chosen().is_some_and(|item| self.models.level_is_lost(&item.value));
                let said = if lost { "effort does nothing on this model".to_string() } else { format!("effort {}, left and right to change it", self.models.level()) };
                out.push(alone(&said, ink::dim(), width));
            }
            out.push(alone(KEYS, ink::quiet(), width));
        }
        out
    }
}

/// One row of a menu: the gutter's mark, the label in its column, two spaces, and
/// one second text.
///
/// The band is the cursor and nothing else: it covers the whole row, and on it the
/// label is the only bold thing. A row whose help carries a state keeps that
/// state's tone while it is under the cursor, because the state is the row's own
/// fact and the band is where the keyboard is.
fn row(item: &Item, selected: bool, labelw: usize, room: usize) -> Line<'static> {
    let band = selected.then(ink::bar);
    let (runs, drawn) = item.cell(selected, labelw, band);
    let second = match (item.hint_ink, selected) {
        (Some(tone), _) => tone,
        (None, true) => ink::dim(),
        (None, false) => ink::quiet(),
    };
    let said = match item.label.as_str() {
        // The one row whose text is a path, and the leaf of a path is the part that
        // names it: cut from the head when the column cannot hold the whole thing.
        "cwd" => tail_path(&item.hint, room),
        _ => clip(&item.hint, room),
    };
    let pad = 2 + labelw.saturating_sub(drawn);
    let rest = room.saturating_sub(columns(&said));
    let mut spans = vec![Span::styled(
        if item.now { "\u{25cf} " } else { "  " },
        tone(ink::text(), band),
    )];
    spans.extend(runs);
    spans.push(Span::styled(" ".repeat(pad), tone(ink::quiet(), band)));
    spans.push(Span::styled(said, tone(second, band)));
    spans.push(Span::styled(" ".repeat(rest), band_only(band)));
    Line::from(spans)
}

/// A row with no label and no second column: what a menu says when there is
/// nothing to say. One row, in the tone that belongs to the reason.
fn alone(text: &str, colour: Color, width: usize) -> Line<'static> {
    let text = clip(text, width.saturating_sub(2));
    Line::from(Span::styled(format!("  {text}"), Style::new().fg(colour)))
}

/// A span's style, with the band behind it when the row is under the cursor.
fn tone(fg: Color, band: Option<Color>) -> Style {
    match band {
        Some(bg) => Style::new().fg(fg).bg(bg),
        None => Style::new().fg(fg),
    }
}

/// The band alone: the padding out to the row's right edge, which has no ink of
/// its own but has to carry the plate the row is drawn on.
fn band_only(band: Option<Color>) -> Style {
    match band {
        Some(bg) => Style::new().bg(bg),
        None => Style::new(),
    }
}

/// Whether `needle`'s letters are in `hay` in order, with gaps allowed: `sn`
/// finds `session`. What makes a menu feel like it is reading the name rather
/// than demanding it.
fn subsequence(hay: &str, needle: &str) -> bool {
    let mut left = hay.chars();
    needle.chars().all(|n| left.any(|h| h == n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(labels: &[&str]) -> Vec<Item> {
        labels.iter().map(|l| Item::new(*l, "", *l)).collect()
    }

    fn labels(menu: &Menu) -> Vec<&str> {
        menu.shown.iter().map(|i| menu.all[*i].label.as_str()).collect()
    }

    /// The `/` menu is the worker's own list, grouped for a person: the things
    /// that choose who answers, then the things that do something, then the things
    /// that only report. Every command the worker sends is a row, so a command
    /// added down there cannot fall out of the menu.
    #[test]
    fn the_slash_menu_is_grouped_settings_first_and_every_command_is_a_row() {
        let items = vec![
            Item::new("version", "which build", "/version"),
            Item::new("provider", "which provider answers", "/provider"),
            Item::new("model", "which model", "/model"),
            Item::new("compact", "compact now", "/compact"),
            Item::new("context", "how much of the window", "/context"),
            // A command this table has never heard of still draws, after the
            // actions it does know.
            Item::new("frobnicate", "nobody told the menu about this one", "/frobnicate"),
        ];
        let rows = with_local(items, &Now::default());
        let labels: Vec<&str> = rows.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            ["provider", "model", "permissions", "compact", "help", "frobnicate", "context", "version"]
        );
        let sections: Vec<&str> = rows.iter().map(|i| i.section.name()).collect();
        assert_eq!(
            sections,
            ["Settings", "Settings", "Settings", "Actions", "Actions", "Actions", "Info", "Info"]
        );
    }

    /// Every row of the `/` menu that has a value shows it, in place of the one
    /// line that describes it. The three rows whose value this frontend cannot
    /// read keep the sentence, and they are the only ones allowed to.
    #[test]
    fn every_row_shows_the_value_it_is_set_to() {
        let now = Now {
            provider: "ollama".into(),
            model: "deepseek-v4.1-flash".into(),
            effort: "MAX".into(),
            mode: "bypass".into(),
            used: 12_400,
            max: 200_000,
            compacting: String::new(),
            cwd: "/Users/me/work/021026-cuacode-rs".into(),
        };
        let items = vec![
            Item::new("provider", "which provider answers", "/provider"),
            Item::new("model", "which model", "/model"),
            Item::new("effort", "how hard it thinks", "/effort"),
            Item::new("context", "how much of the window", "/context"),
            Item::new("cwd", "where it stands", "/cwd"),
            Item::new("usage", "what this cost", "/usage"),
            Item::new("vision", "which provider looks at pictures", "/vision"),
            Item::new("compact", "compact now", "/compact"),
            Item::new("version", "which build", "/version"),
        ];
        let rows = with_local(items, &now);
        let said = |label: &str| {
            rows.iter().find(|i| i.label == label).map(|i| i.hint.clone()).unwrap()
        };
        assert_eq!(said("provider"), "ollama");
        assert_eq!(said("model"), "deepseek-v4.1-flash");
        assert_eq!(said("effort"), "max", "the word you type, not a capitalised label");
        assert_eq!(said("permissions"), "bypass");
        assert_eq!(said("cwd"), "/Users/me/work/021026-cuacode-rs");
        assert_eq!(said("context"), "12k of 200k");
        // Nothing to read, so nothing said: the worker's one line about what the
        // command does is a description, and a description in the value column is
        // what made the menu read like copy.
        assert_eq!(said("version"), "", "the worker's build is not this screen's to say");
        assert_eq!(said("usage"), "");
        assert_eq!(said("vision"), "");
        assert_eq!(said("compact"), "");

        // A fold in progress is the one action that has a value, and it says so in
        // the colour of something to act on.
        let folding = Now { compacting: "start".into(), ..now };
        let rows = with_local(vec![Item::new("compact", "compact now", "/compact")], &folding);
        assert_eq!(rows.iter().find(|i| i.label == "compact").unwrap().hint, "compacting");
        assert_eq!(rows.iter().find(|i| i.label == "compact").unwrap().hint_ink, Some(ink::warn()));
    }

    /// The value column is a column: every row of the list is exactly as wide as
    /// the popup, the label column holds still whatever the filter leaves, and the
    /// second text starts on the same cell on every row.
    #[test]
    fn the_label_column_holds_still_and_every_row_is_as_wide_as_the_popup() {
        let items: Vec<Item> = ["provider", "model", "context", "version"]
            .iter()
            .map(|name| Item::new(*name, "a description", format!("/{name}")))
            .collect();
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(with_local(items, &Now::default()));
        let lines = menu.lines(68);
        assert!(lines.len() >= 6, "three names and five rows: {lines:?}");
        for line in &lines {
            assert!(line.width() <= 68, "a row wider than the popup: {line:?}");
        }
        // Every row of the list ends at the popup's edge, band or no band. A blank
        // line between groups is not a row and has no width.
        for line in lines.iter().filter(|l| {
            l.width() > 0
                && !l.spans[0].content.as_ref().chars().next().is_some_and(|c| c.is_alphabetic())
        }) {
            assert_eq!(line.width(), 68, "a row that stops short: {line:?}");
        }
        // The column is where the widest label in the whole list puts it, not
        // where the surviving labels would: `permissions` is the widest known row.
        let column = 2 + "permissions".len() + 2;
        let provider = lines.iter().find(|l| l.to_string().contains("provider")).unwrap();
        assert!(provider.to_string()[column..].starts_with("a description"), "{provider:?}");
        // Typing does not move it.
        menu.filter = "mo".into();
        menu.refilter();
        let one = menu.lines(68);
        let model = one.iter().find(|l| l.to_string().contains("model")).unwrap();
        assert!(model.to_string()[column..].starts_with("a description"), "{model:?}");
    }

    /// The row under the cursor is one signal: the plate behind the whole row and
    /// a bold label. No rail, no accent, no arrow, and a failed call keeps its own
    /// red help while it is under the cursor.
    #[test]
    fn the_selected_row_is_one_band_and_nothing_else() {
        let mut menu = Menu::open_apart(Kind::Permissions);
        menu.fill(modes("auto"));
        let lines = menu.lines(40);
        let first = &lines[0];
        assert!(first.spans.iter().all(|s| s.style.bg == Some(ink::bar())), "{first:?}");
        assert!(!first.to_string().contains('\u{2503}'), "no rail: {first:?}");
        assert!(
            first.spans.iter().any(|s| s.style.add_modifier.contains(Modifier::BOLD)),
            "the label is bold: {first:?}"
        );
        // Every other row has no plate at all.
        assert!(lines[1].spans.iter().all(|s| s.style.bg.is_none()), "{:?}", lines[1]);
        // And nothing in the menu wears the accent.
        assert!(
            lines.iter().flat_map(|l| l.spans.iter()).all(|s| s.style.fg != Some(ink::call())),
            "the accent is not a selection colour"
        );
    }

    /// A picker marks the row already in use in its own gutter, and says it in no
    /// other way: the help column belongs to the row's own facts.
    #[test]
    fn the_row_in_use_is_marked_in_the_gutter() {
        let rows = modes("bypass");
        assert_eq!(rows.len(), 4);
        let marked: Vec<&str> = rows.iter().filter(|r| r.now).map(|r| r.label.as_str()).collect();
        assert_eq!(marked, ["bypass"]);
        // The worker's own sentence about each mode, not a `· acting now`.
        assert_eq!(rows[3].hint, "never asks");
        assert!(rows.iter().all(|r| !r.hint.contains("acting now")));

        let mut menu = Menu::open_apart(Kind::Permissions);
        menu.fill(rows);
        let lines = menu.lines(40);
        let on = lines.iter().find(|l| l.to_string().contains("bypass")).unwrap();
        let off = lines.iter().find(|l| l.to_string().contains("yolo")).unwrap();
        assert!(on.to_string().starts_with('\u{25cf}'), "{on:?}");
        assert!(off.to_string().starts_with("  "), "{off:?}");
    }

    /// Four nothings, four rows. A menu still waiting on the worker draws nothing;
    /// a filter that matched nothing says which; a list that is genuinely empty
    /// says that; and a directory that could not be read says why, in the tone of
    /// something to act on.
    #[test]
    fn an_empty_menu_says_which_empty_it_is() {
        let mut waiting = Menu::open_apart(Kind::Providers);
        assert!(waiting.lines(40).is_empty(), "nothing is drawn before the first answer");
        waiting.fill(Vec::new());
        assert_eq!(waiting.lines(40)[0].to_string(), "  nothing here");
        waiting.filter = "zz".into();
        waiting.refilter();
        assert_eq!(waiting.lines(40)[0].to_string(), "  no matches");

        let mut broken = Menu::open(Kind::Dirs, 0);
        broken.error = "No such file or directory".into();
        let lines = broken.lines(40);
        assert_eq!(lines[0].to_string(), "  No such file or directory");
        assert_eq!(lines[0].spans[0].style.fg, Some(ink::warn()));
    }

    /// A menu's rows, and what choosing one writes onto the message.
    ///
    /// The host picker is the one list a worker never answers, so it is checked
    /// here: this machine is always a row, and a host's help is the `ssh` string
    /// that is the whole answer to how the conversation gets there.
    #[test]
    fn the_machines_are_this_one_first_and_the_file_after_it() {
        let list = vec![
            Host { name: "box".into(), ssh: "me@box".into(), dir: "/srv".into(), ..Host::default() },
        ];
        let rows = hosts(&list, None);
        assert_eq!(rows[0].label, "this computer");
        assert_eq!(rows[0].value, "", "the empty value is this machine");
        assert!(rows[0].now, "this machine is the one in use");
        assert_eq!(rows[1].label, "box");
        assert_eq!(rows[1].hint, "me@box", "the ssh destination, so a broken one is visible");
        assert_eq!(rows[1].value, "box");
        assert!(!rows[1].now);

        // On a host, the mark moves to it and this machine is only a destination.
        let rows = hosts(&list, Some("box"));
        assert!(!rows[0].now);
        assert!(rows[1].now);
        assert_eq!(rows[1].hint, "me@box", "the destination does not change with the mark");
    }

    /// The filter is the tail of the message, and what a menu does with it. A
    /// prefix is the best match, not merely a match: someone typing `mo` means
    /// the row that starts with it, wherever it sits in the list.
    #[test]
    fn a_prefix_beats_a_word_inside_beats_the_letters_in_order() {
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(named(&["old_model", "model", "mod.rs", "context"]));
        assert_eq!(labels(&menu), ["old_model", "model", "mod.rs", "context"]);
        menu.filter = "mo".into();
        menu.refilter();
        assert_eq!(labels(&menu), ["model", "mod.rs", "old_model"]);
        // Letters in order and nowhere else: `cxt` is nothing but context.
        menu.filter = "cxt".into();
        menu.refilter();
        assert_eq!(labels(&menu), ["context"]);
        menu.filter = "zzz".into();
        menu.refilter();
        assert!(labels(&menu).is_empty());
    }

    /// The selection wraps, and it is clamped down rather than reset when the
    /// list shrinks: a cursor that jumped to the top of its own accord would
    /// make the next enter choose the wrong row.
    #[test]
    fn the_selection_wraps_and_is_clamped_not_reset() {
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(named(&["one", "two", "three"]));
        menu.move_sel(-1);
        assert_eq!(menu.chosen().unwrap().label, "three");
        menu.move_sel(1);
        assert_eq!(menu.chosen().unwrap().label, "one");
        menu.move_sel(1);
        menu.move_sel(1);
        assert_eq!(menu.chosen().unwrap().label, "three");
        menu.filter = "t".into();
        menu.refilter();
        assert_eq!(menu.sel, 1);
        menu.filter = "three".into();
        menu.refilter();
        assert_eq!(menu.sel, 0);
    }

    /// A file filter is a path. The directory part is what the worker has to be
    /// asked for, and only the part after the last `/` names an entry.
    #[test]
    fn a_file_filter_is_a_path_and_only_its_last_part_names_a_row() {
        let mut menu = Menu::open(Kind::Files, 0);
        menu.fill(named(&["main.rs", "mod.rs"]));
        assert_eq!(menu.walked(), ("", ""));
        menu.filter = "src/main".into();
        assert_eq!(menu.walked(), ("src", "main"));
        menu.refilter();
        assert_eq!(labels(&menu), ["main.rs"]);
        menu.filter = "src/".into();
        assert_eq!(menu.walked(), ("src", ""));
        menu.refilter();
        assert_eq!(labels(&menu), ["main.rs", "mod.rs"]);
    }

    /// `/cwd`'s list: a directory anywhere on the machine. The row that
    /// finishes is the directory being read, and it carries no slash because a
    /// slash means "walk into this"; the entry above it says where walking up
    /// goes, and every row under it is a way in.
    #[test]
    fn the_directory_list_says_where_you_are_and_how_to_leave_it() {
        let reply = from_reply(
            "dirs",
            &serde_json::json!({"dir": "/home/me/work", "parent": "/home/me",
                 "error": "", "entries": [
                {"name": "src", "dir": true, "path": "/home/me/work/src"}]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Dirs);
        assert_eq!(reply.items[0], Item::new("use this folder", "/home/me/work", "/home/me/work"));
        assert_eq!(reply.items[1].value, "/home/me/", "the row above walks up");
        assert_eq!(reply.items[2].value, "/home/me/work/src/", "an entry walks in");

        // A path that is not there says why, rather than drawing an empty frame
        // that reads as an empty directory.
        let reply = from_reply(
            "dirs",
            &serde_json::json!({"dir": "/nope", "parent": "/", "entries": [],
                 "error": "No such file or directory"}),
        )
        .unwrap();
        let mut menu = Menu::open(Kind::Dirs, 0);
        menu.fill(reply.items);
        menu.error = reply.error;
        // The row a person reads says the reason, in the tone of something to act on.
        let said = menu.lines(60);
        assert_eq!(said[0].to_string(), "  No such file or directory");
        assert_eq!(said[0].spans[0].style.fg, Some(ink::warn()));
    }

    /// An absolute filter walks from the root, which is what makes `/cwd /etc`
    /// different from `/cwd etc`.
    #[test]
    fn an_absolute_filter_starts_at_the_root() {
        let mut menu = Menu::open(Kind::Dirs, 0);
        menu.filter = "/etc/".into();
        assert_eq!(menu.walked(), ("/etc", ""));
        menu.filter = "/".into();
        assert_eq!(menu.walked(), ("/", ""));
        menu.filter = "etc".into();
        assert_eq!(menu.walked(), ("", "etc"), "a bare word is still the conversation's own");
    }

    /// Every list the worker sends becomes rows, and choosing one writes the
    /// thing itself: the worker parses the finished line rather than being told.
    #[test]
    fn a_reply_becomes_rows_and_a_row_becomes_what_it_writes() {
        let reply = from_reply(
            "commands",
            &serde_json::json!({"commands": [{"name": "model", "description": "which model"}]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Commands);
        assert_eq!(reply.items, vec![Item::new("model", "which model", "/model")]);

        let reply = from_reply(
            "skills",
            &serde_json::json!({"skills": [{"name": "unslop", "description": "Cut AI tells. Always."}]}),
        )
        .unwrap();
        // Cut at the first sentence, because a row has one line for it.
        assert_eq!(reply.items, vec![Item::new("unslop", "Cut AI tells", "$unslop")]);

        let reply = from_reply(
            "files",
            &serde_json::json!({"dir": "", "entries": [
                {"name": "src", "dir": true, "path": "src"},
                {"name": "run.sh", "dir": false, "path": "run.sh"}]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Files);
        // A directory keeps its slash, so the next thing typed keeps walking.
        assert_eq!(reply.items[0].value, "src/");
        assert_eq!(reply.items[1].value, "run.sh");

        assert!(from_reply("status", &serde_json::json!({})).is_none());
    }

    /// A picker says where it is: the row already in use is marked, and the
    /// model catalog is marked for the provider it was asked of rather than for
    /// whichever one the frontend last heard about.
    #[test]
    fn a_picker_marks_the_row_it_is_already_on() {
        let reply = from_reply(
            "providers",
            &serde_json::json!({"providers": [
                {"name": "ollama", "active": true, "model": "deepseek-v4.1-flash"},
                {"name": "openai", "active": false, "model": "gpt-5"}]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Providers);
        assert_eq!(reply.items[0].value, "ollama");
        assert!(reply.items[0].now, "the provider answering is the row in use");
        assert_eq!(reply.items[0].hint, "deepseek-v4.1-flash", "the model it would run");
        assert!(!reply.items[1].now);

        let reply = from_reply(
            "models",
            &serde_json::json!({"provider": "ollama", "models": ["a", "b", "c"],
                                "active": "b", "blind": ["c"]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Models);
        // Which provider the catalog belongs to travels with it, so a choice is
        // set on the provider that was listed and not on a guess.
        assert_eq!(reply.provider, "ollama");
        assert_eq!(reply.items[1].value, "b");
        assert!(reply.items[1].now);
        assert_eq!(reply.items[2].hint, "no data found");
        assert_eq!(reply.items[0].hint, "no data found");
    }

    /// A list with headings opens on the row in use, however little room it is given.
    #[test]
    fn a_list_of_models_keeps_the_row_under_the_cursor() {
        let names: Vec<String> = (0..30).map(|n| format!("m{n}")).collect();
        let data = serde_json::json!({ "models": names, "active": "m7", "recent": ["m7", "m3"], "recommended": ["m9"], "efforts": ["low", "high"],
                                       "info": { "m7": { "window": 1_048_576, "thinks": true, "tools": true, "sees": false } } });
        let mut menu = Menu::open_apart(Kind::Models);
        menu.models.renew(Models::of(&data, "high"));
        menu.fill(from_reply("models", &data).unwrap().items);
        for down in 0..30 {
            for height in [8, 12, 20, 60] {
                let lines = menu.lines_in(80, height);
                assert!(lines.len() <= height, "{} in {height}", lines.len());
                assert!(lines.iter().any(|l| l.spans.iter().any(|s| s.style.bg == Some(ink::bar()))), "{down} down in {height}");
            }
            menu.move_sel(1);
        }
        let said: Vec<String> = menu.lines(80).iter().map(|l| l.to_string()).collect();
        assert_eq!(said[0], "Recent", "back at the top: {said:#?}");
        assert!(said[1].contains("m7") && said[1].contains("1m context  reasoning  tools"));
        assert!(said[2].contains("no data found"));
    }

    /// A fresh file menu has asked for nothing yet, so listing the root is a
    /// change even though the root's name is the empty string. Without the
    /// two being different, the first `@` opens a menu that never asks and so
    /// never fills.
    #[test]
    fn a_fresh_file_menu_has_not_asked_for_the_root_yet() {
        let menu = Menu::open(Kind::Files, 0);
        assert_eq!(menu.walked(), ("", ""));
        assert_ne!(menu.dir.as_deref(), Some(""));
    }

    /// A menu says how much of itself is off the window, which is the count a
    /// person needs and the only one: a title row with "command · 3" under nine
    /// rows of commands said a number that was already on the screen.
    #[test]
    fn a_menu_counts_only_what_it_cannot_show() {
        let mut menu = Menu::open_apart(Kind::Skills);
        menu.fill(named(&["one", "two", "three"]));
        assert_eq!(menu.lines(40).len(), 3, "a list that fits says nothing about itself");
        menu.fill(named(&["row"; ROWS + 4]));
        let lines = menu.lines(40);
        assert_eq!(lines.len(), ROWS + 1);
        assert_eq!(lines[ROWS].to_string(), "  4 more");
    }

    /// A call's row in a menu is the conversation's own head, colours and all: the
    /// mark in the colour of what happened to the call, the verb in the call's
    /// colour, and the file standing out from the way to it. Every other row in
    /// every other menu is one string in one colour, as it was.
    #[test]
    fn a_calls_row_is_drawn_in_the_colours_of_the_row_it_lists() {
        let mut log = cuacode::transcript::Transcript::default();
        for line in [
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{"action":"read","path":"src/main.rs"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"file","result":{"result":{"path":"src/main.rs","lines":10}}}}"#,
        ] {
            log.apply(&cuacode::wire::parse(line).unwrap());
        }
        let items = calls(&log);
        assert_eq!(items.len(), 1);
        // The label is the runs as one string, so what the filter reads is what
        // the screen draws.
        assert_eq!(items[0].label, "\u{2713} read(src/main.rs)");

        let mut menu = Menu::open_apart(Kind::Calls);
        menu.fill(items);
        let row = &menu.lines(60)[0];
        // Runs that share a style are drawn as one span, so a span is looked for by
        // what it says rather than by being exactly one run.
        let ink_of = |text: &str| {
            row.spans
                .iter()
                .find(|span| span.content.contains(text))
                .map(|span| span.style.fg)
                .unwrap_or_else(|| panic!("no {text} run in {row:?}"))
        };
        assert_eq!(ink_of("\u{2713}"), Some(ink::done()), "the mark of a call that ran");
        assert_eq!(ink_of("read"), Some(ink::call()), "the verb is a call's colour");
        assert_eq!(ink_of("src/"), Some(ink::faint()), "the way there is fainter");
        assert_eq!(ink_of("main.rs"), Some(ink::text()), "the file is the bright part");
        assert_eq!(ink_of("lines"), Some(ink::done()), "the help carries the mark's tone");
    }

    /// A call that failed says so in its help as well as in its mark. One grey help
    /// line for every outcome is what made a list of calls read as one colour, and
    /// the red one is the row a person opens.
    #[test]
    fn a_failed_calls_help_is_red_like_its_mark() {
        let mut log = cuacode::transcript::Transcript::default();
        for line in [
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"nope"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":127,"stderr":"zsh: command not found: nope\n"}}}}"#,
        ] {
            log.apply(&cuacode::wire::parse(line).unwrap());
        }
        let items = calls(&log);
        let mut menu = Menu::open_apart(Kind::Calls);
        menu.fill(items);
        let row = &menu.lines(60)[0];
        let red: Vec<&str> = row
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(ink::failed()))
            .map(|span| span.content.as_ref())
            .collect();
        // The cross, the whole `shell(...)` head, and the message it came back with.
        assert!(red.iter().any(|s| s.contains('\u{2717}')), "the mark: {row:?}");
        assert!(!red.contains(&"shell"), "the verb is the accent, not the state: {row:?}");
        assert!(red.iter().any(|s| s.contains("command not found")), "the help: {row:?}");
        let verb = row.spans.iter().find(|span| span.content.as_ref() == "shell").expect("the verb");
        assert_eq!(verb.style.fg, Some(ink::call()), "and the accent is what it wears");
    }

    /// A conversation on disk becomes a row: its name, when it was last touched
    /// and where it lives, with the one already open marked.
    #[test]
    fn a_session_row_reads_as_a_conversation() {
        let reply = from_reply(
            "sessions",
            &serde_json::json!({"active": "20261003-083142-b1ea", "sessions": [
                {"id": "20261003-085129-b013", "title": "add spacing before text output",
                 "updated": "2026-10-03T08:54:37+00:00", "cwd": "/home/dev/Work/021026-cuacode-rs"},
                {"id": "20261003-083142-b1ea", "title": "",
                 "updated": "2026-10-03T08:31:42+00:00", "cwd": "/tmp"}]}),
        )
        .unwrap();
        assert_eq!(reply.kind, Kind::Sessions);
        assert_eq!(reply.items[0].label, "add spacing before text output");
        assert_eq!(reply.items[0].value, "20261003-085129-b013");
        assert!(reply.items[0].hint.contains("10-03 08:54"), "{}", reply.items[0].hint);
        assert!(reply.items[0].hint.contains("021026-cuacode-rs"), "{}", reply.items[0].hint);
        // Unnamed shows its own id, which is the truth about it.
        assert_eq!(reply.items[1].label, "20261003-083142-b1ea");
        assert!(reply.items[1].now, "the conversation that is open");
        assert!(!reply.items[0].now);
        // Two facts in one column, two spaces apart and no middot between them.
        assert_eq!(reply.items[0].hint, "10-03 08:54  021026-cuacode-rs");
        // A stamp that is not a stamp leaves no room for invention.
        assert_eq!(stamp("whenever"), "");
    }

    /// The keys are shown only where enter and tab differ.
    #[test]
    fn a_list_of_settings_says_who_each_key_is_for() {
        let says = |mut menu: Menu| {
            menu.fill(named(&["a", "b"]));
            menu.lines(80).iter().any(|l| l.to_string().contains(KEYS))
        };
        for kind in [Kind::Providers, Kind::Models, Kind::Permissions] {
            assert!(says(Menu::open_apart(kind)), "{kind:?}");
        }
        assert!(!says(Menu::open_apart(Kind::Sessions)) && !says(Menu::open(Kind::Commands, 0)));
        let snap = Snapshot { model: "m".into(), own: vec!["model".into()], ..Snapshot::default() };
        let mut item = Item::new("model", "", "/model");
        value(&mut item, &Now::of(Some(&snap)));
        assert_eq!(item.hint, "m, this chat only");
    }

    /// A picker's filter is its own. Typing at one must not put characters on
    /// the message, which is a line the user never gave it.
    #[test]
    fn a_picker_filters_without_writing_on_the_line() {
        assert!(Menu::open(Kind::Skills, 4).on_line());
        assert!(!Menu::open_apart(Kind::Sessions).on_line());
    }

    /// A path typed into a conversation picker is not a filter: it is where the new
    /// conversation would stand, so its row survives the filter it typed, at the top.
    #[test]
    fn a_typed_path_is_a_row_the_filter_cannot_remove() {
        let mut menu = Menu::open_apart(Kind::Sessions);
        menu.fill(sessions("/home/me", named(&["an older one"])));
        menu.filter = "/home/me/deep".into();
        menu.refilter();
        let chosen = menu.chosen().expect("the typed path is a row");
        assert_eq!(chosen.value, NEW_IN);
        assert_eq!(chosen.label, "new chat here");
        assert_eq!(chosen.hint, "/home/me/deep", "the path is the column beside it");
        // And the filter still filters everything else.
        assert_eq!(menu.shown.len(), 1);
    }

    /// A menu never draws taller than it was told to, whatever the list holds, and
    /// it says how much of the list is off the window rather than leaving the
    /// reader to scroll to the end to measure it.
    #[test]
    fn a_long_list_is_windowed_over_the_selection() {
        let mut menu = Menu::open_apart(Kind::Skills);
        menu.fill(named(&["row"; 30]));
        let lines = menu.lines(40);
        assert_eq!(lines.len(), ROWS + 1, "the window, and the row that counts the rest");
        assert_eq!(lines[ROWS].to_string(), format!("  {} more", 30 - ROWS));
        for _ in 0..20 {
            menu.move_sel(1);
        }
        assert_eq!(menu.sel, 20);
        let scrolled = menu.lines(40);
        assert_eq!(scrolled.len(), ROWS + 2, "a row on each side of the window");
        assert_eq!(scrolled[0].to_string(), "  13 above", "the rows behind the window");
        assert_eq!(scrolled[ROWS + 1].to_string(), "  9 more", "and the ones after it");
        // The row under the cursor is in the window, not scrolled off it.
        assert!(
            menu.lines(40).iter().any(|l| l.spans.iter().any(|s| s.style.bg == Some(ink::bar()))),
            "the row under the cursor is not marked"
        );
        // A list that fits says nothing about itself.
        let mut short = Menu::open_apart(Kind::Skills);
        short.fill(named(&["one", "two"]));
        assert_eq!(short.lines(40).len(), 2);
    }

    /// The `/` menu draws all of itself: three names and eleven commands, so no
    /// command is a name you have to remember. Every other menu is a window.
    #[test]
    fn the_slash_menu_shows_its_whole_self_and_the_others_do_not() {
        let items = ["provider", "model", "vision", "effort", "cwd", "compact", "context", "usage", "version"]
            .iter()
            .map(|name| Item::new(*name, "", format!("/{name}")))
            .collect();
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(with_local(items, &Now::default()));
        let lines = menu.lines(68);
        assert_eq!(lines.len(), ROWS_ALL, "three names and eleven commands: {lines:?}");
        for name in ["Settings", "Actions", "Info"] {
            assert!(lines.iter().any(|l| l.to_string() == name), "no {name} name");
        }
        // Filtering drops the names and the window: it is one list of matches.
        menu.filter = "e".into();
        menu.refilter();
        assert!(menu.lines(68).iter().all(|l| l.to_string() != "Settings"));
    }

    /// 80 columns is the size that must hold. The popup is `min(68, pane - 4)`,
    /// which is 68 there, and no row is wider than it, no hint is dropped and no
    /// label loses a glyph it needed.
    #[test]
    fn a_menu_is_drawn_whole_at_eighty_columns() {
        let now = Now {
            provider: "ollama".into(),
            model: "deepseek-v4.1-flash".into(),
            effort: "max".into(),
            mode: "ask".into(),
            used: 12_400,
            max: 200_000,
            compacting: String::new(),
            cwd: "/Users/me/work/021026-cuacode-rs".into(),
        };
        let items = ["provider", "model", "vision", "effort", "cwd", "compact", "context", "usage", "version"]
            .iter()
            .map(|name| Item::new(*name, "the line that describes it when there is no value", format!("/{name}")))
            .collect();
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(with_local(items, &now));
        let lines = menu.lines(68);
        for line in &lines {
            assert!(line.width() <= 68, "{} cells: {line:?}", line.width());
        }
        let said: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let row = said.iter().find(|l| l.contains("permissions")).unwrap();
        assert!(row.contains("ask"), "the mode in use is on its row: {row:?}");
        let row = said.iter().find(|l| l.contains("context")).unwrap();
        assert!(row.contains("12k of 200k"), "{row:?}");
        let row = said.iter().find(|l| l.contains("cwd")).unwrap();
        assert!(row.contains("021026-cuacode-rs"), "the leaf survives: {row:?}");
        assert!(!said.iter().any(|l| l.contains('\u{2026}')), "nothing at 80 had to be cut");
    }

    /// A path is shortened from the head, because the leaf is the part that names
    /// the directory: a clip that keeps the head turns where you are into a row
    /// that no longer says it.
    #[test]
    fn a_long_path_keeps_its_leaf() {
        let long = "/Users/somebody/documents/work/021026-cuacode-rs";
        let short = tail_path(long, 20);
        assert!(short.starts_with('\u{2026}'), "{short}");
        assert!(short.ends_with("021026-cuacode-rs"), "{short}");
        assert!(columns(&short) <= 20, "{short} is {} cells", columns(&short));
        assert_eq!(tail_path("/tmp", 40), "/tmp", "a path that fits is not touched");
        assert_eq!(tail_path("", 40), "");
    }

    /// The `/` menu as it is drawn, in cells, for a person reading a report rather
    /// than a terminal. The band under the cursor is its background, which a
    /// character grid cannot show, so the row is also marked here.
    ///
    ///   cargo test -p cuacode-quik -- --ignored --nocapture show_the_slash_menu
    #[test]
    #[ignore]
    fn show_the_slash_menu() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::widgets::Paragraph;

        let now = Now {
            provider: "ollama".into(),
            model: "deepseek-v4.1-flash".into(),
            effort: "max".into(),
            mode: "ask".into(),
            used: 12_400,
            max: 200_000,
            compacting: String::new(),
            cwd: "/Users/boaz/documents/work/021026-cuacode-rs".into(),
        };
        let items = [
            ("provider", "which provider answers, from here on"),
            ("model", "which model that provider runs"),
            ("vision", "which provider looks at pictures"),
            ("effort", "how hard it thinks: off low medium high max"),
            ("cwd", "where the next conversation stands"),
            ("compact", "compact the conversation now, or set the size it compacts at"),
            ("context", "how much of the window the conversation fills"),
            ("usage", "what this and every other session has cost"),
            ("version", "which build of cuacode this worker is running"),
        ]
        .iter()
        .map(|(name, said)| Item::new(*name, *said, format!("/{name}")))
        .collect();
        let mut menu = Menu::open(Kind::Commands, 0);
        menu.fill(with_local(items, &now));
        // The cursor on `model`, so the band is not the first row.
        menu.move_sel(1);
        // The popup at 80 columns, and at the narrower end of what a pane gives it:
        // min(68, pane - 4), so 36 at forty columns.
        for (w, h) in [(68usize, 16usize), (36, 16)] {
            println!("\n===== {w} cells =====");
            let mut term = Terminal::new(TestBackend::new(w as u16, h as u16)).unwrap();
            term.draw(|f| {
                f.render_widget(Paragraph::new(menu.lines(w)), f.area());
            })
            .unwrap();
            let buf = term.backend().buffer();
            for y in 0..h {
                let row: String = (0..w).map(|x| buf[(x as u16, y as u16)].symbol()).collect();
                let band = (0..w).any(|x| buf[(x as u16, y as u16)].bg == Color::Rgb(0x3d, 0x3d, 0x3d));
                println!("{}|{}", if band { '>' } else { ' ' }, row);
            }
        }
    }
}
