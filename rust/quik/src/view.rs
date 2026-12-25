//! What quik draws, in cells.
//!
//! One page of a terminal: a dark page, every row led by a mark in its first two
//! cells and its content on column 2 (`CONTRACT.md` section 3), a step compressed
//! to its name and one `fold row`, and the line you typed on a plate of its own.
//! The rows come from `cuacode::transcript`: nothing here re-derives a
//! conversation, and nothing here owns one.
//!
//! The model's own text is markdown and is drawn as some of it: bold, italic,
//! code, headings, bullets and fences, with the markers gone. Nothing else on a row
//! is read that way -- a call, a result and a notice are drawn as written.

use crate::keys::{KeyRow, Keymap};
use cuacode::transcript::Row;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

pub use cuacode_term::call::*;
pub use cuacode_term::ink;
use cuacode_term::markdown::*;
pub use cuacode_term::text::*;

/// The page colour, in one place: the terminal's own background is set to this
/// at startup, so a cell nothing draws is still the page.
///
/// `#191919`, neutral graphite. It has to match the pane this terminal sits in
/// exactly -- one digit of difference is a seam down the edge of the pane -- and
/// it is the value every tone below is measured against.
pub const PAGE: (u8, u8, u8) = (0x19, 0x19, 0x19);

/// The model's own reasoning, in the voice a quote is set in: `branch` -- the grey
/// the detail corner is already drawn in -- and italic, because this is somebody
/// thinking and not the answer. The rail it hangs from stays `branch` and
/// unitalic: a rail is a mark, and only the words are quoted.
fn thought_style() -> Style {
    Style::new().fg(ink::branch()).add_modifier(Modifier::ITALIC)
}

/// The dot, the tick, the cross, the prompt, and what hangs in front of a head line
/// or its detail. A lead is a mark and the space after it, two cells wide, and it
/// owns columns 0..2: the content of every row starts on column 2 (`CONTRACT.md`
/// section 3). A continuation is indented by the lead's own width, so it lands
/// under the text it belongs to rather than under the glyph.
///
/// U+25CF is a filled circle with text presentation, unlike the mockup's U+23FA,
/// which terminals paint as an emoji. There is no dot icon to be had, so the dot is
/// a character that cannot be mistaken for one.
const DOT: &str = "\u{25cf}";
/// A call that has not reported yet: a hollow circle, the same family as the dot and
/// not the same state. A filled dot beside a filled dot is two things at one column
/// that a reader has to tell apart by the words after them.
const PENDING: &str = "\u{25cc}";
const TICK: &str = "\u{2713}";
const CROSS: &str = "\u{2717}";
/// The checklist's own three marks: the step being worked, one not started, and one
/// crossed out of the plan. Nothing else on the page draws them. The tick above is a
/// call's own and a finished step's is the same word as this one, so it is shared
/// rather than copied.
const NOW: &str = "\u{25b8}";
const TODO: &str = "\u{25cb}";
const GONE: &str = "\u{2500}";
/// The peer mark: a four-pointed star. A shape and not a picture, so it takes the
/// row's colour and stays in the glyph column, and unlike a tick or a cross it says
/// nothing about whether anything worked. U+2726 over the smiling face it started as:
/// a face is an emoji in a column of dots, and this reads as a mark.
const BUDDY: &str = "\u{2726}";
pub const PROMPT: &str = "\u{276f}";
/// The step's own mark: a filled dot, in `quiet` unless something inside it
/// failed. Green is not a state here, it is what every row is: a finished step is
/// the default and says nothing.
const HEAD_LEAD: &str = "\u{25cf} ";
/// The fold row's mark, closed and open. It says there is more under this row, so
/// it is drawn on the row that has more under it and nowhere else.
const FOLD_LEAD: &str = "\u{25b8} ";
const OPEN_LEAD: &str = "\u{25be} ";
/// A quiet line that is content and not a row of its own: a notice, a plan's own
/// state, a peer's message. Its lead is the gutter and nothing more, so its words
/// still start on column 2 and the eye reads a column and not a shape.
const NOTE_LEAD: &str = "  ";
/// A thought inside an opened step hangs off the call above it. The rail puts it
/// under that call and the branch says it is the one line of it, so reasoning and
/// the calls it came from never read as one column of rows. Both leads are eight
/// cells and the same eight, so a thought sits on one column whether it is folded
/// or open.
const THOUGHT_FOLD: &str = "  \u{2502} \u{2514} \u{25b8} ";
const THOUGHT_LEAD: &str = "  \u{2502}     ";
/// The one child line under a step's head: what the step cost and what it ran.
const META_LEAD: &str = "  \u{2514} ";

/// The shape that leads a row, which is what says at a glance what kind of row it
/// is and what became of it: a reasoning row and the answer keep the dot, a call
/// that ran gets a tick or a cross, and a call that never reported keeps a hollow
/// one.
///
/// The mockup led every row with the same dot in one of four colours, and four
/// colours down a column is four things to tell apart from memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    Dot,
    /// A call that has not reported: the dot's shape with nothing in it.
    Hollow,
    Tick,
    Cross,
    /// Two agents talking. Its own shape because it is neither of the other two: a
    /// peer message is not work that finished, and a tick beside it would say it was.
    Buddy,
}

impl Mark {
    fn glyph(self) -> &'static str {
        match self {
            Mark::Dot => DOT,
            Mark::Hollow => PENDING,
            Mark::Tick => TICK,
            Mark::Cross => CROSS,
            Mark::Buddy => BUDDY,
        }
    }
}

/// What the worker last said about a round's thinking.
///
/// It is what the design's readout on the reasoning row is made of. All of it is
/// zero when the worker has said nothing, and the readout is then absent rather
/// than zero.
#[derive(Clone, Copy, Default, Debug)]
pub struct Round {
    pub tokens: i64,
    pub tps: f64,
    pub estimated: bool,
}

/// One logical line of the transcript, before it is wrapped to a width: what
/// hangs in front of it, and the runs it is drawn in.
///
/// Runs rather than a string because the model writes markdown and a terminal row
/// can carry some of it: what is left here has the markers gone and the styles
/// they asked for, so wrapping and drawing never see an asterisk.
#[derive(Debug)]
pub struct Piece {
    pub lead: String,
    pub lead_style: Style,
    /// Whether a blank line sits above this piece, below it, or both. Two flags
    /// rather than one, because a row showing its detail wants air around the row
    /// and not inside it: the gap belongs above the head and after the last line
    /// of the detail, never between the head and the detail the corner joins it
    /// to.
    ///
    /// A row that is only a step sits close to the one above it, which is what
    /// makes a run of calls read as one list and an answer read as its own thing.
    air_above: bool,
    air_below: bool,
    /// One entry per line the text itself had, so a thought's paragraphs stay
    /// paragraphs.
    pub lines: Vec<Vec<Run>>,
    /// Whether the lead opens every line or only the first. A rail is part of the
    /// quote -- a paragraph that wraps must still look quoted on the line it
    /// wrapped to -- where a mark belongs to the piece once, at the front.
    pub rail: bool,
}

impl Piece {
    /// The piece as plain text with the styles dropped: what `--print` writes and
    /// what a test reads.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|(text, _)| text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A piece drawn as written: a head line, a result, a notice.
fn plain(lead: impl Into<String>, lead_style: Style, text: &str, style: Style) -> Piece {
    Piece {
        lead: lead.into(),
        lead_style,
        air_above: false,
        air_below: false,
        rail: false,
        lines: text
            .split('\n')
            .map(|line| vec![(line.to_string(), style)])
            .collect(),
    }
}

/// A piece whose text is the model's own, drawn as the markdown it is. `room` is
/// how wide its row is, which a rule and a table are sized to.
fn prose(
    lead: impl Into<String>,
    lead_style: Style,
    text: &str,
    style: Style,
    room: usize,
) -> Piece {
    Piece {
        lead: lead.into(),
        lead_style,
        air_above: false,
        air_below: false,
        rail: false,
        lines: formatted(text, style, room),
    }
}

/// The transcript, wrapped to a width, and which screen lines each row took.
///
/// Wrapping happens here rather than in the widget so the scroll offset is
/// exact: one screen line is one line, and the offset counts them.
pub struct Drawn {
    pub lines: Vec<Line<'static>>,
    pub spans: Vec<(usize, usize)>,
    /// For every piece, the row it was drawn from and the row its step is folded
    /// against. Those two numbers are what a click on its screen lines acts on.
    pub anchors: Vec<(usize, usize)>,
    /// Where the links on those lines are, and where each of them goes.
    pub links: Vec<Link>,
}

/// Fold `pieces` onto a screen of this width, with a blank line wherever a piece
/// earns one.
///
/// The gap is a screen line, so it is counted like any other: that is what keeps
/// the scroll offset exact and a click on the gap landing on the row above it.
pub fn draw(pieces: &[Held], width: usize) -> Drawn {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut links: Vec<Link> = Vec::new();
    let mut spans = vec![(0usize, 0usize); pieces.len()];
    for (i, held) in pieces.iter().enumerate() {
        let piece = &held.piece;
        let lead = columns(&piece.lead);
        let start = lines.len();
        let room = width.saturating_sub(lead).max(1);
        for (n, logical) in piece.lines.iter().enumerate() {
            let urls = link_urls(logical);
            for (k, wrapped) in wrap_runs(logical, &urls, room).into_iter().enumerate() {
                // The line this is about to become, so a link lands on the row it
                // is actually drawn on and not one either side of it.
                for (col, wide, url) in &wrapped.links {
                    links.push(Link { line: lines.len(), col: lead + col, width: *wide, url: url.clone() });
                }
                let runs = wrapped.runs;
                // A continuation is indented by as many columns as the lead draws
                // in, not by as many characters as it is written with: a lead is
                // two columns wide and two characters long only while it is ASCII.
                let indent = if piece.rail || (n == 0 && k == 0) {
                    piece.lead.to_string()
                } else {
                    " ".repeat(lead)
                };
                // A line carrying a background is a bar, and a bar spans its row
                // rather than stopping at the last word.
                let mut spans_out = vec![Span::styled(indent, piece.lead_style)];
                spans_out.extend(
                    runs.into_iter()
                        .map(|(text, style)| Span::styled(text, style)),
                );
                if let Some(bg) = piece
                    .lines
                    .first()
                    .and_then(|l| l.first())
                    .and_then(|(_, s)| s.bg)
                {
                    let used: usize = spans_out.iter().map(|s| columns(&s.content)).sum();
                    spans_out.push(Span::styled(
                        " ".repeat(width.saturating_sub(used)),
                        Style::new().bg(bg),
                    ));
                }
                lines.push(Line::from(spans_out));
            }
        }
        // Air between rows, but only where there is something to separate: a run of
        // steps sits close, because a column of calls is one list to read, and the
        // answer is given room on both sides -- even when more calls follow it. A row
        // showing its detail claims the air above its head and below its detail, so
        // the gap lands outside the row and not between a head and its own detail.
        if i + 1 < pieces.len() && (piece.air_below || pieces[i + 1].air_above) {
            lines.push(Line::from(""));
        }
        spans[i] = (start, lines.len());
    }
    Drawn { lines, spans, anchors: pieces.iter().map(|p| (p.row, p.head)).collect(), links }
}

/// One piece, and where it came from.
///
/// `row` is the transcript row the piece is drawn from, which is what a click on
/// it acts on; `head` is the row at the head of the step it belongs to, which is
/// what folding it acts on. They are the same for a row that stands alone.
#[derive(Debug)]
pub struct Held {
    pub row: usize,
    pub head: usize,
    pub piece: Piece,
}

impl std::ops::Deref for Held {
    type Target = Piece;
    fn deref(&self) -> &Piece {
        &self.piece
    }
}

/// A stretch of the conversation as one thing on screen: either a row that stands
/// alone, or a step -- a thought with the calls that came out of it, or a run of
/// calls with no thought above them.
///
/// This is the compression the compact screen is: a thought and the six calls it
/// made are three lines, not fourteen, and what those calls were is on the one
/// line that hangs under the head.
enum Cluster {
    Row(usize),
    Step {
        /// The latest thought, which is what the step is called.
        think: Option<usize>,
        /// The thoughts this step swallowed on the way: a run of think, act,
        /// think again with nothing said in between is one stretch of work, and
        /// it reads as one row that keeps renaming itself.
        earlier: Vec<usize>,
        calls: Vec<usize>,
    },
}

/// Group the rows into what the screen draws as one thing.
///
/// A thought opens a step and the calls that follow it join it. A call with no
/// thought above it opens a step of its own, and the calls after it join that.
/// Anything else -- what a person said, what the model answered, a notice, a peer
/// -- ends the open step and stands on its own.
fn clusters(rows: &[Row]) -> Vec<Cluster> {
    type Open = (Option<usize>, Vec<usize>, Vec<usize>);
    let mut out = Vec::with_capacity(rows.len());
    let mut open: Option<Open> = None;
    let flush = |out: &mut Vec<Cluster>, open: &mut Option<Open>| {
        if let Some((think, earlier, calls)) = open.take() {
            out.push(Cluster::Step { think, earlier, calls });
        }
    };
    for (i, row) in rows.iter().enumerate() {
        match row {
            Row::Thinking { .. } => {
                // A thought after a round of calls, with nothing said in between,
                // is the same stretch of work carrying on. It joins the step it
                // was already in and becomes that step's new name; anything else
                // starts a step of its own.
                match open.take() {
                    Some((prev, mut earlier, calls)) if !calls.is_empty() => {
                        earlier.extend(prev);
                        open = Some((Some(i), earlier, calls));
                    }
                    Some((prev, earlier, calls)) => {
                        out.push(Cluster::Step { think: prev, earlier, calls });
                        open = Some((Some(i), Vec::new(), Vec::new()));
                    }
                    None => open = Some((Some(i), Vec::new(), Vec::new())),
                }
            }
            Row::Tool { .. } => match &mut open {
                Some((_, _, calls)) => calls.push(i),
                None => open = Some((None, Vec::new(), vec![i])),
            },
            _ => {
                flush(&mut out, &mut open);
                out.push(Cluster::Row(i));
            }
        }
    }
    flush(&mut out, &mut open);
    out
}

/// What a stretch of the screen is to the reader, which is the only thing that
/// decides where the one blank line goes: `CONTRACT.md` section 3 asks for one
/// blank row between turns and none between the rows of one step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Step,
    User,
    Answer,
    Peer,
    Notice,
    Fold,
    Error,
}

impl Kind {
    /// Whether a blank row sits above this thing, given what came before it.
    ///
    /// `CONTRACT.md` section 3: one blank row between voices. Your line stands alone
    /// with whatever rode in on it (a recall note, the images line), then a blank,
    /// then the reply. Inside the reply, one blank between its own prose blocks and
    /// none between the rows of one step, so the work hangs under the sentence that
    /// led to it.
    fn opens(self, prev: Option<Kind>) -> bool {
        match self {
            // The reply takes the air where it starts, and nothing after it does: a
            // step is the working of the sentence above it, not a new voice.
            Kind::Step => !matches!(prev, Some(Kind::Answer) | Some(Kind::Step)),
            // Two answers in a row are the model talking twice with nothing
            // between: its own paragraphs, not two voices.
            Kind::Answer => prev != Some(Kind::Answer),
            // A notice rode in on the turn above it, so it is glued to the user's
            // line and to the notice beside it and opens on its own only when it
            // follows something else.
            Kind::Notice => !matches!(prev, Some(Kind::User) | Some(Kind::Notice)),
            _ => prev.is_some(),
        }
    }
}

/// Every logical line of the transcript, each tagged with the row it came from.
///
/// The one definition of what a row looks like: `draw` wraps these for the
/// screen and `--print` writes them out unwrapped, so the two cannot drift.
/// `expanded` answers whether a step shows its detail, which is the reader's
/// folding rather than anything about the conversation, and `unfolded` answers the
/// same for one thought inside an opened step: a step shows its calls, and each
/// thought in it is a line until the reader asks for the text. `figures` is what
/// the worker reported for a row's own round, if it reported anything. `writing`
/// is the row being written right now, `flash` is which half of its blink is on,
/// and `width` is how wide a row draws, which a rule and a table are sized to.
pub fn pieces(
    rows: &[Row],
    expanded: &dyn Fn(usize, &Row) -> bool,
    unfolded: &dyn Fn(usize) -> bool,
    figures: &dyn Fn(usize) -> Option<Round>,
    writing: Option<usize>,
    flash: bool,
    width: usize,
    // How far the highlight on a newly arrived peer message has travelled, or None
    // when there is nothing to sweep. Last, so every call site keeps the order it
    // was written in down to `width`.
    shimmer: Option<usize>,
) -> Vec<Held> {
    let mut out = Vec::new();
    let mut prev: Option<Kind> = None;
    for cluster in clusters(rows) {
        let at = out.len();
        let kind;
        match cluster {
            Cluster::Step { think, earlier, calls } => {
                let head = think.unwrap_or_else(|| calls[0]);
                // The step's own first row, which does not move when a later round
                // joins it and renames it. Folding has to be remembered against that:
                // keyed on the name, an opened step closed itself every time the work
                // moved on to its next thought.
                let start = earlier.first().copied().or(think).unwrap_or(head);
                let start = step_start(rows, start);
                let open = expanded(start, &rows[start]);
                out.extend(step(think, &earlier, &calls, shimmer, rows, open, unfolded, figures, writing, flash, width, start));
                kind = Kind::Step;
            }
            Cluster::Row(i) => {
                let row = &rows[i];
                match row {
                    // The line you typed, on its own plate. The prompt is the lead
                    // and not the first word of the text, so a line that wraps keeps
                    // its two columns of indent and its own left edge. Neither the
                    // line nor its attachments has a mark: this is the person, and a
                    // mark would make it a row of the machine's work.
                    Row::User { text, images } => {
                        let plate = Style::new().fg(ink::text()).bg(ink::bar());
                        out.push(Held { row: i, head: i, piece: plain(
                            format!("{PROMPT} "),
                            plate,
                            text,
                            plate,
                        ) });
                        if !images.is_empty() {
                            out.push(Held { row: i, head: i, piece: plain(
                                NOTE_LEAD,
                                Style::new(),
                                &format!("{} attached: {}", images.len(), images.join(", ")),
                                Style::new().fg(ink::faint()),
                            ) });
                        }
                        kind = Kind::User;
                    }
                    Row::Peer { head, text } => {
                        // The buddy leads it, in the peer colour: "agent x to y" is not
                        // a note about the machine, and a plain notice row reads as one.
                        // The body hangs under it in the content column, so a long
                        // message collapses to its head and opens on a press.
                        let shown = expanded(i, row);
                        out.push(Held { row: i, head: i, piece: led(Mark::Buddy, ink::peer(), ink::peer(), head) });
                        if shown && !text.trim().is_empty() {
                            let room = width.saturating_sub(columns(NOTE_LEAD)).max(1);
                            // A message that just landed is swept once, and a round that is
                            // still running keeps its sweep: the same highlight either way,
                            // and the same phase, so the row does not change speed when the
                            // run ends. `shimmer` counts this screen's own clock and is None
                            // when nothing is moving.
                            let lines = match shimmer {
                                Some(phase) => shimmer_runs(
                                    formatted(text, Style::new().fg(ink::dim()), room),
                                    ink::dim(),
                                    ink::text(),
                                    Motion::Pass,
                                    phase,
                                ),
                                None => formatted(text, Style::new().fg(ink::dim()), room),
                            };
                            out.push(Held { row: i, head: i, piece: Piece {
                                lead: NOTE_LEAD.to_string(),
                                lead_style: Style::new(),
                                air_above: false,
                                air_below: false,
                                rail: false,
                                lines,
                            } });
                        }
                        kind = Kind::Peer;
                    }
                    // A notice is one quiet line: the runtime words a turn rode in
                    // on, and the one-line mark a fold leaves behind. It has no mark
                    // and no count behind it, because the payload never reached the
                    // screen and a "+3 lines" on something that cannot open is a
                    // promise the rows cannot keep.
                    Row::Notice { head, .. } => match compaction(head) {
                        Some(words) => {
                            out.push(Held { row: i, head: i, piece: plain(
                                NOTE_LEAD,
                                Style::new(),
                                &words,
                                Style::new().fg(ink::quiet()),
                            ) });
                            kind = Kind::Fold;
                        }
                        None => {
                            out.push(Held { row: i, head: i, piece: plain(
                                NOTE_LEAD,
                                Style::new(),
                                head,
                                Style::new().fg(ink::quiet()),
                            ) });
                            kind = Kind::Notice;
                        }
                    },
                    // The answer is the model's own text, so it is the one head that is
                    // read as markdown. Its dot is white whatever else is true: this is
                    // what the run was for, and the one row that is not a step towards it.
                    Row::Content { text, .. } => {
                        out.push(Held { row: i, head: i, piece: led_prose(
                            Mark::Dot,
                            ink::text(),
                            ink::text(),
                            text,
                            width.saturating_sub(columns(HEAD_LEAD)).max(1),
                        ) });
                        kind = Kind::Answer;
                    }
                    Row::Error(text) => {
                        out.push(Held { row: i, head: i, piece: led(Mark::Cross, ink::failed(), ink::failed(), text) });
                        kind = Kind::Error;
                    }
                    // Thought and call rows never reach here: `clusters` has already put
                    // them in a step, and `step` draws the lot.
                    Row::Thinking { .. } | Row::Tool { .. } => {
                        kind = Kind::Step;
                    }
                }
            }
        }
        if let Some(first) = out.get_mut(at) {
            first.piece.air_above = kind.opens(prev);
        }
        prev = Some(kind);
    }
    out
}

