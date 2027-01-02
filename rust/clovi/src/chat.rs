//! The chat: what has been said and done, as lines at a width.
//!
//! Built whole and then looked at through a window, so a scroll offset is exact: one
//! line here is one line on the screen. Everything a click or a jump needs to know about
//! a line is kept beside it, so there is no second idea of where anything was drawn.

use std::collections::HashSet;
use std::ops::Range;

use cuacode::steps::{self, Block, JOIN, Kind, Step, Tone, Turn};
use cuacode::transcript::{Mood, Outcome, Row, Transcript};
use cuacode::wire::{Compacted, Context, KeptSkill};
use cuacode_term::markdown::formatted;
use cuacode_term::picture::Pictures;
use cuacode_term::text::{Link, Run, clip, clip_runs, columns, runs_width, wrap_runs};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::blocks::{self, Piece};
use crate::composer::{Topic, goal, named, skills};
use crate::icons;
use crate::menu::Item;
use crate::prose::{self, Refs};
use crate::{theme, when};

/// What pressing a line does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    /// Open or close what this row's line stands for.
    Toggle(usize),
    /// Show this call's whole result.
    Call(usize),
    /// Open or close the thought being written. The second row is the line of work above it,
    /// where the thought can go when it ends.
    Live(usize, Option<usize>),
}

/// One line of the chat, and what is known about it.
pub struct Drawn {
    pub line: Line<'static>,
    /// The row it was drawn from, which is what a scroll position is kept against.
    pub row: usize,
    pub press: Option<Press>,
    /// Columns at its start that are a margin or a mark, and no part of the text.
    pub lead: usize,
    /// What was between this and the line above when it is the rest of that one: a space,
    /// or nothing where a long word was cut. A copy puts the two back together with it.
    pub joined: Option<&'static str>,
    /// The ground it stands on, when that is not the page.
    pub ground: Option<Ground>,
    /// The colour of the light going over it, while it is still being worked on.
    pub glow: Option<Color>,
}

/// Which row of a filled stretch a line is. The first and the last are half a row high,
/// drawn with a half block, so the words inside have air without a whole row of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ground {
    pub part: Part,
    pub colour: Color,
    /// The columns it covers, the second not included.
    pub from: usize,
    pub to: usize,
    /// A word at its right end, where the line leaves room.
    pub tag: String,
}

/// Something with a copy button: the line and the column the button is at, counted to its
/// right end, and what it copies.
pub struct Whole {
    pub line: usize,
    pub right: usize,
    pub text: String,
}

#[derive(Default)]
pub struct Chat {
    pub lines: Vec<Drawn>,
    pub links: Vec<Link>,
    /// What can be copied whole: blocks of code and tables.
    pub copies: Vec<Whole>,
    /// Each message you sent: its row, and the line it starts on.
    pub asks: Vec<(usize, usize)>,
    /// When the first of the endings that say only a time has to say its date as well, in
    /// seconds since 1970.
    pub dated: Option<i64>,
    /// The columns to the left of all text. A mark hangs in the last two of them.
    margin: usize,
    /// What all of it was laid out for. Another width is another chat.
    kept: Kept,
    turns: Vec<Laid>,
    growing: Option<Growing>,
}

#[derive(Default)]
struct Kept {
    width: usize,
    tight: bool,
    all: bool,
    open: HashSet<usize>,
    /// How many chips and skills are known.
    chips: (usize, usize),
    lost: usize,
    style: when::Style,
}

/// How much of each list there is at some point of the chat.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct At {
    lines: usize,
    links: usize,
    copies: usize,
    asks: usize,
}

impl At {
    /// The same point, once what was at `from` is at `to`.
    fn moved(self, from: At, to: At) -> At {
        At {
            lines: self.lines + to.lines - from.lines,
            links: self.links + to.links - from.links,
            copies: self.copies + to.copies - from.copies,
            asks: self.asks + to.asks - from.asks,
        }
    }
}

/// A turn as it was laid out: where it starts and what each part of it was made from, so
/// that the next frame begins at the first part that is made from something else.
struct Laid {
    from: usize,
    user: Option<usize>,
    /// Whether the message was open, which a long one can be.
    asked: (bool, bool),
    start: At,
    /// Where the message ends and the first block starts.
    head: At,
    blocks: Vec<(Made, At)>,
    /// The live thought or running call, unless the last block draws it, and the ending.
    last: (Option<Now>, Option<String>),
}

/// Everything a block is drawn from. Rows are only ever added and a result comes once, so
/// besides the block itself that is how long its text is and what is open in it.
#[derive(PartialEq, Debug)]
struct Made {
    block: Block,
    text: usize,
    open: bool,
    thoughts: Vec<usize>,
    live: bool,
    glow: bool,
    /// For what the runtime told the model: whether the next block goes on the same line.
    joins: bool,
    /// The live thought or running call, drawn as the last step of an open line of work.
    now: Option<Now>,
}

/// The thought being written or the running call, at the end of the chat.
#[derive(PartialEq, Debug)]
struct Now {
    row: usize,
    kind: Kind,
    said: String,
    /// The length of an open thought so far, so that new words redraw it.
    open: Option<usize>,
    /// The line of work above it.
    above: Option<usize>,
}

/// The answer that is being written, as far as nothing that is still to come can change
/// how it is drawn.
struct Growing {
    row: usize,
    refs: Refs,
    start: At,
    /// How much of the text that is, and the end of it here.
    text: usize,
    at: At,
    /// Whether it ends in prose, which the blank lines after it are then part of.
    prose: bool,
}

/// What is open, and what else the chat needs besides the conversation.
#[derive(Default)]
pub struct Look<'a> {
    pub open: Option<&'a HashSet<usize>>,
    /// Everything opened at once, in which case `open` holds the ones closed again.
    pub all: bool,
    /// The newest line of the thought being written.
    pub thought: &'a str,
    /// A call with no result yet is running. False while it waits for a person's OK.
    pub calling: bool,
    /// Words that were chips when they were sent.
    pub chips: Option<&'a HashSet<String>>,
    /// The skills there are, which a message can ask for with `$name`.
    pub skills: &'a [Item],
    /// The pill still has the last turn's figures, so the chat does not say them yet.
    pub hold_end: bool,
    /// No room for a margin in front of the marks.
    pub tight: bool,
    /// Seconds since 1970, which is what an ending is old against.
    pub now: i64,
    /// How that is written.
    pub style: when::Style,
    /// What draws the pictures sent with a message, where there is something that does.
    pub pictures: Option<&'a Pictures>,
}

impl Look<'_> {
    fn is_open(&self, row: usize) -> bool {
        self.all != self.open.is_some_and(|set| set.contains(&row))
    }
}

/// A message longer than this shows its head until it is opened.
const LONG: usize = 12;
/// How many lines what went along with a message has until it is opened.
const BESIDE: usize = 3;
/// More things than this opened or closed at once, and the chat is laid out whole.
const MANY: usize = 16;

impl Chat {
    pub fn build(log: &Transcript, look: &Look, width: usize) -> Chat {
        let mut chat = Chat::default();
        chat.update(log, look, width);
        chat
    }

    /// Lay out what has changed since the last time, or all of it when it would all look
    /// different. A different conversation needs a new `Chat`.
    pub fn update(&mut self, log: &Transcript, look: &Look, width: usize) {
        let none = HashSet::new();
        let (open, chips) = (look.open.unwrap_or(&none), (look.chips.map_or(0, HashSet::len), look.skills.len()));
        let lost = look.pictures.map_or(0, Pictures::lost);
        let kept = &self.kept;
        let older = self.dated.is_some_and(|at| at <= look.now);
        let changed: Vec<usize> = kept.open.symmetric_difference(open).copied().collect();
        let other = (kept.width, kept.tight, kept.all, kept.chips, kept.lost, kept.style) != (width, look.tight, look.all, chips, lost, look.style);
        self.margin = if look.tight { 2 } else { 4 };
        // The last two turns are looked at every time: the newest is being written, and a
        // message typed into the one before it can turn out to be the start of the newest.
        let settled = log.spans().len().checked_sub(2).map_or(0, |at| log.spans()[at].from);
        let mut first = self.turns.iter().rposition(|t| t.from <= settled).unwrap_or(0);
        if older || other || changed.len() > MANY {
            self.back_to(At::default());
            self.turns.clear();
            (self.dated, self.growing, first) = (None, None, 0);
            self.kept = Kept { width, tight: look.tight, all: look.all, open: open.clone(), chips, lost, style: look.style };
        } else if !changed.is_empty() {
            let mut turns: Vec<usize> = changed.iter().filter_map(|&key| self.turn_of(key.min(thought_key(key)))).filter(|&n| n < first).collect();
            turns.sort_unstable();
            turns.dedup();
            turns.into_iter().for_each(|n| self.again(log, look, n, width));
            self.kept.open.clone_from(open);
        }
        let turns = steps::turns_from(log, self.turns.get(first).map_or(0, |t| t.from));
        let end = first + turns.len();
        for (n, turn) in (first..).zip(turns) {
            let newest = n + 1 == end;
            self.turn(log, look, turn, n, newest && log.running().is_some(), newest && look.hold_end, width);
        }
        if let Some(gone) = self.turns.get(end).map(|t| t.start) {
            self.back_to(gone);
            self.turns.truncate(end);
        }
    }

    fn here(&self) -> At {
        At { lines: self.lines.len(), links: self.links.len(), copies: self.copies.len(), asks: self.asks.len() }
    }

    fn back_to(&mut self, at: At) {
        self.lines.truncate(at.lines);
        self.links.truncate(at.links);
        self.copies.truncate(at.copies);
        self.asks.truncate(at.asks);
    }

    /// The turn a row is drawn in. A message can be drawn in the turn after its own.
    fn turn_of(&self, row: usize) -> Option<usize> {
        self.turns.iter().position(|t| t.user == Some(row)).or_else(|| self.turns.partition_point(|t| t.from <= row).checked_sub(1))
    }

