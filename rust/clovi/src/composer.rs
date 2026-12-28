//! The message being written: characters and chips, a caret, and how both wrap.
//!
//! The draft is one flat list of units, where a unit is a character or a whole chip.
//! That is what makes a chip atomic without a rule for it: the caret counts units, so
//! it cannot stop inside one, and one backspace takes one unit.

use cuacode::attach::{self, Image, Shown};
use cuacode_term::text::columns;
use ratatui::style::{Color, Style};
use serde_json::{Value, json};

use crate::pill::dots;
use crate::{icons, theme};

/// Something in the message that stands for more than its own words.
#[derive(Debug, Clone, PartialEq)]
pub enum Chip {
    /// A file or a folder, by the path the model is given.
    File(String),
    /// A picture's bytes, and the path it came from when it came from one.
    Image(Image, Option<String>),
    /// A paste too long to read in the box.
    Paste(String),
    /// Words of the chat that what comes after them is about.
    Quote(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Unit {
    Char(char),
    Chip(Chip),
}

impl Unit {
    fn is(&self, test: fn(char) -> bool) -> bool {
        matches!(self, Unit::Char(c) if test(*c))
    }
}

/// A message ready to go: the words, the pictures, and which of the words were chips.
pub struct Sent {
    pub text: String,
    pub images: Vec<Image>,
    pub chips: Vec<String>,
}

/// More lines than this and a paste is a chip.
const PASTE_LINES: usize = 20;

#[derive(Debug, Default)]
pub struct Draft {
    units: Vec<Unit>,
    pub caret: usize,
    /// The draft before each run of deletions, for undo to come back to.
    undo: Vec<(Vec<Unit>, usize)>,
    cutting: bool,
    /// Messages sent from here, and where up has got to in them. `kept` is what was
    /// being written when it started.
    sent: Vec<Vec<Unit>>,
    recall: Option<usize>,
    kept: Vec<Unit>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    /// Nothing but typed characters, for the parts that read commands out of it.
    pub fn plain(&self) -> Option<String> {
        self.units.iter().map(|u| if let Unit::Char(c) = u { Some(*c) } else { None }).collect()
    }

    pub fn set(&mut self, text: &str) {
        self.units = text.chars().map(Unit::Char).collect();
        self.caret = self.units.len();
        self.recall = None;
    }

    fn put(&mut self, unit: Unit) {
        self.cutting = false;
        self.units.insert(self.caret, unit);
        self.caret += 1;
    }

    pub fn insert(&mut self, c: char) {
        match c {
            // A tab draws as nothing and counts as something. Four spaces are what it
            // stands for.
            '\t' => (0..4).for_each(|_| self.put(Unit::Char(' '))),
            '\r' => self.put(Unit::Char('\n')),
            c if c.is_control() && c != '\n' => {}
            c => self.put(Unit::Char(c)),
        }
    }

    pub fn chip(&mut self, chip: Chip) {
        self.put(Unit::Chip(chip));
        // A word typed after a chip is a word of its own.
        if !self.units.get(self.caret).is_some_and(|u| u.is(char::is_whitespace)) {
            self.put(Unit::Char(' '));
        }
    }

    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.lines().count() > PASTE_LINES {
            self.chip(Chip::Paste(text));
        } else {
            text.chars().for_each(|c| self.insert(c));
        }
    }

    /// Put words in at the caret, apart from what is on both sides of it.
    pub fn add(&mut self, words: &str) {
        let apart = |unit: Option<&Unit>| unit.is_some_and(|u| !u.is(char::is_whitespace));
        if apart(self.caret.checked_sub(1).and_then(|at| self.units.get(at))) {
            self.insert(' ');
        }
        words.chars().for_each(|c| self.insert(c));
        if apart(self.units.get(self.caret)) {
            self.insert(' ');
        }
    }

    /// Replace everything from `from` to the caret, which is a word a menu finished.
    pub fn finish_word(&mut self, from: usize, with: Fill) {
        self.units.drain(from..self.caret);
        self.caret = from;
        match with {
            Fill::Chip(chip) => self.chip(chip),
            Fill::Text(text) => text.chars().for_each(|c| self.insert(c)),
        }
    }

    /// The word the caret is at the end of, and where it starts. Only characters: a chip
    /// is a word already.
    pub fn word(&self) -> (usize, String) {
        let from = self.units[..self.caret]
            .iter()
            .rposition(|u| u.is(char::is_whitespace) || matches!(u, Unit::Chip(_)))
            .map_or(0, |at| at + 1);
        let word = self.units[from..self.caret]
            .iter()
            .filter_map(|u| if let Unit::Char(c) = u { Some(*c) } else { None })
            .collect();
        (from, word)
    }

    /// The pictures in it, each with the place it is at.
    pub fn images(&self) -> impl Iterator<Item = (usize, Shown)> {
        self.units.iter().enumerate().filter_map(|(at, unit)| if let Unit::Chip(Chip::Image(image, _)) = unit { Some((at, Shown::from(image))) } else { None })
    }

    // ---- the caret

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn left(&mut self) {
        self.go(self.caret.saturating_sub(1));
    }
    pub fn right(&mut self) {
        self.go(self.caret + 1);
    }
    pub fn go(&mut self, at: usize) {
        self.caret = at.min(self.units.len());
        self.cutting = false;
    }
    fn word_start(&self) -> usize {
        let mut at = self.caret;
        while at > 0 && self.units[at - 1].is(char::is_whitespace) {
            at -= 1;
        }
        if at > 0 && matches!(self.units[at - 1], Unit::Chip(_)) {
            return at - 1;
        }
        while at > 0 && matches!(self.units[at - 1], Unit::Char(c) if !c.is_whitespace()) {
            at -= 1;
        }
        at
    }
    fn word_end(&self) -> usize {
        let (mut at, end) = (self.caret, self.units.len());
        while at < end && self.units[at].is(char::is_whitespace) {
            at += 1;
        }
        if at < end && matches!(self.units[at], Unit::Chip(_)) {
            return at + 1;
        }
        while at < end && matches!(self.units[at], Unit::Char(c) if !c.is_whitespace()) {
            at += 1;
        }
        at
    }
    fn line_start(&self) -> usize {
        self.units[..self.caret].iter().rposition(|u| u.is(|c| c == '\n')).map_or(0, |at| at + 1)
    }
    fn line_end(&self) -> usize {
        self.units[self.caret..].iter().position(|u| u.is(|c| c == '\n')).map_or(self.units.len(), |at| self.caret + at)
    }
    pub fn word_left(&mut self) {
        self.go(self.word_start());
    }
    pub fn word_right(&mut self) {
        self.go(self.word_end());
    }
    pub fn home(&mut self) {
        self.go(self.line_start());
    }
    pub fn end(&mut self) {
        self.go(self.line_end());
    }

    /// One row up or down as the box draws it, keeping the column. `false` when there is
    /// no such row, which is when the arrows mean an earlier message.
    pub fn step(&mut self, by: isize, width: usize) -> bool {
        let rows = self.rows(width);
        let (row, col) = self.at(&rows);
        let Some(&(from, to)) = row.checked_add_signed(by).and_then(|r| rows.get(r)) else { return false };
        let numbers = self.numbers();
        let mut used = 0;
        let mut at = from;
        while at < to && used + self.wide(at, &numbers) <= col {
            used += self.wide(at, &numbers);
            at += 1;
        }
        self.go(at);
        true
    }

    /// An older message, or back towards the one being written.
    pub fn recall(&mut self, by: isize) {
        let end = self.sent.len();
        let at = self.recall.unwrap_or(end);
        let Some(to) = at.checked_add_signed(by).filter(|&to| to <= end && to != at) else { return };
        if at == end {
            self.kept = std::mem::take(&mut self.units);
        }
        self.units = if to == end { std::mem::take(&mut self.kept) } else { self.sent[to].clone() };
        self.recall = (to < end).then_some(to);
        self.go(self.units.len());
    }

    // ---- deleting

    fn cut(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        if !self.cutting {
            self.undo.push((self.units.clone(), self.caret));
        }
        self.units.drain(from..to);
        self.caret = from;
        self.cutting = true;
    }
    pub fn backspace(&mut self) {
        self.cut(self.caret.saturating_sub(1), self.caret);
    }
    pub fn delete(&mut self) {
        self.cut(self.caret, (self.caret + 1).min(self.units.len()));
    }
    pub fn word_back(&mut self) {
        self.cut(self.word_start(), self.caret);
    }
    pub fn word_delete(&mut self) {
        self.cut(self.caret, self.word_end());
    }
    pub fn kill_start(&mut self) {
        // At the start of a line already, the line break is what is left to take.
        let from = self.line_start();
        self.cut(if from == self.caret { from.saturating_sub(1) } else { from }, self.caret);
    }
    pub fn kill_end(&mut self) {
        let to = self.line_end();
        self.cut(self.caret, if to == self.caret { (to + 1).min(self.units.len()) } else { to });
    }
    pub fn clear(&mut self) {
        self.cut(0, self.units.len());
        self.recall = None;
    }
    pub fn undo(&mut self) {
        if let Some((units, caret)) = self.undo.pop() {
            self.units = units;
            self.caret = caret;
            self.cutting = false;
        }
    }

    // ---- sending

    /// The message as it goes out, leaving the draft empty.
    pub fn take(&mut self) -> Sent {
        let numbers = self.numbers();
        let units = std::mem::take(&mut self.units);
        let mut out = Sent { text: String::new(), images: Vec::new(), chips: Vec::new() };
        for (at, unit) in units.iter().enumerate() {
            let chip = match unit {
                Unit::Char(c) => {
                    // The space a chip has after it is nothing at the start of a line.
                    let after = at.checked_sub(1).is_some_and(|at| matches!(units[at], Unit::Chip(Chip::Quote(_))));
                    if !(after && *c == ' ') {
                        out.text.push(*c);
                    }
                    continue;
                }
                Unit::Chip(chip) => chip,
            };
            let said = match chip {
                Chip::File(path) => spoken(path),
                Chip::Image(image, from) => {
                    out.images.push(image.clone());
                    let label = label(chip, numbers[at]);
                    out.chips.push(label.clone());
                    // The path goes along: a picture the model may want to edit is a
                    // file, and its bytes do not say where it is.
                    out.text.push_str(&label);
                    let Some(path) = from else { continue };
                    out.text.push(' ');
                    spoken(path)
                }
                Chip::Paste(text) => {
                    out.text.push_str(text);
                    continue;
                }
                Chip::Quote(text) => {
                    out.text.truncate(out.text.trim_end().len());
                    if !out.text.is_empty() {
                        out.text.push_str("\n\n");
                    }
                    for line in text.lines() {
                        out.text.push_str(format!("> {line}").trim_end());
                        out.text.push('\n');
                    }
                    out.text.push('\n');
                    continue;
                }
            };
            out.text.push_str(&said);
            out.chips.push(said);
        }
        out.text = out.text.trim().to_string();
        self.sent.push(units);
        self.undo.clear();
        self.recall = None;
        self.kept.clear();
        self.cutting = false;
        self.caret = 0;
        out
    }

    /// Put a message back, whole, after it could not be sent.
    pub fn take_back(&mut self) {
        if let Some(units) = self.sent.pop() {
            self.units = units;
            self.caret = self.units.len();
        }
    }

    /// The message as it can be written down, chips and all.
    pub fn save(&self) -> Value {
        let mut out: Vec<Value> = Vec::new();
        for unit in &self.units {
            match (unit, out.last_mut()) {
                (Unit::Char(c), Some(Value::String(s))) => s.push(*c),
                (Unit::Char(c), _) => out.push(json!(c.to_string())),
                (Unit::Chip(Chip::File(path)), _) => out.push(json!({ "file": path })),
                (Unit::Chip(Chip::Image(image, from)), _) => out.push(json!({ "image": image.name, "b64": &*image.b64, "from": from })),
                (Unit::Chip(Chip::Paste(text)), _) => out.push(json!({ "paste": text })),
                (Unit::Chip(Chip::Quote(text)), _) => out.push(json!({ "quote": text })),
            }
        }
        json!({ "caret": self.caret, "units": out })
    }

    pub fn restore(&mut self, saved: &Value) {
        let text = |v: &Value| v.as_str().map(str::to_string);
        self.units = Vec::new();
        for part in saved["units"].as_array().into_iter().flatten() {
            if let Some(words) = part.as_str() {
                self.units.extend(words.chars().map(Unit::Char));
            } else if let Some(path) = text(&part["file"]) {
                self.units.push(Unit::Chip(Chip::File(path)));
            } else if let Some(paste) = text(&part["paste"]) {
                self.units.push(Unit::Chip(Chip::Paste(paste)));
            } else if let Some(quote) = text(&part["quote"]) {
                self.units.push(Unit::Chip(Chip::Quote(quote)));
            } else if let (Some(name), Some(b64)) = (text(&part["image"]), text(&part["b64"])) {
                self.units.push(Unit::Chip(Chip::Image(Image { name, b64: b64.into() }, text(&part["from"]))));
            }
        }
        self.caret = saved["caret"].as_u64().map_or(self.units.len(), |at| (at as usize).min(self.units.len()));
    }

    // ---- drawing

    /// Which picture each unit is, counting from one. A character in words that name a `Topic` has
    /// the mark of that, and the very first one the mark for where the icon goes. Zero for all else.
    fn numbers(&self) -> Vec<usize> {
        let mut n = 0;
        let mut out: Vec<usize> = self
            .units
            .iter()
            .map(|u| match u {
                Unit::Chip(Chip::Image(..)) => {
                    n += 1;
                    n
                }
                _ => 0,
            })
            .collect();
        let mut signed = Vec::new();
        for (from, to, topic) in named(&self.chars()) {
            out[from..to].fill(topic.mark(false));
            if !signed.contains(&topic) {
                out[from] = topic.mark(true);
                signed.push(topic);
            }
        }
        out
    }

    /// One character for each unit, which for a chip is one that is in no word.
    fn chars(&self) -> Vec<char> {
        self.units.iter().map(|u| if let Unit::Char(c) = u { *c } else { '\u{fffc}' }).collect()
    }

    /// Whether computer use or subagents are named in it.
    pub fn names(&self) -> bool {
        !named(&self.chars()).is_empty()
    }

    fn wide(&self, at: usize, numbers: &[usize]) -> usize {
        match &self.units[at] {
            Unit::Char(c) => {
                // The icon is in front of the first letter, and goes where that goes.
                let icon = Topic::signed(numbers[at]).and_then(Topic::icon).map_or(0, |(text, _)| columns(&text));
                icon + unicode_width::UnicodeWidthChar::width(*c).unwrap_or(0)
            }
            Unit::Chip(chip) => columns(&label(chip, numbers[at])),
        }
    }

    /// The rows the draft wraps to, as stretches of units. A row ends where the next one
    /// starts, less a line break; the space a row broke at stays at its end, undrawn.
    pub fn rows(&self, width: usize) -> Vec<(usize, usize)> {
        let width = width.max(1);
        let numbers = self.numbers();
        let mut rows = Vec::new();
        let (mut from, mut used, mut gap) = (0, 0, None);
        let mut at = 0;
        while at < self.units.len() {
            if self.units[at].is(|c| c == '\n') {
                rows.push((from, at));
                (from, used, gap) = (at + 1, 0, None);
                at += 1;
                continue;
            }
            let wide = self.wide(at, &numbers);
            let space = self.units[at].is(|c| c == ' ');
            if used + wide > width && at > from && !space {
                // Back to the last gap when there is one, and through the word when it is
                // longer than a row by itself.
                let to = gap.unwrap_or(at);
                rows.push((from, to));
                (from, used, gap, at) = (to, 0, None, to);
                continue;
            }
            used += wide;
            at += 1;
            if space || matches!(self.units[at - 1], Unit::Chip(_)) {
                gap = Some(at);
            }
        }
        rows.push((from, self.units.len()));
        rows
    }

    /// The caret's row, and its column in it.
    pub fn at(&self, rows: &[(usize, usize)]) -> (usize, usize) {
        // The last row that starts at or before it: where a line wrapped, the caret is at
        // the start of the row under and not past the end of the row above.
        let row = rows.iter().rposition(|&(from, _)| from <= self.caret).unwrap_or(0);
        let numbers = self.numbers();
        let col = (rows[row].0..self.caret.min(rows[row].1)).map(|at| self.wide(at, &numbers)).sum();
        (row, col)
    }

    /// One row as styled text, a chip in amber.
    /// `is_skill` is whether there is a skill called this.
    pub fn runs(&self, (from, to): (usize, usize), is_skill: impl Fn(&str) -> bool) -> Vec<(String, Style)> {
        let numbers = self.numbers();
        let said = self.chars();
        let (skills, goal) = (skills(&said, is_skill), goal(&said));
        let fg = |colour| Style::new().fg(colour);
        let mut out: Vec<(String, Style)> = Vec::new();
        for at in from..to {
            let (said, style) = match &self.units[at] {
                Unit::Char(c) if let Some(topic) = Topic::marked(numbers[at]) => {
                    out.extend(Topic::signed(numbers[at]).and_then(Topic::icon));
                    (c.to_string(), fg(topic.colour()))
                }
                Unit::Char(c) if goal.is_some_and(|(from, to)| (from..to).contains(&at)) => (c.to_string(), theme::goal(theme::page())),
                Unit::Char(c) if skills.iter().any(|&(from, to)| (from..to).contains(&at)) => (c.to_string(), theme::skill(theme::page())),
                Unit::Char(c) => (c.to_string(), fg(theme::text())),
                Unit::Chip(chip @ Chip::File(_)) => (label(chip, 0), theme::file(theme::page())),
                Unit::Chip(chip) => (label(chip, numbers[at]), fg(theme::amber())),
            };
            match out.last_mut() {
                Some((text, last)) if *last == style => text.push_str(&said),
                _ => out.push((said, style)),
            }
        }
        out
    }

    /// The unit under a column of a row, for a click.
    pub fn unit_at(&self, (from, to): (usize, usize), column: usize) -> usize {
        let numbers = self.numbers();
        let mut used = 0;
        for at in from..to {
            used += self.wide(at, &numbers);
            if column < used {
                return at;
            }
        }
        to
    }
}

/// What the agent can be asked for in plain words, which light up as they are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Computer,
    Agents,
}