/// One step on screen: its name when it has a thought to be named for, the plan's
/// own state, and one row that says what it ran.
///
/// `head` is the row the fold is remembered against, which is the thought when
/// there is one and the first call when there is not. `unfolded` is the reader's
/// own fold, per thought: what it says yes to shows its text, and everything else
/// in the step is one line.
#[allow(clippy::too_many_arguments)]
fn step(
    think: Option<usize>,
    earlier: &[usize],
    calls: &[usize],
    shimmer: Option<usize>,
    rows: &[Row],
    open: bool,
    unfolded: &dyn Fn(usize) -> bool,
    figures: &dyn Fn(usize) -> Option<Round>,
    writing: Option<usize>,
    flash: bool,
    width: usize,
    head: usize,
) -> Vec<Held> {
    // The step's newest row, and whether the tools are what the worker is on: a call
    // that has not reported yet is one in flight, and one that has reported with no
    // thought after it is the wait between the tool and the model starting again.
    // Both are blue; a thought after them is the model thinking, and warm. Read off
    // the record rather than off `writing`, which still points at the thought it
    // streamed into while the tool it asked for is running.
    let newest = earlier
        .iter()
        .chain(think.iter())
        .chain(calls.iter())
        .copied()
        .max()
        .unwrap_or(head)
        .max(head);
    let in_tools = matches!(&rows[newest], Row::Tool { .. });
    // `writing` is None when nothing is being written, and `think` is None for a
    // step with no thought: comparing the two directly would call every calls-only
    // step live, which is a colour and a blink that say the wrong thing. Nothing
    // more is needed for the tools: while a call runs, and in the wait after it
    // before the model starts again, `writing` is still the thought the worker
    // streamed into before it asked for the call, so the step is already live.
    let live = think.is_some_and(|t| writing == Some(t))
        || calls.iter().any(|&c| {
            writing == Some(c) && matches!(&rows[c], Row::Tool { result: None, .. })
        });
    let failed_any = calls.iter().any(|&c| match &rows[c] {
        Row::Tool { result: Some(r), .. } => failed(r),
        _ => false,
    });
    let mut out = Vec::new();

    // A `todo` call is not a call that ran: its result is the state of the work. It is
    // drawn as the plan's own line under the head, and as the checklist when the step
    // is open, and it is left out of the tally -- nothing was run. A todo call whose
    // result has not arrived, or whose result is not the tool's own payload, has no
    // plan to draw and stays a call like any other.
    let mut plans: Vec<(usize, Plan)> = Vec::new();
    let mut counted: Vec<usize> = Vec::new();
    for &c in calls {
        match &rows[c] {
            Row::Tool { name, result: Some(r), .. } if name == "todo" => match plan(r) {
                Some(p) => plans.push((c, p)),
                None => counted.push(c),
            },
            _ => counted.push(c),
        }
    }

    // Which thought names the step, in order of preference: one the small model
    // has already named, then one with a call after it (a merged run usually ends
    // on a wrap-up sentence, which is about being finished and not a name), then
    // the step's opening words. Never the newest text for its own sake: a head that
    // re-derived itself from whatever reasoning had arrived last was a head that
    // changed while you were reading it.
    let named = earlier
        .iter()
        .copied()
        .chain(think)
        .rev()
        .find(|&t| matches!(&rows[t], Row::Thinking { name: Some(_), .. }))
        .or_else(|| {
            earlier
                .iter()
                .copied()
                .chain(think)
                .rev()
                .find(|&t| calls.last().is_some_and(|&c| c > t))
        })
        .or_else(|| earlier.first().copied())
        .or(think);
    let said = match named {
        Some(t) => {
            let (text, given) = match &rows[t] {
                Row::Thinking { text, name, .. } => (text.as_str(), name.as_deref()),
                _ => ("", None),
            };
            // The worker's small model names the step when it can; these are the
            // thought's own first words until it does, and the only name there is
            // when nothing is naming anything.
            let name = given.map(str::to_string).unwrap_or_else(|| thought_name(text));
            vec![(name, Style::new().fg(ink::text()))]
        }
        None => Vec::new(),
    };
    // The words on the head, which is what a detail line is compared against: a
    // thought whose whole text is already the head is not drawn again under it.
    let name = said.first().map(|(t, _)| t.clone()).unwrap_or_default();
    // The row being worked carries the band, over its own words: the name is what
    // the eye is on while a round runs, and a band that skipped it and ran under it
    // on a second line was the wrong line shimmering. Which of the two ramps it
    // runs in is `in_tools`, above: one shape of highlight in two families and two
    // motions -- warm and turning back on itself through a thought, blue and passing
    // left to right while the tools have the worker. The name itself rests at `dim`
    // under the warm one and a cooler grey under the blue, which is the same tone
    // moved a step towards the band rather than a second colour.
    let said = match (live, shimmer) {
        (true, Some(phase)) => {
            let (calm, hot, motion) = if in_tools {
                (ink::running_dim(), ink::running(), Motion::Pass)
            } else {
                (ink::dim(), ink::text(), Motion::Back)
            };
            shimmer_runs(vec![said], calm, hot, motion, phase)
                .pop()
                .unwrap_or_default()
        }
        _ => said,
    };

    // The head. A step with a thought is named by it, and the mark in front says
    // one thing: this step had something in it, in `quiet`, or in `failed` when
    // something in it broke. It is not green for finishing, because finishing is
    // what every row on this page did.
    //
    // A step with no thought has no name to lead with: its one row is what it ran,
    // and a head over it would repeat it.
    // The name is the whole head. What the step cost used to hang off it, which put
    // a number where the name is and left the tally on a third row of its own: three
    // rows of paperwork for one step. It is one child line below instead.
    if think.is_some() {
        let mark = if failed_any { ink::failed() } else { ink::quiet() };
        out.push(Held {
            row: head,
            head,
            piece: led_runs(HEAD_LEAD.to_string(), Style::new().fg(mark), said),
        });
    }

    // The plan, in its own words, straight under the head it belongs to: how far along
    // it is and what it is on. One line whether the step is open or folded -- opening
    // it adds the checklist below, it does not add to this -- and it is not in the tally
    // below, because the plan is the state of the work and not a call that ran.
    //
    // Only the newest plan in the step is drawn. Every `todo` call answers with the
    // whole list, so a step that updated it three times answered three times and the
    // first two answers are the same list with fewer ticks on it: three `2/5 done`
    // lines down one step, each true when it was written and only the last one true
    // now. The checklist below already keeps to the same rule.
    if let Some((_, found)) = plans.last() {
        out.push(Held { row: head, head, piece: plan_line(found) });
    }

    // What the step cost and what it ran, on one line hung under the name:
    // `└ Reasoning │ 5.8k tokens  223 tok/s   ·   ran shell ×9`. The count is the
    // step's own, summed over its rounds, and the rate is the last round's, because
    // three rounds have three speeds and an average names none. Each verb carries
    // how many times it ran, so nine shells and four edits say both numbers instead
    // of a total that names neither.
    let spent = rounds(think, earlier, figures).filter(|r| r.tokens > 0 || r.tps > 0.0);
    let tally = if counted.is_empty() { String::new() } else { ran(&counted, rows) };
    if think.is_some() && (spent.is_some() || !tally.is_empty()) {
        let mut runs: Vec<Run> = Vec::new();
        if let Some(round) = spent {
            runs.push(("Reasoning".to_string(), Style::new().fg(ink::quiet())));
            runs.push((" \u{2502} ".to_string(), Style::new().fg(ink::branch())));
            runs.push((cost(round), Style::new().fg(ink::faint())));
        }
        if !tally.is_empty() {
            // A run that broke says so here, because while the step is shut this line
            // is the only place the failure can be seen: the calls are what says
            // which one, and they are one press away.
            let seam = if runs.is_empty() { "" } else { "   \u{b7}   " };
            let tone = if failed_any { ink::failed() } else { ink::quiet() };
            runs.push((seam.to_string(), Style::new().fg(ink::rule())));
            runs.push((format!("ran {tally}"), Style::new().fg(tone)));
        }
        out.push(Held {
            row: head,
            head,
            piece: led_runs(META_LEAD.to_string(), Style::new().fg(ink::branch()), runs),
        });
    }

    // What the step ran, as one row. A step that ran exactly one call is that call's
    // own row, in the shape the calls list gives it, because one result is the whole
    // of what there is to read and a fold row over it would be a second row saying
    // the same call. A run of several is the fold row (`CONTRACT.md` section 7).
    // A step with a head already said what it ran, on the line under the name, so it
    // draws no call row of its own: a row that is there while the call is the only
    // one and gone the moment a second lands is a row the reader loses mid-run, and
    // a closed step should hold still while it works. A step with no thought to name
    // it is only its calls, so those are what it draws.
    match counted.len() {
        1 if think.is_none() => {
            out.push(call_row(counted[0], head, rows, writing, flash, width, ""));
        }
        0 => {}
        _ if think.is_none() => out.push(fold_row(head, open, &counted, rows, failed_any)),
        _ => {}
    }

    // Opened: the step's own rows, in the order they happened -- a thought, the
    // calls that answered it, the thought that came after. That order is the
    // record; drawing every thought and then every call was the transcript
    // rearranged to suit the shape of the data, and it put reasoning above calls
    // that had happened before it.
    if open {
        let before = out.len();
        let last = earlier
            .iter()
            .chain(think.iter())
            .chain(calls.iter())
            .copied()
            .max()
            .unwrap_or(head)
            .max(head);
        // Whether the row before this one was a thought. A round ends with the
        // thought that came out of it and the next round opens with the calls it
        // asked for, so the blank row goes there: between one round and the next,
        // never between a call and its own thought and never inside a run.
        let mut after_thought = false;
        for r in head..=last {
            match &rows[r] {
                Row::Thinking { text, .. } => {
                    if text.trim().is_empty() || is_name(text, &name) {
                        continue;
                    }
                    let was = out.len();
                    // Folded or not, the thought is a line of its own; what the
                    // reader's own fold decides is whether that line is its text or
                    // the triangle that opens it. A step full of reasoning used to be
                    // a wall of it with the calls buried in between, and the calls are
                    // what the step was opened for.
                    if unfolded(r) {
                        out.extend(thought(r, head, text, &name, width));
                    } else if let Some(piece) = folded_thought(r, head, text, &name, figures) {
                        out.push(piece);
                    }
                    if out.len() > was {
                        after_thought = true;
                    }
                }
                // A plan's detail is the checklist, and only the newest plan in the
                // step draws one: an older one's list is the same list with fewer
                // ticks on it, and two checklists is the wall this replaced.
                Row::Tool { .. } => {
                    if let Some(at) = plans.iter().position(|(c, _)| *c == r) {
                        if at + 1 == plans.len() {
                            for piece in checklist(&plans[at].1) {
                                out.push(Held { row: r, head, piece });
                            }
                        }
                        continue;
                    }
                    // The call the step is one row of is not drawn again: an opened
                    // one-call step with no head would otherwise say the same thing
                    // twice. A step with a head never drew it above in the first place.
                    if think.is_none() && counted.len() == 1 && counted[0] == r {
                        continue;
                    }
                    let mut held = call_row(r, head, rows, writing, flash, width, "  ");
                    // The calls that answer a thought open the next round, and the
                    // blank row above them is what makes two rounds read as two.
                    held.piece.air_above = after_thought;
                    after_thought = false;
                    out.push(held);
                }
                _ => {}
            }
        }
        // An opened step is a block and a closed one is a line, so the gap that
        // separates two of them belongs only after a block: the rows of the step
        // itself stay tight, and the block is not run into by the next head.
        if out.len() > before {
            if let Some(last) = out.last_mut() {
                last.piece.air_below = true;
            }
        }
    }
    out
}

/// Whether this thought is the head's line already, word for word.
///
/// A thought short enough that its name is the whole of it is not drawn twice:
/// the head said it, and the detail under it would be the same sentence again.
fn is_name(text: &str, name: &str) -> bool {
    let whole = text.trim().trim_end_matches('.').trim();
    !whole.is_empty() && whole == name.trim().trim_end_matches('.').trim()
}

/// The row a step started on, given any row inside it.
///
/// A step's rows are contiguous -- thoughts and calls, nothing else -- so walking
/// back over them finds its start without building the clusters again. That start
/// is what a fold is remembered against, because the head it is named for moves
/// when a later round joins it.
pub fn step_start(rows: &[Row], at: usize) -> usize {
    let mut i = at;
    while i > 0 {
        match &rows[i - 1] {
            Row::Thinking { .. } | Row::Tool { .. } => i -= 1,
            _ => break,
        }
    }
    i
}

/// What a step's reasoning line says: every round's thinking tokens summed, and the
/// rate the last round reported.
///
/// The count is the step's own, because the number a reader watches climb is what
/// the stretch has thought so far and it should never step back to zero when another
/// round joins in. The rate is not summed or averaged: it is the newest round's own
/// speed, which is the one the model is going at now. Three rounds have three
/// speeds, and the tokens-over-seconds average of them described none of them (it
/// once put 1044 tok/s against a step that had thought at 60).
fn rounds(
    think: Option<usize>,
    earlier: &[usize],
    figures: &dyn Fn(usize) -> Option<Round>,
) -> Option<Round> {
    let all: Vec<Round> = earlier
        .iter()
        .chain(think.iter())
        .filter_map(|&t| figures(t))
        .collect();
    if all.is_empty() {
        return None;
    }
    Some(Round {
        tokens: all.iter().map(|r| r.tokens).sum(),
        // The newest round that timed itself. A round still streaming may not have
        // a rate yet, and the one before it is the latest number the worker gave.
        tps: all.iter().rev().find(|r| r.tps > 0.0).map_or(0.0, |r| r.tps),
        estimated: all.iter().any(|r| r.estimated),
    })
}

/// A thought with its text folded away, as an opened step draws it: a triangle,
/// enough words to tell whether it is worth opening, and what that round cost.
///
/// The words are the thought's own name, which is the same name the head carries
/// when this is the thought the step is named for. That one shows the figures
/// instead: a row whose whole text is the line above it has said nothing. A
/// thought that is the head's words with no figures under it is not drawn at all,
/// because a row that only says "there was a thought here" is the row this file
/// spends its compression to avoid.
///
/// The figures are the round's own -- its tokens and the rate it thought them at,
/// as the worker reported them -- and not the step's total. A step merges rounds,
/// so a reader asking what one thought cost is asking about that thought.
fn folded_thought(
    index: usize,
    head: usize,
    text: &str,
    name: &str,
    figures: &dyn Fn(usize) -> Option<Round>,
) -> Option<Held> {
    let own = thought_name(text);
    let spent = figures(index).map(cost).unwrap_or_default();
    let words = own != name;
    if !words && spent.is_empty() {
        return None;
    }
    // No separator dot: `CONTRACT.md` section 2 retires it from everything but a
    // call's own result, and two spaces say the same thing for free.
    let mut runs: Vec<Run> = Vec::new();
    if words {
        runs.push((own, thought_style()));
        if !spent.is_empty() {
            runs.push(("  ".to_string(), Style::new().fg(ink::branch())));
            runs.push((spent, Style::new().fg(ink::faint())));
        }
    } else {
        runs.push((spent, Style::new().fg(ink::faint())));
    }
    Some(Held {
        row: index,
        head,
        piece: Piece {
            rail: false,
            lead: THOUGHT_FOLD.to_string(),
            lead_style: Style::new().fg(ink::branch()),
            air_above: false,
            air_below: false,
            lines: vec![runs],
        },
    })
}

/// A thought as the opened step draws it: a paragraph per rail, so a long piece of
/// working reads as quoted reasoning rather than as prose that happens to be grey,
/// and the paragraphs inside it keep the blank lines they were written with.
fn thought(index: usize, head: usize, text: &str, name: &str, width: usize) -> Vec<Held> {
    let room = width.saturating_sub(columns(THOUGHT_LEAD)).max(1);
    let mut out: Vec<Held> = Vec::new();
    for (n, paragraph) in text
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .enumerate()
    {
        // The head already says this paragraph's first words: a block that opens by
        // repeating its own name has said nothing twice.
        if n == 0 && is_name(paragraph, name) {
            continue;
        }
        let lines = formatted(paragraph, thought_style(), room);
        if lines.is_empty() {
            continue;
        }
        // The seam between two paragraphs is a rail with nothing after it, not a
        // blank line: the rail is what says this is all one piece of reasoning, and
        // a gap with no rail in it breaks the column in two.
        if !out.is_empty() {
            out.push(Held {
                row: index,
                head,
                piece: Piece {
                    rail: true,
                    lead: THOUGHT_LEAD.to_string(),
                    lead_style: Style::new().fg(ink::branch()),
                    air_above: false,
                    air_below: false,
                    lines: vec![Vec::new()],
                },
            });
        }
        out.push(Held {
            row: index,
            head,
            piece: Piece {
                rail: true,
                lead: THOUGHT_LEAD.to_string(),
                lead_style: Style::new().fg(ink::branch()),
                air_above: false,
                air_below: false,
                lines,
            },
        });
    }
    out
}