    /// Lay out one turn that is over again, and move what is under it to where that ends.
    fn again(&mut self, log: &Transcript, look: &Look, n: usize, width: usize) {
        let Some(turn) = steps::turns_from(log, self.turns[n].from).into_iter().next() else { return };
        let was = self.turns[n + 1].start;
        let mut lines = self.lines.split_off(was.lines);
        let links = self.links.split_off(was.links);
        let copies = self.copies.split_off(was.copies);
        let asks = self.asks.split_off(was.asks);
        let under = self.turns.split_off(n + 1);
        self.back_to(self.turns[n].start);
        self.turns.truncate(n);
        self.turn(log, look, turn, n, false, false, width);

        // The blank line between the two is the next one's, unless this one ends in one.
        let end = self.here();
        let air = |line: Option<&Drawn>| line.is_some_and(|l| l.line.width() == 0 && l.ground.is_none());
        let (mut from, mut to) = (was, end);
        match (air(self.lines.last()), air(lines.first())) {
            (true, true) => {
                lines.remove(0);
                from.lines += 1;
            }
            (false, false) => {
                self.gap();
                to.lines = self.lines.len();
            }
            (false, true) => lines[0].row = self.lines.last().map_or(0, |l| l.row),
            (true, false) => {}
        }
        let line = |at: usize| at + to.lines - from.lines;
        self.lines.extend(lines);
        self.links.extend(links.into_iter().map(|l| Link { line: line(l.line), ..l }));
        self.copies.extend(copies.into_iter().map(|c| Whole { line: line(c.line), ..c }));
        self.asks.extend(asks.into_iter().map(|(row, at)| (row, line(at))));
        self.turns.extend(under.into_iter().map(|mut t| {
            t.start = if t.start == was { end } else { t.start.moved(from, to) };
            // Nothing was between the start and the message of a turn that has none.
            t.head = if t.head == was { end } else { t.head.moved(from, to) };
            t.blocks.iter_mut().for_each(|(_, at)| *at = at.moved(from, to));
            t
        }));
        self.growing.iter_mut().for_each(|g| g.at = g.at.moved(from, to));
    }

    /// Lay out the `n`th turn, from the first part of it that is not as it was.
    #[allow(clippy::too_many_arguments)]
    fn turn(&mut self, log: &Transcript, look: &Look, turn: Turn, n: usize, live: bool, hold: bool, width: usize) {
        let asked = turn.user.map_or((false, false), |row| (look.is_open(row), told_more(log, row)));
        let ending = self.ending(&turn, look, width).filter(|_| !hold);
        let mut now = if live { now(log, look, &turn.blocks) } else { None };
        let mut made = made(log, look, turn.blocks, live);
        // An open line of work takes it as its last step. On a closed one the light already
        // says that a call runs, so only a thought is drawn under it.
        if let Some(part) = made.last_mut().filter(|part| matches!(part.block, Block::Steps(_))) {
            if part.open {
                part.now = now.take();
                part.glow &= part.now.is_none();
            } else {
                now = now.filter(|now| now.kind == Kind::Think);
            }
        }
        let last = (now, ending);
        let old = self.turns.get_mut(n).filter(|t| (t.from, t.user, t.asked) == (turn.from, turn.user, asked));
        if old.as_ref().is_some_and(|t| t.last == last && t.blocks.iter().map(|(made, _)| made).eq(&made)) {
            return;
        }
        let (start, head, mut blocks) = if let Some(t) = old {
            (t.start, t.head, std::mem::take(&mut t.blocks))
        } else {
            let start = self.turns.get(n).map_or(self.here(), |t| t.start);
            self.back_to(start);
            if let Some(row) = turn.user {
                self.user(log, look, row, width);
            }
            (start, self.here(), Vec::new())
        };
        self.turns.truncate(n);

        let mut same = blocks.iter().zip(&made).take_while(|((was, _), now)| was == *now).count();
        // A line for several of them is started from its first.
        while same > 0 && made[same - 1].joins {
            same -= 1;
        }
        // There can be more of the answer that was being written, and most of it stays.
        let text = |made: Option<&Made>| made.map(|m| &m.block).filter(|b| matches!(b, Block::Text(_))).cloned();
        let goes_on = text(made.get(same)).filter(|now| text(blocks.get(same).map(|(made, _)| made)).as_ref() == Some(now));
        self.growing = self.growing.take().filter(|g| goes_on == Some(Block::Text(g.row)));
        blocks.truncate(same);
        self.back_to(self.growing.as_ref().map(|g| g.at).or(blocks.last().map(|&(_, at)| at)).unwrap_or(head));

        let (mut told, bare) = (Vec::new(), made.is_empty());
        for part in made.into_iter().skip(same) {
            self.block(log, look, &part, blocks.last().map(|(made, _)| &made.block), &mut told, width);
            let end = self.here();
            blocks.push((part, end));
        }
        if let Some(now) = &last.0 {
            // `block` puts this gap above a step, so the line does not jump when it becomes one.
            if bare || matches!(blocks.last(), Some((Made { block: Block::Said(_) | Block::Other(_), .. }, _))) {
                self.gap();
            }
            self.now(log, now, None, width);
        }
        if let Some(said) = &last.1 {
            self.gap();
            // Under the last row it had, so a place in the chat is still counted in order.
            let row = self.lines.last().map_or(0, |l| l.row);
            self.one(row, None, dotted(said, theme::gray()), width);
        }
        self.turns.push(Laid { from: turn.from, user: turn.user, asked, start, head, blocks, last });
    }

    /// One block, under the one before it.
    fn block(&mut self, log: &Transcript, look: &Look, made: &Made, before: Option<&Block>, told: &mut Vec<usize>, width: usize) {
        // What the runtime told the model, all of it on one line.
        if let Some(row) = for_the_model(log, &made.block) {
            told.push(row);
            if !made.joins {
                self.told(log, look, &std::mem::take(told), width);
            }
            return;
        }
        if let Some(growing) = self.growing.take() {
            return self.reply(log, growing.row, Some(growing), width);
        }
        // Work sits right under the words that announced it, and close together: a run
        // of it is one thing to read. Words get air.
        let work = matches!(made.block, Block::Steps(_) | Block::Call(_) | Block::Edits(_));
        // Questions one after the other are one thing too.
        let asked = |b: &Block| matches!(b, Block::Other(row) if log.question(*row).is_some());
        let goes_on = asked(&made.block) && before.is_some_and(asked);
        if !goes_on && (!work || before.is_none_or(|b| matches!(b, Block::Said(_) | Block::Other(_)))) {
            self.gap();
        }
        let at = self.lines.len();
        match &made.block {
            Block::Text(row) => self.reply(log, *row, None, width),
            Block::Said(row) => self.user(log, look, *row, width),
            Block::Steps(steps) => self.steps(log, look, steps, made.now.as_ref(), width),
            Block::Call(step) => self.call(log, step, width),
            Block::Edits(steps) => self.edits(log, look, steps, width),
            Block::Other(row) => self.other(log, look, *row, made.live, width),
        }
        // The newest work, for as long as nothing has been said after it.
        if made.glow && let Block::Steps(steps) = &made.block {
            self.lines[at].glow = Some(theme::work(steps::mostly(steps)));
        }
    }

    /// How a turn ended and when. The figures make room for the time, from the right.
    fn ending(&mut self, turn: &Turn, look: &Look, width: usize) -> Option<String> {
        let said = steps::end_line(turn)?;
        let time = turn.end.and_then(|end| end.at).and_then(|at| when::said(at, look.now, look.style)).map(|(time, until)| {
            self.dated = self.dated.into_iter().chain(until).min();
            time
        });
        let mut parts: Vec<&str> = said.split(JOIN).collect();
        let whole = |parts: &[&str]| parts.iter().copied().chain(time.as_deref()).collect::<Vec<_>>().join(JOIN);
        while parts.len() > 1 && columns(&whole(&parts)) + self.margin > width {
            parts.pop();
        }
        Some(whole(&parts))
    }

    fn user(&mut self, log: &Transcript, look: &Look, row: usize, width: usize) {
        let Row::User { text, images, voice, with } = &log.rows[row] else { return };
        self.gap();
        self.asks.push((row, self.lines.len()));
        self.blank(row);
        let start = self.lines.len();
        let inner = width.saturating_sub(self.margin - 2);
        // The dot that is in the message box while somebody talks.
        let sign = match (log.from_agent(row), voice) {
            (true, _) => icons::robot(),
            (_, true) => ("\u{25cf}", theme::blue()),
            _ => (">", theme::gray()),
        };
        let mark = |first| if first { Some(sign) } else { None };
        let mut paint = Paint::new(text, theme::raised(), theme::bright());
        // What a model writes has markdown in it, and what a person types is shown as typed.
        let (written, typed) = if log.from_agent(row) { (formatted(text, fg(theme::bright()), inner.saturating_sub(self.margin)), "") } else { (Vec::new(), text.as_str()) };
        for runs in &written {
            let first = mark(self.lines.len() == start);
            self.wrapped(row, self.margin, first, runs, inner);
        }
        for line in typed.split('\n').filter(|_| written.is_empty()) {
            let first = mark(self.lines.len() == start);
            // What it is a reply to has a bar beside it, as a quote in an answer does.
            if let Some(quoted) = line.strip_prefix("> ").or((line == ">").then_some("")) {
                self.flow(row, self.margin, first, &[("│ ".to_string(), fg(theme::faint()))], &[(quoted.to_string(), fg(theme::soft()))], inner);
                continue;
            }
            self.wrapped(row, self.margin, first, &paint.line(line, look), inner);
        }
        // A picture is named in the text where it was sent from here. Reopened, or sent
        // from another frontend, its name is all there is.
        if !images.is_empty() && !text.contains("[image ") {
            let names = images.iter().map(|i| format!("[{}]", i.name)).collect::<Vec<_>>().join(" ");
            self.wrapped(row, self.margin, mark(text.is_empty()), &[(names, fg(theme::amber()))], inner);
        }
        let drawn = self.lines.len() - start;
        if drawn > LONG + 1 {
            if !look.is_open(row) {
                self.lines.truncate(start + LONG);
                self.links.retain(|l| l.line < start + LONG);
                let more = steps::count(drawn - LONG, "more line");
                self.one(row, None, vec![(format!("... {more}"), fg(theme::gray()))], inner);
            }
            for line in &mut self.lines[start..] {
                line.press = Some(Press::Toggle(row));
            }
        }
        // What the model got besides, all of it, and in two lines until somebody opens it.
        if let Some(said) = with.as_ref().and_then(|with| beside(with)) {
            let from = self.lines.len();
            self.wrapped(row, self.margin, None, &[(said, fg(theme::gray()))], inner);
            if self.lines.len() - from > BESIDE {
                if !look.is_open(row) {
                    self.lines.truncate(from + BESIDE - 1);
                    self.links.retain(|l| l.line < from + BESIDE - 1);
                    self.one(row, None, vec![("... show all of what was sent along".into(), fg(theme::gray()))], inner);
                }
                for line in &mut self.lines[from..] {
                    line.press = Some(Press::Toggle(row));
                }
            }
        }
        self.blank(row);
        // Only as wide as its words, with the same air on both sides.
        let wide = self.lines[start..].iter().map(|l| l.line.width()).max().unwrap_or(0);
        let place = with.as_ref().map_or("", |with| with.place.as_str());
        let tag = if !*voice { String::new() } else if place.is_empty() { "voice".into() } else { format!("voice, {place}") };
        // With room for the tag after the first line.
        let wide = if *voice { wide.max(self.lines[start].line.width() + 3 + columns(&tag)) } else { wide };
        self.ground(start - 1, theme::raised(), (0, (wide + self.margin - 2).min(width)), &tag);
        // None of it is text, so none of it is copied.
        for mut runs in look.pictures.map(|p| p.gallery(images, inner.saturating_sub(self.margin))).unwrap_or_default() {
            runs.insert(0, lead(self.margin, None));
            self.line(row, None, runs_width(&runs), runs);
        }
    }

