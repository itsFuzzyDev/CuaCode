//! The agents this chat has started, which the screen calls workers: what each of them is
//! doing, and the board that lists them. The worker process sends the list (`children` in
//! `WIRE.md`), and all of it is replaced by the next one.

use std::collections::HashMap;
use std::time::Instant;

use cuacode::steps;
use ratatui::style::Color;
use serde::Deserialize;
use serde_json::Value;

use crate::menu::lately;
use crate::theme;

/// The finished ones that are listed before somebody asks for the rest.
const RECENT: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Queued,
    Running,
    WaitingUser,
    WaitingParent,
    Done,
    Failed,
    Cancelled,
}

/// What one is doing right now.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Doing {
    what: String,
    step: String,
    name: String,
    args: Value,
}

/// What one waits for an answer to.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Asks {
    pub id: String,
    kind: String,
    app: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Kid {
    #[serde(rename = "child_id")]
    pub id: String,
    pub title: String,
    pub model: String,
    pub state: State,
    /// The person started it, and not the agent.
    pub priority: bool,
    /// The agent has not heard about it yet and will with the next message.
    pub untold: bool,
    pub paused: bool,
    pub stopping: bool,
    /// How long it had worked when the list was sent.
    secs: f64,
    ended: Option<i64>,
    doing: Doing,
    said: String,
    pub ask: Option<Asks>,
}

/// The parts of the board, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Needs,
    Working,
    Queued,
    Over,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Needs => "Needs you",
            Group::Working => "Working",
            Group::Queued => "Waiting to start",
            Group::Over => "Finished",
        }
    }

    pub fn colour(self) -> Color {
        match self {
            Group::Needs => theme::amber(),
            Group::Working => theme::worker(),
            Group::Queued => theme::gray(),
            Group::Over => theme::green(),
        }
    }
}

impl Kid {
    pub fn group(&self) -> Group {
        match self.state {
            State::WaitingUser => Group::Needs,
            State::Running | State::WaitingParent => Group::Working,
            State::Queued => Group::Queued,
            State::Done | State::Failed | State::Cancelled => Group::Over,
        }
    }

    pub fn over(&self) -> bool {
        self.group() == Group::Over
    }

    /// How it is, in a word and its colour.
    pub fn status(&self) -> (&'static str, Color) {
        match self.state {
            _ if self.stopping && !self.over() => ("stopping", theme::gray()),
            _ if self.paused => ("paused", theme::gray()),
            State::Queued => ("waiting to start", theme::gray()),
            State::Running => ("working", theme::worker()),
            State::WaitingUser => ("needs you", theme::amber()),
            State::WaitingParent => ("waiting", theme::worker()),
            State::Done => ("finished", theme::green()),
            State::Failed => ("failed", theme::red()),
            State::Cancelled => ("stopped", theme::gray()),
        }
    }

    /// What it is doing, or what came of it. `parent` is the name of the chat that started it.
    pub fn activity(&self, parent: &str) -> String {
        let ask = self.ask.as_ref();
        match self.state {
            _ if self.stopping && !self.over() => "Stopping".into(),
            _ if self.paused => "Paused".into(),
            State::Queued => "Waiting to start".into(),
            State::WaitingUser => match ask.map(|ask| (ask.kind.as_str(), ask.app.as_str())) {
                Some(("app", app)) => format!("Asking to use {app}"),
                Some(("permission", _)) if self.doing.what == "call" => format!("Asking permission to {}", steps::to_do(&self.doing.name, &self.doing.args)),
                Some(("permission", _)) => "Asking permission".into(),
                _ => "Waiting for your answer".into(),
            },
            State::WaitingParent => format!("Waiting for an answer from {parent}"),
            State::Running => match self.doing.what.as_str() {
                "starting" => "Starting".into(),
                "writing" => "Writing".into(),
                "call" => steps::doing(&self.doing.name, &self.doing.args),
                _ if !self.doing.step.is_empty() => self.doing.step.clone(),
                _ => "Thinking".into(),
            },
            State::Done | State::Failed if !self.said.is_empty() => self.said.clone(),
            State::Done => "Finished without a result".into(),
            State::Failed => "Failed".into(),
            State::Cancelled => "Stopped".into(),
        }
    }