impl Topic {
    pub const ALL: [Topic; 2] = [Topic::Computer, Topic::Agents];

    pub fn icon(self) -> Option<(String, Style)> {
        icons::sign(match self {
            Topic::Computer => "pointer",
            Topic::Agents => "agents",
        })
    }

    pub fn colour(self) -> Color {
        match self {
            Topic::Computer => theme::computer(),
            Topic::Agents => theme::agents(),
        }
    }

    /// What its characters have in `Draft::numbers`, and the one the icon goes before.
    fn mark(self, first: bool) -> usize {
        2 * self as usize + if first { 1 } else { 2 }
    }
    fn marked(mark: usize) -> Option<Topic> {
        Topic::ALL.into_iter().find(|topic| [topic.mark(true), topic.mark(false)].contains(&mark))
    }
    fn signed(mark: usize) -> Option<Topic> {
        Topic::ALL.into_iter().find(|topic| topic.mark(true) == mark)
    }
}

/// Where `said` names one of those, each as (start, end, which). For computer use that is
/// "computer use", or a request such as "use my computer". `handler/computer.py` and
/// `handler/subagents.py` match the same words, and the tests of both sides read
/// `fixtures/computer_use.json` and `fixtures/subagents.json`.
pub fn named(said: &[char]) -> Vec<(usize, usize, Topic)> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < said.len() {
        let found = named_from(said, at);
        out.extend(found.map(|(end, topic)| (at, end, topic)));
        at = found.map_or(at + 1, |(end, _)| end);
    }
    out
}