    /// An answer. One that is still being written goes on from where it was last certain.
    fn reply(&mut self, log: &Transcript, row: usize, growing: Option<Growing>, width: usize) {
        let Row::Content { text, .. } = &log.rows[row] else { return };
        let refs = prose::refs(text);
        let start = growing.as_ref().map_or(self.here(), |g| g.start);
        // An address that arrives late changes the words that were waiting for it.
        let mut growing = growing.filter(|g| g.refs == refs);
        let fresh = growing.is_none();
        if fresh {
            self.back_to(start);
        }
        let (mut from, mut prose) = growing.as_ref().map_or((0, false), |g| (g.text, g.prose));
        if log.open_row() == Some(row) && let Some(sure) = blocks::sure(&text[from..]) {
            prose = self.pieces(row, text, from..from + sure, &refs, prose, width);
            from += sure;
            growing = Some(Growing { row, refs: refs.clone(), start, text: from, at: self.here(), prose });
        }
        self.pieces(row, text, from..text.len(), &refs, prose, width);
        let start = start.lines;
        while self.lines.len() > start + 1 && self.lines.last().is_some_and(|l| l.line.width() == 0 && l.ground.is_none()) {
            self.lines.pop();
        }
        // The mark in front of it all is on what is kept, so there has to be a line of that.
        self.growing = growing.filter(|g| log.open_row() == Some(row) && (start + 1..=self.lines.len()).contains(&g.at.lines));
        if !fresh {
            return;
        }
        // On the first line with words on it, which in a block of code is not its first.
        let at = start + usize::from(self.lines.get(start).is_some_and(|l| l.ground.is_some()));
        if let Some(line) = self.lines.get_mut(at) {
            let margin = self.margin;
            let lead = line.lead.max(margin);
            let mut spans = vec![Span::raw(" ".repeat(margin - 2)), Span::styled("●", fg(theme::bright())), Span::raw(" ".repeat(lead - margin + 1))];
            // The lead is always a span of its own, and the first.
            spans.extend(line.line.spans.drain(..).skip(1));
            line.line.spans = spans;
        }
    }

    /// Lay out part of an answer. `prose` is whether what is above it ends in prose, and
    /// what comes back is whether this does.
    fn pieces(&mut self, row: usize, text: &str, part: Range<usize>, refs: &Refs, mut prose: bool, width: usize) -> bool {
        let (margin, room) = (self.margin, width.saturating_sub(self.margin));
        // Blank lines between two stretches of prose are drawn, and any others are not.
        let above = &text[..part.start];
        let blank = (above.len() - above.trim_end_matches('\n').len()).saturating_sub(1);
        for (n, piece) in blocks::pieces(&text[part]).into_iter().enumerate() {
            match piece {
                Piece::Prose(said) => {
                    if prose && n == 0 && blank > 0 {
                        self.prose(row, &"\n".repeat(blank), refs, width);
                    }
                    self.prose(row, &said, refs, width);
                    prose = true;
                }
                Piece::Code(lang, code) => {
                    self.blank(row);
                    let from = self.lines.len();
                    for runs in blocks::code(&code, &lang) {
                        self.flow(row, margin + 2, None, &[], &runs, width.saturating_sub(4 + icons::copy_width() as usize));
                    }
                    if !code.is_empty() {
                        self.copies.push(Whole { line: from, right: width - 2, text: code.join("\n") });
                    }
                    self.blank(row);
                    self.ground(from - 1, theme::sunken(), (margin, width), &lang);
                    prose = false;
                }
                Piece::Table(rows) => {
                    let button = icons::copy_width() as usize + 1;
                    let Some((lines, links)) = blocks::table(&rows, room.saturating_sub(button), refs) else {
                        self.prose(row, &rows.join("\n"), refs, width);
                        prose = false;
                        continue;
                    };
                    // A block of code already ends in air.
                    if self.lines.last().is_some_and(|l| l.row == row && l.ground.is_none()) {
                        self.gap();
                    }
                    let at = self.lines.len();
                    self.links.extend(links.into_iter().map(|l| Link { line: at + l.line, col: margin + l.col, ..l }));
                    let right = margin + runs_width(&lines[0]) + button;
                    self.copies.push(Whole { line: at + 1, right, text: rows.join("\n") });
                    for mut runs in lines {
                        runs.insert(0, (" ".repeat(margin), Style::new()));
                        self.line(row, None, margin, runs);
                    }
                    self.gap();
                    prose = false;
                }
            }
        }
        prose
    }

    fn prose(&mut self, row: usize, said: &str, refs: &Refs, width: usize) {
        for runs in formatted(&prose::plain(said, refs), fg(theme::text()), width.saturating_sub(self.margin)) {
            let runs: Vec<Run> = runs.into_iter().map(blocks::weigh).collect();
            self.wrapped(row, self.margin, None, &runs, width);
        }
    }

    /// A stretch of work: what it was called and what it took, or what was done when it
    /// has no name. The mark in front has the colour of the work, and turns when it opens.
    fn steps(&mut self, log: &Transcript, look: &Look, steps: &[Step], now: Option<&Now>, width: usize) {
        let row = steps[0].row;
        let gray = fg(theme::gray());
        let runs = match steps::name(steps) {
            Some(name) => {
                let room = width.saturating_sub(self.margin + columns(name) + 3);
                vec![(name.to_string(), fg(theme::text())), (format!("   {}", steps::tally(steps, room)), fg(theme::faint()))]
            }
            None => verb(&steps::summary(steps, width.saturating_sub(self.margin)), theme::work(steps[0].kind), gray),
        };
        self.one(row, Some(Press::Toggle(row)), runs, width);
        self.mark(look.is_open(row), theme::work(steps::mostly(steps)));
        if !look.is_open(row) {
            return;
        }
        // What came of a thought stands under it.
        let first = steps.iter().position(|s| s.kind == Kind::Think).unwrap_or(steps.len());
        let details: Vec<_> = steps.iter().map(|s| steps::detail(s, log)).collect();
        let deep = |n: usize| self.margin + if n > first { 4 } else { 2 };
        // The column the figures stand in: past the longest step, and never past the edge.
        let room = width.saturating_sub(self.margin + 4);
        let across = details.iter().map(|(said, _)| columns(said) + 3).max().unwrap_or(0).clamp(24, 56.max(room / 2));
        let deep: Vec<usize> = (0..steps.len()).map(deep).collect();
        for (n, (step, (said, found))) in steps.iter().zip(details).enumerate() {
            if let Row::Thinking { text, .. } = &log.rows[step.row] {
                let lead = self.margin + 2;
                let key = thought_key(step.row);
                let open = look.open.is_some_and(|set| set.contains(&key));
                let colour = theme::work(Kind::Think);
                let mut runs = vec![("  ".to_string(), gray)];
                if step.target.is_empty() {
                    runs.extend(verb(&said, colour, gray));
                } else {
                    runs.push((step.target.clone(), fg(theme::soft())));
                    runs.push((format!("   {}", said.to_lowercase()), fg(theme::faint())));
                }
                self.one(step.row, Some(Press::Toggle(key)), runs, width);
                self.mark_in(open, colour);
                if open {
                    self.thought(step.row, text, lead, width);
                }
                continue;
            }
            let lead = deep[n];
            let found = found.unwrap_or_default();
            let across = across.min(room.saturating_sub(columns(&found)));
            // What was done, and then to what. A command is read as one.
            let at = said.find(' ').map_or(said.len(), |at| at + 1);
            let mut runs = vec![(" ".repeat(lead), gray), (said[..at].to_string(), fg(theme::work(step.kind)))];
            match step.kind {
                Kind::Run => runs.extend(blocks::command(&said[at..])),
                _ => runs.push((said[at..].to_string(), fg(theme::soft()))),
            }
            let most = lead + if found.is_empty() { width.saturating_sub(lead) } else { across.saturating_sub(2) };
            if runs_width(&runs) > most {
                runs = clip_runs(&runs, most.saturating_sub(2));
                if let Some((text, _)) = runs.last_mut() {
                    *text = format!("{}...", text.trim_end_matches('\u{2026}').trim_end());
                }
            }
            if !found.is_empty() {
                runs.push((" ".repeat((lead + across).saturating_sub(runs_width(&runs))), gray));
                runs.push((found, fg(theme::faint())));
            }
            self.line(step.row, Some(Press::Call(step.row)), lead, runs);
        }
        if let Some(now) = now {
            let deep = if now.kind != Kind::Think && first < steps.len() { 4 } else { 2 };
            self.now(log, now, Some(deep), width);
        }
        self.gap();
    }