    /// How long it has worked, or how long ago it ended.
    pub fn age(&self, heard: Option<Instant>, now: i64) -> String {
        if self.over() {
            return self.ended.map(|at| lately((now - at) / 60)).unwrap_or_default();
        }
        let since = heard.filter(|_| self.group() != Group::Queued && !self.paused).map_or(0.0, |at| at.elapsed().as_secs_f64());
        let secs = self.secs + since;
        if secs < 1.0 { String::new() } else { steps::clock(secs) }
    }
}

/// A row of the board that can be chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    /// The chat that started them.
    #[default]
    Parent,
    Kid(String),
    /// The finished ones that are not listed, and once they are, the line that folds them again.
    More,
}

/// A line of the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Head(Group),
    Row(Pick),
    /// How many `Pick::More` stands for.
    More(usize),
    Less,
    Air,
}

impl Line {
    pub fn pick(&self) -> Option<Pick> {
        match self {
            Line::Row(pick) => Some(pick.clone()),
            Line::More(_) | Line::Less => Some(Pick::More),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Kids {
    pub list: Vec<Kid>,
    /// When that list came, to count on from its times.
    pub heard: Option<Instant>,
    /// Whether the worker has them at all. An older one on another computer does not.
    pub known: bool,
    pub at: Pick,
    /// All of the finished ones are listed.
    pub all: bool,
    /// What was being written in each view, by the worker's id. The board's is under no name.
    pub drafts: HashMap<String, Value>,
}

impl Kids {
    /// Take in a new list. Returns the ones that wait for the person and did not before.
    pub fn renew(&mut self, data: &Value) -> Vec<Kid> {
        let was = std::mem::take(&mut self.list);
        self.list = data["children"].as_array().into_iter().flatten().filter_map(|row| Kid::deserialize(row).ok()).collect();
        (self.heard, self.known) = (Some(Instant::now()), true);
        if matches!(&self.at, Pick::Kid(id) if self.get(id).is_none()) {
            self.at = Pick::Parent;
        }
        let asked = |kid: &Kid| was.iter().any(|old| old.id == kid.id && old.state == State::WaitingUser && old.ask == kid.ask);
        self.list.iter().filter(|kid| kid.state == State::WaitingUser && !asked(kid)).cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<&Kid> {
        self.list.iter().find(|kid| kid.id == id)
    }

    /// Whether one of them has something left to do.
    pub fn busy(&self) -> bool {
        self.list.iter().any(|kid| !kid.over())
    }

    /// Whether the agent will hear of one of them, which starts it again.
    pub fn owed(&self) -> bool {
        self.list.iter().any(|kid| !kid.over() && !kid.priority)
    }

    pub fn need(&self) -> usize {
        self.list.iter().filter(|kid| kid.group() == Group::Needs).count()
    }

    /// What the agent will hear with the next message, as a long and a short line.
    pub fn untold(&self) -> Option<[String; 2]> {
        let told: Vec<&Kid> = self.list.iter().filter(|kid| kid.untold).collect();
        let what = match told[..] {
            [] => return None,
            [kid] => format!("{} {}", crate::pill::dots(&kid.title, 32), match kid.state {
                State::Done => "finished",
                State::Failed => "failed",
                State::Cancelled => "was stopped",
                _ => "started",
            }),
            _ => format!("updates from {} subagents", told.len()),
        };
        Some([format!("Your next message also tells the agent: {what}"), format!("Also tells: {what}")])
    }

    /// `1 needs you · 3 working`, and what is finished once nothing else is. With where the
    /// first of the two ends.
    pub fn summary(&self) -> (String, usize) {
        let need = self.need();
        let working = self.list.iter().filter(|kid| matches!(kid.group(), Group::Working | Group::Queued)).count();
        let first = match (need, working) {
            (0, 0) => format!("{} finished", self.list.len()),
            (0, n) => format!("{n} working"),
            (1, _) => "1 needs you".into(),
            (n, _) => format!("{n} need you"),
        };
        let end = first.len();
        (if need > 0 && working > 0 { format!("{first} · {working} working") } else { first }, end)
    }

    /// The board from the top. The chat that started them is in the group it belongs to,
    /// ahead of the rest, and the person's own come next.
    pub fn lines(&self, parent: Group) -> Vec<Line> {
        let mut out = Vec::new();
        for group in [Group::Needs, Group::Working, Group::Queued, Group::Over] {
            let mut kids: Vec<&Kid> = self.list.iter().filter(|kid| kid.group() == group).collect();
            if group == Group::Over {
                kids.sort_by_key(|kid| std::cmp::Reverse(kid.ended));
            } else {
                kids.sort_by_key(|kid| !kid.priority);
            }
            if kids.is_empty() && parent != group {
                continue;
            }
            if !out.is_empty() {
                out.push(Line::Air);
            }
            out.push(Line::Head(group));
            out.extend((parent == group).then_some(Line::Row(Pick::Parent)));
            let shown = if group == Group::Over && !self.all { RECENT } else { usize::MAX };
            out.extend(kids.iter().take(shown).map(|kid| Line::Row(Pick::Kid(kid.id.clone()))));
            out.extend(kids.len().checked_sub(shown).filter(|&n| n > 0).map(Line::More));
            out.extend((group == Group::Over && self.all && kids.len() > RECENT).then_some(Line::Less));
        }
        out
    }

    /// List all of the finished ones, or only the last few again.
    pub fn fold(&mut self, parent: Group) {
        let line = self.lines(parent).iter().position(|line| line.pick() == Some(Pick::More));
        self.all = !self.all;
        // What was folded is where one goes on reading, and the end of it can be far down.
        let next = line.filter(|_| self.all).and_then(|n| self.lines(parent)[n].pick());
        self.at = next.unwrap_or(Pick::More);
    }

    /// Choose the row `by` further, and stop at the ends.
    pub fn step(&mut self, by: isize, parent: Group) {
        let picks: Vec<Pick> = self.lines(parent).iter().filter_map(Line::pick).collect();
        let at = picks.iter().position(|pick| *pick == self.at).unwrap_or(0);
        if let Some(pick) = picks.get(at.saturating_add_signed(by).min(picks.len().saturating_sub(1))) {
            self.at = pick.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kids(rows: Value) -> Kids {
        let mut kids = Kids::default();
        kids.renew(&json!({ "children": rows }));
        kids
    }

    #[test]
    fn what_needs_somebody_comes_first_and_old_ones_fold() {
        let mut rows = vec![
            json!({ "child_id": "a", "state": "running" }),
            json!({ "child_id": "mine", "state": "running", "priority": true }),
            json!({ "child_id": "b", "state": "waiting_user", "ask": { "id": "q", "kind": "permission" } }),
        ];
        rows.extend((0..8).map(|n| json!({ "child_id": format!("old{n}"), "state": "done", "ended": n })));
        let mut kids = kids(json!(rows));
        let row = |id: &str| Line::Row(Pick::Kid(id.into()));
        let lines = kids.lines(Group::Working);
        assert_eq!(lines[..7], [Line::Head(Group::Needs), row("b"), Line::Air, Line::Head(Group::Working), Line::Row(Pick::Parent), row("mine"), row("a")]);
        assert_eq!(lines[9], row("old7"), "the last to finish is the first of them");
        assert_eq!(lines.last(), Some(&Line::More(3)));
        kids.step(100, Group::Working);
        assert_eq!(kids.at, Pick::More);
        // Opened, it goes on from the first of them. The line at the end folds them again.
        kids.fold(Group::Working);
        assert_eq!(kids.at, Pick::Kid("old2".into()));
        assert!(kids.lines(Group::Working).ends_with(&[row("old0"), Line::Less]));
        kids.step(100, Group::Working);
        assert_eq!(kids.at, Pick::More);
        kids.fold(Group::Working);
        assert_eq!((kids.lines(Group::Working), &kids.at), (lines, &Pick::More));
        // With nothing to fold there is no such line.
        kids.all = true;
        kids.list.truncate(5);
        assert!(!kids.lines(Group::Working).contains(&Line::Less));
    }

    #[test]
    fn somebody_is_told_once_of_each_request() {
        let asks = |id: &str| json!({ "children": [{ "child_id": "a", "state": "waiting_user", "ask": { "id": id, "kind": "permission" } }] });
        let mut kids = Kids::default();
        assert_eq!(kids.renew(&asks("1")).len(), 1);
        assert_eq!(kids.renew(&asks("1")).len(), 0);
        assert_eq!(kids.renew(&asks("2")).len(), 1);
    }

    #[test]
    fn a_state_nobody_knows_does_not_lose_the_others() {
        let kids = kids(json!([{ "child_id": "a", "state": "dancing" }, { "child_id": "b", "state": "running", "ended": null }]));
        assert_eq!(kids.list.iter().map(|kid| kid.id.as_str()).collect::<Vec<_>>(), ["b"]);
    }
}