/// The end of the words that name something and start at `from`, if there are any. Not inside a
/// longer word or a path, and not where the next word changes the meaning ("use computer vision").
fn named_from(said: &[char], from: usize) -> Option<(usize, Topic)> {
    // Where two start the same, the longer one comes first.
    const DOING: &[&str] = &["using", "use", "controlling", "control", "operating", "operate", "take over", "take control of"];
    const OTHER: &[&str] = &[
        "use", "vision", "science", "graphics", "algebra", "architecture", "engineering", "network", "networks", "networking", "program",
        "programs", "system", "systems", "name", "names", "model", "models", "game", "games", "address",
    ];
    let of_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '\\');
    let letter = |c: char| c.is_alphanumeric() || c == '_';
    let one = |at: usize, words: &[&str]| {
        let is = |word: &&&str| said.get(at..at + word.len()).is_some_and(|s| s.iter().zip(word.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b)));
        words.iter().find(is).map(|word| at + word.len())
    };
    let gap = |at: usize| Some(at + said[at..].iter().take_while(|c| **c == ' ').count()).filter(|to| *to > at);
    let next = |at: usize, words: &[&str]| one(at, words).and_then(gap);

    if from.checked_sub(1).is_some_and(|at| of_word(said[at])) {
        return None;
    }
    let agents = next(from, &["sub", "child"]).or_else(|| one(from, &["sub-", "child-", "sub"])).and_then(|at| one(at, &["agents", "agent"]));
    let computer = || one(from, &["computer use", "computer-use"]).or_else(|| {
        let what = next(from, DOING)?;
        let to = one(what, &["computer"])
            .or_else(|| one(next(what, &["my", "the", "this", "your"])?, &["computer"]))
            .or_else(|| one(next(what, &["my", "this", "your"])?, &["macbook", "mac", "laptop", "pc"]))?;
        let after: String = gap(to).map_or(&[][..], |at| &said[at..]).iter().take_while(|c| letter(**c)).collect();
        (!OTHER.contains(&after.to_ascii_lowercase().as_str())).then_some(to)
    });
    let (to, topic) = agents.map(|to| (to, Topic::Agents)).or_else(|| computer().map(|to| (to, Topic::Computer)))?;
    let more = match said[to..] {
        ['.' | '\'' | '\u{2019}', c, ..] => letter(c),
        [c, ..] => of_word(c),
        [] => false,
    };
    (!more).then_some((to, topic))
}