    /// Draw the live thought or the running call. `deep` is how far to indent it as a step of
    /// the work above, and `None` gives it its own line. An open thought shows all its words.
    fn now(&mut self, log: &Transcript, now: &Now, deep: Option<usize>, width: usize) {
        let (at, colour) = (self.lines.len(), theme::work(now.kind));
        let lead = self.margin + deep.unwrap_or(0);
        let pad = deep.map(|deep| (" ".repeat(deep), Style::new()));
        if let Row::Thinking { text, .. } = &log.rows[now.row] {
            // The newest words come last, so cut from the front.
            let (said, tone) = if now.open.is_some() { (now.said.clone(), theme::soft()) } else { (last_words(&now.said, width.saturating_sub(lead).max(8)), theme::faint()) };
            self.one(now.row, Some(Press::Live(now.row, now.above)), pad.into_iter().chain([(said, fg(tone))]).collect(), width);
            if deep.is_some() {
                self.mark_in(now.open.is_some(), colour);
            } else {
                self.mark(now.open.is_some(), colour);
            }
            if now.open.is_some() {
                self.thought(now.row, text, self.margin + 2, width);
            }
        } else {
            let runs = pad.into_iter().chain(verb(&now.said, colour, fg(theme::soft()))).collect();
            self.one(now.row, Some(Press::Call(now.row)), runs, width);
        }
        self.lines[at].lead = lead;
        self.lines[at].glow = Some(colour);
    }

    /// The words of a thought, behind a bar that shows where the thought stops and the work
    /// goes on.
    fn thought(&mut self, row: usize, text: &str, lead: usize, width: usize) {
        let bar = [("│ ".to_string(), fg(theme::mix(theme::page(), theme::work(Kind::Think), 0.45)))];
        for line in text.trim().split('\n') {
            self.flow(row, lead, None, &bar, &[(line.to_string(), fg(theme::gray()))], width);
        }
    }

    /// The mark from `mark`, for a step, which is indented by two columns.
    fn mark_in(&mut self, open: bool, colour: Color) {
        if let Some(line) = self.lines.last_mut() {
            line.line.spans[1] = Span::styled(if open { "▾ " } else { "▸ " }, fg(colour));
            line.line.spans[0] = Span::raw(" ".repeat(self.margin));
            line.lead = self.margin + 2;
        }
    }

    /// The mark in the margin of the line just laid out, which says that it opens.
    fn mark(&mut self, open: bool, colour: Color) {
        let hang = " ".repeat(self.margin - 2);
        if let Some(line) = self.lines.last_mut() {
            line.line.spans[0] = Span::raw(hang);
            line.line.spans.insert(1, Span::styled(if open { "▾ " } else { "▸ " }, fg(colour)));
        }
    }

    /// Changes to one file on one line, and each of them under it once it is opened.
    fn edits(&mut self, log: &Transcript, look: &Look, steps: &[Step], width: usize) {
        let row = steps[0].row;
        self.one(row, Some(Press::Toggle(row)), toned(steps::edits_line(steps, log), theme::work(steps[0].kind)), width);
        self.mark(look.is_open(row), theme::work(steps[0].kind));
        if look.is_open(row) {
            for step in steps {
                let mut runs = toned(steps::call_line(step, log.fact(step.row)), theme::work(step.kind));
                runs.insert(0, ("  ".into(), Style::new()));
                self.one(step.row, Some(Press::Call(step.row)), runs, width);
            }
        }
    }

    fn call(&mut self, log: &Transcript, step: &Step, width: usize) {
        let fact = log.fact(step.row);
        // Only what was done has the colour of doing it.
        let done = fact.is_none_or(|f| f.outcome == Outcome::Ok);
        let runs = toned(steps::call_line(step, fact), if done { theme::work(step.kind) } else { theme::gray() });
        // A refusal has no result to show: nothing ran.
        let press = (fact.map(|f| &f.outcome) != Some(&Outcome::Refused)).then_some(Press::Call(step.row));
        self.one(step.row, press, runs, width);
    }

    /// `+ Also sent: 1 memory, 2 earlier chats`. Fainter than the work and with a mark of
    /// its own, since nobody did this and nobody asked for it. Opened, it says which.
    /// What the message asked for by its name hangs from the message instead, each on a line.
    fn told(&mut self, log: &Transcript, look: &Look, rows: &[usize], width: usize) {
        let mut heads: Vec<String> = Vec::new();
        for &row in rows {
            let asked = asked(log.told(row));
            if let Row::Notice { head, .. } = &log.rows[row] && asked.is_empty() {
                heads.push(given(head));
            }
            for runs in asked {
                self.wrapped(rows[0], self.margin, Some(("└", theme::faint())), &runs, width);
            }
        }
        if heads.is_empty() {
            return;
        }
        self.gap();
        let at = self.lines.len();
        self.one(rows[0], Some(Press::Toggle(rows[0])), vec![("Also sent".into(), fg(theme::blue())), (format!(": {}", heads.join(", ")), fg(theme::soft()))], width);
        self.lines[at].line.spans[0] = Span::raw(" ".repeat(self.margin - 2));
        self.lines[at].line.spans.insert(1, Span::styled("+ ", fg(theme::blue())));
        if look.is_open(rows[0]) {
            for &row in rows {
                for item in log.told(row).lines().filter(|l| l.starts_with("- ")) {
                    self.wrapped(row, self.margin + 2, None, &[(item[2..].to_string(), fg(theme::gray()))], width);
                }
            }
        }
    }

    fn other(&mut self, log: &Transcript, look: &Look, row: usize, live: bool, width: usize) {
        match &log.rows[row] {
            // One line that opens on the note the model goes on from, which is what to look
            // at when it goes on wrong.
            Row::Notice { head, mood, .. } if log.compacted(row).is_some() => {
                self.one(row, Some(Press::Toggle(row)), verb(head, news(*mood).1, fg(theme::soft())), width);
                self.mark(look.is_open(row), news(*mood).1);
                let Some(did) = log.compacted(row) else { return };
                if look.is_open(row) {
                    for runs in formatted(&steps::compacted_page(did), fg(theme::soft()), width.saturating_sub(self.margin + 2)) {
                        self.wrapped(row, self.margin + 2, None, &runs, width);
                    }
                    return;
                }
                // Shortened to one line for each kind. Opened, all of it is there.
                for (n, runs) in still_known(did, width.saturating_sub(self.margin + 2)).into_iter().enumerate() {
                    self.wrapped(row, self.margin + 2, (n == 0).then_some(("└", theme::faint())), &runs, width);
                }
            }
            // What it asked, and under it what was answered, as what a message loaded is
            // under the message.
            Row::Notice { .. } if log.question(row).is_some() => {
                let Some((question, said)) = log.question(row) else { return };
                let (asks, gray) = (theme::work(Kind::Ask), fg(theme::gray()));
                for (n, line) in question.split('\n').enumerate() {
                    let mut runs = vec![(line.to_string(), fg(theme::text()))];
                    if n == 0 {
                        runs.insert(0, ("Asked you  ".into(), fg(asks)));
                    }
                    self.wrapped(row, self.margin, (n == 0).then_some(("?", asks)), &runs, width);
                }
                let elbow = |n: usize| (n == 0).then_some(("└", theme::faint()));
                let Some(said) = said else { return self.wrapped(row, self.margin, elbow(0), &[("You did not answer".into(), gray)], width) };
                for (n, line) in said.split('\n').enumerate() {
                    let mut runs = vec![(line.to_string(), fg(theme::bright()))];
                    if n == 0 {
                        runs.insert(0, ("You answered  ".into(), gray));
                    }
                    self.wrapped(row, self.margin, elbow(n), &runs, width);
                }
            }
            // What the workers came back with, a line for each. Opened, it is all of what they said.
            Row::Notice { .. } if !updates(log.told(row)).is_empty() => {
                for (title, state, said) in updates(log.told(row)) {
                    let (mark, did, colour) = match state {
                        "done" => ("✓", "finished", theme::green()),
                        "failed" => ("✗", "failed", theme::red()),
                        "cancelled" => ("■", "was stopped", theme::gray()),
                        "running" => ("+", "started", theme::worker()),
                        _ => ("?", "has a question", theme::work(Kind::Ask)),
                    };
                    let mut runs = vec![(title.to_string(), fg(theme::text())), (format!(" {did}"), fg(colour))];
                    if !look.is_open(row) {
                        runs.push((format!("  {}", crate::draw::flat(said.lines().next().unwrap_or(""))), fg(theme::gray())));
                    }
                    let at = self.lines.len();
                    self.one(row, Some(Press::Toggle(row)), runs, width);
                    self.lines[at].line.spans[0] = Span::styled(lead(self.margin, Some((mark, colour))).0, fg(colour));
                    if look.is_open(row) {
                        for runs in formatted(&said, fg(theme::soft()), width.saturating_sub(self.margin + 2)) {
                            self.wrapped(row, self.margin + 2, None, &runs, width);
                        }
                    }
                }
            }
            // Why a turn began that nobody asked for. Opened, it is what the command printed.
            Row::Notice { .. } if let Some((title, said)) = job(log.told(row)) => {
                let at = self.lines.len();
                let runs = vec![("Finished in the background  ".into(), fg(theme::blue())), (title.to_string(), fg(theme::text()))];
                self.one(row, Some(Press::Toggle(row)), runs, width);
                self.lines[at].line.spans[0] = Span::styled(lead(self.margin, Some(("•", theme::blue()))).0, fg(theme::blue()));
                if look.is_open(row) {
                    for line in said.lines() {
                        self.wrapped(row, self.margin + 2, None, &[(line.to_string(), fg(theme::soft()))], width);
                    }
                }
            }
            // The answer to a command is read, not glanced at. Anything the runtime says
            // while a turn is running is one line of it until it is opened.
            Row::Notice { head, mood, .. } => {
                let start = self.lines.len();
                let mark = Some(news(*mood));
                for line in head.split('\n') {
                    let mark = mark.filter(|_| self.lines.len() == start);
                    self.wrapped(row, self.margin, mark, &[(line.to_string(), fg(theme::text()))], width);
                }
                if live && self.lines.len() > start + 1 && !look.is_open(row) {
                    self.lines.truncate(start);
                    let first = head.lines().next().unwrap_or("").to_string();
                    self.wrapped(row, self.margin, mark, &[(clip(&first, width.saturating_sub(self.margin + 4)) + " ...", fg(theme::text()))], width);
                }
                for line in &mut self.lines[start..] {
                    line.press = live.then_some(Press::Toggle(row));
                }
            }
            Row::Peer { head, text } => {
                self.one(row, None, vec![(head.clone(), fg(theme::work(Kind::Agent)))], width);
                for runs in formatted(text, fg(theme::soft()), width.saturating_sub(self.margin)) {
                    self.wrapped(row, self.margin, None, &runs, width);
                }
            }
            Row::Error(text) => {
                for line in text.split('\n') {
                    self.wrapped(row, self.margin, None, &[(line.to_string(), fg(theme::red()))], width);
                }
            }
            _ => {}
        }
    }

