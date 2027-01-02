//! The rows of a conversation as turns, with the work between two answers on one line:
//! "Searched for files, thought for 3s, read 6 files".
//!
//! Draws nothing and holds nothing. It reads a [`Transcript`] and says what belongs
//! together and in what words, so the line in the chat and the line that says what is
//! running now cannot disagree about what a call is called.

use std::path::Path;

use serde_json::Value;

use crate::transcript::{End, Fact, How, Outcome, Row, Transcript};
use crate::wire::Compacted;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Think,
    Read,
    Grep,
    Glob,
    Web,
    Fetch,
    List,
    Run,
    Edit,
    Write,
    Delete,
    Move,
    Undo,
    Mkdir,
    Agent,
    /// Looking at the screen, or at the window of the app that is the target.
    Look,
    /// Working in an app's window.
    Use,
    /// Starting an app, or bringing it up.
    Open,
    /// Drawing over an app's window, for the person.
    Show,
    Ask,
    /// Any other tool. Its name is the step's target, and `own` has the words for it.
    Other,
}

/// One thing that was done. `row` is where it is in the transcript, which stays good
/// for as long as the conversation is open: rows are only ever added.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub row: usize,
    pub kind: Kind,
    /// What it was done to, whole: a path, a command, a pattern. For a thought, the name
    /// the worker's small model gave the work that came of it, or nothing.
    pub target: String,
    pub secs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// The model's own words.
    Text(usize),
    /// A message typed into the turn while it ran.
    Said(usize),
    /// One quiet line.
    Steps(Vec<Step>),
    /// A call with a line of its own: a change to a file, a failure, a refusal.
    Call(Step),
    /// Changes to one file, one after another, which are read as one change.
    Edits(Vec<Step>),
    /// A notice, a peer's message, an error.
    Other(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// `None` for a turn nobody here typed, and for rows that belong to no turn.
    pub user: Option<usize>,
    /// Its first row, not counting a message it took from the turn before.
    pub from: usize,
    pub blocks: Vec<Block>,
    pub end: Option<End>,
    /// Calls that ran. One that was refused or never started did not.
    pub tools: usize,
}

/// What a piece of a line is, for whoever colours it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Added,
    Removed,
    Failed,
}

/// The whole conversation, oldest turn first.
pub fn turns(log: &Transcript) -> Vec<Turn> {
    turns_from(log, 0)
}

/// The turns from this row on, for a caller that only wants the end of it.
pub fn turns_from(log: &Transcript, row: usize) -> Vec<Turn> {
    let mut out = Vec::new();
    let mut at = row;
    for span in log.spans().iter().filter(|s| s.from >= row) {
        // Rows between two turns are a command's answer or a notice. They are said
        // where they happened, under neither.
        if span.from > at {
            out.push(turn(log, at, span.from, None, None));
        }
        let until = span.until.unwrap_or(log.rows.len());
        out.push(turn(log, span.from, until, span.user, span.end));
        at = until;
    }
    if at < log.rows.len() {
        out.push(turn(log, at, log.rows.len(), None, None));
    }
    out.retain(|t| t.user.is_some() || !t.blocks.is_empty() || t.end.is_some());
    out
}

fn turn(log: &Transcript, from: usize, until: usize, user: Option<usize>, end: Option<End>) -> Turn {
    let mut blocks = Vec::new();
    let mut open: Vec<Step> = Vec::new();
    let mut tools = 0;
    // The thought being written now is the one line the chat shows live, so it is not
    // yet one of the things that were done.
    let writing = log.running().and_then(|_| log.open_row());
    for row in from..until {
        if Some(row) == user {
            continue;
        }
        match &log.rows[row] {
            // A message typed into this turn that the turn never read is the next
            // turn's own, and is drawn there.
            Row::User { .. } if !log.said_mid_turn(row) => {}
            Row::User { .. } => {
                close(&mut blocks, &mut open);
                blocks.push(Block::Said(row));
            }
            Row::Content { text, .. } if text.trim().is_empty() => {}
            Row::Content { .. } => {
                close(&mut blocks, &mut open);
                blocks.push(Block::Text(row));
            }
            Row::Thinking { text, name, .. } => {
                if Some(row) != writing && !text.trim().is_empty() {
                    let secs = log.thought_secs(row);
                    open.push(Step { row, kind: Kind::Think, target: name.clone().unwrap_or_default(), secs });
                }
            }
            Row::Tool { result: None, .. } => {}
            Row::Tool { name, call, .. } => {
                let (kind, target) = read_call(name, call);
                let step = Step { row, kind, target, secs: None };
                let fact = log.fact(row);
                let outcome = fact.map_or(&Outcome::Ok, |f| &f.outcome);
                if !matches!(outcome, Outcome::NeverRan | Outcome::Refused) {
                    tools += 1;
                }
                let own = *outcome != Outcome::Ok
                    || matches!(
                        kind,
                        Kind::Edit | Kind::Write | Kind::Delete | Kind::Move | Kind::Undo | Kind::Mkdir
                    );
                if *outcome == Outcome::NeverRan || fact.is_some_and(|f| f.unchanged) {
                    continue;
                }
                if own {
                    close(&mut blocks, &mut open);
                    let again = |s: &Step| *outcome == Outcome::Ok && kind == Kind::Edit && s.kind == kind && s.target == step.target
                        && log.fact(s.row).is_none_or(|f| f.outcome == Outcome::Ok);
                    let block = match blocks.pop() {
                        Some(Block::Edits(all)) if again(&all[0]) => Block::Edits([all, vec![step]].concat()),
                        Some(Block::Call(first)) if again(&first) => Block::Edits(vec![first, step]),
                        last => {
                            blocks.extend(last);
                            Block::Call(step)
                        }
                    };
                    blocks.push(block);
                } else {
                    open.push(step);
                }
            }
            Row::Notice { .. } | Row::Peer { .. } | Row::Error(_) => {
                close(&mut blocks, &mut open);
                blocks.push(Block::Other(row));
            }
        }
    }
    close(&mut blocks, &mut open);
    Turn { user, from, blocks, end, tools }
}

/// Put the steps gathered so far on a line. A thought between two changes is no news of its
/// own, so its time goes on the line above them, or on one put there for it.
fn close(blocks: &mut Vec<Block>, open: &mut Vec<Step>) {
    if open.is_empty() {
        return;
    }
    let steps = std::mem::take(open);
    let work = |b: &Block| matches!(b, Block::Steps(_) | Block::Call(_) | Block::Edits(_));
    let run = blocks.iter().rposition(|b| !work(b)).map_or(0, |at| at + 1);
    if steps.iter().any(|s| s.kind != Kind::Think) {
        blocks.push(Block::Steps(steps));
    } else if let Some(Block::Steps(above)) = blocks[run..].iter_mut().rfind(|b| matches!(b, Block::Steps(_))) {
        above.extend(steps);
    } else {
        blocks.insert(run, Block::Steps(steps));
    }
}

/// What a call is and what it is on.
pub fn read_call(name: &str, call: &Value) -> (Kind, String) {
    let arg = |key: &str| call.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string();
    match name {
        "file" => match arg("action").as_str() {
            "read" => (Kind::Read, arg("path")),
            "grep" => (Kind::Grep, arg("pattern")),
            "glob" => (Kind::Glob, arg("pattern")),
            "ls" => (Kind::List, arg("path")),
            "edit" => (Kind::Edit, arg("path")),
            "write" => (Kind::Write, arg("path")),
            "delete" => (Kind::Delete, arg("path")),
            "move" => (Kind::Move, arg("path")),
            "undo" => (Kind::Undo, arg("path")),
            "mkdir" => (Kind::Mkdir, arg("path")),
            _ => (Kind::Other, name.into()),
        },
        "shell" => (Kind::Run, command(&arg("command")).to_string()),
        "WebSearch" => (Kind::Web, arg("query")),
        "WebFetch" => (Kind::Fetch, host(&arg("url")).to_string()),
        "agent" | "workflow" => (Kind::Agent, String::new()),
        "look" => (Kind::Look, arg("app")),
        "act" => (Kind::Use, arg("app")),
        "show" => (Kind::Show, arg("app")),
        "screenshot" | "describe_image" => (Kind::Look, String::new()),
        "ask_user" => (Kind::Ask, String::new()),
        "app_open" => (Kind::Open, file_name(&arg("app"), false).trim_end_matches(".app").to_string()),
        // One line for both ways of looking.
        "child" if arg("action") == "list" => (Kind::Other, "child status".into()),
        // By its server. The mark keeps one called `memory` apart from the tool.
        "mcp" if arg("action") == "call" && !arg("server").is_empty() => (Kind::Other, format!("{} (MCP)", arg("server"))),
        _ => {
            let doing = format!("{name} {}", arg("action"));
            (Kind::Other, if own(&doing).is_some() { doing } else { name.into() })
        }
    }
}