/// A fold's one line, off the sentence the worker sends when it makes one
/// (`CONTRACT.md` section 7: `14 records  3 sections  2.1k freed`, quiet, no lead).
///
/// The numbers are the worker's own and are read out of its sentence: `compacted 412
/// records to 9 - 138,204 chars freed - 7 sections in archive/01.jsonl - the
/// original is in archive/ on this session`. Nothing is invented -- a part the
/// sentence does not carry is left out, and a sentence that is not a fold is drawn
/// as it was written by the caller.
///
/// ponytail: a sentence parse, because the only fold a frontend ever sees is this
/// notice. Give the wire a fold token (records, freed, sections) and this function
/// is four fields and a format.
fn compaction(head: &str) -> Option<String> {
    let rest = head.strip_prefix("compacted ")?;
    let before = |key: &str| -> Option<u64> {
        let at = rest.find(key)?;
        rest[..at].split_whitespace().last()?.replace(',', "").parse().ok()
    };
    let records = before(" records")?;
    let mut facts = vec![format!("{records} {}", if records == 1 { "record" } else { "records" })];
    if let Some(n) = before(" sections") {
        facts.push(format!("{n} {}", if n == 1 { "section" } else { "sections" }));
    }
    if let Some(n) = before(" chars freed") {
        facts.push(format!("{} freed", kchars(n)));
    }
    Some(facts.join("  "))
}

/// A count of characters as a line says it: `138k`, `2.1k`, `900`.
fn kchars(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1000..=9999 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{}k", n / 1000),
    }
}

/// The verbs of a run, in the order they were run, each said once: `read, edit`.
///
/// The count of calls is the fold row's own fact, so a verb does not need a `×4`
/// beside it. `CONTRACT.md` section 7 is `▸ 5 tools  read, edit`, and a verb
/// repeated five times would say the count a second time.
/// What a run of calls ran, each verb once with how many times: `shell \u{d7}9, edit \u{d7}4`.
/// One call of a verb keeps its bare name, because a `\u{d7}1` is a number that says
/// nothing.
fn ran(calls: &[usize], rows: &[Row]) -> String {
    let mut pairs: Vec<(String, usize)> = Vec::new();
    for verb in verbs(calls, rows) {
        match pairs.iter_mut().find(|(seen, _)| *seen == verb) {
            Some((_, n)) => *n += 1,
            None => pairs.push((verb, 1)),
        }
    }
    pairs
        .into_iter()
        .map(|(verb, n)| if n == 1 { verb } else { format!("{verb} \u{d7}{n}") })
        .collect::<Vec<_>>()
        .join(", ")
}

fn verb_list(calls: &[usize], rows: &[Row]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for verb in verbs(calls, rows) {
        if !seen.iter().any(|s| *s == verb) {
            seen.push(verb);
        }
    }
    seen.join(", ")
}

/// The verbs of a run, in the order they were run.
fn verbs(calls: &[usize], rows: &[Row]) -> Vec<String> {
    calls
        .iter()
        .filter_map(|&c| match &rows[c] {
            Row::Tool { name, args, call, .. } => Some(call_name(name, args, call).0),
            _ => None,
        })
        .collect()
}

/// A result as the runs a row draws it in: the facts in the row's own tone, the
/// dot between two of them in `rule` (`CONTRACT.md` section 2: the dot survives
/// inside a call's result, in `rule`, and nowhere else, and only between two **like**
/// facts).
///
/// The duration is not one of those facts: it is what the call cost and the others
/// are the shape of what came back, so a leading `0.3s` takes the row's own
/// two-space slot instead of a dot, and `stdout:29B \u{b7} +1` keeps the one dot it
/// earns. A duration anywhere but first is somebody else's format and is left alone.
fn result_runs(text: &str, tone: Color) -> Vec<Run> {
    let mut parts: Vec<&str> = text.split(" \u{b7} ").collect();
    let mut out: Vec<Run> = Vec::new();
    // A lone duration is the whole result, so it is drawn as the whole result and
    // not as a slot with nothing after it.
    if parts.len() > 1 && parts.first().is_some_and(|p| duration(p)) {
        let first = parts.remove(0);
        out.push((first.to_string(), Style::new().fg(tone)));
        out.push(("  ".to_string(), Style::new()));
    }
    for (n, part) in parts.into_iter().enumerate() {
        if n > 0 {
            out.push((" \u{b7} ".to_string(), Style::new().fg(ink::rule())));
        }
        out.push((part.to_string(), Style::new().fg(tone)));
    }
    out
}

/// Whether a segment is the worker's own duration: `0.3s`, `12s`, `1.2s`. `brief`
/// in `transcript.rs` writes it that way and nothing else on the wire does, so this
/// reads one shape rather than guessing at prose.
fn duration(text: &str) -> bool {
    let digits = text.strip_suffix('s').unwrap_or("");
    digits.chars().any(|c| c.is_ascii_digit())
        && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// One call on a row of its own: its state in the mark, its verb and what it was
/// run on, and what came back. `indent` is empty at the top level, where the call is
/// the whole step, and two columns inside an opened one.
///
/// The ingredients are `call_lead`'s, so a call reads the same here as in the list
/// behind ctrl-o: the verb in the accent and bold, the argument in the row's own
/// white, the mark in the colour of what happened.
fn call_row(
    index: usize,
    head: usize,
    rows: &[Row],
    writing: Option<usize>,
    flash: bool,
    width: usize,
    indent: &str,
) -> Held {
    let Row::Tool { name, args, call, result, .. } = &rows[index] else {
        return Held { row: index, head, piece: plain("", Style::new(), "", Style::new()) };
    };
    let live = writing == Some(index) && result.is_none();
    let mark = if live { blink(flash) } else { call_ink(result.as_deref()) };
    let (verb, hint) = call_name(name, args, call);
    let colour = arg_ink(result.as_deref());
    // Inside an opened step a call is a dot in the colour of what happened to it.
    // The run is one receipt: the tick belongs on the line that folds it, not on
    // every row under that line.
    let glyph = match (indent.is_empty(), result.is_none()) {
        (true, _) => call_state(result.as_deref()).glyph(),
        // A call inside an opened step is a dot once it has answered and the hollow
        // circle until it has: the dot is a call that happened, and one that has not
        // answered yet has not happened.
        (false, true) => PENDING,
        (false, false) => DOT,
    };
    let lead = format!("{indent}{glyph} ");
    let tail = result
        .as_deref()
        .filter(|r| !r.is_empty())
        .map(|r| call_result(args, r))
        .unwrap_or_default();
    // A call is one row by design: the panel has the whole of it, and a row that
    // wraps takes a second line that reads like a second result. So the argument
    // and the result are both cut to what the line has left, not wrapped. The
    // argument gives way first: a verb and a result are what the row is about, and
    // a path cut at its head still names its file.
    let seam = if indent.is_empty() { "  " } else { " \u{b7} " };
    let used = columns(&lead) + columns(&verb) + 2 + columns(seam) + columns(&tail);
    let hint_room = width.saturating_sub(used).max(8);
    let mut said: Vec<Run> = vec![(verb, verb_style())];
    if let Some(hint) = hint {
        said.push(("(".to_string(), Style::new().fg(colour)));
        said.extend(arg_runs(&clip(&hint, hint_room), colour));
        said.push((")".to_string(), Style::new().fg(colour)));
    }
    if !tail.is_empty() {
        let r = result.as_deref().unwrap_or_default();
        let tone = if failed(r) { ink::failed() } else { ink::quiet() };
        let left = width.saturating_sub(columns(&lead) + runs_width(&said) + columns(seam)).max(8);
        said.push((seam.to_string(), Style::new().fg(ink::rule())));
        said.extend(clip_runs(&result_runs(&tail, tone), left));
    }
    Held {
        row: index,
        head,
        piece: led_runs(lead, Style::new().fg(mark), said),
    }
}

/// The fold row: the one line a run of calls says when it is closed (`CONTRACT.md`
/// section 7: `▸ 5 tools  read, edit`).
///
/// The count is the run's own and the verbs are each said once, in the row's quiet
/// tone with the count one rung louder. A run that broke keeps its triangle in the
/// failure's red, because the row is where that is visible while the run is folded.
fn fold_row(
    head: usize,
    open: bool,
    counted: &[usize],
    rows: &[Row],
    failed_any: bool,
) -> Held {
    let lead = if open { OPEN_LEAD } else { FOLD_LEAD };
    let mark = if failed_any { ink::failed() } else { ink::quiet() };
    let quiet = Style::new().fg(ink::quiet());
    let n = counted.len();
    let word = if n == 1 { "tool" } else { "tools" };
    let runs = vec![
        (format!("{n} {word}"), Style::new().fg(ink::dim())),
        ("  ".to_string(), quiet),
        (verb_list(counted, rows), quiet),
    ];
    Held {
        row: head,
        head,
        piece: led_runs(lead.to_string(), Style::new().fg(mark), runs),
    }
}

/// A plan, read off a `todo` call's result.
///
/// The tool answers every call with the whole list, so what comes back is the state
/// of the work rather than a report of one action: which steps exist, which is being
/// worked, and what each turned up. That is why a step draws it as a line of its own
/// and leaves it out of the tally -- nothing was run.
struct Plan {
    /// The plan's own word on how far along it is, as the tool wrote it: `2/5 done`.
    /// Quoted and never counted here: a second count is a second answer.
    summary: String,
    /// What it is on, when it is on anything.
    current: Option<String>,
    items: Vec<PlanItem>,
}

/// One line of a plan: the step, the state it is in, and what it turned up.
struct PlanItem {
    id: i64,
    text: String,
    state: PlanState,
    note: Option<String>,
}

/// The four states the tool keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PlanState {
    Done,
    Now,
    Pending,
    Dropped,
}

/// A `todo` call's result as the plan it is, or None for everything else: a call whose
/// result has not arrived, another tool's payload, a list this file cannot read whole.
///
/// Every field is required and an item that does not parse takes the plan with it. A
/// half-read checklist would be a row that says a step is pending when the payload
/// never said so, and the honest answer to that is the row this drew before there was
/// a checklist: a call like any other.
fn plan(result: &str) -> Option<Plan> {
    let value: Value = serde_json::from_str(result).ok()?;
    // The worker wraps every answer one level down; a row's own copy may hold either.
    let value = match value.get("result") {
        Some(inner @ Value::Object(_)) => inner,
        _ => &value,
    };
    let summary = value.get("summary")?.as_str()?.to_string();
    let items: Vec<PlanItem> = value.get("todo")?.as_array()?.iter().map(plan_item).collect::<Option<_>>()?;
    let current = value
        .get("current")
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .filter(|c| !c.trim().is_empty())
        .map(str::to_string);
    Some(Plan { summary, current, items })
}

/// One item of that list, or None if it is not the tool's own shape.
fn plan_item(item: &Value) -> Option<PlanItem> {
    Some(PlanItem {
        id: item.get("id")?.as_i64()?,
        text: item.get("text")?.as_str()?.to_string(),
        state: match item.get("state")?.as_str()? {
            "done" => PlanState::Done,
            "in_progress" => PlanState::Now,
            "pending" => PlanState::Pending,
            "dropped" => PlanState::Dropped,
            _ => return None,
        },
        note: item
            .get("note")
            .and_then(Value::as_str)
            .filter(|n| !n.trim().is_empty())
            .map(str::to_string),
    })
}

/// The mark and the tone of one item's row, in one place: the shape says what state
/// the step is in and the tone says it again, because a colour on its own is four
/// things to tell apart from memory.
fn plan_mark(state: PlanState) -> (&'static str, Style) {
    match state {
        PlanState::Done => (TICK, Style::new().fg(ink::done())),
        PlanState::Now => (NOW, Style::new().fg(ink::call()).add_modifier(Modifier::BOLD)),
        PlanState::Pending => (TODO, Style::new().fg(ink::text())),
        PlanState::Dropped => (GONE, Style::new().fg(ink::quiet())),
    }
}

/// The words of one item's row. Finished work recedes to `dim` rather than going grey
/// the way a dropped step does: it is done, and it is still what the plan is made of.
fn plan_text(state: PlanState) -> Color {
    match state {
        PlanState::Done => ink::dim(),
        PlanState::Dropped => ink::quiet(),
        PlanState::Now | PlanState::Pending => ink::text(),
    }
}

/// A plan under a step's head: how far along it is, and what it is on.
///
/// The summary is the plan's own words and is in `text`, because the number in it is
/// what this line exists to say; the step it is on follows in `dim`, and the dot
/// between them is `quiet` like the rest of a row's tail.
fn plan_line(plan: &Plan) -> Piece {
    let mut said: Vec<Run> = vec![(plan.summary.clone(), Style::new().fg(ink::text()))];
    if let Some(current) = &plan.current {
        said.push(("  ".to_string(), Style::new().fg(ink::quiet())));
        said.push((current.clone(), Style::new().fg(ink::dim())));
    }
    led_runs(NOTE_LEAD.to_string(), Style::new(), said)
}

/// The checklist itself: one row per item, in the order the plan keeps them, and a
/// note under the row it belongs to.
///
/// The mark and the id are the row's lead, so a long step wraps under its own words
/// instead of under its mark, and the note hangs at that same column. Nothing is
/// clipped: a step's text wraps like any other row's.
fn checklist(plan: &Plan) -> Vec<Piece> {
    let mut out = Vec::with_capacity(plan.items.len());
    for item in &plan.items {
        let (mark, style) = plan_mark(item.state);
        // The id is two cells and right-aligned, so the words start on one column
        // whatever the number is.
        let lead = format!("  {mark} {:>2}  ", item.id);
        let pad = columns(&lead);
        out.push(led_runs(
            lead,
            style,
            vec![(item.text.clone(), Style::new().fg(plan_text(item.state)))],
        ));
        if let Some(note) = &item.note {
            for line in note.lines() {
                out.push(plain(
                    " ".repeat(pad),
                    Style::new(),
                    line,
                    Style::new().fg(ink::faint()),
                ));
            }
        }
    }
    out
}

/// A name for a thought, taken from the thought itself.
///
/// This is the name a row carries before any model has named it: the first
/// The thought's name is **the shared half's rule**, not a copy of it: both frontends
/// name a thinking row, and two cutting rules is how a terminal and a window disagree
/// about the same run. Re-exported under the path this crate's own call sites use.
pub use cuacode::transcript::thought_name;

/// Whether a step has anything to open. A thought does (its own text), a run of
/// calls does (one line each), and a peer message does (the message, which is
/// often a paragraph nobody needs on screen twice).
pub fn foldable(row: &Row) -> bool {
    matches!(row, Row::Thinking { .. } | Row::Tool { .. })
        || matches!(row, Row::Peer { text, .. } if !text.trim().is_empty())
}

/// The mark that leads a row, in the shape its state has.
///
/// A colour alone was the design's idea and it does not survive a glance: four
/// colours down a column is four things to tell apart from memory.
fn led(mark: Mark, colour: Color, lead: Color, text: &str) -> Piece {
    plain(
        format!("{} ", mark.glyph()),
        Style::new().fg(lead),
        text,
        Style::new().fg(colour),
    )
}

/// The same lead, over a head that is more than one colour: a call's verb and the
/// argument it names are two things, and the head says so.
fn led_runs(lead: String, lead_style: Style, runs: Vec<Run>) -> Piece {
    Piece {
        lead,
        lead_style,
        air_above: false,
        air_below: false,
        rail: false,
        lines: vec![runs],
    }
}

/// A head line whose text is the model's own, drawn as the markdown it is.
fn led_prose(mark: Mark, colour: Color, lead: Color, text: &str, room: usize) -> Piece {
    prose(
        format!("{} ", mark.glyph()),
        Style::new().fg(lead),
        text,
        Style::new().fg(colour),
        room,
    )
}

/// How far the highlight's falloff reaches from its own centre, in characters.
///
/// The band is a falloff rather than a window: brightest where it is centred and back to
/// the row's own colour at this distance, so what travels along a line is a soft
/// highlight and not a block of white stepping through the text. The whole highlight is
/// twice this wide, and this number is what the stride below is spaced against.
const SHIMMER: usize = 7;

/// How far the highlight moves between two frames, in characters.
///
/// Read by the app as well as here: one number decides how the sweep looks, and a
/// second copy of it in the app is how a shimmer ends up moving at two speeds.
pub const SHIMMER_STEP_MS: u128 = 90;

/// How many characters of travel one step buys.
///
/// A band of five creeping a character at a time would need a hundred and twenty
/// steps to cross a message, which is four seconds of the row moving while somebody
/// is trying to read it.
const SHIMMER_STRIDE: usize = 1;

/// When a just-arrived peer message is drawn at all: a landed message is worth a
/// second's glance. It fades by not being drawn, which is what keeps a settled screen
/// exactly as it was.
///
/// Not the only reason a sweep is on: the app keeps the same highlight travelling while
/// the worker is running something, which is the rest of the time. This is how long the
/// *arrival* is marked after the run has already stopped.
pub const SHIMMER_MS: u128 = 1600;

/// `base` moved towards `top` by `t`, which is in 0..=1.
///
/// The page's tones are all `Color::Rgb`, so a falloff that lands between two of them is
/// mixed per channel and invents nothing: every step of it is a tone the palette already
/// spans. A colour that is not RGB -- a terminal on the 16-colour fallback -- is left
/// exactly as it was rather than handed an index nobody chose.
pub(crate) fn mix(base: Color, top: Color, t: f64) -> Color {
    let (Color::Rgb(br, bg, bb), Color::Rgb(tr, tg, tb)) = (base, top) else {
        return base;
    };
    let t = t.clamp(0.0, 1.0);
    let blend = |from: u8, to: u8| (from as f64 + (to as f64 - from as f64) * t).round() as u8;
    Color::Rgb(blend(br, tr), blend(bg, tg), blend(bb, tb))
}

/// How the highlight travels along a row.
///
/// One shape of highlight in two motions, because the two halves of a round are not
/// doing the same thing with it: a model thinking is going nowhere and a call is one
/// step of the work going past.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// In from the left, out past the right, and round again, with the row dark at
    /// both ends of the cycle. A pass: the work is advancing, and a band that has left
    /// the row is what says one has finished and the next is coming.
    Pass,
    /// Right, then back left, always on the words: it turns around inside the line
    /// instead of leaving it. Thinking does not go anywhere, and a band that left the
    /// row would say it had.
    Back,
}