    /// A blank line, unless there is one or this is the top.
    fn gap(&mut self) {
        if let Some(last) = self.lines.last().filter(|l| l.line.width() > 0 || l.ground.is_some()) {
            self.blank(last.row);
        }
    }

    fn blank(&mut self, row: usize) {
        self.line(row, None, 0, Vec::new());
    }

    fn line(&mut self, row: usize, press: Option<Press>, lead: usize, runs: Vec<Run>) {
        let line = Line::from(runs.into_iter().map(|(t, s)| Span::styled(t, s)).collect::<Vec<_>>());
        self.lines.push(Drawn { line, row, press, lead, joined: None, ground: None, glow: None });
    }

    /// Put everything from this line on, which starts and ends with a blank, on a ground.
    fn ground(&mut self, start: usize, colour: Color, (from, to): (usize, usize), tag: &str) {
        let last = self.lines.len() - start - 1;
        for (n, line) in self.lines[start..].iter_mut().enumerate() {
            let part = if n == 0 { Part::Top } else if n == last { Part::Bottom } else { Part::Middle };
            let tag = if n == 1 { tag.to_string() } else { String::new() };
            line.ground = Some(Ground { part, colour, from, to, tag });
        }
    }

    /// Exactly one row, cut to fit.
    fn one(&mut self, row: usize, press: Option<Press>, runs: Vec<Run>, width: usize) {
        let room = width.saturating_sub(self.margin);
        let mut runs = runs;
        if runs_width(&runs) > room {
            runs = clip_runs(&runs, room.saturating_sub(2));
            if let Some((text, _)) = runs.last_mut() {
                *text = format!("{}...", text.trim_end_matches('\u{2026}').trim_end());
            }
        }
        runs.insert(0, lead(self.margin, None));
        self.line(row, press, self.margin, runs);
    }

    /// One line of text on as many rows as it takes, every row starting on the same
    /// column, and what hangs in front of it, a bullet or a bar, in front of that.
    fn wrapped(&mut self, row: usize, margin: usize, mark: Mark, runs: &[Run], width: usize) {
        let (hang, runs) = hanging(runs);
        self.flow(row, margin, mark, &hang, &runs, width);
    }

    fn flow(&mut self, row: usize, margin: usize, mark: Mark, hang: &[Run], runs: &[Run], width: usize) {
        let deep = runs_width(hang);
        let room = width.saturating_sub(margin + deep).max(8);
        let (runs, urls) = prose::linked(runs.to_vec());
        // The text as it was, walked beside its rows to see what each break swallowed.
        let whole: String = runs.iter().map(|(t, _)| t.as_str()).collect();
        let mut rest = whole.as_str();
        for (k, row_runs) in wrap_runs(&runs, &urls.iter().map(Option::as_deref).collect::<Vec<_>>(), room).into_iter().enumerate() {
            let at = self.lines.len();
            let gap = if k > 0 && rest.starts_with(' ') { " " } else { "" };
            rest = &rest[gap.len()..];
            for (text, _) in &row_runs.runs {
                rest = rest.strip_prefix(text.as_str()).unwrap_or(rest);
            }
            self.links.extend(row_runs.links.into_iter().map(|(col, width, url)| Link { line: at, col: margin + deep + col, width, url }));
            let mut out = vec![lead(margin, mark.filter(|_| k == 0))];
            if k == 0 {
                out.extend(hang.iter().cloned());
            } else if deep > 0 {
                // A quote's bar is part of every row of it; a bullet is only the first's.
                let bar = hang.iter().any(|(t, _)| t.contains('│'));
                let under = hang.iter().map(|(t, s)| (if bar { t.clone() } else { " ".repeat(columns(t)) }, *s));
                out.extend(under);
            }
            out.extend(row_runs.runs);
            self.line(row, None, margin + if k == 0 { 0 } else { deep }, out);
            self.lines[at].joined = (k > 0).then_some(gap);
        }
    }
}

/// Find the live thought or the running call. A closed thought says its newest words. An open
/// one says its name, because the words are under it.
fn now(log: &Transcript, look: &Look, blocks: &[Block]) -> Option<Now> {
    let work = |b: &&Block| matches!(b, Block::Steps(_) | Block::Call(_) | Block::Edits(_));
    let above = blocks.iter().rev().take_while(work).find_map(|b| if let Block::Steps(steps) = b { Some(steps[0].row) } else { None });
    if let Some(row) = log.open_row()
        && let Row::Thinking { text, name, .. } = &log.rows[row]
    {
        let open = look.open.is_some_and(|open| open.contains(&thought_key(row))).then_some(text.len());
        let said = if open.is_some() { name.as_deref().unwrap_or("Thinking") } else { look.thought };
        return (open.is_some() || !look.thought.is_empty()).then(|| Now { row, kind: Kind::Think, said: said.into(), open, above });
    }
    let (step, said) = steps::running(log).filter(|_| look.calling)?;
    Some(Now { row: step.row, kind: step.kind, said, open: None, above })
}

/// The blocks of a turn with all that each of them is drawn from.
fn made(log: &Transcript, look: &Look, blocks: Vec<Block>, live: bool) -> Vec<Made> {
    let told: Vec<bool> = blocks.iter().map(|b| for_the_model(log, b).is_some()).collect();
    let count = blocks.len();
    // A line for several is opened by the first of them.
    let mut leads = 0;
    blocks.into_iter().enumerate().map(|(n, block)| {
        let joins = told[n] && told.get(n + 1) == Some(&true);
        let thought = |s: &Step| (s.kind == Kind::Think && look.open.is_some_and(|open| open.contains(&thought_key(s.row)))).then_some(s.row);
        let (row, text, thoughts) = match &block {
            Block::Text(row) => (*row, if let Row::Content { text, .. } = &log.rows[*row] { text.len() } else { 0 }, Vec::new()),
            Block::Steps(steps) | Block::Edits(steps) => (steps[0].row, 0, steps.iter().filter_map(thought).collect()),
            Block::Call(step) => (step.row, 0, Vec::new()),
            // What went along with it is known a moment after it was sent.
            Block::Said(row) => (*row, usize::from(told_more(log, *row)), Vec::new()),
            Block::Other(row) => (*row, 0, Vec::new()),
        };
        if !told[n] || n == 0 || !told[n - 1] {
            leads = row;
        }
        let glow = live && look.thought.is_empty() && n + 1 == count && matches!(block, Block::Steps(_));
        // Only what the runtime says reads differently while the turn runs.
        let live = live && matches!(block, Block::Other(_));
        Made { block, text, open: look.is_open(leads), thoughts, live, glow, joins, now: None }
    }).collect()
}

/// Whether it is known what else the model got with this message.
fn told_more(log: &Transcript, row: usize) -> bool {
    matches!(log.rows[row], Row::User { with: Some(_), .. })
}

/// What the mouse was on, as it went to the model with the words. Where they were is beside those.
fn beside(with: &Context) -> Option<String> {
    if with.app.is_empty() {
        return None;
    }
    let did = if with.how == "circled" { "Circled" } else { "Mouse on" };
    let words = with.words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(", ");
    Some(match (words.is_empty(), with.how == "circled") {
        (false, _) => format!("{did} in {}: {words}", with.app),
        (true, true) => format!("{did} in {}", with.app),
        (true, false) => return None,
    })
}

/// The row of a notice the model reads and a person is only told of.
fn for_the_model(log: &Transcript, block: &Block) -> Option<usize> {
    let Block::Other(row) = block else { return None };
    matches!(log.rows[*row], Row::Notice { hidden, .. } if hidden > 0 && updates(log.told(*row)).is_empty() && job(log.told(*row)).is_none()).then_some(*row)
}

/// What started a turn when a job in the background ended: its command, and how it ended with the
/// end of what it printed.
fn job(told: &str) -> Option<(&str, &str)> {
    let (head, rest) = told.strip_prefix("Finished in the background: ")?.split_once('\n')?;
    // The first paragraph is for the model.
    let said = rest.split_once("<background_jobs>")?.1.split_once("\n\n")?.1;
    Some((head, said.trim_end().trim_end_matches("</background_jobs>").trim_end()))
}

/// What a notice says of the workers: the name of each, how it is, and what it said. One that
/// asks something has no state.
fn updates(told: &str) -> Vec<(&str, &str, String)> {
    let mut out: Vec<(&str, &str, String)> = Vec::new();
    let mut end = None;
    for line in told.lines() {
        match (end, out.last_mut()) {
            (Some(tag), _) if line == tag => end = None,
            (Some(_), Some((.., said))) => {
                said.push_str(line);
                said.push('\n');
            }
            _ => {
                end = match line.split(' ').next() {
                    Some("<child_update") => Some("</child_update>"),
                    Some("<child_question") => Some("</child_question>"),
                    _ => continue,
                };
                out.push((attribute(line, "title"), attribute(line, "state"), String::new()));
            }
        }
    }
    out
}

fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
    tag.split_once(&format!(" {name}=\"")).and_then(|(_, rest)| rest.split('"').next()).unwrap_or("")
}

/// What the message asked for by its name, out of what went to the model beside it: the skills
/// that were loaded, computer use, subagents, and what is said about a goal. One note can have several.
fn asked(told: &str) -> Vec<Vec<Run>> {
    let (mut out, mut head) = (Vec::new(), "");
    let gray = fg(theme::gray());
    for line in told.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // The head and then its block. A skill can have any words in it, also one of these.
        if let Some(name) = line.strip_prefix("<skill name=\"").and_then(|l| l.split('"').next())
            && ["Loaded the skill ", "skill loaded: "].iter().any(|said| head.strip_prefix(said) == Some(name))
        {
            out.push(vec![("Loaded the skill ".into(), gray), (name.to_string(), theme::skill(theme::page()))]);
        } else if let Some((name, rest)) = head.split_once(" mentioned")
            && let Some(topic) = match (line, name) {
                ("<computer_use>", "Computer use") => Some(Topic::Computer),
                ("<subagents>", "Subagents") => Some(Topic::Agents),
                _ => None,
            }
        {
            // The rest says so when it was in the message before this one.
            out.push(topic.icon().into_iter().chain([(name.to_string(), fg(topic.colour())), (format!(" mentioned{rest}"), gray)]).collect());
        } else if line == "<goal>" && head.starts_with("Goal ") {
            out.push(verb(head, theme::work(Kind::Think), gray));
        }
        head = line;
    }
    out
}

/// What a notice's head says was sent, in as few words as a list of them has room for. A
/// head that is not one of these is said as it is.
fn given(head: &str) -> String {
    if let Some(found) = head.strip_suffix(" found") {
        return found.to_string();
    }
    if let Some((number, docs)) = head.split_once(" project doc") {
        return format!("{number} unread project doc{}", if docs.starts_with('s') { "s" } else { "" });
    }
    head.strip_prefix("Loaded ").unwrap_or(head).to_string()
}

/// The pieces of a call's line in their colours.
/// A sentence that starts with what was done, that word in its colour.
fn verb(said: &str, colour: Color, rest: Style) -> Vec<Run> {
    let at = said.find([' ', ',']).unwrap_or(said.len());
    vec![(said[..at].to_string(), fg(colour)), (said[at..].to_string(), rest)]
}

/// What stands for a thought among the rows that are open. Its row is taken by the line
/// of the work it begins.
pub fn thought_key(row: usize) -> usize {
    usize::MAX - row
}

fn toned(pieces: Vec<(String, Tone)>, done: Color) -> Vec<Run> {
    let mut runs = Vec::new();
    for (text, tone) in pieces {
        match tone {
            // What was done, and then to what, which is the part looked for.
            Tone::Plain => {
                runs.extend(verb(&text, done, fg(theme::soft())));
            }
            Tone::Added => runs.push((text, fg(theme::green()))),
            Tone::Removed | Tone::Failed => runs.push((text, fg(theme::red()))),
        }
    }
    runs
}

/// The mark and the colour of a kind of news.
fn news(mood: Mood) -> (&'static str, Color) {
    match mood {
        Mood::Good => ("✓", theme::green()),
        Mood::Info => ("•", theme::blue()),
        Mood::Warn => ("!", theme::amber()),
    }
}

/// What hangs in the margin beside a line.
type Mark = Option<(&'static str, Color)>;

/// The margin of one line, its mark two columns before the text.
fn lead(margin: usize, mark: Mark) -> Run {
    let (mark, colour) = mark.unwrap_or((" ", theme::gray()));
    // A picture is two columns wide, with the air after it in it.
    let air = if icons::is_picture(mark) { "" } else { " " };
    (format!("{}{mark}{air}", " ".repeat(margin.saturating_sub(2))), fg(colour))
}

/// How wide the labels in `still_known` are.
const LABEL: usize = 16;

/// What the model still knows after a compaction: a line for each kind, with a label and as many names
/// as fit in `room`.
fn still_known(did: &Compacted, room: usize) -> Vec<Vec<Run>> {
    let paths: Vec<String> = did.changed.iter().chain(&did.read).cloned().collect();
    let mut changed: Vec<Run> = steps::short_paths(&paths).into_iter().map(|name| (name, fg(theme::soft()))).collect();
    let read = changed.split_off(did.changed.len());
    let skill = |s: &KeptSkill| match s.whole {
        true => (s.name.clone(), theme::skill(theme::page())),
        false => (format!("{} (to read again)", s.name), fg(theme::gray())),
    };
    let plain = |names: &[String]| names.iter().map(|name| (name.clone(), fg(theme::soft()))).collect::<Vec<Run>>();
    let kinds = [
        ("Files changed", changed, did.changed_more),
        ("Files read", read, 0),
        ("Skills", did.skills.iter().map(skill).collect(), 0),
        ("Backgrounded", plain(&did.jobs), 0),
        ("Subagents", plain(&did.subagents), 0),
        ("Computer use", plain(&did.apps), 0),
    ];
    kinds.into_iter().filter(|(_, names, _)| !names.is_empty()).map(|(label, names, more)| names_line(label, &names, more, room)).collect()
}

/// A label, as many names as fit in `room` and at least one, and how many are left out. `more` is how
/// many there are beyond `names`.
fn names_line(label: &str, names: &[Run], more: usize, room: usize) -> Vec<Run> {
    let left_out = |shown: usize| match names.len() - shown + more {
        0 => String::new(),
        n => format!("  +{n}"),
    };
    let width = |shown: usize| {
        let words: usize = names[..shown].iter().map(|(name, _)| columns(name)).sum();
        LABEL + words + 2 * (shown - 1) + columns(&left_out(shown))
    };
    let shown = (1..=names.len()).rev().find(|&n| width(n) <= room).unwrap_or(1);
    // What a message can ask for by its name looks as it does there (`draw::glow`).
    let topic = match label {
        "Subagents" => Some(Topic::Agents),
        "Computer use" => Some(Topic::Computer),
        _ => None,
    };
    let mut out: Vec<Run> = topic.and_then(Topic::icon).into_iter().collect();
    out.push((label.to_string(), fg(topic.map_or(theme::gray(), Topic::colour))));
    out.push((" ".repeat(LABEL.saturating_sub(runs_width(&out))), fg(theme::gray())));
    for (n, name) in names[..shown].iter().enumerate() {
        if n > 0 {
            out.push(("  ".into(), fg(theme::faint())));
        }
        out.push(name.clone());
    }
    let left_out = left_out(shown);
    if !left_out.is_empty() {
        out.push((left_out, fg(theme::faint())));
    }
    out
}

/// Figures with dots between them, the dots quieter than the figures.
pub fn dotted(text: &str, colour: Color) -> Vec<Run> {
    text.split_inclusive(JOIN)
        .flat_map(|part| match part.strip_suffix(JOIN) {
            Some(said) => vec![(said.to_string(), fg(colour)), (JOIN.to_string(), fg(theme::faint()))],
            None => vec![(part.to_string(), fg(colour))],
        })
        .collect()
}

/// Split the bullet, the number or the bar off the front of a line, so that what wraps
/// lines up under the words and not under the mark.
fn hanging(runs: &[Run]) -> (Vec<Run>, Vec<Run>) {
    let mark = |text: &str| {
        let t = text.trim_start();
        let number = t.trim_end().strip_suffix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        matches!(t, "• " | "☑ " | "☐ ") || number || (!t.is_empty() && t.chars().all(|c| c == '│' || c == ' '))
    };
    // The indent is a run of its own in front of a bullet, and part of it before a bar.
    let at = runs.iter().take(2).position(|(t, _)| mark(t));
    match at {
        Some(at) if runs[..at].iter().all(|(t, _)| t.trim().is_empty()) => (runs[..=at].to_vec(), runs[at + 1..].to_vec()),
        _ => (Vec::new(), runs.to_vec()),
    }
}

/// Draws the lines of one message as they looked in the message box: chips, skills, `/goal` and
/// what is named in plain words in their colours.
pub struct Paint {
    ground: Color,
    plain: Style,
    /// The topics that have had their icon, which goes before the first words that name one.
    signed: Vec<Topic>,
    /// Whether `/goal` is still to come. It is the first word of the message.
    goal: bool,
}

impl Paint {
    /// For the message `text`, drawn in the colour `words` on `ground`.
    pub fn new(text: &str, ground: Color, words: Color) -> Paint {
        let goal = goal(&text.chars().collect::<Vec<_>>()).is_some();
        Paint { ground, plain: fg(words), signed: Vec::new(), goal }
    }

    pub fn line(&mut self, line: &str, look: &Look) -> Vec<Run> {
        let mut out = Vec::new();
        let mut rest = line;
        if self.goal && !line.trim().is_empty() {
            self.goal = false;
            let start = line.len() - line.trim_start().len();
            let end = line[start..].find(char::is_whitespace).map_or(line.len(), |n| start + n);
            out.push((line[..start].to_string(), self.plain));
            out.push((line[start..end].to_string(), theme::goal(self.ground)));
            rest = &line[end..];
        }
        for (text, style) in chipped(rest, look, self.ground, self.plain) {
            if style == self.plain {
                out.extend(self.words(&text, look));
            } else {
                out.push((text, style));
            }
        }
        out.retain(|(text, _)| !text.is_empty());
        out
    }

    /// Words with no chip in them: the skills and computer use among them get their colours.
    fn words(&mut self, text: &str, look: &Look) -> Vec<Run> {
        let said: Vec<char> = text.chars().collect();
        let skills = skills(&said, |name| look.skills.iter().any(|item| item.value == name));
        let mut found: Vec<_> = named(&said).into_iter().map(|(from, to, topic)| (from, to, Some(topic))).chain(skills.into_iter().map(|(from, to)| (from, to, None))).collect();
        found.sort_unstable_by_key(|&(from, ..)| from);
        let (mut out, mut at) = (Vec::new(), 0);
        for (from, to, topic) in found {
            out.push((said[at..from].iter().collect(), self.plain));
            if let Some(topic) = topic.filter(|topic| !self.signed.contains(topic)) {
                out.extend(topic.icon());
                self.signed.push(topic);
            }
            out.push((said[from..to].iter().collect(), topic.map_or_else(|| theme::skill(self.ground), |topic| fg(topic.colour()))));
            at = to;
        }
        out.push((said[at..].iter().collect(), self.plain));
        out
    }
}

fn chipped(line: &str, look: &Look, ground: Color, plain: Style) -> Vec<Run> {
    let Some(known) = look.chips.filter(|c| !c.is_empty()) else { return vec![(line.to_string(), plain)] };
    let mut out: Vec<Run> = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let next = known.iter().filter_map(|c| rest.find(c.as_str()).map(|at| (at, c.len()))).min_by_key(|&(at, len)| (at, usize::MAX - len));
        let Some((at, len)) = next.filter(|n| n.1 > 0) else {
            out.push((rest.to_string(), plain));
            break;
        };
        if at > 0 {
            out.push((rest[..at].to_string(), plain));
        }
        // A file has a box. A picture is shown under the message, so its name needs none.
        let said = &rest[at..at + len];
        out.push((said.to_string(), if said.starts_with("[image ") { fg(theme::amber()) } else { theme::file(ground) }));
        rest =&rest[at + len..];
    }
    out
}