/// The wording of a tool that is said by what it does, and not by its name: doing it, having
/// done it, failing to, and having done it `#` times. By the tool, and by its action where it
/// has some.
fn own(tool: &str) -> Option<[&'static str; 4]> {
    Some(match tool {
        "app_list" => ["Checking your apps", "checked your apps", "check your apps", "checked your apps # times"],
        "memory list" => ["Looking through memories", "looked through memories", "look through memories", "looked through memories # times"],
        "memory search" => ["Searching memories", "searched memories", "search memories", "searched memories # times"],
        "memory load" => ["Reading a memory", "read a memory", "read a memory", "read # memories"],
        "memory write" => ["Saving a memory", "saved a memory", "save a memory", "saved # memories"],
        "memory delete" => ["Deleting a memory", "deleted a memory", "delete a memory", "deleted # memories"],
        "memory session" => ["Reading an earlier chat", "read an earlier chat", "read an earlier chat", "read earlier chats # times"],
        "memory rename_session" => ["Renaming the chat", "renamed the chat", "rename the chat", "renamed the chat # times"],
        "history" => ["Reading an earlier part of the chat", "read an earlier part of the chat", "read an earlier part of the chat", "read earlier parts of the chat # times"],
        "skill" => ["Loading a skill", "loaded a skill", "load a skill", "loaded # skills"],
        "photos" => ["Looking at pictures", "looked at pictures", "look at pictures", "looked at pictures # times"],
        "child spawn" => ["Starting a subagent", "started a subagent", "start a subagent", "started # subagents"],
        "child send" => ["Writing to a subagent", "wrote to a subagent", "write to a subagent", "wrote to subagents # times"],
        "child status" => ["Checking on the subagents", "checked on the subagents", "check on the subagents", "checked on the subagents # times"],
        "child answer" => ["Answering a subagent", "answered a subagent", "answer a subagent", "answered subagents # times"],
        "child cancel" => ["Stopping a subagent", "stopped a subagent", "stop a subagent", "stopped # subagents"],
        "roster init" => ["Checking which agents are running", "checked which agents are running", "check which agents are running", "checked which agents are running # times"],
        "roster message" => ["Messaging an agent", "messaged an agent", "message an agent", "sent # messages to agents"],
        "todo plan" => ["Making a plan", "made a plan", "make a plan", "made a plan # times"],
        "todo list" => ["Checking the plan", "checked the plan", "check the plan", "checked the plan # times"],
        "todo clear" => ["Clearing the plan", "cleared the plan", "clear the plan", "cleared the plan # times"],
        "todo add" | "todo start" | "todo done" | "todo drop" | "todo note" => ["Updating the plan", "updated the plan", "update the plan", "updated the plan # times"],
        "background list" => ["Checking background jobs", "checked background jobs", "check background jobs", "checked background jobs # times"],
        "background output" => ["Checking output of backgrounded task", "checked output of backgrounded task", "check output of backgrounded task", "checked output of backgrounded task # times"],
        "background wait" => ["Waiting for a background job", "waited for a background job", "wait for a background job", "waited for background jobs # times"],
        "background kill" => ["Stopping a background job", "stopped a background job", "stop a background job", "stopped # background jobs"],
        "mcp list" => ["Checking the MCP servers", "checked the MCP servers", "check the MCP servers", "checked the MCP servers # times"],
        "mcp load" => ["Starting an MCP server", "started an MCP server", "start an MCP server", "started # MCP servers"],
        "mcp stop" => ["Stopping an MCP server", "stopped an MCP server", "stop an MCP server", "stopped # MCP servers"],
        "wait" => ["Waiting", "waited", "wait", "waited # times"],
        "click" => ["Clicking", "clicked", "click", "clicked # times"],
        "scroll" => ["Scrolling", "scrolled", "scroll", "scrolled # times"],
        "type_text" => ["Typing", "typed", "type", "typed # times"],
        "key" => ["Pressing a key", "pressed a key", "press a key", "pressed # keys"],
        "mouse_move" => ["Moving the mouse", "moved the mouse", "move the mouse", "moved the mouse # times"],
        _ => return None,
    })
}

/// The part of a command that says what it does. Models open with where it runs and what
/// a few names stand for, `cd somewhere &&` and `N=/a/long/path;`, and that is not it.
fn command(text: &str) -> &str {
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines().map(past_setup).find(|l| !l.is_empty()).or_else(|| lines().next()).unwrap_or("")
}

fn past_setup(line: &str) -> &str {
    let mut rest = line;
    loop {
        let named = rest.strip_prefix("export ").unwrap_or(rest).trim_start();
        let name = named.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(named.len());
        let end = if name > 0 && named[name..].starts_with('=') {
            // To the end of the value. What follows it on the same line is the command.
            named.len() - statement(&named[name..], true).len()
        } else if rest.starts_with("cd ") || rest.starts_with("set ") {
            rest.len() - statement(rest, false).len()
        } else {
            return rest;
        };
        let after = if name > 0 && named[name..].starts_with('=') { &named[end..] } else { &rest[end..] };
        let after = after.trim_start();
        rest = after.strip_prefix("&&").or_else(|| after.strip_prefix(';')).unwrap_or(after).trim_start();
    }
}

/// What is left of a line after its first statement, or after its first word: quotes and
/// brackets are gone through whole.
fn statement(line: &str, word: bool) -> &str {
    let (mut quote, mut deep) = (None, 0);
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(') => deep += 1,
            (None, ')') => deep -= 1,
            (None, ';') if deep == 0 => return &line[at..],
            (None, '&') if deep == 0 && line[at..].starts_with("&&") => return &line[at..],
            (None, c) if word && deep == 0 && c.is_whitespace() => return &line[at..],
            _ => {}
        }
    }
    ""
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// The wording of one kind: doing it, having done it, and failing to.
///
/// The one table. The first column is the pill's, the second the chat's, the third
/// follows "Could not".
fn words(kind: Kind, target: &str) -> (&'static str, &'static str, &'static str) {
    if kind == Kind::Other && let Some([doing, did, could, _]) = own(target) {
        return (doing, did, could);
    }
    match kind {
        Kind::Open => ("Opening", "opened", "open"),
        Kind::Think => ("Thinking", "thought", "think"),
        Kind::Read => ("Reading", "read", "read"),
        Kind::Grep => ("Searching for", "searched for", "search for"),
        Kind::Glob => ("Searching for files", "searched for files", "search for files"),
        Kind::Web => ("Searching the web for", "searched the web for", "search the web for"),
        Kind::Fetch => ("Reading", "read", "read"),
        Kind::List => ("Looking in", "looked in", "look in"),
        Kind::Run => ("Running", "ran", "run"),
        Kind::Edit => ("Editing", "edited", "edit"),
        Kind::Write => ("Writing", "edited", "write"),
        Kind::Delete => ("Deleting", "deleted", "delete"),
        Kind::Move => ("Moving", "moved", "move"),
        Kind::Undo => ("Undoing the last change to", "undid the last change to", "undo the last change to"),
        Kind::Mkdir => ("Making the folder", "made the folder", "make the folder"),
        Kind::Agent => ("Running an agent", "ran an agent", "run an agent"),
        Kind::Look => ("Looking at", "looked at", "look at"),
        Kind::Use => ("Using", "used", "use"),
        Kind::Show => ("Showing you something", "showed you something", "show you something"),
        Kind::Ask => ("Asking you a question", "asked you a question", "ask you a question"),
        Kind::Other => ("Using", "used", "use"),
    }
}

/// A run of the same kind, once there are too many to name.
fn counted(kind: Kind, n: usize, target: &str) -> String {
    if kind == Kind::Other && let Some([.., many]) = own(target) {
        return many.replace('#', &n.to_string());
    }
    match kind {
        Kind::Open => format!("opened {n} apps"),
        Kind::Read => format!("read {n} files"),
        Kind::Grep => format!("searched {n} times"),
        Kind::Glob => format!("searched for files {n} times"),
        Kind::Web => format!("searched the web {n} times"),
        Kind::Fetch => format!("read {n} pages"),
        Kind::List => format!("looked in {n} folders"),
        Kind::Run => format!("ran {n} commands"),
        Kind::Agent => format!("ran {n} agents"),
        Kind::Ask => format!("asked you {n} questions"),
        _ => format!("{} {} {n} times", words(kind, target).1, object(kind, target, false)),
    }
}