/// A soft highlight travelling along a line of text.
///
/// The colour, not the characters: the words are the peer's and are drawn as written, and a
/// row that reshuffled them once a frame would be unreadable. `phase` moves the highlight
/// along, every character inside the falloff is mixed from `base` towards `top` by how far
/// it is from the highlight's centre, and everything outside keeps the colour it would have
/// had. `top` is the caller's, because the two things this sweeps are not the same
/// loudness: a peer's own words go to `ink::text`, the status line only to `ink::dim`.
fn shimmer_runs(
    lines: Vec<Vec<Run>>,
    base: Color,
    top: Color,
    motion: Motion,
    phase: usize,
) -> Vec<Vec<Run>> {
    // How far the band has to travel to have crossed the whole row. Read off the
    // longest line rather than wrapped on a fixed period: a period shorter than the line
    // puts two or three bands on it at once, which is a row of stripes and not a
    // highlight passing over it.
    let longest = lines
        .iter()
        .map(|l| l.iter().map(|(t, _)| t.chars().count()).sum::<usize>())
        .max()
        .unwrap_or(0);
    // Where the highlight is centred, which is what each character's distance is
    // measured from. The ramp reaches `SHIMMER` characters either side of it.
    let centre = match motion {
        // A whole ramp of travel either side of the words, so the sweep starts with
        // nothing lit, rises off the first character and sets past the last, and the
        // wrap lands on darkness rather than snapping the band onto the left edge.
        Motion::Pass => {
            let span = longest + 2 * SHIMMER;
            ((phase * SHIMMER_STRIDE) % span.max(1)) as isize - SHIMMER as isize
        }
        // A triangle over the words themselves: right to the last character, then left
        // again, so the band is never off the row and never jumps when it turns.
        Motion::Back => {
            let travel = longest.saturating_sub(1).max(1);
            let p = (phase * SHIMMER_STRIDE) % (2 * travel).max(1);
            (if p <= travel { p } else { 2 * travel - p }) as isize
        }
    };
    lines
        .into_iter()
        .map(|runs| {
            // Each line starts its own count at zero, so a short line is not lit from
            // wherever the line above it happened to finish.
            let mut at = 0usize;
            let mut out: Vec<Run> = Vec::new();
            for (run, style) in runs {
                for ch in run.chars() {
                    let away = (at as isize - centre).unsigned_abs();
                    // Brightest at the centre and fading to `base` at the edge of the ramp,
                    // so the highlight has a middle to it rather than an edge. Off the ramp,
                    // the colour is the row's own, byte for byte.
                    // A bell rather than a ramp: a linear one has a crease down the
                    // middle where it turns around, and a band that lands on its peak
                    // reads as a corner in the text.
                    let colour = if away < SHIMMER {
                        let u = (SHIMMER - away) as f64 / SHIMMER as f64;
                        mix(base, top, 0.5 - 0.5 * (std::f64::consts::PI * u).cos())
                    } else {
                        base
                    };
                    push(&mut out, &ch.to_string(), style.fg(colour));
                    at += 1;
                }
            }
            out
        })
        .collect()
}

/// The colour of a row that is being written: white, blinking off and on.
fn blink(flash: bool) -> Color {
    if flash { ink::text() } else { ink::quiet() }
}


/// A call's head as the conversation and the list behind ctrl-o both draw it: the
/// lead it is marked with, the style that lead is in, and the runs of the head
/// itself -- the verb, and what the call was run on.
///
/// One function for both, because the list behind ctrl-o is the conversation's own
/// rows read back. A call that read one way in a row and another way in a list of
/// rows would be two ideas of what a call is, which is the bug this file's header
/// warns about.
///
/// The verb wears ember's accent: the one hue that means "you can act on this",
/// and a call is the thing you act on. It is not replaced by the state, because
/// the mark at the front is already the state, and a row whose one colour is its
/// state is a row you read twice. On a failed call the accent and the red cross
/// beside it are 12.6 dE apart and are two shapes as well, which keeps the pair
/// two things even though the whole row is red.
pub fn call_lead(
    name: &str,
    args: &str,
    call: &Value,
    result: Option<&str>,
    live: bool,
    flash: bool,
) -> (String, Style, Vec<Run>) {
    // The lead is in the colour of what happened -- the tick's green, the cross's
    // red, the dim dot of a call that has said nothing -- except while this is the
    // row being written, which blinks instead.
    let mark_ink = if live && result.is_none() {
        blink(flash)
    } else {
        call_ink(result)
    };
    let colour = arg_ink(result);
    // The verb is the one coloured thing on the row: in a column of calls it is
    // what says which rows are calls at all.
    let (verb, hint) = call_name(name, args, call);
    let mut said = vec![(verb, verb_style())];
    if let Some(hint) = hint {
        said.push(("(".to_string(), Style::new().fg(colour)));
        said.extend(arg_runs(&hint, colour));
        said.push((")".to_string(), Style::new().fg(colour)));
    }
    (
        format!("{} ", call_state(result).glyph()),
        Style::new().fg(mark_ink),
        said,
    )
}

/// The colour of that mark: green when the call worked, red when it failed, and
/// the dim nothing of a call that has not reported. The transcript's own rule,
/// so the list cannot drift from the rows it lists.
pub fn call_ink(result: Option<&str>) -> Color {
    match call_state(result) {
        Mark::Tick => ink::done(),
        Mark::Cross => ink::failed(),
        // A call never reports as a peer: the buddy mark belongs to the peer row, and
        // this arm is here so the two marks cannot be confused for each other.
        Mark::Dot | Mark::Hollow | Mark::Buddy => ink::quiet(),
    }
}

/// What became of a call, from the one line the worker said about it. One place
/// decides, so the mark a row is led by and the colour it is led in agree.
fn call_state(result: Option<&str>) -> Mark {
    match result {
        Some(r) if failed(r) => Mark::Cross,
        Some(_) => Mark::Tick,
        None => Mark::Hollow,
    }
}

/// The colour of what a call was called on: the failure's red, or the row's own
/// white. A call still running is white too: it has not failed yet.
fn arg_ink(result: Option<&str>) -> Color {
    if result.is_some_and(failed) {
        ink::failed()
    } else {
        ink::text()
    }
}

/// The figures of one round: the thinking tokens it spent and, when it timed
/// itself, the rate it thought them at. Empty when the worker reported neither.
fn cost(round: Round) -> String {
    let mut out = String::new();
    if round.tokens > 0 {
        out.push_str(&format!("{} tokens", tokens(round.tokens, round.estimated)));
        if round.tps > 0.0 {
            out.push_str("  ");
        }
    }
    if round.tps > 0.0 {
        out.push_str(&format!("{:.0} tok/s", round.tps));
    }
    out
}

/// The keys, on request. `/help` is the one door to them.
///
/// Deliberately not on screen at startup: a row of shortcuts in the corner of
/// every frame is noise, and the one thing it helps with is learned once. It is a
/// panel rather than anything special, so what closes any other panel closes this
/// one.
///
/// The rows are the keymap's own and not a table kept here, so a key rebound in
/// `keys.json` is what this list says: `keys::Keymap` is the one owner of what a
/// key means. Keys and nothing else -- the commands are the `/` menu's own list,
/// and naming one here would put a single command on a screen with no room for the
/// rest of them. The three rows at the end are not keys and cannot come from the
/// map; they are a mouse and a paste, which is why they read as words.
///
/// The page is grouped, one key to a row, and the key column is as wide as the
/// longest *key* rather than the longest list of them: a column sized to a row of
/// four spellings pushes every description an inch from its key, and thirty
/// unbroken rows is not a page anybody finds a key on.
pub fn keys(map: &Keymap) -> Opened {
    let mut rows = map.rows();
    rows.extend([
        KeyRow {
            group: "the mouse",
            key: "drop or paste".to_string(),
            also: "a path".to_string(),
            what: "attach the picture at it",
        },
        KeyRow {
            group: "the mouse",
            key: "click".to_string(),
            also: "a chip".to_string(),
            what: "take that picture off the message",
        },
        KeyRow {
            group: "the mouse",
            key: "double click".to_string(),
            also: String::new(),
            what: "a call in full, or a thinking opened",
        },
    ]);
    // The widest key, capped: a chord is short, and the cap is what keeps a page
    // with one long spelling on it from setting the column for all the others.
    let width = rows
        .iter()
        .map(|row| row.key.chars().count())
        .max()
        .unwrap_or(0)
        .min(KEY_COL)
        + 2;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut group = "";
    for row in &rows {
        if row.group != group {
            // A blank line between groups and none before the first: the heading
            // is what says a block starts, and a leading blank would just be a
            // panel that starts two rows down.
            if !group.is_empty() {
                lines.push(Line::from(""));
            }
            group = row.group;
            lines.push(Line::from(Span::styled(group, Style::new().fg(ink::faint()))));
        }
        let mut said = vec![
            Span::raw("  "),
            // A chord is a literal you type, which is what this page's other
            // amber literals are, and it is the one hue in the palette that
            // cannot be read as a state. `ink::link()` is the blue that means
            // clickable, which a key is not, and that was the mistake here.
            Span::styled(
                format!("{:<width$}", row.key),
                Style::new().fg(ink::code()),
            ),
            Span::styled(row.what, Style::new().fg(ink::text())),
        ];
        if !row.also.is_empty() {
            said.push(Span::raw("  "));
            said.push(Span::styled(row.also.clone(), Style::new().fg(ink::faint())));
        }
        lines.push(Line::from(said));
    }
    Opened {
        title: "keys".to_string(),
        lines,
        scroll: 0,
    }
}

/// The widest the key column is allowed to be, before the descriptions that hang
/// off it start reading as a second page.
const KEY_COL: usize = 20;

/// Whether a call's summary reads as a failure. The worker says so two ways: an
/// `error:` prefix, or a non-zero exit. A successful run is still a pass when the
/// summary carries on past the code -- the wire says `exit 0 \u{b7} stdout:7B` --
/// so it is the first word of the rest that decides, not the whole line.
fn failed(result: &str) -> bool {
    result.starts_with("error") || (result.starts_with("exit ") && !result.starts_with("exit 0"))
}