fn fg(colour: Color) -> Style {
    Style::new().fg(colour)
}

/// What the live thought shows: the end of its last line with words on it, cut at a word.
pub fn last_words(text: &str, room: usize) -> String {
    // Skip a line with no words, such as a code fence.
    let words = |line: &str| line.trim().trim_start_matches(['#', '*', '-', '>', ' ']).replace("**", "").replace('`', "");
    let line = text.lines().rev().map(words).find(|l| !l.is_empty()).unwrap_or_default();
    if columns(&line) <= room {
        return line;
    }
    let mut from = line.len();
    let mut used = 3;
    for (at, c) in line.char_indices().rev() {
        used += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used > room {
            break;
        }
        from = at;
    }
    // On to the next word, unless the cut already fell between two.
    let tail = &line[from..];
    let whole = line[..from].ends_with(' ');
    let tail = if whole { tail } else { tail.split_once(' ').map_or(tail, |(_, rest)| rest) };
    format!("...{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuacode::wire;

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn log(lines: &[&str]) -> Transcript {
        let mut log = Transcript::default();
        for line in lines {
            log.apply(&wire::parse(line).unwrap());
        }
        log
    }

    #[test]
    fn no_line_is_wider_than_the_chat() {
        let log = {
            let mut log = Transcript::default();
            for line in include_str!("../../fixtures/replay.jsonl").lines() {
                log.apply(&wire::parse(line).unwrap());
            }
            log
        };
        for width in [30, 50, 83, 160] {
            for all in [false, true] {
                let chat = Chat::build(&log, &Look { all, tight: width < 60, ..Look::default() }, width);
                assert!(chat.lines.len() > 50);
                for l in &chat.lines {
                    assert!(l.line.width() <= width, "{width}: {:?}", text(&l.line));
                }
            }
        }
    }

    #[test]
    fn what_the_model_was_told_is_one_line_that_opens() {
        let told = |text: &str| format!(r#"{{"type":"token","id":"a","data":{{"state":"notice","token":"{text}"}}}}"#);
        let log = log(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"hi"}}"#,
            &told("recall: 1 memory outside this scope\\n\\n<recall-memories>\\nfor the model\\n- a note\\n</recall-memories>"),
            &told("recall: 2 earlier sessions that may be related\\n\\n<recall-sessions>\\n- one\\n- two\\n</recall-sessions>"),
            &told("project docs: 1 not read yet in this directory\\n\\n<project_docs>\\n- README.md\\n</project_docs>"),
            r#"{"type":"token","id":"a","data":{"state":"content","token":"Hello."}}"#,
        ]);
        let said = |all| Chat::build(&log, &Look { all, ..Look::default() }, 90).lines.iter().map(|l| text(&l.line).trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        let line = "+ Also sent: 1 related memory, 2 related chats, 1 unread project doc";
        assert_eq!(said(false), ["> hi", line, "● Hello."]);
        assert_eq!(said(true), ["> hi", line, "a note", "one", "two", "README.md", "● Hello."]);
    }

    #[test]
    fn a_job_that_started_a_turn_says_so() {
        let log = log(&[
            r#"{"type":"token","id":"a","data":{"state":"notice","token":"Finished in the background: gh run watch 5\n\n<background_jobs>\nfor the model\n\nbg_1, `gh run watch 5`, exit code 1, 312s\nstdout:\ntests failed\n</background_jobs>"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"content","token":"CI failed."}}"#,
        ]);
        let said = |all| Chat::build(&log, &Look { all, ..Look::default() }, 90).lines.iter().map(|l| text(&l.line).trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        let line = "• Finished in the background  gh run watch 5";
        assert_eq!(said(false), [line, "● CI failed."]);
        assert_eq!(said(true), [line, "bg_1, `gh run watch 5`, exit code 1, 312s", "stdout:", "tests failed", "● CI failed."]);
    }

    #[test]
    fn what_a_message_asked_for_by_name_hangs_from_it() {
        let told = |text: &str| format!(r#"{{"type":"token","id":"a","data":{{"state":"notice","token":"{text}"}}}}"#);
        let skill = |name: &str, body: &str| format!(r#"Loaded the skill {name}\n\n<skill name=\"{name}\" dir=\"/s\">\n{body}\n</skill>"#);
        let computer = r"Computer use mentioned\n\n<computer_use>\nfor the model\n</computer_use>";
        let said = |notes: &[String]| {
            let user = r#"{"type":"token","id":"a","data":{"state":"user","token":"$ship it"}}"#.to_string();
            let all: Vec<String> = std::iter::once(user).chain(notes.iter().map(|n| told(n))).collect();
            let log = log(&all.iter().map(String::as_str).collect::<Vec<_>>());
            Chat::build(&log, &Look::default(), 90).lines.iter().map(|l| text(&l.line).trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>()
        };
        let docs = r"1 project doc not read yet\n\n<project_docs>\n- README.md\n</project_docs>".to_string();
        assert_eq!(
            said(&[docs, skill("ship", "Loaded the skill other"), computer.into()]),
            ["> $ship it", "└ Loaded the skill ship", "└ Computer use mentioned", "+ Also sent: 1 unread project doc"]
        );
        let before = r"Subagents mentioned in the last message\n\n<subagents>\nfor the model\n</subagents>";
        assert_eq!(said(&[before.into()]), ["> $ship it", "└ Subagents mentioned in the last message"]);
        // Sent while it worked, all of it is one note.
        let one = [skill("ship", "x"), skill("tidy", "x"), computer.into()].join(r"\n\n");
        assert_eq!(said(&[one]), ["> $ship it", "└ Loaded the skill ship", "└ Loaded the skill tidy", "└ Computer use mentioned"]);
    }

    #[test]
    fn a_compaction_is_one_line_that_opens_on_the_note() {
        let log = log(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"hi"}}"#,
            r###"{"type":"token","id":"a","data":{"state":"notice","token":"Compacted the chat, which freed about 274k tokens","compacted":{"freed":273604,"used":397407,"now":105500,"window":1048576,"sections":13,"failed":1,"note":"## Goal\nRip out the old CSS","stale":false}}}"###,
            r#"{"type":"token","id":"a","data":{"state":"content","token":"Hello."}}"#,
        ]);
        let said = |all| Chat::build(&log, &Look { all, ..Look::default() }, 90).lines.iter().map(|l| text(&l.line).trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        let line = "Compacted the chat, 397k/1m → ~106k/1m";
        assert_eq!(said(false), ["> hi".to_string(), format!("▸ {line}"), "● Hello.".into()]);
        let open = said(true);
        assert_eq!(open[1], format!("▾ {line}"));
        assert!(open.iter().any(|l| l.contains("1 of 13")) && open.iter().any(|l| l.contains("Rip out the old CSS")), "{open:?}");
    }

    #[test]
    fn a_compaction_says_what_the_model_still_knows() {
        let log = log(&[r##"{"type":"token","id":"a","data":{"state":"notice","token":"Compacted the chat","compacted":{"freed":9000,"note":"n","changed":["rust/clovi/src/draw.rs","rust/clovi/src/main.rs","rust/quik/src/main.rs"],"changed_more":2,"read":["tools/_mac.py"],"skills":[{"name":"unslop","whole":true},{"name":"how","whole":false}],"subagents":["Check installer","Prices"],"apps":["Safari"],"jobs":["cargo build"]}}}"##]);
        let said = |all, width| Chat::build(&log, &Look { all, ..Look::default() }, width).lines.iter().map(|l| text(&l.line).trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        // Two files of one name are told apart, and no other is any longer for it.
        assert_eq!(said(false, 90)[1..], [
            "└ Files changed   draw.rs  clovi/src/main.rs  quik/src/main.rs  +2",
            "Files read      _mac.py",
            "Skills          unslop  how (to read again)",
            "Backgrounded    cargo build",
            "Subagents       Check installer  Prices",
            "Computer use    Safari",
        ]);
        // These two have the colours that they have in a message, and only the words do.
        let chat = Chat::build(&log, &Look::default(), 90);
        for (word, colour) in [("Subagents", theme::agents()), ("Computer use", theme::computer())] {
            let lit: Vec<&str> = chat.lines.iter().flat_map(|l| &l.line.spans).filter(|s| s.style.fg == Some(colour)).map(|s| s.content.as_ref()).collect();
            assert_eq!(lit, [word]);
        }
        // One line each, however little room there is.
        let narrow = said(false, 50);
        assert!(narrow.len() == 7 && narrow[1].ends_with("draw.rs  clovi/src/main.rs  +3") || narrow[1].ends_with("draw.rs  +4"), "{narrow:?}");
        // Opened, all of them are there, once.
        let open = said(true, 90);
        assert!(open.iter().any(|l| l.contains("rust/quik/src/main.rs")) && open.iter().any(|l| l.contains("and 2 more")) && !open.iter().any(|l| l.contains('└')), "{open:?}");
    }

    #[test]
    fn a_chat_laid_out_as_it_grew_is_the_chat_laid_out_at_once() {
        let (mut log, mut chat, look) = (Transcript::default(), Chat::default(), Look::default());
        for line in include_str!("../../fixtures/replay.jsonl").lines() {
            log.apply(&wire::parse(line).unwrap());
            chat.update(&log, &look, 83);
        }
        let all = Chat::build(&log, &look, 83);
        assert!(chat.turns.len() > 5);
        assert_eq!((chat.lines.len(), &chat.asks), (all.lines.len(), &all.asks));
        assert!(chat.lines.iter().zip(&all.lines).all(|(a, b)| a.line == b.line && a.row == b.row));
    }

    /// All there is to see and to press, for two chats to be compared by.
    fn whole(chat: &Chat) -> Vec<String> {
        let line = |l: &Drawn| {
            let ground = l.ground.as_ref().map(|g| (match g.part { Part::Top => 0, Part::Middle => 1, Part::Bottom => 2 }, g.colour, g.from, g.to, g.tag.clone()));
            format!("{:?}", (&l.line, l.row, l.press, l.lead, l.joined, ground, l.glow))
        };
        let links = chat.links.iter().map(|l| format!("{:?}", (l.line, l.col, l.width, &l.url)));
        let copies = chat.copies.iter().map(|c| format!("{:?}", (c.line, c.right, &c.text)));
        chat.lines.iter().map(line).chain(links).chain(copies).chain([format!("{:?}", chat.asks)]).collect()
    }

    fn same(chat: &Chat, log: &Transcript, look: &Look, width: usize, about: &str) {
        let (now, new) = (whole(chat), whole(&Chat::build(log, look, width)));
        let at = now.iter().zip(&new).position(|(a, b)| a != b).unwrap_or(now.len().min(new.len()));
        assert!(now == new, "{about}\nat {at} of {} and {}\nkept {:?}\nnew  {:?}", now.len(), new.len(), now.get(at), new.get(at));
    }

    /// Numbers that are the same on every run.
    fn dice(mut seed: u64) -> impl FnMut(usize) -> usize {
        move |most| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % most
        }
    }

    #[test]
    fn an_answer_laid_out_as_it_is_written_is_the_answer_laid_out_at_once() {
        const LINES: &[&str] = &[
            "", "", "", "", "Some words that go on for long enough to be wrapped at this width.", "More `code` and **bold** words.", "# Title", "- one", "  - two, set in",
            "1. first", "2) second", "    set in by four", "```rs", "```", "~~~", "let a = 1; // so", "| a | b |", "|---|--:|", "| 1 | 2 |", "a | b", "> quoted", "> ```", "> - item",
            "---", "===", "***", "--", "  ", "[x]: https://example.com/x", "See [x] and [this][x].", "https://example.com/a.", "<br>", "<div>", "</div>", "- [ ] todo", "\tset in by a tab", "&lt;b&gt;", "[^1]: note",
        ];
        // Another test may do this meanwhile, and the colours are then others.
        theme::install(false);
        let look = Look::default();
        for seed in 0..300 {
            let mut dice = dice(seed);
            let text = (0..4 + dice(22)).map(|_| LINES[dice(LINES.len())]).collect::<Vec<_>>().join("\n");
            let say = |log: &mut Transcript, state: &str, said: &str| {
                let part = serde_json::json!({ "type": "token", "id": "a", "data": { "state": state, "status": "running", "token": said } });
                log.apply(&wire::parse(&part.to_string()).unwrap());
            };
            let (mut log, mut chat) = (Transcript::default(), Chat::default());
            log.say("go", Vec::new());
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let (now, then) = rest.split_at((1 + dice(24)).min(rest.len()));
                rest = then;
                say(&mut log, "content", now);
                chat.update(&log, &look, 40);
                // The same words as an answer nothing more is added to, which is laid out whole.
                let (said, mut whole) = (&text[..text.len() - rest.len()], Transcript::default());
                whole.say("go", Vec::new());
                say(&mut whole, "content", said);
                say(&mut whole, "tool_calls", "");
                same(&chat, &whole, &look, 40, &format!("seed {seed}, after {said:?}"));
            }
        }
    }

    #[test]
    fn a_chat_with_things_opened_and_closed_is_the_chat_laid_out_with_them_open() {
        // Another test may do this meanwhile, and the colours are then others.
        theme::install(false);
        for seed in 0..2 {
            let mut log = Transcript::default();
            let mut chat = Chat::default();
            let mut open: HashSet<usize> = HashSet::new();
            let mut dice = dice(seed);
            let mut all = false;
            for (n, line) in include_str!("../../fixtures/replay.jsonl").lines().enumerate() {
                log.apply(&wire::parse(line).unwrap());
                if n % 20 > 0 {
                    continue;
                }
                for _ in 0..dice(4) {
                    let row = dice(log.rows.len().max(1));
                    let key = if dice(3) == 0 { thought_key(row) } else { row };
                    if !open.remove(&key) {
                        open.insert(key);
                    }
                }
                if dice(60) == 0 {
                    (all, open) = (!all, HashSet::new());
                }
                let look = Look { open: Some(&open), all, thought: if dice(3) == 0 { "still thinking" } else { "" }, calling: dice(3) > 0, ..Look::default() };
                chat.update(&log, &look, 83);
                same(&chat, &log, &look, 83, &format!("event {n}"));
            }
            // Long after, with nothing new, where all but the end is settled.
            for n in 0..300 {
                let press = chat.lines[dice(chat.lines.len())].press;
                if let Some(Press::Toggle(key)) = press && !open.remove(&key) {
                    open.insert(key);
                }
                let look = Look { open: Some(&open), all, ..Look::default() };
                chat.update(&log, &look, 83);
                same(&chat, &log, &look, 83, &format!("press {n} on {press:?}"));
            }
        }
    }

    #[test]
    fn a_live_turn_laid_out_step_by_step_is_the_turn_laid_out_at_once() {
        // Another test may do this meanwhile, and the colours are then others.
        theme::install(false);
        let mut shown = [0; 4];
        for seed in 0..60 {
            let (mut log, mut chat, mut open, mut dice) = (Transcript::default(), Chat::default(), HashSet::new(), dice(seed));
            log.say("go", Vec::new());
            let (mut all, mut owed) = (false, 0);
            for n in 0..60 {
                let (state, mut data) = match dice(8) {
                    _ if owed > 0 && dice(2) == 0 => {
                        owed -= 1;
                        ("tool_output", serde_json::json!({ "token": "file", "result": { "result": { "content": "x" } } }))
                    }
                    0..=3 => ("thinking", serde_json::json!({ "token": "some words of a thought\nand more " })),
                    4 => ("content", serde_json::json!({ "token": "An answer. " })),
                    _ if owed > 0 => continue,
                    k => {
                        owed = 1 + dice(3);
                        let action = if k == 5 { "edit" } else { "read" };
                        ("tool_calls", serde_json::json!({ "token": vec![serde_json::json!({ "name": "file", "args": { "action": action, "path": "src/a.rs" } }); owed] }))
                    }
                };
                (data["state"], data["status"]) = (state.into(), "running".into());
                log.apply(&wire::parse(&serde_json::json!({ "type": "token", "id": "a", "data": data }).to_string()).unwrap());
                if dice(3) == 0 && let Some(Press::Toggle(key) | Press::Live(key, _)) = chat.lines.get(dice(chat.lines.len().max(1))).and_then(|l| l.press) {
                    let key = if dice(2) == 0 { key } else { thought_key(key.min(thought_key(key))) };
                    if !open.remove(&key) {
                        open.insert(key);
                    }
                }
                if dice(30) == 0 {
                    (all, open) = (!all, HashSet::new());
                }
                let thinking = log.open_row().is_some_and(|row| matches!(log.rows[row], Row::Thinking { .. }));
                let look = Look { open: Some(&open), all, thought: if thinking { "and more" } else { "" }, calling: true, ..Look::default() };
                chat.update(&log, &look, 60);
                same(&chat, &log, &look, 60, &format!("seed {seed}, event {n}"));
                let laid = chat.turns.last().unwrap();
                for (k, now) in [laid.last.0.as_ref(), laid.blocks.last().and_then(|(made, _)| made.now.as_ref())].into_iter().enumerate() {
                    now.into_iter().for_each(|now| shown[2 * k + usize::from(now.kind == Kind::Think)] += 1);
                }
            }
        }
        assert!(shown.iter().all(|&n| n > 20), "{shown:?}");
    }

    #[test]
    fn what_wraps_lines_up_under_its_words() {
        let log = log(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"- one two three four\n  1. five six seven eight\n> nine ten eleven twelve"}}"#,
        ]);
        let chat = Chat::build(&log, &Look { tight: true, ..Look::default() }, 18);
        let lines: Vec<String> = chat.lines.iter().map(|l| text(&l.line).trim_end().to_string()).collect();
        assert_eq!(
            lines,
            ["● • one two three", "    four", "    1. five six", "       seven eight", "  │ nine ten", "  │ eleven twelve"]
        );
        assert_eq!((chat.lines[1].joined, chat.lines[2].joined), (Some(" "), None));
    }

    #[test]
    fn the_live_thought_is_its_newest_words() {
        assert_eq!(last_words("one\n\n## two three\n\n", 20), "two three");
        assert_eq!(last_words("alpha beta gamma delta", 14), "...gamma delta");
        assert_eq!(last_words("alpha beta gamma delta", 13), "...delta");
        assert_eq!(last_words("", 9), "");
        assert_eq!(last_words("let a = 1;\n```\n---\n", 20), "let a = 1;");
    }
}