/// How long a target may be inside a line that carries others.
const TARGET_MAX: usize = 48;

/// A target as a line names it: a path by its file, a search in quotes.
fn object(kind: Kind, target: &str, parent: bool) -> String {
    let cut = |text: &str| {
        let line = text.lines().next().unwrap_or("");
        match line.chars().count() > TARGET_MAX {
            true => format!("{}...", line.chars().take(TARGET_MAX - 3).collect::<String>().trim_end()),
            false => line.to_string(),
        }
    };
    match kind {
        Kind::Grep | Kind::Web => format!("\"{}\"", cut(target)),
        Kind::Glob | Kind::Agent | Kind::Ask | Kind::Think => String::new(),
        Kind::Look if target.is_empty() => "the screen".into(),
        Kind::Other if own(target).is_some() => String::new(),
        Kind::Use | Kind::Open if target.is_empty() => "an app".into(),
        Kind::Show if target.is_empty() => "on the screen".into(),
        Kind::Show => format!("in {}", cut(target)),
        Kind::List => format!("{}/", file_name(target, parent).trim_end_matches('/')),
        Kind::Run | Kind::Fetch | Kind::Look | Kind::Use | Kind::Open | Kind::Other => cut(target),
        _ => file_name(target, parent),
    }
}

/// The last part of a path, or the last two when one is not enough to tell it apart.
fn file_name(path: &str, parent: bool) -> String {
    let path = path.trim_end_matches('/');
    let parts: Vec<&str> = path.rsplit(['/', '\\']).take(if parent { 2 } else { 1 }).collect();
    match parts[..] {
        [""] | ["."] => "the project".into(),
        [name] => name.into(),
        [name, above] => format!("{above}/{name}"),
        _ => path.into(),
    }
}

fn phrase(verb: &str, object: &str) -> String {
    if object.is_empty() { verb.into() } else { format!("{verb} {object}") }
}

fn thought(secs: Option<f64>) -> String {
    match secs {
        Some(s) => format!("thought for {}", clock(s)),
        None => "thought".into(),
    }
}

/// What a stretch of work is called: the newest name in it that something was done under,
/// or else the newest there is.
pub fn name(steps: &[Step]) -> Option<&str> {
    let named = |s: &&Step| s.kind == Kind::Think && !s.target.is_empty();
    let done = steps.iter().rposition(|s| s.kind != Kind::Think).unwrap_or(0);
    steps[..done].iter().rev().find(named).or_else(|| steps.iter().rev().find(named)).map(|s| s.target.as_str())
}

/// What was mostly done in it.
pub fn mostly(steps: &[Step]) -> Kind {
    let many = |kind: Kind| steps.iter().filter(|s| s.kind == kind).count();
    steps.iter().map(|s| s.kind).filter(|&k| k != Kind::Think).rev().max_by_key(|&k| many(k)).unwrap_or(Kind::Think)
}

/// What goes after a name: `6 files, 2 searches, used Calculator 3 times, thought for 3s`.
/// What there is no noun for is said as it is without a name.
pub fn tally(steps: &[Step], room: usize) -> String {
    struct Part<'a> {
        one: &'static str,
        many: &'static str,
        of: Vec<&'a Step>,
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut seen: Vec<(Kind, &str)> = Vec::new();
    let same_app = |a: &Step, b: &Step| a.target.eq_ignore_ascii_case(&b.target);
    for step in steps {
        if matches!(step.kind, Kind::Read | Kind::List | Kind::Fetch) {
            if seen.contains(&(step.kind, step.target.as_str())) {
                continue;
            }
            seen.push((step.kind, &step.target));
        }
        let (one, many) = match step.kind {
            Kind::Think => continue,
            Kind::Read => ("file", "files"),
            Kind::Grep | Kind::Glob => ("search", "searches"),
            Kind::Web => ("web search", "web searches"),
            Kind::Fetch => ("page", "pages"),
            Kind::List => ("folder", "folders"),
            Kind::Run => ("command", "commands"),
            Kind::Agent => ("agent", "agents"),
            Kind::Ask => ("question", "questions"),
            _ => ("", ""),
        };
        let alike = |p: &Part| if one.is_empty() { p.of[0].kind == step.kind && (!named_alone(step.kind) || same_app(p.of[0], step)) } else { p.one == one };
        match parts.iter_mut().find(|p| alike(p)) {
            Some(part) => part.of.push(step),
            None => parts.push(Part { one, many, of: vec![step] }),
        }
    }
    let mut out: Vec<(Kind, String)> = parts
        .iter()
        .map(|p| {
            let said = match p.of.len() {
                _ if p.one.is_empty() => group(&p.of, steps),
                1 => format!("1 {}", p.one),
                n => format!("{n} {}", p.many),
            };
            (p.of[0].kind, said)
        })
        .collect();
    let thoughts: Vec<&Step> = steps.iter().filter(|s| s.kind == Kind::Think && s.secs.is_some()).collect();
    if !thoughts.is_empty() {
        out.push((Kind::Think, group(&thoughts, steps)));
    }
    fit(out, room)
}

/// The parts of a line, as many as there is room for. Some of them are left out where it is
/// not enough, and never half of a word: the time that was thought goes first, then the looks
/// at an app that was used, then the lookups, then the opening of it, then the rest from the end.
fn fit(mut parts: Vec<(Kind, String)>, room: usize) -> String {
    loop {
        let line = joined(&parts);
        if parts.len() < 2 || line.chars().count() <= room {
            return line;
        }
        let last = |kind: Kind| parts.iter().rposition(|(k, _)| *k == kind);
        let used = |kind: Kind| last(kind).filter(|_| last(Kind::Use).is_some());
        parts.remove(last(Kind::Think).or(used(Kind::Look)).or(last(Kind::Other)).or(used(Kind::Open)).unwrap_or(parts.len() - 1));
    }
}

/// An app that was opened and then used is named once: `opened Calculator, used it 3 times`.
fn joined(parts: &[(Kind, String)]) -> String {
    let mut out = String::new();
    for (n, (kind, said)) in parts.iter().enumerate() {
        let opened = n.checked_sub(1).map(|n| &parts[n]).filter(|(k, _)| (*k, *kind) == (Kind::Open, Kind::Use)).and_then(|(_, before)| before.strip_prefix("opened "));
        let rest = opened.and_then(|app| said.strip_prefix("used ")?.strip_prefix(app)).filter(|rest| rest.is_empty() || rest.starts_with(' '));
        out.push_str(if n > 0 { ", " } else { "" });
        match rest {
            Some(rest) => out.push_str(&format!("used it{rest}")),
            None => out.push_str(said),
        }
    }
    out
}

/// What kind of thing is running.
pub fn kind_now(log: &Transcript) -> Option<Kind> {
    let Row::Tool { name, call, .. } = &log.rows[log.calling()?.0] else { return None };
    Some(read_call(name, call).0)
}

/// The running call as a step, and the words for it in an opened line. A command is written
/// out in full, the way `detail` writes it once it has run.
pub fn running(log: &Transcript) -> Option<(Step, String)> {
    let (row, n, of) = log.calling()?;
    let Row::Tool { name, call, .. } = &log.rows[row] else { return None };
    let (kind, target) = read_call(name, call);
    let object = match kind {
        Kind::Run => target.clone(),
        Kind::Glob => format!("\"{target}\""),
        Kind::Read | Kind::List => tidy(&target),
        _ => object(kind, &target, false),
    };
    let verb = if kind == Kind::Glob { "Searching for" } else { words(kind, &target).0 };
    let said = phrase(verb, &object);
    let said = if of > 1 { format!("{said} ({n} of {of})") } else { said };
    Some((Step { row, kind, target, secs: None }, said))
}

/// What is running, for the pill: `Reading hello.sh (2 of 3)`. A command goes by what the
/// step is called, once that is known.
pub fn now(log: &Transcript) -> Option<String> {
    let (row, n, of) = log.calling()?;
    let Row::Tool { name, call, .. } = &log.rows[row] else { return None };
    let (kind, target) = read_call(name, call);
    let title = step_name(log, row).filter(|_| kind == Kind::Run);
    let said = title.unwrap_or_else(|| phrase(words(kind, &target).0, &object(kind, &target, false)));
    Some(if of > 1 { format!("{said} ({n} of {of})") } else { said })
}