/// Where a skill is asked for with `$name`, each from where to where. It starts a word, as the
/// worker has it (`skills.invocation`), and only one that there is counts: `$5` is money.
pub fn skills(said: &[char], is_skill: impl Fn(&str) -> bool) -> Vec<(usize, usize)> {
    let starts = |at: usize| said[at] == '$' && at.checked_sub(1).is_none_or(|before| said[before].is_whitespace());
    (0..said.len())
        .filter(|&at| starts(at))
        .map(|at| (at, at + 1 + said[at + 1..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-')).count()))
        .filter(|&(from, to)| is_skill(&said[from + 1..to].iter().collect::<String>()))
        .collect()
}

/// Where a message starts with `/goal`, or with `goal:` and words after it, as (start, end).
/// `inline.parse` in the worker has the same rule.
pub fn goal(said: &[char]) -> Option<(usize, usize)> {
    let start = said.iter().position(|c| !c.is_whitespace())?;
    let end = start + said[start..].iter().take_while(|c| !c.is_whitespace()).count();
    let word: String = said[start..end].iter().collect();
    let more = said[end..].iter().any(|c| !c.is_whitespace());
    (word == "/goal" || word == "goal:" && more).then_some((start, end))
}

/// What a menu puts in place of the word that opened it.
pub enum Fill {
    Text(String),
    Chip(Chip),
}

/// A chip as the box draws it.
fn label(chip: &Chip, number: usize) -> String {
    match chip {
        Chip::File(path) => {
            let slash = if path.ends_with('/') { "/" } else { "" };
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
            format!("@{name}{slash}")
        }
        Chip::Image(..) => format!("[image {number}]"),
        Chip::Paste(text) => format!("[pasted {} lines]", text.lines().count()),
        Chip::Quote(text) => {
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            format!("[reply to \"{}\"]", dots(&words, 30))
        }
    }
}

/// A path as the model reads it: quoted when a space would end it early.
fn spoken(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path.to_string() }
}

/// A file on this machine as a chip: a picture with its bytes, anything else by path.
///
/// The error is a picture's, too large or not really one. The file is still a file, so
/// the caller can say so and attach the path.
pub fn file_chip(path: &str, here: &str) -> (Chip, Option<String>) {
    let near = near(path, here);
    if attach::looks_like_image(path) {
        match attach::read_file(path) {
            Ok(image) => return (Chip::Image(image, Some(near)), None),
            Err(e) => return (Chip::File(near), Some(e)),
        }
    }
    (Chip::File(near), None)
}

/// A path from where the conversation stands when it is under there, whole when it is not
/// or when that is no longer known.
fn near(path: &str, here: &str) -> String {
    if here.is_empty() {
        return path.to_string();
    }
    match std::path::Path::new(path).strip_prefix(here) {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_topic_is_named_where_the_worker_finds_it() {
        for (topic, cases) in [
            (Topic::Computer, include_str!("../../fixtures/computer_use.json")),
            (Topic::Agents, include_str!("../../fixtures/subagents.json")),
        ] {
            for (text, marked) in serde_json::from_str::<Vec<(String, Vec<String>)>>(cases).unwrap() {
                let said: Vec<char> = text.chars().collect();
                let found: Vec<(String, Topic)> = named(&said).into_iter().map(|(from, to, topic)| (said[from..to].iter().collect(), topic)).collect();
                assert_eq!(found, marked.into_iter().map(|words| (words, topic)).collect::<Vec<_>>(), "{text:?}");
            }
        }
    }

    fn draft(text: &str) -> Draft {
        let mut d = Draft::default();
        d.set(text);
        d
    }

    fn drawn(d: &Draft, width: usize) -> Vec<String> {
        d.rows(width).iter().map(|&r| d.runs(r, |_| false).into_iter().map(|(t, _)| t).collect()).collect()
    }

    #[test]
    fn a_reply_goes_out_as_a_quote_over_the_words_about_it() {
        let mut draft = Draft::default();
        draft.chip(Chip::Quote("one\n\ntwo".into()));
        "why?".chars().for_each(|c| draft.insert(c));
        draft.chip(Chip::Quote("three".into()));
        "and this".chars().for_each(|c| draft.insert(c));
        assert_eq!(draft.take().text, "> one\n>\n> two\n\nwhy?\n\n> three\n\nand this");
        // One backspace takes all of it.
        draft.chip(Chip::Quote("one".into()));
        draft.backspace();
        draft.backspace();
        assert!(draft.is_empty());
    }

    #[test]
    fn a_message_comes_back_from_the_file_it_was_kept_in() {
        let mut draft = Draft::default();
        "é \"a\"\n".chars().for_each(|c| draft.insert(c));
        draft.chip(Chip::File("src/a b.rs".into()));
        draft.chip(Chip::Paste("one\ntwo".into()));
        draft.chip(Chip::Quote("said\nbefore".into()));
        draft.chip(Chip::Image(Image { name: "x.png".into(), b64: "AAAA".into() }, Some("/x.png".into())));
        draft.chip(Chip::Image(Image { name: "y.png".into(), b64: "BBBB".into() }, None));
        draft.caret = 3;
        let mut back = Draft::default();
        back.restore(&serde_json::from_str(&draft.save().to_string()).unwrap());
        assert_eq!((back.units(), back.caret), (draft.units(), 3));
        back.restore(&Value::Null);
        assert!(back.is_empty());
    }

    #[test]
    fn a_chip_is_one_step_for_the_caret_and_one_backspace() {
        let mut d = draft("see ");
        d.chip(Chip::File("src/a b.rs".into()));
        assert_eq!(drawn(&d, 40), ["see @a b.rs "]);
        d.left();
        d.left();
        assert_eq!(d.caret, 4);
        d.right();
        d.backspace();
        assert_eq!(drawn(&d, 40), ["see  "]);
        d.undo();
        d.go(99);
        d.word_left();
        assert_eq!(d.caret, 4, "a word back lands in front of the chip");
        assert_eq!(d.take().text, "see \"src/a b.rs\"");
    }

    #[test]
    fn pictures_are_numbered_in_the_order_they_stand() {
        let shot = |n: &str| Chip::Image(Image { name: n.into(), b64: n.into() }, None);
        let mut d = Draft::default();
        d.chip(shot("second"));
        d.go(0);
        d.chip(shot("first"));
        let sent = d.take();
        assert_eq!(sent.text, "[image 1] [image 2]");
        assert_eq!(sent.images.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["first", "second"]);
        assert!(d.is_empty());
        d.recall(-1);
        assert_eq!(d.take().images.len(), 2, "a recalled message still has its pictures");
    }

    #[test]
    fn a_long_paste_is_a_chip_and_is_sent_whole() {
        let mut d = draft("read ");
        let long = "line\r\n".repeat(30);
        d.paste(&long);
        assert_eq!(drawn(&d, 40), ["read [pasted 30 lines] "]);
        assert_eq!(d.take().text.lines().count(), 30);
        d.paste("two\nlines");
        assert_eq!(drawn(&d, 40), ["two", "lines"]);
    }

    #[test]
    fn rows_break_on_words_and_never_past_the_width() {
        assert_eq!(drawn(&draft("one two three"), 8), ["one two ", "three"]);
        assert_eq!(drawn(&draft("abcdefghij"), 4), ["abcd", "efgh", "ij"]);
        assert_eq!(drawn(&draft("a\n\nb"), 4), ["a", "", "b"]);
        assert_eq!(drawn(&draft("日本語"), 4), ["日本", "語"]);
        // The caret after a wrap is on the row under, at its start.
        let mut d = draft("one two three");
        d.go(8);
        assert_eq!(d.at(&d.rows(8)), (1, 0));
        d.go(13);
        assert_eq!(d.at(&d.rows(8)), (1, 5));
    }

    #[test]
    fn up_moves_through_the_rows_and_then_through_what_was_sent() {
        let mut d = draft("first");
        d.take();
        d.set("one two three");
        assert!(d.step(-1, 8));
        assert_eq!(d.caret, 5, "the column is kept");
        assert!(!d.step(-1, 8));
        d.recall(-1);
        assert_eq!(d.plain().unwrap(), "first");
        d.recall(-1);
        assert_eq!(d.plain().unwrap(), "first", "there is nothing older");
        d.recall(1);
        assert_eq!(d.plain().unwrap(), "one two three", "what was being written comes back");
    }

    #[test]
    fn one_undo_takes_back_one_run_of_deleting() {
        let mut d = draft("one two");
        d.backspace();
        d.word_back();
        d.insert('x');
        d.clear();
        d.undo();
        assert_eq!(d.plain().unwrap(), "one x");
        d.undo();
        assert_eq!(d.plain().unwrap(), "one two");
    }
}
