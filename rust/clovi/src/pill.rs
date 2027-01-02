//! The pill: what is happening now, above the message. The chat is the past. Its
//! last line can also show the live thought or the running call, see `chat::now`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cuacode::session::Snapshot;
use cuacode::steps::{self, JOIN, Kind, cost};
use cuacode::transcript::{Row, Transcript};
use cuacode_term::text::{clip, columns};
use cuacode_term::text::Run;
use ratatui::style::{Color, Style};

use crate::chat::dotted;
use crate::theme;

const SPIN: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// The least of what is being done that is worth showing. Past it the figures go first.
const DOING_MIN: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Pill {
    Working,
    /// The worker is waiting on a person, and for what.
    Needs(&'static str),
    Stopping,
    /// Why, and it stays until something else is asked.
    Failed(String),
    /// The turn that just ended, for the three seconds before the chat says so.
    Done,
}

/// The mark of something that goes on.
pub fn spin(tick: usize) -> char {
    SPIN[tick % SPIN.len()]
}

impl Pill {
    /// Whether it starts with a mark. An ending is only its words.
    pub fn marked(&self) -> bool {
        !matches!(self, Pill::Failed(_) | Pill::Done)
    }
}

/// The words of the pill at this width, and the colour of its border and its mark.
pub struct Face {
    pub text: String,
    pub border: Color,
    tone: Color,
    /// How much of it is the mark and what is being done, which comes before the figures.
    pub said: usize,
}

/// The colour of what is going on: the work that is running, a thought, or an answer.
pub fn colour(log: &Transcript) -> Color {
    match (steps::kind_now(log), log.open_row().map(|row| &log.rows[row])) {
        (Some(kind), _) => theme::work(kind),
        (None, Some(Row::Content { .. })) => theme::code(),
        (None, Some(Row::Thinking { name: Some(_), .. })) => theme::work(Kind::Think),
        _ if log.watched().is_some() => theme::work(Kind::Use),
        _ => theme::work(Kind::Think),
    }
}

impl Face {
    /// What is being done stands out from what it has cost so far.
    pub fn runs(&self) -> Vec<Run> {
        let (said, cost) = self.text.split_at(self.said);
        let first = if self.tone == theme::gray() { theme::text() } else { self.tone };
        let mut out = vec![(said.to_string(), Style::new().fg(first))];
        out.extend(dotted(cost, self.tone));
        out
    }
}

/// What is going on, in the words of the first of these that is true.
pub fn doing(log: &Transcript, snap: Option<&Snapshot>, retry: Option<&str>) -> String {
    if let Some(words) = snap.and_then(Snapshot::compacting_words) {
        return words;
    }
    if snap.is_some_and(|snap| snap.goal.checking) {
        return "Checking the goal".into();
    }
    if let Some(retry) = retry {
        return retry.into();
    }
    if let Some(call) = steps::now(log) {
        return call;
    }
    match log.open_row().map(|row| &log.rows[row]) {
        Some(Row::Content { .. }) => "Writing".into(),
        // A thought that goes on is called by what it is about, as that changes.
        Some(Row::Thinking { name: Some(name), .. }) => name.clone(),
        // Where a terminal draws no pictures, this is all that says which window it is in.
        _ if let Some(screen) = log.watched() => steps::using(&screen.app),
        _ => "Thinking".into(),
    }
}

/// Lay the pill out in `room` columns: mark, what it is doing, time, tools, tokens.
///
/// What is being done shrinks first, as far as [`DOING_MIN`], and then the figures go
/// from the right. The one that says something is happening at all goes last.
pub fn face(pill: &Pill, doing: &str, tick: usize, cost: Vec<String>, room: usize) -> Face {
    let (mark, said, tone, border) = match pill {
        Pill::Working => (spin(tick).to_string(), doing.to_string(), theme::gray(), theme::line()),
        Pill::Needs(what) => ("◆".into(), what.to_string(), theme::amber(), theme::amber()),
        Pill::Stopping => (spin(tick).to_string(), "Stopping".into(), theme::gray(), theme::line()),
        Pill::Failed(why) => (String::new(), why.clone(), theme::red(), theme::red()),
        Pill::Done => (String::new(), String::new(), theme::gray(), theme::line()),
    };
    let mark = if mark.is_empty() { mark } else { format!("{mark} ") };
    let mut cost = if matches!(pill, Pill::Failed(_)) { Vec::new() } else { cost };
    loop {
        let tail: String = cost.iter().map(|c| format!("{JOIN}{c}")).collect();
        let tail = if said.is_empty() { tail.trim_start_matches(JOIN).to_string() } else { tail };
        let left = room.saturating_sub(columns(&mark) + columns(&tail));
        let fits = left >= columns(&said).min(DOING_MIN);
        if fits || cost.is_empty() {
            let said = format!("{mark}{}", dots(&said, left));
            return Face { said: said.len(), text: said + &tail, tone, border };
        }
        cost.pop();
    }
}

/// The same in the edge of the message: what is being done, and the figures for the other
/// end of the line. The time is last there and what comes and goes is first, so that none
/// of them moves another. At least two columns of the edge show between the two.
pub fn split(pill: &Pill, doing: &str, tick: usize, mut cost: Vec<String>, room: usize) -> (Face, String) {
    if matches!(pill, Pill::Failed(_)) {
        cost.clear();
    }
    let short = |c: &String| c.replace(" tokens", " tok").replace(" tok/s", "/s");
    let whole = face(pill, doing, tick, Vec::new(), usize::MAX);
    loop {
        let figures = cost.iter().rev().map(short).collect::<Vec<_>>().join(JOIN);
        let taken = if figures.is_empty() || whole.text.is_empty() { columns(&figures) } else { columns(&figures) + 4 };
        let left = room.saturating_sub(taken);
        if cost.is_empty() || taken <= room && left >= columns(&whole.text).min(DOING_MIN + 2) {
            return (face(pill, doing, tick, Vec::new(), left), figures);
        }
        cost.pop();
    }
}

/// Cut with three dots, which is how this screen says something was cut.
pub fn dots(text: &str, room: usize) -> String {
    if columns(text) <= room {
        return text.to_string();
    }
    if room <= 3 {
        return ".".repeat(room);
    }
    // One column more than the dots leave, which is the one `clip` spends on its mark.
    let head = clip(text, room - 2);
    format!("{}...", head.trim_end_matches('\u{2026}').trim_end())
}

/// Time, tools and tokens of the whole turn so far, and how fast it is writing right now.
pub fn running_cost(log: &Transcript, speed: &Speed) -> Vec<String> {
    let Some(span) = log.running() else { return Vec::new() };
    let tools = steps::turns_from(log, span.from).last().map_or(0, |t| t.tools);
    let mut out = cost(span.secs(), tools, span.tokens());
    out.extend(speed.now(Instant::now()).map(|n| format!("~{n} tok/s")));
    out
}

/// How fast the model is writing at this moment: the last few seconds of a count that only
/// grows. The worker's own rate is the average since the thought or the answer began, which
/// is the same thing for the first moments, before there is anything to count over.
#[derive(Default)]
pub struct Speed {
    seen: VecDeque<(Instant, i64)>,
    last: Option<(Instant, i64)>,
}

const OVER: Duration = Duration::from_secs(3);

impl Speed {
    pub fn count(&mut self, at: Instant, tokens: i64, average: f64) {
        self.seen.push_back((at, tokens));
        while self.seen.front().is_some_and(|&(first, _)| at.duration_since(first) > OVER) {
            self.seen.pop_front();
        }
        let (from, first) = self.seen[0];
        let secs = at.duration_since(from).as_secs_f64();
        let speed = if secs >= 0.5 { (tokens - first) as f64 / secs } else { average };
        if speed >= 1.0 {
            self.last = Some((at, speed.round() as i64));
        }
    }

    /// The round is over, and the next one counts from somewhere else.
    pub fn next(&mut self) {
        self.seen.clear();
    }

    /// Held through the moment between two rounds, and gone once it has been quiet: a
    /// command is running, or a call is being written that arrives whole.
    fn now(&self, now: Instant) -> Option<i64> {
        self.last.filter(|&(at, _)| now.duration_since(at) < Duration::from_secs(2)).map(|(_, n)| n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_is_of_the_last_seconds_and_goes_when_it_stops() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut speed = Speed::default();
        assert_eq!(speed.now(at(0)), None);
        speed.count(at(0), 1000, 31.0);
        assert_eq!(speed.now(at(0)), Some(31));
        (1..=20).for_each(|n| speed.count(at(n * 250), 1000 + 5 * n as i64, 31.0));
        assert_eq!(speed.now(at(5000)), Some(20));
        // Four times as fast from here, and soon nothing is left of how it was.
        (1..=16).for_each(|n| speed.count(at(5000 + n * 250), 1100 + 20 * n as i64, 31.0));
        assert_eq!(speed.now(at(9000)), Some(80));
        // The next round starts its own count, and the last speed stays until it has one.
        speed.next();
        assert_eq!(speed.now(at(10000)), Some(80));
        speed.count(at(10100), 3, 45.0);
        assert_eq!(speed.now(at(10100)), Some(45));
        assert_eq!(speed.now(at(12200)), None);
    }

    fn text(doing: &str, room: usize) -> String {
        let cost = vec!["5m 02s".into(), "12 tools".into(), "~5.3k tokens".into()];
        face(&Pill::Working, doing, 2, cost, room).text
    }

    #[test]
    fn the_doing_shrinks_first_and_then_the_figures_go_from_the_right() {
        let long = "Running a very long command indeed";
        assert_eq!(text(long, 80), "⠹ Running a very long command indeed · 5m 02s · 12 tools · ~5.3k tokens");
        assert_eq!(text(long, 60), "⠹ Running a very long... · 5m 02s · 12 tools · ~5.3k tokens");
        assert_eq!(text(long, 45), "⠹ Running a very long... · 5m 02s · 12 tools");
        assert_eq!(text(long, 33), "⠹ Running a very long... · 5m 02s");
        assert_eq!(text(long, 24), "⠹ Running a very long...");
        assert_eq!(text("Thinking", 11), "⠹ Thinking");
        for room in 5..90 {
            assert!(columns(&text(long, room)) <= room, "{room}");
        }
    }

    #[test]
    fn in_the_edge_the_figures_keep_their_places() {
        let at = |doing: &str, speed: bool, room: usize| {
            let mut cost = vec!["5m 02s".to_string(), "12 tools".into(), "~5.3k tokens".into()];
            cost.extend(speed.then(|| "~45 tok/s".to_string()));
            let (face, figures) = split(&Pill::Working, doing, 2, cost, room);
            assert!(columns(&face.text) + columns(&figures) <= room, "{room}");
            (face.text, figures)
        };
        assert_eq!(at("Thinking", true, 80), ("⠹ Thinking".into(), "~45/s · ~5.3k tok · 12 tools · 5m 02s".into()));
        assert_eq!(at("Thinking", false, 80).1, "~5.3k tok · 12 tools · 5m 02s");
        let long = "Running a very long command indeed";
        assert_eq!(at(long, true, 80).0, "⠹ Running a very long command indeed");
        assert_eq!(at(long, true, 57), ("⠹ Running a very long...".into(), "~5.3k tok · 12 tools · 5m 02s".into()));
        assert_eq!(at(long, true, 24), ("⠹ Running a very long...".into(), String::new()));
        for room in 5..90 {
            at(long, true, room);
        }
        assert_eq!(split(&Pill::Failed("No API key".into()), "", 0, vec!["1s".into()], 60).1, "");
        assert_eq!(split(&Pill::Done, "", 0, vec!["32s".into(), "1 tool".into()], 60).1, "1 tool · 32s");
    }

    #[test]
    fn a_finished_turn_is_only_its_figures_and_a_failed_one_only_its_reason() {
        let cost = || vec!["32s".to_string(), "12 tools".to_string()];
        assert_eq!(face(&Pill::Done, "Writing", 0, cost(), 60).text, "32s · 12 tools");
        assert_eq!(face(&Pill::Failed("no key".into()), "Writing", 0, cost(), 60).text, "no key");
    }
}