/// A token count: `~2.2k`, `1.5k`, `845`. One decimal, because a round's count is
/// worth knowing to a tenth of a thousand and a truncated one says 1k for 1500,
/// which is off by half.
fn tokens(n: i64, est: bool) -> String {
    let mark = if est { "~" } else { "" };
    if n >= 1000 {
        format!("{mark}{:.1}k", n as f64 / 1000.0)
    } else {
        format!("{mark}{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::{Buffer, CellDiffOption};
    use ratatui::layout::Rect;
    use std::num::NonZeroU16;
    use cuacode::transcript::Transcript;
    use cuacode::wire;

    fn rows(lines: &[&str]) -> Vec<Row> {
        let mut log = Transcript::default();
        for line in lines {
            log.apply(&wire::parse(line).unwrap());
        }
        log.rows
    }

    /// Nothing folded: the screen as the design draws it.
    fn all_open() -> impl Fn(usize, &Row) -> bool {
        |_, _| true
    }

    /// Every thought unfolded too, which is the reader who opened the lot.
    fn all_folded() -> impl Fn(usize) -> bool {
        |_| false
    }
    fn all_unfolded() -> impl Fn(usize) -> bool {
        |_| true
    }

    /// No figures filed: the screen at rest.
    fn no_figures() -> impl Fn(usize) -> Option<Round> {
        |_| None
    }

    /// The width a row draws at, unless the test is about the width.
    const ROOM: usize = 80;

    /// `pieces` at the width and the screen the tests do not care about. The
    /// thinking is open here: what an opened step holds is what these are about,
    /// and the folded line it opens as has its own test.
    fn pieces_at(
        rows: &[Row],
        expanded: &dyn Fn(usize, &Row) -> bool,
        figures: &dyn Fn(usize) -> Option<Round>,
        writing: Option<usize>,
        flash: bool,
    ) -> Vec<Held> {
        pieces(rows, expanded, &all_unfolded(), figures, writing, flash, ROOM, None)
    }

    /// A piece with no row behind it, for the tests that are about `draw` and not
    /// about where a piece came from.
    /// The band, for the demo that prints the peer rows as a terminal would.
    fn band(text: &str, phase: usize) -> Line<'static> {
        let runs = vec![vec![(text.to_string(), Style::new().fg(ink::quiet()))]];
        Line::from(
            shimmer_runs(runs, ink::quiet(), ink::text(), Motion::Pass, phase)
                .pop()
                .unwrap_or_default()
                .into_iter()
                .map(|(text, style)| Span::styled(text, style))
                .collect::<Vec<_>>(),
        )
    }

    fn held(piece: Piece) -> Held {
        Held { row: 0, head: 0, piece }
    }

    #[test]
    fn the_mark_says_what_happened() {
        // A step that is one call is that call's own row: a cross, the call, and
        // the failure's own words, without opening anything.
        let call = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"adb devices"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":127,"stderr":"zsh:1: command not found: adb\n"}}}}"#,
        ]);
        let after = pieces_at(&call, &all_open(), &no_figures(), None, true);
        assert_eq!(after.len(), 1, "one row: the call itself");
        assert_eq!(after[0].lead_style.fg, Some(ink::failed()));
        assert!(after[0].lead.starts_with('\u{2717}'), "{:?}", after[0].lead);
        assert!(after[0].text().contains("command not found"), "{after:?}");

        // A call with no result yet: white while it is the row being written,
        // dim on the other half of the blink.
        let running = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"adb devices"}}]}}"#,
        ]);
        let written = Some(0);
        assert_eq!(
            pieces_at(&running, &all_open(), &no_figures(), written, true)[0]
                .lead_style
                .fg,
            Some(ink::text())
        );
        assert_eq!(
            pieces_at(&running, &all_open(), &no_figures(), written, false)[0]
                .lead_style
                .fg,
            Some(ink::quiet())
        );

        // A call that already failed is red whether or not it is the live row.
        assert_eq!(
            pieces_at(&call, &all_open(), &no_figures(), written, true)[0]
                .lead_style
                .fg,
            Some(ink::failed())
        );

        // The answer is white whatever else is true, blinking or not.
        let answered =
            rows(&[r#"{"type":"token","id":"a","data":{"state":"content","token":"done"}}"#]);
        for flash in [true, false] {
            assert_eq!(
                pieces_at(&answered, &all_open(), &no_figures(), written, flash)[0]
                    .lead_style
                    .fg,
                Some(ink::text())
            );
        }
    }

    #[test]
    fn the_models_own_text_is_drawn_as_the_markdown_it_is() {
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"**bold** and `code`\n\n# Heading\n\n- one\n- two\n\n```\nlet x = 1;\n```"}}"#,
        ]);
        let piece = &pieces_at(&answer, &all_open(), &no_figures(), None, true)[0];
        let text = piece.text();
        assert!(text.contains("bold and code"), "{text}");
        assert!(
            !text.contains('*') && !text.contains('`'),
            "markers are gone: {text}"
        );
        assert!(text.contains("Heading") && !text.contains('#'), "{text}");
        assert!(text.contains("\u{2022} one"), "{text}");
        assert!(text.contains("let x = 1;"), "{text}");

        // The styles the markers asked for, on the runs they named.
        let base = Style::new().fg(ink::text());
        let styled = |wanted: &str| {
            piece
                .lines
                .iter()
                .flatten()
                .find(|(text, _)| text == wanted)
                .map(|(_, style)| *style)
                .unwrap_or_else(|| panic!("no {wanted} run: {:?}", piece.lines))
        };
        assert_eq!(styled("bold"), base.add_modifier(Modifier::BOLD));
        assert_eq!(styled("code"), base.fg(ink::code()));
        assert_eq!(styled("Heading"), base.add_modifier(Modifier::BOLD));
        // A fenced line is read as the code it is, so `let` is no longer part of one
        // run of code colour. What the whole line is drawn as is checked in
        // `a_fenced_line_is_highlighted_and_a_plain_one_stays_one_colour`.
        assert_eq!(
            styled("let"),
            base.fg(ink::link()),
            "a keyword takes a tone of its own"
        );
    }

    /// A fenced line is read as code: a comment, a string, a keyword and a number take
    /// the tones the palette already has, and a line with none of them stays the one
    /// run in the code colour it has always been.
    ///
    /// The whole line is checked rather than a tone at a time, because what makes a
    /// highlighter wrong is run boundaries: a colour that took a comma with it, or a
    /// keyword that swallowed the identifier after it, still contains the words.
    #[test]
    fn a_fenced_line_is_highlighted_and_a_plain_one_stays_one_colour() {
        let base = Style::new().fg(ink::code());
        // One line, through the fence and the fence markers, which is the only path
        // the screen takes to it.
        let runs = |line: &str| {
            formatted(
                &format!("```\n{line}\n```"),
                Style::new().fg(ink::text()),
                ROOM,
            )
            .into_iter()
            .next()
            .expect("the one line inside the fence")
        };

        // A comment and a string, which is the pair a reader skims a fence for. The
        // comment runs to the end of the line and takes nothing before it with it.
        let line = "let s = \"hi\"; // say it";
        assert_eq!(
            runs(line)
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<String>(),
            line,
            "highlighting is a colour, not an edit"
        );
        assert_eq!(
            runs(line),
            vec![
                ("let".to_string(), base.fg(ink::link())),
                (" s = ".to_string(), base),
                ("\"hi\"".to_string(), base.fg(ink::done())),
                ("; ".to_string(), base),
                ("// say it".to_string(), base.fg(ink::faint())),
            ]
        );

        // A number is taken whole, and `2` is not a number when it is part of a word.
        assert_eq!(
            runs("if x2 < 0x1f { return 2; }"),
            vec![
                ("if".to_string(), base.fg(ink::link())),
                (" x2 < ".to_string(), base),
                ("0x1f".to_string(), base.fg(ink::text())),
                (" { ".to_string(), base),
                ("return".to_string(), base.fg(ink::link())),
                (" ".to_string(), base),
                ("2".to_string(), base.fg(ink::text())),
                ("; }".to_string(), base),
            ]
        );

        // Nothing in the vocabulary is one run, and a blank line draws nothing: an
        // empty run is not a run.
        assert_eq!(
            runs("widget.mount(theme);"),
            vec![("widget.mount(theme);".to_string(), base)]
        );
        assert!(runs("").is_empty(), "a blank fence line is no runs at all");

        // A `'` that opens nothing is left alone: a lifetime is not a string, and
        // reading `&'a` as one would swallow the real string later on the line.
        assert_eq!(
            runs("let p: &'a str = \"it's here\";"),
            vec![
                ("let".to_string(), base.fg(ink::link())),
                (" p: &'a str = ".to_string(), base),
                ("\"it's here\"".to_string(), base.fg(ink::done())),
                (";".to_string(), base),
            ]
        );
    }

    /// A fence is read in the language its markers name, and a block it leaves open
    /// is still open on the line under it. Both are the fence's own doing: the info
    /// string is the only thing that says `#` is a comment here and an attribute
    /// there, and without it the second half of a block comment is code.
    #[test]
    fn a_fence_is_read_in_the_language_its_markers_name() {
        let base = Style::new().fg(ink::code());
        let rows_of = |text: &str| {
            formatted(text, Style::new().fg(ink::text()), ROOM)
                .into_iter()
                .map(|runs| {
                    runs.into_iter()
                        .map(|(text, style)| (text, style.fg.unwrap_or(ink::text())))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };

        // The one line, in two languages: a comment in Python, code in Rust.
        assert_eq!(
            rows_of("```py\n# a note\n```"),
            vec![vec![("# a note".to_string(), ink::faint())]]
        );
        assert_eq!(
            rows_of("```rust\n#[derive(Debug)]\n```"),
            vec![vec![("#[derive(Debug)]".to_string(), ink::code())]]
        );
        // Nothing said which language: the generic shapes, which is what a bare
        // fence has always been read as.
        assert_eq!(
            rows_of("```\n# a note\n```"),
            vec![vec![("# a note".to_string(), ink::faint())]]
        );
        // A comment left open runs into the lines under it.
        assert_eq!(
            rows_of("```c\nint x; /* open\nstill here\ndone */ int y;\n```"),
            vec![
                vec![
                    ("int x; ".to_string(), ink::code()),
                    ("/* open".to_string(), ink::faint()),
                ],
                vec![("still here".to_string(), ink::faint())],
                vec![
                    ("done */".to_string(), ink::faint()),
                    (" int y;".to_string(), ink::code()),
                ],
            ]
        );
        // And it reaches the screen: the same line through the rows, the pieces and the
        // wrap is one span in the keyword's tone, not a word the fence coloured and the
        // painter forgot.
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"```rust\nfn main() {}\n```"}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&answer, &all_open(), &no_figures(), None, true),
            ROOM,
        );
        let fn_span = drawn
            .lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .find(|span| span.content.as_ref() == "fn")
            .expect("`fn` is on the screen");
        assert_eq!(fn_span.style.fg, Some(ink::link()));
        assert_eq!(base.fg.unwrap(), ink::code());
    }

    #[test]
    fn wrapping_keeps_each_words_style() {
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"**alpha beta gamma delta epsilon zeta**"}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&answer, &all_open(), &no_figures(), None, true),
            20,
        );
        assert!(
            drawn.lines.iter().all(|line| line.width() <= 20),
            "{:?}",
            drawn.lines
        );
        let bold = Style::new().fg(ink::text()).add_modifier(Modifier::BOLD);
        for line in &drawn.lines {
            // The first span is the dot's lead; everything after it is the text.
            for span in line.spans.iter().skip(1) {
                assert_eq!(span.style, bold, "a wrapped run lost its style: {:?}", line);
            }
        }
    }
    #[test]
    fn the_rest_of_the_markdown_is_there_too() {
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"***both*** ~~gone~~ [docs](https://x)\n\n> quoted\n> > nested\n\n- [ ] todo\n- [x] done\n\n---\n\n| Name | What |\n|---|---|\n| a | first |\n| bb | second |"}}"#,
        ]);
        let text = pieces_at(&answer, &all_open(), &no_figures(), None, true)[0].text();
        // Nothing is left wearing its markers.
        assert!(
            !text.contains('*') && !text.contains('~') && !text.contains('['),
            "{text}"
        );
        assert!(text.contains("both") && text.contains("gone"), "{text}");
        // A link keeps its address, because a terminal cannot follow it otherwise.
        assert!(text.contains("docs (https://x)"), "{text}");
        // Quotes, nested, one bar per level.
        assert!(text.contains("\u{2502} quoted"), "{text}");
        assert!(text.contains("\u{2502} \u{2502} nested"), "{text}");
        // Task lists, ticked and not, with the box instead of the brackets.
        assert!(
            text.contains("\u{2610} todo") && text.contains("\u{2611} done"),
            "{text}"
        );
        // A rule, and a table whose columns line up with each other.
        assert!(text.contains("\u{2500}\u{2500}"), "{text}");
        assert!(text.contains("Name"), "{text}");
        let columns: Vec<usize> = text
            .lines()
            // A table's row, not a quote's: a quote's bar is its first character.
            .filter(|line| line.contains(" \u{2502} ") && !line.starts_with('\u{2502}'))
            .map(|line| line.find('\u{2502}').expect("the pipe just found"))
            .collect();
        assert!(columns.len() >= 3, "a header and its rows: {text}");
        assert!(
            columns.windows(2).all(|pair| pair[0] == pair[1]),
            "lined up: {text}"
        );
    }

    #[test]
    fn the_markdown_a_model_actually_writes_is_read() {
        // The shapes real answers use and the flat parser could not: an autolink, a
        // destination in angle brackets, an identifier, an ordered list, a heading
        // with a marker inside it, a setext heading, an escaped marker, and a code
        // span inside a bold run.
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"<https://auto.test/x> and [youtube](<youtube.com>) and [two words](<https://x.test/a b>)\n\nset_cwd and api_key_name stay as they are\n\n1. first\n2. second\n\n## **bold** heading\n\nTitle\n=====\n\n\\*not italic\\* and **bold with `code`**"}}"#,
        ]);
        let piece = &pieces_at(&answer, &all_open(), &no_figures(), None, true)[0];
        let text = piece.text();
        assert!(text.contains("https://auto.test/x"), "{text}");
        assert!(!text.contains('<'), "a bracket is still on the screen: {text}");
        assert!(text.contains("youtube (youtube.com)"), "{text}");
        assert!(text.contains("two words (https://x.test/a b)"), "{text}");
        assert!(text.contains("set_cwd and api_key_name stay"), "{text}");
        assert!(text.contains("1. first") && text.contains("2. second"), "{text}");
        assert!(text.contains("bold heading"), "{text}");
        assert!(!text.contains('#') && !text.contains("====="), "{text}");
        assert!(text.contains("*not italic*"), "{text}");
        let runs: Vec<&Run> = piece.lines.iter().flatten().collect();
        // The autolink is a link and not three characters in front of one.
        let auto = runs
            .iter()
            .find(|(t, _)| t == "https://auto.test/x")
            .expect("the address is on the screen");
        assert_eq!(auto.1.fg, Some(ink::link()));
        assert!(auto.1.add_modifier.contains(Modifier::UNDERLINED));
        // An underscore inside a word is part of the word.
        assert!(
            !runs.iter().any(|(t, s)| t.contains("api_key")
                && s.add_modifier.contains(Modifier::ITALIC)),
            "{runs:?}"
        );
        // The heading's own marker is read as the bold it is.
        let heading = runs.iter().find(|(t, _)| t.contains("bold")).unwrap();
        assert!(heading.1.add_modifier.contains(Modifier::BOLD));
        // A code span inside a bold run keeps both: the code's colour and the weight.
        let code = runs.iter().find(|(t, _)| t == "code").expect("the span is drawn");
        assert_eq!(code.1.fg, Some(ink::code()));
        assert!(code.1.add_modifier.contains(Modifier::BOLD), "{code:?}");
    }

    #[test]
    fn a_table_with_alignment_and_a_two_tick_fence() {
        // A model writes `|:---|---:|` for an aligned table, and quotes a block inside
        // a block with two ticks: neither is a table row or prose.
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"| a | b |\n|:---|---:|\n| 1 | 2 |\n\n``\nplain code\n``\n\n[docs](https://x \"the docs\")"}}"#,
        ]);
        let text = pieces_at(&answer, &all_open(), &no_figures(), None, true)[0].text();
        assert!(!text.contains(":---"), "the alignment is still a row: {text}");
        assert!(text.contains("plain code"), "{text}");
        assert!(!text.contains("``"), "{text}");
        assert!(text.contains("docs (https://x)"), "the title is not drawn: {text}");
        assert!(!text.contains("the docs"), "{text}");
    }

    #[test]
    fn a_marker_that_never_closes_is_left_as_written() {
        // A half-written marker is not eaten and does not hang the parse: what came
        // in is what goes out, one character at a time.
        for line in [
            "**", "***", "`", "``", "\\", "[", "](<", "!", "<https://x", "<>", "__", "~~",
            "1.", "[a]", "**a", "a<b", "[a](<b", "[a](b \"t\"", "___x",
        ] {
            let runs = inline(line, Style::new());
            let text: String = runs.iter().map(|(t, _)| t.as_str()).collect();
            assert_eq!(text, line, "{line:?} came out as {text:?}");
        }
    }

    #[test]
    fn a_link_is_clickable_where_it_is_drawn() {
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"see [docs](https://x.test/a) here"}}"#,
        ]);
        let pieces = pieces_at(&answer, &all_open(), &no_figures(), None, true);
        let drawn = draw(&pieces, 60);
        let link = drawn
            .links
            .iter()
            .find(|l| l.url == "https://x.test/a")
            .expect("the link is on the screen");
        // The columns are the ones the word was actually drawn at, not the ones it
        // was written at: the row's lead is in front of it.
        let text: String = drawn.lines[link.line]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        let start = text.char_indices().nth(link.col).expect("a column on the line").0;
        assert!(text[start..].starts_with("docs"), "{text:?}");
        // And the buffer says so, in the terminal's own spelling, with the width
        // the cell still draws at.
        let mut buf = Buffer::with_lines([text]);
        hyperlinks(&mut buf, Rect::new(0, 0, 60, 1), 0, &drawn.links);
        let cell = &buf[(link.col as u16, 0)];
        assert!(cell.symbol().starts_with('\u{1b}'), "{:?}", cell.symbol());
        assert!(cell.symbol().contains("https://x.test/a"), "{:?}", cell.symbol());
        assert!(cell.symbol().ends_with("\u{1b}\\"), "{:?}", cell.symbol());
        assert_eq!(cell.diff_option, CellDiffOption::ForcedWidth(NonZeroU16::new(1).unwrap()));
        // What is beside the label is not part of it.
        assert!(!buf[(link.col as u16 - 1, 0)].symbol().contains("https://"));
    }

    #[test]
    fn the_space_before_a_link_is_not_part_of_it() {
        let runs = inline("see [docs](https://x.test/a) here", Style::new());
        let wrapped = wrap_plain(&runs, 60);
        let underlined: String = wrapped[0]
            .iter()
            .filter(|(_, style)| style.add_modifier.contains(Modifier::UNDERLINED))
            .map(|(text, _)| text.as_str())
            .collect();
        assert_eq!(underlined, "docs");
    }

    #[test]
    fn a_path_link_is_handed_to_the_terminal_as_a_file() {
        assert_eq!(target("https://x.test/a"), "https://x.test/a");
        assert_eq!(target("/tmp/a b.md"), "file:///tmp/a%20b.md");
        // Prose is left alone: nothing is invented for it.
        assert_eq!(target("not a path"), "not a path");
    }

    /// A path is read the way a person reads one: from the directory this
    /// conversation is in, from home, and with its middle dropped only when what
    /// is left still fits. What a row has no room for is in full in the panel.
    #[test]
    fn a_long_path_is_shortened_for_the_row() {
        let here = cuacode::session::working_dir();
        assert_eq!(short_path(&format!("{here}/src/view.rs")), "src/view.rs");
        let home = cuacode::home_dir()
            .expect("a home to shorten against")
            .display()
            .to_string();
        assert_eq!(
            short_path(&format!(
                "{home}/.cuacode/sessions/20260917-172453-ea54/notebook/SESSION_BREAKDOWN.md"
            )),
            "~/\u{2026}/notebook/SESSION_BREAKDOWN.md"
        );
        // One that fits is left where it is, and one that is nowhere near either is
        // cut in the middle rather than made up to be somewhere it is not.
        assert_eq!(short_path("/tmp/x.py"), "/tmp/x.py");
        assert_eq!(
            short_path("/opt/one/two/three/four/five/six/seven.txt"),
            "/\u{2026}/six/seven.txt"
        );
        // A sibling whose name starts the same way is not inside it.
        assert_eq!(inside("/a/bc/d", "/a/b"), None);
        assert_eq!(
            inside("/a/b", "/a/b"),
            None,
            "the directory itself has no shorter name"
        );
        assert_eq!(inside("/a/b/d", "/a/b").as_deref(), Some("d"));
    }

    /// A file's row names the file, not the way to it, and says the path once: the
    /// head carries it and the summary under the head leaves it out. The two parts
    /// of the head are the verb and what it ran on, which is where the file's own
    /// name gets to be the bright part of a long path.
    #[test]
    fn a_files_row_shortens_its_path_and_says_it_once() {
        let home = cuacode::home_dir()
            .expect("a home to shorten against")
            .display()
            .to_string();
        let path =
            format!("{home}/.cuacode/sessions/20260917-172453-ea54/notebook/SESSION_BREAKDOWN.md");
        // The path is a Windows path too, and a backslash inside JSON is an
        // escape: the test has to send the path the worker would send.
        let path_json = path.replace('\\', "\\\\");
        let call = rows(&[
            &format!(
                r#"{{"type":"token","id":"a","data":{{"state":"tool_calls","token":[{{"name":"file","args":{{"action":"write","path":"{path_json}","content":"x"}}}}]}}}}"#
            ),
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"file","result":{"result":{"created":true,"path":"/tmp/x","written":7977}}}}"#,
        ]);
        let after = pieces_at(&call, &all_open(), &no_figures(), None, true);
        assert_eq!(after[0].lead, "\u{2713} ");
        assert_eq!(
            after[0].text(),
            "write(~/…/notebook/SESSION_BREAKDOWN.md)  created · written 7977"
        );
        // The way there is fainter than the file, and the file is the row's own
        // colour: what a person is looking for in a list of files is the file.
        assert_eq!(
            after[0].lines[0][..5],
            vec![
                ("write".to_string(), verb_style()),
                ("(".to_string(), Style::new().fg(ink::text())),
                (
                    "~/\u{2026}/notebook/".to_string(),
                    Style::new().fg(ink::faint())
                ),
                (
                    "SESSION_BREAKDOWN.md".to_string(),
                    Style::new().fg(ink::text())
                ),
                (")".to_string(), Style::new().fg(ink::text())),
            ]
        );
        // The path is said once. The head has it; the summary after it does not
        // repeat it, and keeps everything else it was told.
        assert!(after[0].text().contains("created \u{b7} written 7977"), "{:?}", after[0].text());
    }

    /// The verb is what says a row is something that ran, so it is the one word on
    /// a head that is bold and the one word in the accent, and the thing it ran on
    /// is neither.
    #[test]
    fn a_calls_verb_is_the_coloured_part_of_its_head() {
        let call = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{"action":"write","path":"a.py"}}]}}"#,
        ]);
        let head = &pieces_at(&call, &all_open(), &no_figures(), None, true)[0];
        assert_eq!(head.lines[0][0], ("write".to_string(), verb_style()));
        assert!(
            head.lines[0][0].1.add_modifier.contains(Modifier::BOLD),
            "the verb is bold"
        );
        assert_eq!(
            head.text(),
            "write(a.py)",
            "and a head with no path in it is one run of argument"
        );
        // No slash to split on, so the argument is the one run after the verb: a
        // call is never one colour, and the argument is never the verb's.
        let arg = head.lines[0].last().expect("an argument");
        assert_eq!(arg.0, ")");
        assert_ne!(arg.1.fg, Some(ink::call()), "the argument is not the verb");
    }

    /// A verb is bold wherever a call is named, because there is one definition of
    /// that voice and three places that draw a call: the row, the list behind
    /// ctrl-o, and the document a permission is decided on. A tone written out at
    /// each of them is how one of the three ends up not bold.
    #[test]
    fn a_verb_is_bold_wherever_a_call_is_named() {
        let args = serde_json::json!({"action": "write", "path": "a.py"});
        let result = Some("created a.py");
        let (_, _, said) = call_lead("file", "action=write", &args, result, false, true);
        assert_eq!(said[0], ("write".to_string(), verb_style()));

        let document = ask_body("file", &serde_json::json!({"args": args}));
        let verb = &document[0].spans[0];
        assert_eq!(verb.content, "write");
        assert!(
            verb.style.add_modifier.contains(Modifier::BOLD),
            "a verb on the permission document is the same verb: {:?}",
            verb.style
        );
    }

    /// The folded line an opened step gives a thought is its own words, which wear
    /// the reasoning's voice, and that round's figures, which are meta and are not
    /// italic. The words are said by the head when this is the thought the step is
    /// named for, so that line is the figures alone.
    #[test]
    fn a_folded_thoughts_own_words_are_italic_and_its_figure_is_not() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Look at the loader first. Then read the file."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Now the loader is clear. Write the patch."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"pwd"}}]}}"#,
        ]);
        let folded = pieces(&stream, &all_open(), &|_| false, &no_figures(), None, true, ROOM, None);
        let words = folded
            .iter()
            .find(|p| p.lead == "  \u{2502} \u{2514} \u{25b8} " && p.text().starts_with("Look at the loader"))
            .expect("the folded thought's own words");
        assert_eq!(words.lines[0][0].1, thought_style(), "the reasoning's own voice");
        assert!(
            !words.lead_style.add_modifier.contains(Modifier::ITALIC),
            "the triangle is a mark, not a quote"
        );

        // The step is named for the second thought, so that line says the figure
        // instead, and a figure is not reasoning.
        let mine = |i: usize| {
            (i == 2).then_some(Round {
                tokens: 820,
                tps: 0.0,
                estimated: false,
            })
        };
        let cost = pieces(&stream, &all_open(), &|_| false, &mine, None, true, ROOM, None);
        let figure = cost
            .iter()
            .find(|p| p.lead == "  \u{2502} \u{2514} \u{25b8} " && p.text().starts_with("820 tokens"))
            .expect("the figure");
        assert_eq!(figure.lines[0][0].1.fg, Some(ink::faint()));
        assert_eq!(figure.lines[0][0].1.add_modifier, Modifier::empty());

        // A thought that is not the step's name keeps its words and carries its own
        // figures beside them: what that round cost, not what the step did.
        let both = |i: usize| {
            (i == 0).then_some(Round {
                tokens: 400,
                tps: 62.0,
                estimated: false,
            })
        };
        let mixed = pieces(&stream, &all_open(), &|_| false, &both, None, true, ROOM, None);
        let line = mixed
            .iter()
            .find(|p| p.lead == "  \u{2502} \u{2514} \u{25b8} " && p.text().starts_with("Look at the loader"))
            .expect("the thought's words and its figures");
        assert_eq!(
            line.text(),
            "Look at the loader first  400 tokens  62 tok/s"
        );
        assert_eq!(line.lines[0][0].1, thought_style(), "the words keep the thought's voice");
        assert_eq!(
            line.lines[0].last().unwrap().1.fg,
            Some(ink::faint()),
            "the figure is meta"
        );
    }

    /// A diff is read by its colours: a line that went is red, a line that came is
    /// green, and the file names and hunk markers are not the change.
    #[test]
    fn a_diff_is_drawn_in_its_two_colours() {
        let data = serde_json::json!({
            "name": "file",
            "index": 1,
            "total": 1,
            "args": {"action": "edit", "path": "a.py", "edits": [{"old": "x", "new": "y"}]},
            "result": {"result": {"path": "a.py", "edits": 1,
                "diff": "--- a/a.py\n+++ b/a.py\n@@ -1 +1 @@\n-x\n+y"}}
        });
        let panel = call_detail(&data, 60);
        let ink_of = |wanted: &str| {
            panel
                .lines
                .iter()
                .find(|line| line.to_string().contains(wanted))
                .and_then(|line| line.spans.iter().find(|s| s.content.contains(wanted)))
                .map(|s| s.style.fg)
                .unwrap_or_else(|| {
                    panic!(
                        "no line with {wanted}: {:?}",
                        panel.lines.iter().map(Line::to_string).collect::<Vec<_>>()
                    )
                })
        };
        assert_eq!(ink_of("-x"), Some(ink::failed()), "a line that went");
        assert_eq!(ink_of("+y"), Some(ink::done()), "a line that came");
        assert_eq!(ink_of("--- a/a.py"), Some(ink::dim()), "what it is against");
    }

    #[test]
    fn the_question_to_allow_a_call_carries_everything_needed_to_answer_it() {
        let data = serde_json::json!({
            "name": "file",
            "args": {"action": "write", "path": "src/main.rs", "content": "lots"},
            "note": "it writes outside the directory the run started in",
            "preview": {"summary": "write 6542 bytes to src/main.rs"},
        });
        let lines = ask_body("file", &data);
        let text: String = lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        // The order is the argument: the reason, the call as the row names it, then
        // what it would do. A yes or a no on a clipped line is a blind one.
        assert!(
            text.starts_with("write(src/main.rs)\n\nit writes outside the directory the run started in\n"),
            "{text}"
        );
        assert!(text.contains("write 6542 bytes to src/main.rs"), "{text}");
        // No headings over any of it: `why:` over a sentence read as a form, and
        // `the call:` read as a tool called "the call".
        for label in ["why:", "the call:", "it would:", "change:"] {
            assert!(!text.contains(label), "{label} is still a heading: {text}");
        }
    }

    #[test]
    fn a_call_reads_as_a_call() {
        // The action is what it did, and the path is the whole of what the summary
        // would have cut short.
        let write = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{"action":"write","path":"crates/quik/src/a/rather/long/name.rs","content":"lots of text"}}]}}"#,
        ]);
        let head = pieces_at(&write, &all_open(), &no_figures(), None, true)[0].text();
        assert_eq!(head, "write(crates/quik/src/a/rather/long/name.rs)");

        let shell = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
        ]);
        assert_eq!(
            pieces_at(&shell, &all_open(), &no_figures(), None, true)[0].text(),
            "shell(date)"
        );

        // A call with nothing to put in the brackets is still its verb.
        let bare = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{}}]}}"#,
        ]);
        assert_eq!(
            pieces_at(&bare, &all_open(), &no_figures(), None, true)[0].text(),
            "todo"
        );

        // The action is the verb, so it is not also a bracketed argument: a call
        // whose action is all it has says it once.
        let planned = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"plan","steps":["one"]}}]}}"#,
        ]);
        assert_eq!(
            pieces_at(&planned, &all_open(), &no_figures(), None, true)[0].text(),
            "plan"
        );
    }

    /// A call's row is its head and what came back, and nothing else: the input
    /// the head had no room for -- a file's content -- is the panel's, so the row
    /// is not a second copy of the call. A call that has not reported yet is only
    /// its head.
    #[test]
    fn a_call_shows_what_came_back_and_not_its_input() {
        let write = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{"action":"write","path":"a.py","content":"one\ntwo"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"file","result":{"result":{"created":true,"written":268}}}}"#,
        ]);
        let open = pieces_at(&write, &all_open(), &no_figures(), None, true);
        assert_eq!(
            open.len(),
            1,
            "one call is one row: {:?}",
            open.iter().map(|p| p.text()).collect::<Vec<_>>()
        );
        assert_eq!(open[0].lead, "\u{2713} ", "a tick, because it finished");
        assert_eq!(open[0].text(), "write(a.py)  created \u{b7} written 268");
        // The input is nowhere on the row: no code block, no `content`.
        let all: String = open.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        assert!(
            !all.contains("content") && !all.contains('\u{256d}'),
            "{all}"
        );

        // A call still running has nothing to show under its head.
        let running = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
        ]);
        assert_eq!(
            pieces_at(&running, &all_open(), &no_figures(), None, true).len(),
            1
        );
    }

    /// The short result is on the row whatever ctrl-t is doing: a column of calls
    /// with nothing said about their results is a list you open one line at a time
    /// to read, and the fold is for thoughts.
    #[test]
    fn a_call_shows_its_result_whether_the_thoughts_are_folded_or_not() {
        let call = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"Friday\n"}}}}"#,
        ]);
        let folded = |_: usize, _: &Row| false;
        let shut = pieces_at(&call, &folded, &no_figures(), None, true);
        assert_eq!(shut.len(), 1);
        assert_eq!(shut[0].text(), "shell(date)  stdout:7B \u{b7} +1");
    }

    /// The block is a real one: the title on its edge, the code inside it with an
    /// edge on every line, and a line too long for the box wrapped inside it and
    /// keeping its edge rather than running off or being cut short.
    #[test]
    fn a_code_block_is_a_block_without_a_frame() {
        let long = "x".repeat(40);
        let call = serde_json::json!({
            "action": "write",
            "path": "a.py",
            "content": format!("short\n{long}")
        });
        let panel = call_from_row("file", "path=a.py", &call, None, 44);
        let lines: Vec<String> = panel.lines.iter().map(Line::to_string).collect();
        // `CONTRACT.md` section 4: no frame, no corner, no vertical mark. The block
        // is its title row, then the code, and the code's own indent is its edge.
        let text = lines.join("\n");
        assert!(
            !text.contains('\u{256d}')
                && !text.contains('\u{256e}')
                && !text.contains('\u{256f}')
                && !text.contains('\u{2502}'),
            "a block drew a frame: {text}"
        );
        // Its title says what it is and how much of it there is, in the row above.
        let open = lines
            .iter()
            .position(|l| l.starts_with("content, 2 lines"))
            .expect("no title row");
        assert!(lines[open + 1].starts_with("1  short"), "{lines:?}");
        // A line too long for the room wraps, and every part of it is still there:
        // wrapping is not clipping.
        for line in &lines {
            assert!(
                line.chars().count() <= 44,
                "a block line ran past the room: {line:?}"
            );
        }
        let xs: usize = lines.iter().map(|l| l.matches('x').count()).sum();
        assert_eq!(xs, 40, "{lines:?}");

        // A block narrower than its own gutter is drawn as the lines it is, not as
        // a title over nothing.
        let tight = call_from_row("file", "path=a.py", &call, None, 10);
        let text: String = tight
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !text.contains('\u{256d}') && !text.contains('\u{2502}'),
            "{text}"
        );
        assert!(text.contains("short") && text.contains("xxx"), "{text}");
    }

    /// The dot inside a call's result is between two like facts, so the worker's
    /// own duration takes the row's two-space slot instead of a third dot, and a
    /// duration that is the whole result gets no slot with nothing after it.
    #[test]
    fn a_result_dots_only_the_like_facts() {
        let said = |text: &str| -> String {
            result_runs(text, ink::quiet())
                .iter()
                .map(|(t, _)| t.as_str())
                .collect()
        };
        assert_eq!(said("0.3s \u{b7} stdout:29B \u{b7} +1"), "0.3s  stdout:29B \u{b7} +1");
        assert_eq!(said("0.3s"), "0.3s");
        // A segment that only ends in an `s` is not a duration.
        assert_eq!(said("status \u{b7} +1"), "status \u{b7} +1");
    }

    /// A call in full, from the worker's record: the arguments and the result as
    /// the documents they are, and not as the JSON the wire carried.
    #[test]
    fn a_call_in_full_draws_documents_as_documents() {
        let data = serde_json::json!({
            "name": "file",
            "index": 2,
            "total": 5,
            "args": {"action": "write", "path": "a.py", "content": "one\ntwo"},
            "result": {"result": {"created": true, "written": 7}}
        });
        let panel = call_detail(&data, 60);
        assert_eq!(panel.title, "write(a.py) #2 of 5");
        let text: String = panel
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        // The head says the path, so the panel does not say it again.
        assert!(!text.contains("path"), "{text}");
        // A block is its title row and its lines: no frame, no edge, no border
        // (`CONTRACT.md` section 4).
        assert!(text.contains("content, 2 lines"), "{text}");
        assert!(
            !text.contains('\u{256d}') && !text.contains('\u{256e}') && !text.contains('\u{2502}'),
            "no frame: {text}"
        );
        assert!(text.contains("1  one") && text.contains("2  two"), "{text}");
        assert!(text.contains("result:"), "{text}");
        assert!(
            text.contains("created  true") && text.contains("written  7"),
            "{text}"
        );
        // A newline is a newline. An escaped one, and the braces around it, are
        // exactly what this replaced.
        assert!(!text.contains("\\n") && !text.contains('{'), "{text}");
    }

    /// A row's own copy is enough for a panel: that is what a replay has, and what
    /// a live one shows while the worker is being asked for the rest of it.
    #[test]
    fn a_call_from_the_row_is_a_panel_without_a_round_trip() {
        let call = serde_json::json!({
            "action": "edit",
            "path": "a.py",
            "edits": [{"old": "x", "new": "y", "all": false}]
        });
        let panel = call_from_row("file", "path=a.py", &call, Some("edited 1"), 60);
        assert_eq!(panel.title, "edit(a.py)");
        let text: String = panel
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("old  x") && text.contains("new  y"), "{text}");
        // A flag that is off says nothing, and the path is the title's.
        assert!(!text.contains("all  false"), "{text}");
        assert!(!text.contains("path"), "{text}");
        assert!(text.contains("result:\nedited 1"), "{text}");
    }

    /// A call that never reported has no result to draw, so the panel is the
    /// arguments and nothing else rather than an empty block named "result". A
    /// call whose only argument is the path its head already says has nothing to
    /// add, so it is the head alone.
    #[test]
    fn a_panel_leaves_out_a_block_it_has_nothing_for() {
        let call = serde_json::json!({"action": "read", "path": "a.py"});
        let panel = call_from_row("file", "path=a.py", &call, None, 60);
        let text: String = panel
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(text, "", "the title is the whole panel: {text}");
        assert!(!text.contains("result:"), "{text}");

        // Something else in the arguments is drawn, and the path still is not.
        let ranged = serde_json::json!({"action": "read", "path": "a.py", "start": 10});
        let text: String = call_from_row("file", "path=a.py", &ranged, None, 60)
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("start  10"), "{text}");
        assert!(!text.contains("path"), "{text}");
    }

    /// A document's lines carry the file's own numbers, in a gutter ruled off from
    /// the text, and the file tool's `7\tcode` offset is read as that number rather
    /// than drawn as part of the code. Without it a read of a source file draws a
    /// wall of amber that happens to start with digits.
    #[test]
    fn a_documents_lines_are_numbered_in_a_gutter() {
        let body = body_of(&["1\tdef f():".to_string(), "2\t    return 1".to_string()]);
        let boxed: Vec<String> = framed("content", &body, 40, 0)
            .iter()
            .map(|r| r.iter().map(|(t, _)| t.as_str()).collect())
            .collect();
        assert_eq!(boxed[0], "content", "the title is the first row: {boxed:?}");
        assert_eq!(boxed[1], "1  def f():", "{boxed:?}");
        assert_eq!(boxed[2], "2      return 1", "{boxed:?}");
        // The number is not code: it is drawn in the gutter's tone, and the line
        // after it is highlighted as code.
        let runs = framed("content", &body, 40, 0);
        let gutter = runs[1][1].0.as_str();
        assert_eq!(gutter, "1  ", "the gutter comes before the text: {gutter:?}");
        assert!(
            runs[1][1].1.fg == Some(ink::faint()),
            "the number is the gutter's tone"
        );
        // A diff keeps the hunk header's own numbers and gets no gutter.
        let diff = diff_block("@@ -1 +1 @@\n-a\n+b", 40, 0);
        assert!(
            diff.iter()
                .all(|r| !r.iter().any(|(t, _)| t.starts_with("1  "))),
            "{diff:?}"
        );
    }

    /// A code block keeps the code's indentation, which is most of what makes it
    /// code. The row's wrapping and the block's own are both places it could be
    /// lost, so this is checked through a drawn panel rather than a piece.
    #[test]
    fn a_code_block_keeps_the_codes_indentation() {
        let call = serde_json::json!({
            "action": "write",
            "path": "a.py",
            "content": "def f():\n    if x:\n        return 1"
        });
        let panel = call_from_row("file", "path=a.py", &call, None, 40);
        let drawn = wrap_lines(&panel.lines, 40);
        let text: String = drawn
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("1  def f():"), "{text}");
        assert!(text.contains("2      if x:"), "{text}");
        assert!(text.contains("3          return 1"), "{text}");
    }

    /// The wrap always finishes, whatever the width: a split that cut nothing would
    /// be a loop that never ends, which is the shape of every wrapping bug that
    /// hangs a screen instead of drawing a wrong line.
    #[test]
    fn wrapping_always_finishes() {
        for width in [1usize, 2, 3] {
            let runs: Vec<Run> = vec![("\u{8868}\u{8868}ab".to_string(), Style::new())];
            let lines = wrap_plain(&runs, width);
            let text: String = lines.iter().flatten().map(|r| r.0.as_str()).collect();
            assert_eq!(
                text, "\u{8868}\u{8868}ab",
                "a width of {width} lost or repeated a character"
            );
        }
    }

    /// A terminal column is not a character, and a word is split to the room its
    /// line has left rather than to the whole width. Both mistakes draw past the
    /// width the line was wrapped to: the first because a wide glyph is two
    /// columns, the second because the indent was already spent.
    ///
    /// `Line::width` is ratatui's own measure, so this asserts what the terminal is
    /// handed and not a number this file decided for itself.
    #[test]
    fn a_wrapped_line_never_draws_past_its_width() {
        // Ten glyphs of U+8868 draw in twenty columns, not ten.
        let wide = Piece {
            lead: String::new(),
            lead_style: Style::new(),
            air_above: false,
            air_below: false,
            rail: false,
            lines: vec![vec![("\u{8868}".repeat(10), Style::new())]],
        };
        let drawn = draw(&[held(wide)], 10);
        assert!(
            drawn.lines.len() > 1,
            "twenty columns did not wrap in ten: {}",
            drawn.lines.len()
        );
        for line in &drawn.lines {
            assert!(
                line.width() <= 10,
                "a wide character was counted as one: {:?}",
                line.to_string()
            );
        }

        // A word after an indent is split to what the indent left it. Ten letters
        // behind four spaces on an eight-column row: four, then four, then two.
        let indented = Piece {
            lead: String::new(),
            lead_style: Style::new(),
            air_above: false,
            air_below: false,
            rail: false,
            lines: vec![vec![("    abcdefghij".to_string(), Style::new())]],
        };
        for line in &draw(&[held(indented)], 8).lines {
            assert!(
                line.width() <= 8,
                "a word was split to the row, not to the room left: {:?}",
                line.to_string()
            );
        }

        // A block around a wide body draws inside the room it is given, and a tab
        // in a code line keeps the indent it stands for instead of being dropped by
        // the terminal and taking the indent with it.
        let body: Vec<Body> = ["\u{8868}\u{8868}", "\treturn 1"]
            .into_iter()
            .map(|l| (None, vec![(untabbed(l), Style::new())]))
            .collect();
        let widths: Vec<usize> = framed("t", &body, 40, 0)
            .iter()
            .map(|r| runs_width(r))
            .collect();
        assert_eq!(widths.len(), 3, "a title and two lines: {widths:?}");
        assert!(
            widths.iter().all(|w| *w <= 40),
            "a block line ran past the room: {widths:?}"
        );
        let code: String = framed("t", &body, 40, 0)
            .iter()
            .flatten()
            .map(|r| r.0.as_str())
            .collect();
        assert!(
            code.contains("    return 1"),
            "a tab lost its indent: {code:?}"
        );

        // A cut measured in columns lands on a character boundary and inside the
        // width: taking the byte count as a character count splits a wide glyph in
        // half. Three glyphs and a mark in four columns is one glyph and the mark,
        // because half of the second glyph is not a cell.
        let cut = clip("\u{8868}\u{8868}\u{8868}", 4);
        assert!(columns(&cut) <= 4, "the mark is outside the width: {cut:?}");
        assert!(cut.ends_with('\u{2026}'), "the cut is not marked: {cut:?}");
        assert_eq!(clip("abcdef", 4), "abc\u{2026}");
    }

    /// The row's own wrapping must not eat a code line's indentation, and must
    /// not eat the spaces a box pads with either: whatever the block is drawn
    /// with has to survive being put on a row.
    #[test]
    fn wrapping_keeps_its_spaces() {
        let runs: Vec<Run> = vec![("    return 1".to_string(), Style::new())];
        assert_eq!(
            wrap_plain(&runs, 20)[0][0].0,
            "    return 1",
            "leading indent"
        );
        let runs: Vec<Run> = vec![("a      b".to_string(), Style::new())];
        assert_eq!(wrap_plain(&runs, 20)[0][0].0, "a      b", "interior run");
    }

    #[test]
    fn a_reasoning_row_keeps_its_figures() {
        let thought =
            rows(&[r#"{"type":"token","id":"a","data":{"state":"thinking","token":"hm"}}"#]);
        let mine = |i: usize| {
            (i == 0).then_some(Round {
                tokens: 2048,
                tps: 351.4,
                estimated: true,
            })
        };
        // The name is the head and the figures are the one child line under it: a
        // count and a rate, two spaces and no label, on the quietest tone the palette
        // has.
        let live = pieces_at(&thought, &all_open(), &mine, Some(0), true);
        assert_eq!(live.len(), 2, "the head and the line under it");
        assert_eq!(live[0].text(), "hm", "the head is the name alone");
        assert_eq!(live[1].text(), "Reasoning \u{2502} ~2.0k tokens  351 tok/s");
        // The step's mark says what the step was, not how loud it is: quiet at rest
        // and quiet while it runs, and the band over the name is the motion.
        assert_eq!(live[0].lead_style.fg, Some(ink::quiet()));
        // The round is over. The figures stay: they are what that round cost, not
        // what is happening now.
        let after = pieces_at(&thought, &all_open(), &mine, None, true);
        assert_eq!(after[0].text(), "hm");
        assert_eq!(after[1].text(), "Reasoning \u{2502} ~2.0k tokens  351 tok/s");
        assert_eq!(after[0].lead_style.fg, Some(ink::quiet()));
        // A thought with nothing filed is its name alone, and no empty line under it.
        let bare = pieces_at(&thought, &all_open(), &no_figures(), Some(0), true);
        assert_eq!(bare.len(), 1);
        assert_eq!(bare[0].text(), "hm");
    }

    /// A merged step counts all of it and rates the last of it: the tokens are the
    /// rounds' sum, the rate is the newest round's own, never an average of the lot.
    #[test]
    fn a_merged_step_counts_it_all_and_rates_the_last() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"first"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":0,"result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"second"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"pwd"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":0,"result":{"result":{"exit_code":0,"stdout":"/\n"}}}}"#,
        ]);
        // Rows: thought, call, thought, call.
        let mine = |i: usize| match i {
            0 => Some(Round { tokens: 100, tps: 50.0, estimated: false }),
            2 => Some(Round { tokens: 300, tps: 100.0, estimated: false }),
            _ => None,
        };
        let ps = pieces_at(&stream, &|_: usize, _: &Row| false, &mine, None, true);
        assert_eq!(ps[0].text(), "second", "the head is the name alone");
        assert_eq!(ps.len(), 2, "a tally on the head's line is not said again as a fold row");
        assert_eq!(
            ps[1].text(),
            "Reasoning \u{2502} 400 tokens  100 tok/s   \u{b7}   ran shell \u{d7}2",
            "the step's figures and what it ran, on the one line under it"
        );
    }

    /// While a round runs, the count is still the whole step's -- it climbs past the
    /// rounds already behind it rather than restarting -- and the rate is the one
    /// the round in flight is going at.
    #[test]
    fn a_live_step_counts_the_stretch_and_rates_the_round() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"first"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":0,"result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"second"}}"#,
        ]);
        // Rows: thought, call, thought. The second thought is the one being written.
        let mine = |i: usize| match i {
            0 => Some(Round { tokens: 4200, tps: 1044.0, estimated: false }),
            2 => Some(Round { tokens: 300, tps: 80.0, estimated: false }),
            _ => None,
        };
        let ps = pieces_at(&stream, &|_: usize, _: &Row| false, &mine, Some(2), true);
        assert_eq!(ps[0].text(), "first", "the head is the name alone");
        assert!(
            ps[1].text().starts_with("Reasoning \u{2502} 4.5k tokens  80 tok/s"),
            "the step's count with the live round's rate: {:?}",
            ps[1].text()
        );
    }

    /// The thought under a reasoning row is set apart from the answer, and by two
    /// things at once: it is the quote's grey rather than the body's off-white, and
    /// it is italic. It is worth reading, and it is not what was asked for: at full
    /// white it out-shouted the reply it was thinking towards.
    #[test]
    fn an_open_thought_is_dimmer_than_the_answer() {
        // Two sentences, so the name is the first one and the detail under it is
        // the whole thought: a thought of one short sentence is its own name and
        // is not drawn twice.
        let thought = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"hm. one two"}}"#,
        ]);
        let open = pieces_at(&thought, &all_open(), &no_figures(), None, true);
        assert_eq!(open[0].text(), "hm");
        assert_eq!(open[1].lines[0][0].1, thought_style());
        let answer = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"content","token":"it is 04:56"}}"#,
        ]);
        let said = &pieces_at(&answer, &all_open(), &no_figures(), None, true)[0].lines[0][0].1;
        assert_eq!(said.fg, Some(ink::text()));
        assert_eq!(said.add_modifier, Modifier::empty(), "the answer wears no modifier");
    }

    /// A step opened is its calls. Its thinking is one line each -- the thought's
    /// own opening words, which is what says whether it is worth opening -- so a
    /// long stretch of work is a column of calls with the reasoning behind a rail
    /// rather than a wall of prose with the calls buried in it.
    #[test]
    fn an_opened_step_folds_its_thinking_to_one_line_each() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Look at the loader first. Then read the file."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":0,"result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Now the loader is clear. Write the patch."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"pwd"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","index":1,"result":{"result":{"exit_code":0,"stdout":"/\n"}}}}"#,
        ]);
        // Rows: thought, call, thought, call. The step is open -- ctrl-t -- and the
        // thinking inside it is not.
        let folded = pieces(&stream, &all_open(), &|_| false, &no_figures(), None, true, ROOM, None);
        let said: Vec<String> = folded.iter().map(|p| p.text()).collect();
        assert!(said[0].starts_with("Now the loader is clear"), "{said:?}");
        assert_eq!(folded[1].lead, "  \u{2514} ", "the line under the head");
        assert_eq!(folded[2].text(), "Look at the loader first", "{said:?}");
        assert_eq!(
            folded[2].lead, "  \u{2502} \u{2514} \u{25b8} ",
            "a thought hangs off the call above it"
        );
        // The step is named for the second thought, so that one has already been
        // said by the head: with nothing filed about its round it draws nothing at
        // all rather than a line saying `thinking`.
        assert!(!said.iter().any(|t| t == "thinking"), "{said:?}");
        // This is a column to scroll rather than a page to read: one line each,
        // whatever the thought's length, and the calls still a line each.
        for piece in &folded[1..] {
            assert_eq!(piece.lines.len(), 1, "{:?}", piece.text());
        }

        // The head's own thought says what its round cost, since whose words are on
        // the head above it is already answered.
        let mine = |i: usize| {
            (i == 2).then_some(Round {
                tokens: 820,
                tps: 0.0,
                estimated: false,
            })
        };
        let cost = pieces(&stream, &all_open(), &|_| false, &mine, None, true, ROOM, None);
        let said: Vec<String> = cost.iter().map(|p| p.text()).collect();
        assert!(said[1].contains("820 tokens"), "the figures under the head: {said:?}");
        assert!(said.iter().any(|t| t == "820 tokens"), "the thought's own: {said:?}");

        // Opened on the reader's own fold, the text is there again.
        let open = pieces_at(&stream, &all_open(), &no_figures(), None, true);
        let all: String = open.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        assert!(all.contains("Then read the file"), "{all}");
        assert!(!all.contains('\u{25b8}'), "an opened thought is not a triangle: {all}");
    }

    /// A run of tools is counted once, in the count, and named once, in the verbs:
    /// `▸ 2 tools  shell, read`. The count is the fold row's own fact, so a verb
    /// does not carry a `×1` beside it.
    #[test]
    fn a_run_of_tools_is_counted_as_calls() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Look, then read."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"file","args":{"action":"read","path":"a.py"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"file","result":{"result":{"content":"x"}}}}"#,
        ]);
        assert_eq!(verb_list(&[1, 2], &stream), "shell, read");
        assert_eq!(verb_list(&[1, 1], &stream), "shell");
        // And on the screen: the fold row under the step's name.
        let shut = pieces_at(&stream, &|_, _| false, &no_figures(), None, true);
        assert_eq!(shut[1].lead, "  \u{2514} ", "the line under the head");
        assert_eq!(
            shut[1].text(),
            "ran shell, read",
            "what it ran, on the head's own line"
        );
    }

    /// The sweep over a step's name runs in one of two ramps: warm while the model
    /// is thinking, blue while a tool is in flight. The two halves of a round are
    /// then told apart at a glance instead of by reading what the row says.
    #[test]
    fn the_sweep_is_blue_while_a_tool_runs() {
        let think = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Reading the loader first. Then the patch."}}"#,
        ]);
        // The name is under the warm ramp, turned back on itself: at the top of the
        // cycle the band is centred on its first character, and the far end of the same
        // row is the tone the row always had.
        let warm = pieces(&think, &all_open(), &|_| false, &no_figures(), Some(0), true, ROOM, Some(0));
        assert_eq!(warm[0].lines[0][0].1.fg, Some(ink::text()), "the band starts on the name");
        assert_eq!(
            warm[0].lines[0].last().expect("a name").1.fg,
            Some(ink::dim()),
            "the thought's own ramp"
        );

        // The call it asked for, with nothing back yet: the blue one, resting at the
        // cooled grey rather than the warm one.
        let tool = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Reading the loader first. Then the patch."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
        ]);
        // `writing` is still the thought: the worker streams a thought, then asks for
        // the call, and the row it was writing is not closed until the answer starts.
        let cold = pieces(&tool, &all_open(), &|_| false, &no_figures(), Some(0), true, ROOM, Some(0));
        assert_eq!(cold[0].lines[0][0].1.fg, Some(ink::running_dim()), "the name cools with the band");
        // The mark in front says what the step is, not how loud it is: a step at rest
        // is quiet whatever the band is doing, and only a failure turns it red.
        assert_eq!(cold[0].lead_style.fg, Some(ink::quiet()));

        // The band itself is the blue one, and only the band: a quarter of a cycle in,
        // the highlight is centred on the first character of the name.
        let lit = pieces(&tool, &all_open(), &|_| false, &no_figures(), Some(0), true, ROOM, Some(SHIMMER));
        let runs = &lit[0].lines[0];
        assert_eq!(runs[0].1.fg, Some(ink::running()), "the band is not at the blue");
        assert_eq!(
            runs.last().expect("a name").1.fg,
            Some(ink::running_dim()),
            "the band lit the whole name"
        );

        // And it sets past the right before the cycle takes it round again: the frame
        // before the wrap is the name's own colour, which is what keeps the pass from
        // snapping the band back onto the left edge.
        let name = lit[0].text().chars().count();
        let setting = pieces(
            &tool,
            &all_open(),
            &|_| false,
            &no_figures(),
            Some(0),
            true,
            ROOM,
            Some(name + 2 * SHIMMER - 1),
        );
        assert!(
            setting[0].lines[0].iter().all(|(_, s)| s.fg == Some(ink::running_dim())),
            "the band is still on the name when the cycle ends: {:?}",
            setting[0].lines[0]
        );

        // A call that has reported, with no thought after it yet: the wait between the
        // tool and the model. Still the tools' blue, because the worker is still in
        // them rather than thinking.
        let back = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Reading the loader first. Then the patch."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
        ]);
        let wait = pieces(&back, &all_open(), &|_| false, &no_figures(), Some(0), true, ROOM, Some(SHIMMER));
        assert_eq!(
            wait[0].lines[0][0].1.fg,
            Some(ink::running()),
            "the wait after a tool is not blue"
        );

        // Nothing in flight and nothing streaming: no sweep at all, and the name is
        // the white it always was.
        let idle = pieces(&tool, &all_open(), &|_| false, &no_figures(), None, true, ROOM, Some(40));
        assert_eq!(idle[0].lines[0][0].1.fg, Some(ink::text()));
    }

    /// Not an assertion: what a frame costs on a long conversation, so the clock the
    /// loop runs on is a decision rather than a guess. `QUIK_BENCH_ROUNDS` is how long
    /// the conversation is, four rows a round. Run with
    ///   cargo test -p cuacode-quik -- --ignored --nocapture measure_a_frame
    #[test]
    #[ignore]
    fn measure_a_frame() {
        let rounds: usize = std::env::var("QUIK_BENCH_ROUNDS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(60);
        let mut log = Vec::new();
        for i in 0..rounds {
            log.push(format!(
                r#"{{"type":"token","id":"a","data":{{"state":"thinking","token":"Round {i}. Looking at the loader before the patch, because the last one was the wrong file and this one is the right one."}}}}"#
            ));
            log.push(format!(
                r#"{{"type":"token","id":"a","data":{{"state":"tool_calls","token":[{{"name":"shell","args":{{"command":"grep -n \"match(\" lumen/router.py"}}}}]}}}}"#
            ));
            log.push(format!(
                r#"{{"type":"token","id":"a","data":{{"state":"tool_output","token":"shell","result":{{"result":{{"exit_code":0,"stdout":"line {i}\n"}}}}}}}}"#
            ));
            log.push(format!(
                r#"{{"type":"token","id":"a","data":{{"state":"content","token":"Answer {i}: the router compiles a pattern per segment and the tests cover one of them."}}}}"#
            ));
        }
        let lines: Vec<&str> = log.iter().map(String::as_str).collect();
        let rows = rows(&lines);
        let (width, frames) = (100usize, 60);
        for (what, open) in [("folded", false), ("opened", true)] {
            let expanded = |_: usize, _: &Row| open;
            let mut made = std::time::Duration::ZERO;
            let mut drawn = std::time::Duration::ZERO;
            let start = std::time::Instant::now();
            for phase in 0..frames {
                let at = std::time::Instant::now();
                let ps = pieces(&rows, &expanded, &|_| false, &no_figures(), Some(0), true, width, Some(phase));
                made += at.elapsed();
                let at = std::time::Instant::now();
                let _ = draw(&ps, width);
                drawn += at.elapsed();
            }
            let each = start.elapsed() / frames as u32;
            println!(
                "{:>6}: {:?} a frame at {width} columns, {} rows (pieces {:?}, draw {:?})",
                what,
                each,
                rows.len(),
                made / frames as u32,
                drawn / frames as u32
            );
        }
    }

    /// Not an assertion: prints the peer rows as a terminal would draw them, and the
    /// shimmer at four points along its sweep. Run with
    ///   cargo test -p cuacode-quik -- --ignored --nocapture show_the_peer_rows
    #[test]
    #[ignore]
    fn show_the_peer_rows() {
        let log = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"check function_a for me"}}"#,
            r#"{"type":"token","id":"b","data":{"state":"peer","token":"peer message from work: clearing rust code (20261014-123418-7044)\nfunction_a looks fine on this worktree. I would change line 11."}}"#,
            r#"{"type":"token","id":"c","data":{"state":"notice","token":"recall: 2 memories outside this scope"}}"#,
            r#"{"type":"token","id":"d","data":{"state":"peer","token":"you to work: building a\nis function_a valid in main.py?"}}"#,
        ]);
        for (i, row) in log.iter().enumerate() {
            let open = |j: usize, _: &Row| j == i;
            let ps = pieces(
                std::slice::from_ref(row),
                &open,
                &|_| true,
                &no_figures(),
                None,
                true,
                68,
                None,
            );
            for line in draw(&ps, 68).lines {
                let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                println!("{i} |{}|", text.trim_end());
            }
        }
        println!();
        println!(
            "the sweep, on the peer body, at four moments. Each cell is its red channel:\n'ea' is the bright end, 'a8' the row's own dim, and the run between them is the ramp."
        );
        let msg = std::slice::from_ref(&log[1]);
        for (n, phase) in [0usize, 9, 18, 27].into_iter().enumerate() {
            let ps = pieces(msg, &all_open(), &|_| true, &no_figures(), None, true, 68, Some(phase));
            // Every cell as the red channel it will be painted, so the falloff is visible
            // in a plain pipe: a block would be a run of one value beside a run of another.
            let d = draw(&ps, 68);
            let body = d
                .lines
                .iter()
                .skip(1)
                .map(|l| {
                    l.spans
                        .iter()
                        .flat_map(|s| {
                            let cell = match s.style.fg {
                                Some(Color::Rgb(r, _, _)) => format!("{r:02x}"),
                                other => format!("{other:?}"),
                            };
                            std::iter::repeat_n(cell, s.content.chars().count())
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("\n    ");
            println!("  t{:<2} {}", n, body.trim_end());
        }
        println!();
        println!("the status line, swept at the same four moments (quiet 9a -> dim a8):");
        let said = " running  \u{b7}  ctx 12k/200k  \u{b7}  waiting on work: clearing rust code";
        for (n, phase) in [0usize, 9, 18, 27].into_iter().enumerate() {
            let line = band(said, phase);
            let reds: Vec<String> = line
                .spans
                .iter()
                .flat_map(|s| {
                    let cell = match s.style.fg {
                        Some(Color::Rgb(r, _, _)) => format!("{r:02x}"),
                        other => format!("{other:?}"),
                    };
                    std::iter::repeat_n(cell, s.content.chars().count())
                })
                .collect();
            println!("  t{:<2} {}", n, reds.join(" "));
        }
        // The text is the same text, whatever the highlight is doing to its colour.
        let plain: String = band(said, 0)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(plain, said, "a sweep recolours, it does not rewrite");
    }

    #[test]
    fn a_peer_message_is_drawn_apart_from_a_note_and_from_the_person() {
        // The buddy mark, in its own colour, with the head naming both ends. A tick or
        // a cross would say the message finished or failed, and neither is true of words.
        let msg = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"peer","token":"peer message from work: building a (20261014-123501-046f)\nfunction_a looks valid"}}"#,
        ]);
        let ps = pieces_at(&msg, &all_open(), &no_figures(), None, true);
        assert_eq!(ps[0].lead, "\u{2726} ", "the buddy leads it");
        assert_eq!(
            ps[0].lead_style.fg,
            Some(ink::peer()),
            "in the peer colour, not a state's"
        );
        assert!(
            ps[0]
                .text()
                .starts_with("peer message from work: building a")
        );
        assert_eq!(ps.len(), 2, "the body hangs under the head");
        assert_eq!(ps[1].text(), "function_a looks valid");

        // Folded, it is the head alone: the same shape a thought folds into.
        let kept = pieces_at(&msg, &|_, _| false, &no_figures(), None, true);
        assert_eq!(kept.len(), 1);
        assert!(foldable(&msg[0]), "a peer message has a body to open");

        // And it is not the user's own line, which is the whole point of the row.
        assert!(!ps[0].text().contains("\u{276f}"));
        assert_ne!(ps[0].lead_style.bg, Some(ink::bar()));
    }

    #[test]
    fn a_peer_message_is_swept_once_and_then_left_alone() {
        let msg = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"peer","token":"peer message from work: building a\nfunction_a looks valid"}}"#,
        ]);
        let body = |phase: Option<usize>| {
            pieces(&msg, &all_open(), &|_| true, &no_figures(), None, true, ROOM, phase)[1]
                .lines
                .clone()
        };
        // Characters, not runs: two neighbours sharing a colour are merged into one
        // run, so counting runs would be counting how the text happened to split.
        let lit = |lines: &Vec<Vec<Run>>| {
            lines
                .iter()
                .flatten()
                .filter(|(_, st)| st.fg == Some(ink::text()))
                .map(|(t, _)| t.chars().count())
                .sum::<usize>()
        };
        let all = |lines: &Vec<Vec<Run>>| {
            lines
                .iter()
                .flatten()
                .map(|(t, _)| t.chars().count())
                .sum::<usize>()
        };
        let text = |lines: &Vec<Vec<Run>>| {
            lines
                .iter()
                .map(|l| l.iter().map(|(t, _)| t.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };

        // Two phases where the highlight is over a character rather than off the end: a
        // pass starts a whole ramp off the left of the words, so the first phases after
        // the wrap light nothing at all. A stride per step, so these land two characters
        // apart on the first line.
        let a = body(Some(SHIMMER));
        let b = body(Some(SHIMMER + 4));
        assert!(lit(&a) > 0 && lit(&b) > 0, "the band is lit at both phases");
        assert!(lit(&a) < all(&a), "and the rest of the line is not");
        // The band travels rather than the same cells blinking.
        let where_lit = |lines: &Vec<Vec<Run>>| {
            let mut at = 0usize;
            let mut out = Vec::new();
            for (t, st) in lines.iter().flatten() {
                if st.fg == Some(ink::text()) {
                    out.push(at..at + t.chars().count());
                }
                at += t.chars().count();
            }
            out
        };
        assert_ne!(
            where_lit(&a),
            where_lit(&b),
            "the band moves along the line"
        );
        // The words are untouched: a shimmer recolours, it does not rewrite.
        assert_eq!(text(&a), text(&b));
        assert!(text(&a).contains("function_a looks valid"));

        // Nothing to sweep: every cell is the settled colour, nothing lit and nothing
        // lost. This is the frame every second after the first one draws.
        let still = body(None);
        assert_eq!(lit(&still), 0, "no highlight once the sweep is over");
        assert_eq!(all(&still), all(&a), "and no character went with it");
        assert_eq!(text(&still), text(&a), "the same words, in the same order");
    }

    #[test]
    fn a_sweep_does_not_change_where_a_row_wraps() {
        let msg = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"peer","token":"peer message from work: building a\nfunction_a looks valid in every case and the whole sentence has to wrap somewhere"}}"#,
        ]);
        let drawn = |phase: Option<usize>| {
            let ps = pieces(&msg, &all_open(), &|_| true, &no_figures(), None, true, 40, phase);
            draw(&ps, 40)
                .lines
                .iter()
                .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
                .collect::<Vec<_>>()
        };
        let still = drawn(None);
        for phase in 0..200 {
            assert_eq!(
                drawn(Some(phase)),
                still,
                "the band recolours a row, it does not re-wrap it (phase {phase})"
            );
        }
    }

    #[test]
    fn a_sent_message_is_drawn_the_same_way() {
        let sent = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"peer","token":"you to work: building a\nwhat is the word?"}}"#,
        ]);
        let ps = pieces_at(&sent, &all_open(), &no_figures(), None, true);
        assert_eq!(ps[0].lead, "\u{2726} ", "the same mark as a received one");
        assert!(ps[0].text().starts_with("you to work: building a"));
        assert_eq!(ps[1].text(), "what is the word?");
    }

    /// The worker's small model names the step, and its name is what the row says.
    /// The thought's own first words are only the stand-in until it arrives.
    /// A call's row does not spend its columns on the directory it ran in.
    #[test]
    fn a_call_result_leaves_out_the_directory_it_ran_in() {
        assert_eq!(
            call_result(r#"{"command":"wc -l x"}"#, "bytes 30 \u{b7} cwd /Users/me/work/thing \u{b7} 0.4s"),
            "bytes 30 \u{b7} 0.4s"
        );
    }

    /// The band is a band: a few characters brighter than the line they cross, and
    /// the rest of the line its own colour. A shimmer that recoloured everything
    /// would be a colour change, not a highlight moving.
    #[test]
    fn the_band_lights_a_few_characters_and_leaves_the_rest() {
        let line = shimmer_runs(
            vec![vec![("the status line".to_string(), Style::new().fg(ink::quiet()))]],
            ink::quiet(),
            ink::text(),
            Motion::Pass,
            2,
        )
        .pop()
        .unwrap_or_default();
        let colours: Vec<Color> = line.iter().filter_map(|(_, s)| s.fg).collect();
        assert!(colours.iter().any(|c| *c == ink::quiet()), "{colours:?}");
        assert!(colours.iter().any(|c| *c != ink::quiet()), "{colours:?}");
    }

    #[test]
    fn a_named_step_says_the_name_the_worker_gave_it() {
        let log = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"The router needs pattern segments. Let me see how the app calls it first."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"step_name","token":"Tracing router callers","of":"The router needs pattern"}}"#,
        ]);
        let folded = |_: usize, _: &Row| false;
        let shut = pieces_at(&log, &folded, &no_figures(), None, true);
        assert_eq!(shut[0].text(), "Tracing router callers");
        // Opened, the thought behind the name is still there to read.
        let open = pieces_at(&log, &all_open(), &no_figures(), None, true);
        assert_eq!(open[0].text(), "Tracing router callers");
        assert!(open[1].text().starts_with("The router needs pattern"), "{open:?}");
    }

    #[test]
    fn folding_keeps_the_head_and_drops_the_detail() {
        let thought =
            rows(&[r#"{"type":"token","id":"a","data":{"state":"thinking","token":"one\ntwo"}}"#]);
        // The head, and the whole thought as one piece: the corner marks the block
        // rather than every line of it.
        let open = pieces_at(&thought, &all_open(), &no_figures(), None, true);
        assert_eq!(open.len(), 2);
        assert_eq!(open[1].text(), "one\ntwo");
        let kept = pieces_at(&thought, &|_, _| false, &no_figures(), None, true);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text(), "one");
    }

    #[test]
    fn the_bar_under_what_you_typed_spans_the_width() {
        let short = rows(&[r#"{"type":"token","id":"a","data":{"state":"user","token":"hi"}}"#]);
        let drawn = draw(
            &pieces_at(&short, &all_open(), &no_figures(), None, true),
            20,
        );
        assert_eq!(drawn.lines[0].width(), 20);
        assert_eq!(drawn.spans[0], (0, 1));

        // A line longer than the screen wraps onto the next one instead of
        // running off the edge, and every line of the bar is still a bar.
        let long = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"a line far too long to fit in twenty columns"}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&long, &all_open(), &no_figures(), None, true),
            20,
        );
        assert!(drawn.lines.len() > 1);
        assert!(
            drawn.lines.iter().all(|l| l.width() == 20),
            "{:?}",
            drawn.lines
        );
    }

    #[test]
    fn a_wrapped_detail_line_starts_under_its_own_text() {
        let thought = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"alpha bravo. charlie delta echo foxtrot golf"}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&thought, &all_open(), &no_figures(), None, true),
            24,
        );
        assert!(drawn.lines.len() > 3, "{:?}", drawn.lines);
        assert!(
            drawn.lines.iter().all(|l| l.width() <= 24),
            "{:?}",
            drawn.lines
        );
        // A railed piece keeps its rail on every line it takes, including the ones
        // it wrapped to: a paragraph that stops looking quoted halfway down is a
        // paragraph you read as prose.
        for line in &drawn.lines[1..] {
            assert_eq!(line.spans[0].content.as_ref(), "  \u{2502}     ", "{:?}", drawn.lines);
        }
    }

    /// A step of three rounds as the screen draws it, opened. The dump is the
    /// artifact this shape is judged on.
    ///   cargo test -p cuacode-quik -- --ignored --nocapture show_the_rounds
    #[test]
    #[ignore]
    fn show_the_rounds() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"fix the wrap"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Look at the loader first. Then read the file."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"sed -n 1,40p view.rs"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"a\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"The rail starts at two. Move it to four."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"edit","args":{"path":"view.rs"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"edit","result":{"result":{"result":"edited","diff_bytes":1667,"edits":1}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"Now the head. One line for the name."}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"cargo test"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"ok"}}}}"#,
        ]);
        let mine = |i: usize| match i {
            1 => Some(Round { tokens: 1100, tps: 342.0, estimated: true }),
            3 => Some(Round { tokens: 2500, tps: 303.0, estimated: true }),
            5 => Some(Round { tokens: 900, tps: 250.0, estimated: true }),
            _ => None,
        };
        for open in [false, true] {
            let opened = move |_: usize, _: &Row| open;
            let drawn = draw(&pieces(&stream, &opened, &all_folded(), &mine, None, true, 80, None), 80);
            println!("----- {}", if open { "opened" } else { "shut" });
            for line in &drawn.lines {
                println!("|{}", line.to_string().trim_end());
            }
        }
    }

    /// A permission over a command that does not fit one row: the verb on its own,
    /// the command as a block under it, its strings in the green and its own words
    /// in the white, and the reason the gate stopped it under that. A short command
    /// still reads on the call's own line, the way a row names it.
    #[test]
    fn a_long_command_is_a_block_and_its_strings_are_green() {
        let long = serde_json::json!({
            "args": {"command": "cd /tmp/notebook && sed -i '' 's/a/b/' shot.py && python3 shot.py"},
            "note": "the command overwrites shot.py",
        });
        let body = ask_body("shell", &long);
        let said: Vec<String> = body.iter().map(|l| l.to_string()).collect();
        assert_eq!(said[0], "shell", "the verb alone, the command under it");
        assert!(said[1].starts_with("  cd /tmp/notebook &&"), "{said:?}");
        assert!(said.iter().any(|l| l.contains("'s/a/b/'")), "{said:?}");
        let ink_of = |text: &str| {
            body.iter()
                .flat_map(|l| l.spans.iter())
                .find(|s| s.content.contains(text))
                .map(|s| s.style.fg)
                .unwrap_or_else(|| panic!("no {text} on the panel: {said:?}"))
        };
        assert_eq!(ink_of("'s/a/b/'"), Some(ink::done()), "the string is the green");
        assert_eq!(ink_of("sed -i"), Some(ink::text()), "the words are the white");
        assert_eq!(ink_of("overwrites"), Some(ink::text()), "the reason is not the command");

        // Short enough to name on the call's own line, where a row names it.
        let short = serde_json::json!({"args": {"command": "rm -rf build"}});
        assert_eq!(ask_body("shell", &short)[0].to_string(), "shell(rm -rf build)");
    }

    /// A row showing its detail is spaced from what comes next and not from
    /// itself: the head and the thought under it are one thing, joined by the
    /// corner, and the gap belongs after the last line of it.
    #[test]
    fn an_open_detail_hangs_off_its_head_and_stands_off_the_next_row() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"one two"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&stream, &all_open(), &no_figures(), None, true),
            40,
        );
        let screen: Vec<String> = drawn.lines.iter().map(Line::to_string).collect();
        assert_eq!(
            screen,
            // The head, the line under it saying what it ran, and the call at the
            // child column with the dot that says it is inside this step rather than
            // a step of its own.
            vec!["\u{25cf} one two", "  \u{2514} ran shell", "  \u{25cc} shell(date)"]
        );
    }

    /// A file tool's panel draws its document once. The row already said the path,
    /// and the panel used to say it again as a bare `path  ...` line beside the
    /// box holding the same file's content: one shape for the thing, not two.
    #[test]
    fn a_file_calls_document_is_drawn_once() {
        let data = serde_json::json!({
            "name": "file", "index": 2, "total": 5,
            "args": {"action": "read", "path": "a.py"},
            "result": {"result": {"path": "/tmp/a.py", "content": "one\ntwo\n", "lines": 2, "truncated": false}}
        });
        let panel = call_detail(&data, 60);
        let text: String = panel
            .lines
            .iter()
            .map(Line::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            panel.title.contains("a.py"),
            "the head says the path: {}",
            panel.title
        );
        assert_eq!(
            text.matches("content, 2 lines").count(),
            1,
            "one document, one block: {text}"
        );
        assert!(
            !text.contains('\u{256d}') && !text.contains('\u{2502}'),
            "no frame: {text}"
        );
        assert!(
            !text.contains("path"),
            "and the path is not said again: {text}"
        );
        assert!(
            !text.contains("truncated"),
            "a flag that is off is not a fact: {text}"
        );
        assert!(
            !text.contains("lines  "),
            "the box's own title counts the lines: {text}"
        );
        assert!(
            !text.contains("result  "),
            "the tool's wrapper is not a field: {text}"
        );
    }

    /// One blank row between voices: your line stands alone with whatever rode in on
    /// it, then a blank, then the reply. The step's own rows stay tight under the
    /// sentence that led to them, so the air belongs to the change of speaker and not
    /// to every round of work.
    #[test]
    fn your_line_stands_alone_and_the_reply_takes_the_air() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"user","token":"hi"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"notice","token":"recall: 1 memory may bear on this scope"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"content","token":"Checking"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"read","args":{"path":"a.py"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"read","result":{"result":{"path":"a.py","content":"x"}}}}"#,
        ]);
        let nothing_open = |_: usize, _: &Row| false;
        let drawn = draw(
            &pieces_at(&stream, &nothing_open, &no_figures(), None, true),
            60,
        );
        // Trimmed at the end: the plate under the prompt is padding, and this test
        // is about where the blank rows are.
        let screen: Vec<String> = drawn
            .lines
            .iter()
            .map(|l| l.to_string().trim_end().to_string())
            .collect();
        assert_eq!(
            screen,
            vec![
                "\u{276f} hi",
                "  recall: 1 memory may bear on this scope",
                "",
                "\u{25cf} Checking",
                "\u{2713} read(a.py)  content:1B",
            ]
        );
    }

    /// The answer opens and the work under it hangs tight.
    #[test]
    fn the_answer_opens_and_the_work_hangs_under_it() {
        let stream = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"Friday\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"content","token":"it is Friday"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"notes.txt\n"}}}}"#,
        ]);
        let nothing_open = |_: usize, _: &Row| false;
        let drawn = draw(
            &pieces_at(&stream, &nothing_open, &no_figures(), None, true),
            40,
        );
        let screen: Vec<String> = drawn.lines.iter().map(Line::to_string).collect();
        assert_eq!(
            screen,
            vec![
                "\u{2713} shell(date)  stdout:7B \u{b7} +1",
                "",
                "\u{25cf} it is Friday",
                "\u{2713} shell(ls)  stdout:10B \u{b7} +1",
            ]
        );

        // Two calls with no answer between them are one step: the verbs and the
        // count on one line, and the two results behind it when it is opened.
        let calls = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"date"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"Friday\n"}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"shell","args":{"command":"ls"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"shell","result":{"result":{"exit_code":0,"stdout":"notes.txt\n"}}}}"#,
        ]);
        let drawn = draw(
            &pieces_at(&calls, &nothing_open, &no_figures(), None, true),
            40,
        );
        let screen: Vec<String> = drawn.lines.iter().map(Line::to_string).collect();
        assert_eq!(screen, vec!["\u{25b8} 2 tools  shell"]);
    }

    #[test]
    fn the_key_panel_is_grouped_and_its_words_start_on_one_column() {
        let map = crate::keys::defaults();
        let panel = keys(&map);
        let text: Vec<String> = panel.lines.iter().map(Line::to_string).collect();
        // A heading names each run of keys, in the order the work happens: the first
        // line is one, and a blank line is what separates two runs and nothing else.
        let heads: Vec<&str> = text
            .iter()
            .map(String::as_str)
            .filter(|line| !line.is_empty() && !line.starts_with("  "))
            .collect();
        assert_eq!(
            heads,
            ["the message", "editing", "the caret", "the conversation", "the app", "the mouse"]
        );
        assert_eq!(text[0], "the message");
        for (i, line) in text.iter().enumerate() {
            if line.is_empty() {
                assert!(i > 0 && !text[i - 1].is_empty(), "two blank lines at {i}");
                assert!(i + 1 < text.len() && !text[i + 1].starts_with("  "), "a gap inside a run at {i}");
            }
        }
        // One key a row, the words on one column, and the other spellings after them
        // rather than in the column: a row whose key list set the width was the wide
        // page this replaced.
        for row in map.rows() {
            let line = text
                .iter()
                .find(|line| line.starts_with(&format!("  {} ", row.key)))
                .unwrap_or_else(|| panic!("no row for {} in {text:#?}", row.key));
            let start = line.find(row.what).unwrap_or_else(|| panic!("{line} says nothing about {}", row.what));
            assert_eq!(line[..start].chars().count(), 18, "{line}");
            if !row.also.is_empty() {
                assert!(line.ends_with(&row.also), "{line} is missing its other spellings");
            }
        }
    }

    /// The plan a `todo` call answers with: five steps, two done, the third being
    /// worked, one still to come, one given up on.
    fn planned() -> Vec<Row> {
        rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"porting the composer"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"start","id":3}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"todo","result":{"result":{"todo":[{"id":1,"text":"read the tool","state":"done"},{"id":2,"text":"check the wrap","state":"done"},{"id":3,"text":"port the composer","state":"in_progress","note":"read the tool first"},{"id":4,"text":"wire the palette","state":"pending"},{"id":5,"text":"drop the old picker","state":"dropped"}],"summary":"2/5 done","open":2,"current":{"id":3,"text":"port the composer","state":"in_progress"}}}}}"#,
        ])
    }

    #[test]
    fn a_plan_on_a_folded_step_says_how_far_along_it_is() {
        // A plan and a call in one step: the plan's line is under the head and the
        // read is what the tally counts, so the plan never appears as a verb.
        let step = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"porting the composer"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"start","id":3}},{"name":"read","args":{"path":"a.py"}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"todo","result":{"result":{"todo":[{"id":1,"text":"read the tool","state":"done"},{"id":2,"text":"port the composer","state":"in_progress"}],"summary":"1/2 done","open":1,"current":{"id":2,"text":"port the composer","state":"in_progress"}}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"read","result":{"result":{"path":"a.py","lines":1}}}}"#,
        ]);
        let pieces = pieces_at(&step, &|_, _| false, &no_figures(), None, true);
        let screen: Vec<String> = draw(&pieces, 40)
            .lines
            .iter()
            .map(Line::to_string)
            .collect();
        assert_eq!(
            screen,
            vec![
                "\u{25cf} porting the composer",
                "  1/2 done  port the composer",
                "  \u{2514} ran read",
            ]
        );
        // The plan's own summary is the tone the eye lands on, and the step it is on
        // hangs under it in a quieter one.
        let plan = pieces.iter().find(|p| p.text().contains("1/2 done")).unwrap();
        assert_eq!(plan.lines[0][0].1.fg, Some(ink::text()));
        assert_eq!(plan.lines[0][2].1.fg, Some(ink::dim()));
        // The read is still counted; the plan is not a call that ran.
        assert!(!screen.iter().any(|l| l.contains("plan")), "{screen:?}");
    }

    #[test]
    fn a_step_that_ticked_the_plan_three_times_draws_one_line() {
        // Every `todo` call answers with the whole list, so a step that moved it three
        // times answered three times: a line saying `0/2 done` is the same plan as the
        // last one with fewer ticks on it.
        let step = rows(&[
            r#"{"type":"token","id":"a","data":{"state":"thinking","token":"porting the composer"}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"plan","steps":["read the tool","port the composer"]}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"todo","result":{"result":{"todo":[{"id":1,"text":"read the tool","state":"pending"},{"id":2,"text":"port the composer","state":"pending"}],"summary":"0/2 done","open":2}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"start","id":1}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"todo","result":{"result":{"todo":[{"id":1,"text":"read the tool","state":"in_progress"},{"id":2,"text":"port the composer","state":"pending"}],"summary":"0/2 done","open":2,"current":{"id":1,"text":"read the tool","state":"in_progress"}}}}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_calls","token":[{"name":"todo","args":{"action":"done","id":1}}]}}"#,
            r#"{"type":"token","id":"a","data":{"state":"tool_output","token":"todo","result":{"result":{"todo":[{"id":1,"text":"read the tool","state":"done"},{"id":2,"text":"port the composer","state":"in_progress"}],"summary":"1/2 done","open":1,"current":{"id":2,"text":"port the composer","state":"in_progress"}}}}}"#,
        ]);
        let pieces = pieces_at(&step, &|_, _| false, &no_figures(), None, true);
        let screen: Vec<String> = draw(&pieces, 40)
            .lines
            .iter()
            .map(Line::to_string)
            .collect();
        assert_eq!(
            screen,
            vec![
                "\u{25cf} porting the composer",
                "  1/2 done  port the composer",
            ]
        );
    }

    #[test]
    fn an_opened_step_draws_the_plan_as_its_checklist() {
        let pieces = pieces_at(&planned(), &all_open(), &no_figures(), None, true);
        let screen: Vec<String> = draw(&pieces, 40)
            .lines
            .iter()
            .map(Line::to_string)
            .collect();
        assert_eq!(
            screen,
            vec![
                "\u{25cf} porting the composer",
                "  2/5 done  port the composer",
                "  \u{2713}  1  read the tool",
                "  \u{2713}  2  check the wrap",
                "  \u{25b8}  3  port the composer",
                "        read the tool first",
                "  \u{25cb}  4  wire the palette",
                "  \u{2500}  5  drop the old picker",
            ]
        );
        // Four marks, four tones, in the order the plan keeps them.
        let row = |mark: &str| {
            pieces
                .iter()
                .find(|p| p.lead.contains(mark))
                .unwrap_or_else(|| panic!("no {mark} row"))
        };
        assert_eq!(row("\u{2713}").lead_style.fg, Some(ink::done()));
        assert_eq!(row("\u{25b8}").lead_style.fg, Some(ink::call()));
        assert!(row("\u{25b8}").lead_style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(row("\u{25cb}").lead_style.fg, Some(ink::text()));
        assert_eq!(row("\u{2500}").lead_style.fg, Some(ink::quiet()));
        // A note hangs at the column its item's own words start on, and nowhere else.
        let note = pieces
            .iter()
            .find(|p| p.text().contains("read the tool first"))
            .unwrap();
        assert_eq!(note.lead, " ".repeat(8));
        assert_eq!(note.lines[0][0].1.fg, Some(ink::faint()));
    }
}