/// The same for a call that is in no transcript here.
pub fn doing(name: &str, call: &Value) -> String {
    let (kind, target) = read_call(name, call);
    phrase(words(kind, &target).0, &object(kind, &target, false))
}

/// The same as something that is still to be done: `run npm test`.
pub fn to_do(name: &str, call: &Value) -> String {
    let (kind, target) = read_call(name, call);
    phrase(words(kind, &target).2, &object(kind, &target, false))
}

/// What is going on between two calls, while there is a window being worked in.
pub fn using(app: &str) -> String {
    phrase(words(Kind::Use, app).0, &object(Kind::Use, app, false))
}

/// What the worker called the step this call is in. The name is on the thought before it.
fn step_name(log: &Transcript, row: usize) -> Option<String> {
    let before = log.rows[..row].iter().rev().find(|row| !matches!(row, Row::Tool { .. }))?;
    if let Row::Thinking { name, .. } = before { name.clone() } else { None }
}

/// The one line a stretch of work is. Kinds come in the order they were first used,
/// and one or two of a kind are named where three are counted.
pub fn summary(steps: &[Step], room: usize) -> String {
    // The same tool or app, for a kind that is only a name, is the thing being counted.
    let same = |a: &Step, b: &Step| a.kind == b.kind && (!named_alone(a.kind) || a.target == b.target);
    let mut groups: Vec<Vec<&Step>> = Vec::new();
    for step in steps {
        match groups.iter_mut().find(|g| same(g[0], step)) {
            Some(group) => group.push(step),
            None => groups.push(vec![step]),
        }
    }
    capital(&fit(groups.iter().map(|g| (g[0].kind, group(g, steps))).collect(), room))
}

/// Whether a line counts it by what it was done with, and not together with the rest of its kind.
fn named_alone(kind: Kind) -> bool {
    matches!(kind, Kind::Look | Kind::Use | Kind::Show | Kind::Other)
}

fn group(group: &[&Step], all: &[Step]) -> String {
    let kind = group[0].kind;
    if kind == Kind::Think {
        let known: Vec<f64> = group.iter().filter_map(|s| s.secs).collect();
        // Rounded one at a time, so the line is the sum of the times under it.
        let sum = known.iter().map(|s| s.round().max(1.0)).sum::<f64>();
        return thought((!known.is_empty()).then_some(sum));
    }
    // Reading one file in three pieces is reading one file. Running one command three
    // times is running three.
    let mut distinct: Vec<&Step> = Vec::new();
    for step in group {
        let again = matches!(kind, Kind::Read | Kind::List | Kind::Fetch | Kind::Open)
            && distinct.iter().any(|d| d.target == step.target);
        if !again {
            distinct.push(step);
        }
    }
    let nameless = named_alone(kind) || object(kind, "x", false).is_empty();
    if distinct.len() > if nameless { 1 } else { 2 } {
        return counted(kind, distinct.len(), &group[0].target);
    }
    let named: Vec<String> = distinct
        .iter()
        .map(|s| phrase(words(kind, &s.target).1, &object(kind, &s.target, shared(s, all))))
        .collect();
    named.join(", ")
}

/// Whether another file on the same line has this one's name.
fn shared(step: &Step, all: &[Step]) -> bool {
    let name = file_name(&step.target, false);
    all.iter().any(|other| other.target != step.target && file_name(&other.target, false) == name)
}

/// What was done in an app: `clicked 11 times, pressed return`. One thing is named and more of
/// a kind are counted: which they were is in the call, a click away. From the helper's own
/// words, where a place is a number of pixels, which says nothing to a person. What it only
/// waited for is left out, unless that is all there was.
fn hands(did: &[String]) -> Option<String> {
    let mut all: Vec<(&str, String)> = Vec::new();
    for said in did {
        let (verb, what) = said.split_once(' ').unwrap_or((said, ""));
        all.push(match verb {
            "clicked" if what.starts_with("at ") => ("clicked", "a spot".into()),
            "scrolled" if !what.starts_with("to ") => {
                let mut by = what.split(',').map(|n| n.trim().parse::<i64>().unwrap_or(0));
                let (right, down) = (by.next().unwrap_or(0), by.next().unwrap_or(0));
                let way = if down.abs() >= right.abs() { if down < 0 { "up" } else { "down" } } else if right < 0 { "left" } else { "right" };
                ("scrolled", way.into())
            }
            // Whether the app confirmed it is for the model.
            "typed" => ("typed", what.split(',').next().unwrap_or(what).into()),
            "clicked" | "scrolled" | "pressed" | "chose" | "dragged" => (verb, what.into()),
            _ => continue,
        });
    }
    if all.is_empty() {
        return did.iter().rev().find_map(|said| said.strip_prefix("saw ")).map(|words| format!("waited for {words}")).or((!did.is_empty()).then(|| "waited".into()));
    }
    let mut kinds: Vec<(&str, Vec<&str>)> = Vec::new();
    for (verb, what) in &all {
        match kinds.iter_mut().find(|(v, _)| v == verb) {
            Some((_, of)) => of.push(what),
            None => kinds.push((verb, vec![what])),
        }
    }
    let said = |(verb, of): &(&str, Vec<&str>)| match (of.len(), *verb) {
        (1, _) => phrase(verb, of[0]),
        (n, "pressed") => format!("pressed {n} keys"),
        (n, "chose") => format!("chose {n} menu items"),
        (n, _) => format!("{verb} {n} times"),
    };
    Some(kinds.iter().map(said).collect::<Vec<_>>().join(", "))
}

/// One step of an opened line, and how much came back.
pub fn detail(step: &Step, log: &Transcript) -> (String, Option<String>) {
    let said = match step.kind {
        Kind::Think => thought(step.secs),
        Kind::Glob => format!("searched for \"{}\"", step.target),
        Kind::Run => format!("ran {}", step.target),
        Kind::Read | Kind::List => phrase(words(step.kind, &step.target).1, &tidy(&step.target)),
        kind => {
            let app = object(kind, &step.target, false);
            let did = log.fact(step.row).filter(|_| kind == Kind::Use).and_then(|f| hands(&f.did));
            did.map_or_else(|| phrase(words(kind, &step.target).1, &app), |did| format!("{did} in {app}"))
        }
    };
    let found = log.fact(step.row).and_then(|f| f.found).map(|(n, what)| count(n, what));
    (capital(&said), found)
}

/// A path relative to where the conversation stands, which is how a person says it.
fn tidy(path: &str) -> String {
    let here = crate::session::working_dir();
    match Path::new(path).strip_prefix(&here) {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
        _ => path.to_string(),
    }
}

/// Several changes to one file as one: `Edited menu.rs +106 -6`.
pub fn edits_line(steps: &[Step], log: &Transcript) -> Vec<(String, Tone)> {
    // Nothing when one of them was not counted, which the rest would then be passed off as.
    let sum = |of: fn(&Fact) -> Option<usize>| steps.iter().map(|s| log.fact(s.row).and_then(of)).sum();
    let all = Fact { outcome: Outcome::Ok, created: false, unchanged: false, added: sum(|f| f.added), removed: sum(|f| f.removed), found: None, did: Vec::new() };
    call_line(&steps[0], Some(&all))
}

/// A call that has a line to itself, in pieces.
pub fn call_line(step: &Step, fact: Option<&Fact>) -> Vec<(String, Tone)> {
    let (_, past, could) = words(step.kind, &step.target);
    let it = object(step.kind, &step.target, false);
    let ok = Outcome::Ok;
    let one = |text: String, tone| vec![(capital(&text), tone)];
    match fact.map_or(&ok, |f| &f.outcome) {
        Outcome::Ok if step.kind == Kind::Write && fact.is_some_and(|f| f.created) => {
            one(format!("created {it}"), Tone::Plain)
        }
        Outcome::Ok => {
            let mut out = one(phrase(past, &it), Tone::Plain);
            let (added, removed) = fact.map_or((None, None), |f| (f.added, f.removed));
            for (n, mark, tone) in [(added, '+', Tone::Added), (removed, '-', Tone::Removed)] {
                if let Some(n) = n.filter(|n| *n > 0) {
                    out.push((format!(" {mark}{n}"), tone));
                }
            }
            out
        }
        // A command that failed did run, and its code is the news.
        Outcome::Failed(why) if step.kind == Kind::Run && (why.starts_with("exit ") || why == "timed out") => {
            one(format!("{}, {why}", phrase(past, &it)), Tone::Failed)
        }
        Outcome::Failed(why) => one(format!("could not {}: {why}", phrase(could, &it)), Tone::Failed),
        Outcome::Refused => one(format!("you refused {}", bare(step, &it)), Tone::Plain),
        Outcome::Stopped => one(format!("stopped {}", bare(step, &it)), Tone::Plain),
        Outcome::Background => one(format!("moved {} to the background", bare(step, &it)), Tone::Plain),
        Outcome::NeverRan => Vec::new(),
    }
}

/// What a sentence says was refused or stopped: the command itself, or for anything
/// else the doing of it.
fn bare(step: &Step, it: &str) -> String {
    match step.kind {
        Kind::Run => it.to_string(),
        kind => {
            let doing = phrase(words(kind, &step.target).0, it);
            doing[..1].to_lowercase() + &doing[1..]
        }
    }
}

/// What stands between two figures of a turn.
pub const JOIN: &str = " · ";

/// The last line of a turn, or nothing when nothing is known about it.
pub fn end_line(turn: &Turn) -> Option<String> {
    let end = turn.end?;
    let (word, joint) = match end.how {
        How::Done => ("Done", "in"),
        How::Stopped => ("Stopped", "after"),
        How::Failed => ("Failed", "after"),
        How::Unknown => ("", ""),
        How::Command => return None,
    };
    let mut parts = cost(end.secs, turn.tools, end.tokens);
    if word.is_empty() {
        // With no clock and no bill there is only a count of what is already above.
        return (end.secs.is_some() || end.tokens.is_some()).then(|| parts.join(JOIN));
    }
    match end.secs {
        Some(_) => parts[0] = format!("{word} {joint} {}", parts[0]),
        None => parts.insert(0, word.into()),
    }
    Some(parts.join(JOIN))
}

/// Time, tools and tokens, each only when there is one.
pub fn cost(secs: Option<f64>, tools: usize, tokens: Option<(i64, bool)>) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(secs.map(clock));
    if tools > 0 {
        out.push(count(tools, "tool"));
    }
    out.extend(tokens.map(|(n, guess)| format!("{}{} tokens", if guess { "~" } else { "" }, amount(n))));
    out
}

/// `Compacted the chat, 123k/1m → ~50k/1m`. The second is an estimate until the next reply
/// is counted.
pub fn compacted(did: &Compacted) -> String {
    let mut out = vec!["Compacted the chat".to_string()];
    let of = did.window.filter(|n| *n > 0).map_or(String::new(), |n| format!("/{}", amount(n)));
    if let (Some(used), Some(now)) = (did.used, did.now) {
        let about = if did.guess { "~" } else { "" };
        out.push(format!("{about}{}{of} \u{2192} ~{}{of}", amount(used), amount(now)));
    } else {
        out.extend(did.freed.filter(|n| *n > 0).map(|n| format!("{} tokens freed", amount(n))));
    }
    if did.stale {
        out.push("summary not updated".to_string());
    }
    out.join(", ")
}

/// Each path cut to its file name, with as many folders before it as it takes to tell it from the others.
pub fn short_paths(paths: &[String]) -> Vec<String> {
    let end = |path: &str, parts: usize| {
        let all: Vec<&str> = path.split('/').collect();
        all[all.len().saturating_sub(parts)..].join("/")
    };
    let short = |path: &String| {
        let most = path.split('/').count();
        let alone = |parts: &usize| paths.iter().filter(|p| *p != path).all(|p| end(p, *parts) != end(path, *parts));
        end(path, (1..most).find(alone).unwrap_or(most))
    };
    paths.iter().map(short).collect()
}

/// The page about a compaction: what went wrong, the note the model continues from, and the files and
/// skills it still knows.
pub fn compacted_page(did: &Compacted) -> String {
    let mut out = Vec::new();
    if did.stale {
        out.push("A new summary could not be written, so this is the one from before.".to_string());
    }
    if let Some(n) = did.failed.filter(|n| *n > 0) {
        let parts = did.sections.map_or(n.to_string(), |all| format!("{n} of {all}"));
        out.push(format!("Older parts that could not be summarized: {parts}. The model can still read them in full."));
    }
    if did.note.trim().is_empty() {
        out.push("No summary could be written.".to_string());
    } else {
        out.push(did.note.trim().to_string());
    }
    let mut list = |head: &str, mut rows: Vec<String>, more: usize| {
        if more > 0 {
            rows.push(format!("and {more} more"));
        }
        if !rows.is_empty() {
            out.push(format!("## {head}\n{}", rows.iter().map(|row| format!("- {row}")).collect::<Vec<_>>().join("\n")));
        }
    };
    let code = |paths: &[String]| paths.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>();
    list("Files changed", code(&did.changed), did.changed_more);
    list("Files read", code(&did.read), 0);
    list("Skills", did.skills.iter().map(|s| if s.whole { s.name.clone() } else { format!("{}, which it has to read again", s.name) }).collect(), 0);
    list("Background jobs", did.jobs.clone(), 0);
    list("Subagents", did.subagents.clone(), 0);
    list("Computer use", did.apps.clone(), 0);
    out.join("\n\n")
}

pub fn count(n: usize, what: &str) -> String {
    match (n, what) {
        (1, _) => format!("1 {what}"),
        (_, "match") => format!("{n} matches"),
        (_, "entry") => format!("{n} entries"),
        _ => format!("{n} {what}s"),
    }
}

/// `32s`, `5m 02s`, `1h 04m`. Never `0s`: something that happened took time.
pub fn clock(secs: f64) -> String {
    let s = secs.round().max(1.0) as u64;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

/// `350`, `5.3k`, `123k`, `1m`.
pub fn amount(n: i64) -> String {
    let short = |n: f64, unit: &str| {
        let text = if n < 10.0 { format!("{n:.1}") } else { format!("{n:.0}") };
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    match n {
        ..=999 => n.to_string(),
        1_000..=999_499 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "m"),
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// What is waiting to be read, oldest first: its words on one line, and when that is.
pub fn waiting(log: &Transcript) -> Vec<(String, &'static str)> {
    let running = log.running().is_some();
    let line = |w: &crate::transcript::Waiting| {
        let mut said = w.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !w.images.is_empty() && !said.contains("[image ") {
            said = format!("{said} [{}]", crate::attach::names(&w.images).join("] [")).trim().to_string();
        }
        let when = match (running, w.command) {
            (false, _) => "next",
            (true, true) => "runs after this reply",
            (true, false) => "sends after this step",
        };
        (said, when)
    };
    log.waiting().iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;
    use serde_json::json;

    /// A conversation built from the events a live turn sends.
    struct Chat(Transcript);

    impl Chat {
        fn new() -> Chat {
            Chat(Transcript::default())
        }
        fn send(&mut self, kind: &str, id: &str, data: Value) -> &mut Chat {
            let line = json!({"type": kind, "id": id, "data": data}).to_string();
            self.0.apply(&wire::parse(&line).unwrap());
            self
        }
        fn say(&mut self, text: &str) -> &mut Chat {
            self.0.say(text, Vec::new());
            self
        }
        fn text(&mut self, state: &str, text: &str) -> &mut Chat {
            self.send("token", "m", json!({"state": state, "token": text, "status": "running"}))
        }
        fn calls(&mut self, calls: &[(&str, Value)]) -> &mut Chat {
            let calls: Vec<Value> = calls.iter().map(|(n, a)| json!({"name": n, "args": a})).collect();
            self.send("token", "m", json!({"state": "tool_calls", "token": calls, "status": "tooling"}))
        }
        fn back(&mut self, name: &str, result: Value) -> &mut Chat {
            self.send("token", "m", json!({"state": "tool_output", "token": name, "result": result, "status": "tooling"}))
        }
        /// One call and its answer.
        fn did(&mut self, name: &str, args: Value, result: Value) -> &mut Chat {
            self.calls(&[(name, args)]).back(name, result)
        }
        fn read(&mut self, path: &str) -> &mut Chat {
            self.did("file", json!({"action": "read", "path": path}), json!({"result": {"lines": 3}}))
        }
        fn end(&mut self, state: &str) -> &mut Chat {
            self.send("token", "m", json!({"state": state, "token": state, "status": state}))
        }
        /// Every turn as the lines a person would see.
        fn lines(&self) -> Vec<Vec<String>> {
            turns(&self.0).iter().map(|t| self.drawn(t)).collect()
        }
        fn drawn(&self, turn: &Turn) -> Vec<String> {
            let text = |row: usize| match &self.0.rows[row] {
                Row::User { text, .. } => format!("> {text}"),
                Row::Content { text, .. } | Row::Error(text) => text.clone(),
                Row::Notice { head, .. } | Row::Peer { head, .. } => head.clone(),
                other => format!("{other:?}"),
            };
            let mut out: Vec<String> = turn.user.iter().map(|&row| text(row)).collect();
            out.extend(turn.blocks.iter().map(|b| match b {
                Block::Text(row) | Block::Said(row) | Block::Other(row) => text(*row),
                Block::Steps(steps) => summary(steps, usize::MAX),
                Block::Edits(steps) => edits_line(steps, &self.0).into_iter().map(|(t, _)| t).collect(),
                Block::Call(step) => {
                    call_line(step, self.0.fact(step.row)).into_iter().map(|(t, _)| t).collect()
                }
            }));
            out
        }
    }

    fn shell(command: &str) -> Value {
        json!({ "command": command })
    }

    #[test]
    fn work_between_two_answers_is_one_line_in_order_of_first_use() {
        let mut c = Chat::new();
        c.say("check it").text("content", "On it.");
        c.did("file", json!({"action": "glob", "pattern": "*.sh"}), json!({"result": {"matches": ["a", "b"]}}));
        c.text("thinking", "hm");
        for i in 0..6 {
            c.read(&format!("/p/{i}.sh"));
        }
        c.did("file", json!({"action": "glob", "pattern": "*.py"}), json!({"result": {"matches": []}}));
        c.text("content", "Fine.");
        c.read("/p/a.sh").read("/p/b.sh").end("done");
        assert_eq!(
            c.lines(),
            [[
                "> check it",
                "On it.",
                "Searched for files 2 times, thought for 1s, read 6 files",
                "Fine.",
                "Read a.sh, read b.sh"
            ]]
        );
        assert_eq!(turns(&c.0)[0].tools, 10);
    }

    #[test]
    fn work_in_an_app_is_counted_by_app_and_the_older_names_still_read() {
        let mut c = Chat::new();
        let ok = || json!({"result": {"ok": true}});
        c.say("go").calls(&[("look", json!({"app": "Safari", "zoom": 2}))]);
        assert_eq!(now(&c.0).as_deref(), Some("Looking at Safari"));
        c.back("look", ok()).did("look", json!({"app": "Safari"}), ok()).did("look", json!({"app": "Notes"}), ok());
        c.calls(&[("act", json!({"app": "Safari", "steps": [{"click": "Go"}, {"wait": 1}]}))]);
        assert_eq!((now(&c.0), kind_now(&c.0)), (Some(using("Safari")), Some(Kind::Use)));
        c.back("act", ok()).did("screenshot", json!({}), ok());
        c.did("show", json!({"app": "Safari", "marks": [{"circle": 3}]}), ok());
        c.did("act", json!({"app": "Safari", "steps": []}), json!({"error": "no such window"})).end("done");
        assert_eq!(
            c.lines(),
            [["> go", "Looked at Safari 2 times, looked at Notes, used Safari, looked at the screen, showed you something in Safari", "Could not use Safari: no such window"]]
        );
    }

    #[test]
    fn no_tool_is_said_by_the_name_it_has_in_the_code() {
        let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools");
        let mut seen = 0;
        for dir in std::fs::read_dir(tools).unwrap().flatten() {
            let Ok(schema) = std::fs::read_to_string(dir.path().join("InputSchema.json")) else { continue };
            let schema: Value = serde_json::from_str(&schema).unwrap();
            let name = dir.file_name().into_string().unwrap();
            let actions = schema["properties"]["action"]["enum"].as_array().cloned().unwrap_or(vec![Value::Null]);
            for action in actions {
                let (kind, target) = read_call(&name, &json!({ "action": action, "server": "x" }));
                assert!(kind != Kind::Other || own(&target).is_some() || target == "x (MCP)", "{name} {action} has no words in `own`");
                seen += 1;
            }
        }
        assert!(seen > 40, "{seen}");
    }

    #[test]
    fn a_name_is_followed_by_what_was_done_in_words() {
        let mut c = Chat::new();
        let ok = || json!({"result": {"ok": true}});
        c.say("go").did("memory", json!({"action": "load", "name": "a"}), ok()).did("app_list", json!({}), ok());
        c.calls(&[("app_open", json!({"app": "/Applications/Calculator.app"}))]);
        assert_eq!(now(&c.0).as_deref(), Some("Opening Calculator"));
        c.back("app_open", ok()).did("app_open", json!({"app": "Calculator"}), ok()).did("memory", json!({"action": "load", "name": "b"}), ok());
        c.did("mcp", json!({"action": "call", "server": "memory", "tool": "x"}), ok()).read("/p/a.sh").end("done");
        assert_eq!(c.lines(), [["> go", "Read 2 memories, checked your apps, opened Calculator, used memory (MCP), read a.sh"]]);
        let steps = turns(&c.0).remove(0).blocks.into_iter().find_map(|b| if let Block::Steps(steps) = b { Some(steps) } else { None }).unwrap();
        assert_eq!(tally(&steps, 200), "read 2 memories, checked your apps, opened Calculator, used memory (MCP), 1 file");
    }

    #[test]
    fn work_in_an_app_says_what_was_done_and_the_line_over_it_fits() {
        let said = |did: &[&str]| hands(&did.iter().map(|d| d.to_string()).collect::<Vec<_>>());
        assert_eq!(said(&["clicked \"AC\"", "clicked \"5\"", "pressed return", "clicked \"5\"", "waited"]).as_deref(), Some("clicked 3 times, pressed return"));
        assert_eq!(said(&["clicked at 365,70", "typed 23 characters, which the app does not confirm", "scrolled 0,-620"]).as_deref(), Some("clicked a spot, typed 23 characters, scrolled up"));
        assert_eq!(said(&["clicked \"Send\"", "pressed cmd+a", "pressed return"]).as_deref(), Some("clicked \"Send\", pressed 2 keys"));
        assert_eq!(said(&["saw \"Inbox\""]).as_deref(), Some("waited for \"Inbox\""));
        assert_eq!(said(&[]), None);

        let mut c = Chat::new();
        let ok = || json!({"result": {"ok": true}});
        c.say("go").did("app_list", json!({}), ok()).did("app_open", json!({"app": "Calculator"}), ok());
        c.did("act", json!({"app": "Calculator"}), json!({"result": {"app": "Calculator", "did": ["clicked \"5\"", "clicked \"=\""]}}));
        c.did("act", json!({"app": "calculator"}), ok()).read("/p/a.sh").end("done");
        let mut steps = turns(&c.0).remove(0).blocks.into_iter().find_map(|b| if let Block::Steps(steps) = b { Some(steps) } else { None }).unwrap();
        assert_eq!(detail(&steps[2], &c.0).0, "Clicked 2 times in Calculator");
        assert_eq!(detail(&steps[3], &c.0).0, "Used calculator");
        steps.push(Step { row: 0, kind: Kind::Think, target: String::new(), secs: Some(2.0) });
        assert_eq!(tally(&steps, 200), "checked your apps, opened Calculator, used it 2 times, 1 file, thought for 2s");
        assert_eq!(tally(&steps, 70), "checked your apps, opened Calculator, used it 2 times, 1 file");
        assert_eq!(tally(&steps, 50), "opened Calculator, used it 2 times, 1 file");
        assert_eq!(tally(&steps, 35), "used Calculator 2 times, 1 file");
        assert_eq!(tally(&steps, 30), "used Calculator 2 times");
        assert_eq!(summary(&steps, 60), "Opened Calculator, used it, used calculator, read a.sh");
    }

    #[test]
    fn a_change_and_a_failure_keep_their_place_in_the_order() {
        let mut c = Chat::new();
        c.say("go").read("/p/a.sh");
        c.did(
            "file",
            json!({"action": "edit", "path": "/p/a.sh"}),
            json!({"result": {"path": "/p/a.sh", "diff": "--- a/a.sh\n+++ b/a.sh\n@@ -1 +1,2 @@\n-x\n+--y\n+z"}}),
        );
        c.read("/p/b.sh");
        c.did("shell", shell("cd /p && npm test"), json!({"result": {"exit_code": 1}}));
        c.did("shell", shell("ls"), json!({"result": {"exit_code": 0}}));
        c.end("done");
        assert_eq!(c.lines(), [["> go", "Read a.sh", "Edited a.sh +2 -1", "Read b.sh", "Ran npm test, exit 1", "Ran ls"]]);
    }

    #[test]
    fn a_stretch_is_called_after_the_newest_work_in_it() {
        let step = |kind, target: &str| Step { row: 0, kind, target: target.into(), secs: (kind == Kind::Think).then_some(2.0) };
        let mut steps = vec![step(Kind::Think, "Reading the router"), step(Kind::Read, "a.rs"), step(Kind::Read, "a.rs"), step(Kind::Think, "Running the suite"), step(Kind::Run, "x"), step(Kind::Run, "y")];
        assert_eq!((name(&steps), mostly(&steps)), (Some("Running the suite"), Kind::Read));
        assert_eq!(tally(&steps, 200), "1 file, 2 commands, thought for 4s");
        // A thought nothing came of here names what came after, not this.
        steps.push(step(Kind::Think, "Patching the router"));
        assert_eq!(name(&steps), Some("Running the suite"));
        assert_eq!(name(&steps[6..]), Some("Patching the router"));
        assert_eq!(name(&steps[1..3]), None);
    }

    #[test]
    fn a_command_is_named_by_what_it_does() {
        for (text, said) in [
            ("cd /p && npm test", "npm test"),
            ("N=/a/b/news; sed -n 1,9p $N/x.txt", "sed -n 1,9p $N/x.txt"),
            ("N=/a/b/news\nawk 'NR>2' $N/x", "awk 'NR>2' $N/x"),
            ("export A=1 B=2 && cd /p; make", "make"),
            ("D=$(mktemp -d; echo x) S=\"a; b\" run it", "run it"),
            ("set -e\n# a note\ngit log", "git log"),
            ("cd /p", "cd /p"),
            ("A=1", "A=1"),
            ("echo a=b; ls", "echo a=b; ls"),
            ("", ""),
        ] {
            assert_eq!(command(text), said, "{text}");
        }
    }

    #[test]
    fn a_thought_between_changes_is_counted_above_them_and_one_file_is_one_line() {
        let edit = |c: &mut Chat, path: &str, added: usize| {
            c.text("thinking", "hm");
            c.did("file", json!({"action": "edit", "path": path}), json!({"result": {"path": path, "added": added, "removed": 1}}));
        };
        let mut c = Chat::new();
        c.say("go").read("/p/x.rs");
        edit(&mut c, "/p/a.rs", 73);
        edit(&mut c, "/p/a.rs", 33);
        edit(&mut c, "/p/b.rs", 4);
        c.text("thinking", "hm").text("content", "Next.");
        // With no line above to go on, the thoughts get one there.
        edit(&mut c, "/p/a.rs", 1);
        edit(&mut c, "/p/a.rs", 2);
        c.end("done");
        assert_eq!(
            c.lines(),
            [["> go", "Read x.rs, thought for 4s", "Edited a.rs +106 -2", "Edited b.rs +4 -1", "Next.", "Thought for 2s", "Edited a.rs +3 -2"]]
        );
        assert_eq!(turns(&c.0)[0].tools, 6);
    }

    /// Every way a call can come out, what it says and whether it counts as one.
    #[test]
    fn a_call_says_how_it_came_out() {
        let edit = json!({"action": "edit", "path": "/p/a.sh"});
        let write = json!({"action": "write", "path": "/p/a.sh"});
        let stop = "the user interrupted the turn while this call was running";
        let never = "the user interrupted the turn before this call ran";
        for (name, args, result, said, counts) in [
            ("shell", shell("npm test"), json!({"result": {"code": 2}}), "Ran npm test, exit 2", 1),
            ("shell", shell("npm test"), json!({"result": {"timeout": true, "exit_code": -9}}), "Ran npm test, timed out", 1),
            ("shell", shell("npm test"), json!({"error": "shell: no such directory"}), "Could not run npm test: shell: no such directory", 1),
            ("file", edit, json!({"result": {"error": "old string not found"}}), "Could not edit a.sh: old string not found", 1),
            ("shell", shell("rm -rf build/"), json!({"error": "denied by the user"}), "You refused rm -rf build/", 0),
            ("shell", shell("npm test"), json!({"error": stop}), "Stopped npm test", 1),
            ("shell", shell("npm test"), json!({"error": never}), "", 0),
            ("shell", shell("npm start"), json!({"result": {"job": "bg_1", "state": "running"}}), "Moved npm start to the background", 1),
            ("file", write.clone(), json!({"result": {"created": true}}), "Created a.sh", 1),
            ("file", write.clone(), json!({"result": {"written": 3}}), "Edited a.sh", 1),
            ("file", write, json!({"result": {"unchanged": true}}), "", 1),
        ] {
            let mut c = Chat::new();
            c.say("go").did(name, args, result.clone()).end("done");
            let lines = c.lines().remove(0);
            assert_eq!(lines.get(1).map(String::as_str).unwrap_or(""), said, "{result}");
            assert_eq!(turns(&c.0)[0].tools, counts, "{result}");
        }
        // A folder made is not a file created, and asking after a job moves nothing.
        let mut c = Chat::new();
        c.did("file", json!({"action": "mkdir", "path": "/p/x"}), json!({"result": {"created": "/p/x"}}));
        c.did("background", json!({"action": "output"}), json!({"result": {"job": "bg_1", "state": "running"}}));
        assert_eq!(c.lines(), [["Made the folder x", "Checked output of backgrounded task"]]);
        // Asking for the list is a different thing, and says what it checked.
        let mut c = Chat::new();
        c.did("background", json!({"action": "list"}), json!({"result": {"jobs": []}}));
        assert_eq!(c.lines(), [["Checked background jobs"]]);
        // Asking twice is counted as the same check.
        let mut c = Chat::new();
        for _ in 0..2 {
            c.did("background", json!({"action": "output"}), json!({"result": {"job": "bg_1", "state": "running"}}));
        }
        assert_eq!(c.lines(), [["Checked output of backgrounded task 2 times"]]);
    }

    #[test]
    fn a_cut_diff_gives_no_count_rather_than_half_of_one() {
        let mut c = Chat::new();
        let edit = |path: &str| json!({"action": "edit", "path": path});
        c.did("file", edit("a"), json!({"result": {"diff": "--- a\n+++ b\n+x\n... 40 more diff lines"}}));
        c.did("file", edit("b"), json!({"result": {"diff": "--- a\n+++ b\n+x\n... 40 more", "added": 41, "removed": 0}}));
        // Nor does the sum of two, when one of them has none.
        c.did("file", edit("a"), json!({"result": {"added": 2, "removed": 0}}));
        c.did("file", edit("a"), json!({"result": {"diff": "--- a\n+++ b\n+x\n... 40 more diff lines"}}));
        assert_eq!(c.lines(), [["Edited a", "Edited b +41", "Edited a"]]);
    }

    #[test]
    fn a_call_without_a_result_is_the_pills_and_never_the_chats() {
        let mut c = Chat::new();
        c.say("go");
        c.calls(&[
            ("file", json!({"action": "read", "path": "/p/a.sh"})),
            ("shell", shell("ls")),
            ("shell", shell("pwd")),
        ]);
        assert_eq!(now(&c.0).as_deref(), Some("Reading a.sh (1 of 3)"));
        c.back("file", json!({"result": {"lines": 1}}));
        assert_eq!(now(&c.0).as_deref(), Some("Running ls (2 of 3)"));
        assert_eq!(c.lines(), [["> go", "Read a.sh"]]);
        // Stopped with two outstanding: they are gone from both.
        c.end("cancelled");
        assert_eq!(now(&c.0), None);
        assert_eq!(c.lines(), [["> go", "Read a.sh"]]);
        assert_eq!(turns(&c.0)[0].tools, 1);
        // The next turn's result is its own, and its round counts from one.
        c.say("again").calls(&[("shell", shell("pwd"))]);
        assert_eq!(now(&c.0).as_deref(), Some("Running pwd"));
        c.back("shell", json!({"result": {"exit_code": 0}})).end("done");
        assert_eq!(c.lines()[1], ["> again", "Ran pwd"]);
    }

    #[test]
    fn a_message_typed_mid_turn_stays_in_it_when_the_turn_read_it() {
        let mut c = Chat::new();
        c.say("go").read("a").say("and the tests");
        c.0.sent_as("msg-2");
        c.read("b").text("content", "Both.").end("done");
        assert_eq!(c.lines(), [["> go", "Read a", "> and the tests", "Read b", "Both."]]);
    }

    #[test]
    fn what_is_sent_during_a_turn_waits_until_it_is_read() {
        let mut c = Chat::new();
        let send = |c: &mut Chat, text: &str, id: &str, command: bool| {
            c.0.send(text, Vec::new());
            c.0.sent_as(id);
            c.send("status", id, json!({"type": "chat_queued", "command": command}));
        };
        c.say("go").read("a");
        send(&mut c, "/compact", "m2", true);
        send(&mut c, "and\nthe tests", "m3", false);
        send(&mut c, "never mind", "m4", false);
        assert_eq!(c.lines(), [["> go", "Read a"]], "nothing in the chat that was not read");
        let when = |c: &Chat| waiting(&c.0);
        assert_eq!(when(&c)[..2], [("/compact".into(), "runs after this reply"), ("and the tests".into(), "sends after this step")]);
        // The newest can be had back, by its own words.
        assert_eq!(c.0.recallable().unwrap().id, "m4");
        let back = wire::parse(r#"{"type":"status","id":"m4","data":{"type":"chat_recalled"}}"#).unwrap();
        assert_eq!(c.0.recalled(&back).as_deref(), Some("never mind"));
        c.send("status", "m3", json!({"type": "chat_read"}));
        c.read("b").text("content", "Both.").end("done");
        assert_eq!(c.lines(), [["> go", "Read a", "> and\nthe tests", "Read b", "Both."]]);
        assert_eq!(when(&c), [("/compact".to_string(), "next")]);
        // The command is a turn of its own once it runs, and nothing is left waiting.
        c.send("status", "m2", json!({"type": "chat_read"}));
        assert!(c.0.running().is_some() && when(&c).is_empty());
        c.send("status", "m2", json!({"status": "idle"}));
        assert_eq!(c.lines()[1], ["> /compact"]);
    }

    #[test]
    fn an_older_worker_or_one_that_is_gone_leaves_nothing_waiting() {
        for (id, data) in [("m2", json!({"type": "chat_queued"})), ("worker-exit", json!({"state": "error", "error": "gone"}))] {
            let mut c = Chat::new();
            c.say("go").read("a");
            c.0.send("more", Vec::new());
            c.0.sent_as("m2");
            c.send("status", id, data);
            assert!(c.0.waiting().is_empty());
            assert!(c.lines()[0].contains(&"> more".to_string()), "{:?}", c.lines());
        }
    }

    #[test]
    fn a_message_the_turn_never_read_becomes_the_next_turn() {
        let mut c = Chat::new();
        c.say("go").text("content", "Writ").say("and the tests");
        c.0.sent_as("msg-2");
        c.text("content", "ten.").end("done");
        assert_eq!(c.lines(), [["> go", "Written.", "> and the tests"]]);
        c.send("token", "msg-2", json!({"state": "thinking", "token": "hm", "status": "running"}));
        assert!(c.0.running().is_some_and(|s| s.secs().is_some()), "its own clock");
        c.send("token", "msg-2", json!({"state": "content", "token": "Those too.", "status": "running"}));
        c.send("token", "msg-2", json!({"state": "done", "token": "done", "status": "done"}));
        assert_eq!(c.lines(), [vec!["> go", "Written."], vec!["> and the tests", "Thought for 1s", "Those too."]]);
    }

    #[test]
    fn a_turn_says_how_it_ended_and_what_it_cost() {
        let cost = |out: i64| json!({"state": "usage", "out_tokens": out});
        let mut c = Chat::new();
        c.say("go").read("a").send("status", "m", cost(5000));
        c.send("status", "m", json!({"state": "rate", "thinking_tokens": 200}));
        assert_eq!(c.0.running().unwrap().tokens(), Some((5200, true)));
        c.send("status", "m", cost(300));
        assert_eq!(c.0.running().unwrap().tokens(), Some((5300, false)));
        // The last event repeats the last round's bill. Added again it would double it.
        c.send("token", "m", json!({"state": "done", "token": "done", "status": "done", "out_tokens": 300}));
        assert_eq!(end_line(&turns(&c.0)[0]).unwrap(), "Done in 1s · 1 tool · 5.3k tokens");
        for (state, word) in [("cancelled", "Stopped after 1s"), ("error", "Failed after 1s")] {
            let mut c = Chat::new();
            c.say("go").end(state);
            assert_eq!(end_line(&turns(&c.0)[0]).unwrap(), word);
        }
    }

    #[test]
    fn a_command_is_not_a_turn_and_a_side_error_does_not_end_one() {
        let mut c = Chat::new();
        c.say("/usage").send("token", "m", json!({"state": "notice", "token": "spent nothing"}));
        c.send("status", "m", json!({"status": "idle"}));
        assert_eq!(end_line(&turns(&c.0)[0]), None);
        assert!(c.0.running().is_none());
        c.say("go").send("status", "x", json!({"state": "error", "error": "no such session"}));
        assert!(c.0.running().is_some());
        c.send("status", "worker-exit", json!({"state": "error", "error": "gone"}));
        assert_eq!(turns(&c.0)[1].end.unwrap().how, How::Failed);
        assert_eq!(c.lines()[1], ["> go", "no such session", "gone"]);
    }

    /// A reopened conversation is whole turns, with the figures its records had and no
    /// others. This one is from before a turn wrote down how it ended.
    #[test]
    fn a_replay_has_turns_and_no_invented_times() {
        let mut log = Transcript::default();
        for line in include_str!("../fixtures/replay.jsonl").lines() {
            log.apply(&wire::parse(line).unwrap());
        }
        let turns = turns(&log);
        assert_eq!(turns.iter().filter(|t| t.user.is_some()).count(), 11);
        for turn in turns.iter().filter(|t| t.user.is_some()) {
            let end = turn.end.unwrap();
            assert!(end.how == How::Unknown && end.secs.is_some() && end.tokens.is_some() && end.at.is_none());
            assert!(end_line(turn).unwrap().starts_with(|c: char| c.is_ascii_digit()));
        }
        let steps = || turns.iter().flat_map(|t| &t.blocks).filter_map(|b| match b {
            Block::Steps(s) => Some(s),
            _ => None,
        });
        assert!(steps().count() > 10);
        assert!(steps().flatten().all(|s| s.secs.is_none()));
        assert!(log.running().is_none());
        // And a message sent into it afterwards is a turn, not a line in the last one.
        log.say("next", Vec::new());
        assert!(!log.said_mid_turn(log.rows.len() - 1));
    }

    #[test]
    fn a_reopened_turn_keeps_its_ending_its_thought_and_what_was_typed_into_it() {
        let mut c = Chat::new();
        c.send("token", "l", json!({"state": "user", "token": "go"}));
        c.send("token", "l", json!({"state": "thinking", "token": "hm", "secs": 4.0}));
        c.send("token", "l", json!({"state": "user", "token": "left", "mid": true}));
        c.send("token", "l", json!({"state": "content", "token": "Fine."}));
        c.send("token", "l", json!({"state": "turn_end", "how": "cancelled", "secs": 9.0, "tokens": 42, "at": 1767225600}));
        c.send("token", "l", json!({"state": "user", "token": "again"}));
        c.send("token", "l", json!({"state": "turn_end", "how": "error"}));
        assert_eq!(c.lines(), [vec!["> go", "Thought for 4s", "> left", "Fine."], vec!["> again"]]);
        let ends: Vec<_> = turns(&c.0).iter().map(end_line).collect();
        assert_eq!(turns(&c.0).iter().map(|t| t.end.unwrap().at).collect::<Vec<_>>(), [Some(1_767_225_600), None]);
        assert_eq!(ends, [Some("Stopped after 9s · 42 tokens".into()), Some("Failed".into())]);
    }

    #[test]
    fn two_files_with_one_name_are_told_apart() {
        let mut c = Chat::new();
        c.read("/p/a/mod.rs").read("/p/b/mod.rs").read("/p/b/mod.rs");
        assert_eq!(c.lines(), [["Read a/mod.rs, read b/mod.rs"]]);
    }

    #[test]
    fn numbers_are_short_and_never_zero() {
        assert_eq!([0.2, 32.4, 302.0, 3840.0].map(clock), ["1s", "32s", "5m 02s", "1h 04m"]);
        assert_eq!([350, 5_300, 9_960, 123_400, 999_700, 1_048_576].map(amount), ["350", "5.3k", "10k", "123k", "1m", "1m"]);
    }
}
