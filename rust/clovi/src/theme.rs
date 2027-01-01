//! Clovi's colours, all of them. Greys carry the screen, and white is kept for what
//! matters most on it. Amber means "yours to act on", green and red are what changed and
//! what broke. Each kind of work has a colour of its own, the same one everywhere.

use std::sync::OnceLock;

use cuacode::steps::Kind;
use cuacode_term::ink;
use ratatui::style::{Color, Style};

/// Set once the terminal is known not to draw 24-bit colour.
static FEW: OnceLock<()> = OnceLock::new();

type Rgb = (u8, u8, u8);

/// The window behind everything, and what the terminal's own padding is set to.
pub const PAGE: Rgb = (0x1c, 0x1c, 0x1c);
const TEXT: Rgb = (0xde, 0xde, 0xde);
const BRIGHT: Rgb = (0xff, 0xff, 0xff);
const GRAY: Rgb = (0x92, 0x92, 0x92);
const FAINT: Rgb = (0x66, 0x66, 0x66);
const LINE: Rgb = (0x44, 0x44, 0x44);
const AMBER: Rgb = (0xf2, 0xb1, 0x4a);
/// The two ends of the effort dial's lit bars. Half way between them is amber.
const SLOPE_LOW: Rgb = (0x7a, 0x62, 0x38);
const SLOPE_HIGH: Rgb = (0xff, 0xe6, 0xb8);

pub fn page() -> Color {
    tone(PAGE)
}
/// Replies. 12:1, a step under white, so that a heading and a bold word have somewhere
/// to go.
pub fn text() -> Color {
    tone(TEXT)
}
/// Your own words, headings, and whatever is chosen or ready.
pub fn bright() -> Color {
    tone(BRIGHT)
}
/// What is said about something else: a description, a file's name in a step.
pub fn soft() -> Color {
    tone((0xb8, 0xb8, 0xb8))
}
/// Steps, the pill, hints. 5.5:1, so it can still be read.
pub fn gray() -> Color {
    tone(GRAY)
}
/// Separators, the live thought, and nothing that has to be read.
pub fn faint() -> Color {
    tone(FAINT)
}
/// Borders and the resting rail.
pub fn line() -> Color {
    tone(LINE)
}
/// Raised off the page: your messages, and code inside a sentence.
pub fn raised() -> Color {
    tone((0x29, 0x29, 0x29))
}
/// Sunk into the page: a block of code.
pub fn sunken() -> Color {
    tone((0x13, 0x13, 0x13))
}
/// The ground under the row being chosen, and the send button with nothing to send.
pub fn band() -> Color {
    tone((0x33, 0x33, 0x33))
}
/// Under selected text.
pub fn marked() -> Color {
    tone((0x4a, 0x42, 0x32))
}
pub fn amber() -> Color {
    tone(AMBER)
}
/// A lit cell of the effort dial, by its place on the whole slope from 0 at the low end
/// to 1 at the top: dim gold, amber at the middle, then a pale gold.
pub fn slope(at: f32) -> Color {
    let at = at.clamp(0.0, 1.0);
    let (from, to, along) = if at < 0.5 { (SLOPE_LOW, AMBER, at * 2.0) } else { (AMBER, SLOPE_HIGH, at * 2.0 - 1.0) };
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * along).round() as u8;
    tone((mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2)))
}
pub fn green() -> Color {
    tone((0x7f, 0xd8, 0x8f))
}
pub fn red() -> Color {
    tone((0xf0, 0x78, 0x80))
}
/// News that is neither good nor bad, and what a page counts.
pub fn blue() -> Color {
    work(Kind::Fetch)
}
pub fn code() -> Color {
    tone((0xe3, 0xc9, 0x9a))
}

/// The colour of a kind of work: its mark and its verb in the chat, the spinner while it
/// runs, and the light that goes over its words.
pub fn work(kind: Kind) -> Color {
    match kind {
        Kind::Think => tone((0xb9, 0xa3, 0xf7)),
        Kind::Read | Kind::Grep | Kind::Glob | Kind::List => tone((0x6f, 0xcf, 0xcb)),
        Kind::Web | Kind::Fetch => tone((0x7f, 0xb2, 0xff)),
        Kind::Run => tone((0xf0, 0xa0, 0x6c)),
        Kind::Edit | Kind::Write | Kind::Move | Kind::Undo | Kind::Mkdir => green(),
        Kind::Delete => red(),
        Kind::Agent | Kind::Look | Kind::Use | Kind::Open | Kind::Show | Kind::Ask | Kind::Other => tone((0xf2, 0x9a, 0xc9)),
    }
}

/// Another agent: one this chat has started, and what it does.
pub fn worker() -> Color {
    work(Kind::Agent)
}
/// The same for one that the person started, and for the chat that started the others.
pub fn priority() -> Color {
    blue()
}
pub fn parent() -> Color {
    amber()
}

/// Part of the way from one colour to another. Of the 256 there is nothing in between.
pub fn mix(from: Color, to: Color, along: f32) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) = (from, to) else { return if along > 0.5 { to } else { from } };
    let part = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * along.clamp(0.0, 1.0)).round() as u8;
    Color::Rgb(part(r, x), part(g, y), part(b, z))
}

/// A file in a message, and a skill: its colour, and a little of it behind the words.
pub fn file(ground: Color) -> Style {
    boxed(amber(), ground)
}
pub fn skill(ground: Color) -> Style {
    boxed(work(Kind::Read), ground)
}
/// `/goal`, the one command that is about what the model does.
pub fn goal(ground: Color) -> Style {
    boxed(work(Kind::Think), ground)
}
fn boxed(colour: Color, ground: Color) -> Style {
    Style::new().fg(colour).bg(mix(ground, colour, 0.16))
}

/// The words "computer use" as they are laid out. `draw::glow` finds them by it, and gives each
/// letter its own colour.
pub fn computer() -> Color {
    cursor("blue")
}

/// The colours the agent's cursor can have, one into the next and back again. One of them is one
/// further on.
pub fn flowing(at: f32) -> Color {
    around(&["blue", "purple", "pink", "orange", "pink", "purple"].map(cursor), at)
}

/// The word "subagents" as it is laid out, for `draw::glow` as well, and the colours it is given.
pub fn agents() -> Color {
    tone((0x2f, 0xe0, 0xc0))
}
pub fn branching(at: f32) -> Color {
    let (lime, gold) = (tone((0xa6, 0xe8, 0x5c)), tone((0xff, 0xd8, 0x4d)));
    around(&[agents(), lime, gold, lime], at)
}

fn around(colours: &[Color], at: f32) -> Color {
    let at = at.rem_euclid(colours.len() as f32);
    let n = at as usize % colours.len();
    mix(colours[n], colours[(n + 1) % colours.len()], at.fract())
}

/// The colours the agent's cursor can have on the screen, by the worker's names.
pub fn cursor(name: &str) -> Color {
    match name {
        "blue" => tone((0x3b, 0x9c, 0xff)),
        "purple" => tone((0xb3, 0x80, 0xff)),
        "pink" => tone((0xff, 0x80, 0xbf)),
        "orange" => tone((0xff, 0xab, 0x42)),
        "green" => tone((0x4a, 0xd1, 0x82)),
        _ => gray(),
    }
}

/// The dot that stands for a provider where its own mark cannot be drawn. One this does
/// not know is gray rather than a guess.
pub fn provider(name: &str) -> Color {
    match name {
        "anthropic" => tone((0xd9, 0x77, 0x57)),
        "openai" => tone((0x74, 0xc0, 0xa8)),
        "gemini" | "google" => tone((0x8a, 0xb4, 0xf8)),
        "deepseek" => tone((0x7a, 0x94, 0xff)),
        "nvidia" => tone((0x76, 0xb9, 0x00)),
        "ollama" => text(),
        _ => gray(),
    }
}

/// The shared drawing in these colours, and in 256 of them where that is all there is.
pub fn install(few: bool) {
    if few {
        let _ = FEW.set(());
    }
    ink::set(ink::Palette {
        text: text(),
        quiet: gray(),
        rule: line(),
        done: green(),
        failed: red(),
        code: code(),
        link: work(Kind::Fetch),
        warn: amber(),
        verb: bright(),
        accent: blue(),
        read: work(Kind::Read),
        run: work(Kind::Run),
        think: work(Kind::Think),
        edit: work(Kind::Edit),
        look: work(Kind::Look),
    });
}

/// Whether this terminal says it draws 24-bit colour. Asked of the environment, because
/// nothing answers the question directly; the ones that do and do not say so by
/// `COLORTERM` are named.
pub fn few_colours() -> bool {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let says = var("COLORTERM");
    !(cfg!(windows)
        || says == "truecolor"
        || says == "24bit"
        || matches!(var("TERM_PROGRAM").as_str(), "ghostty" | "iTerm.app" | "WezTerm" | "vscode")
        || var("TERM").contains("direct"))
}

/// Whether it draws only the 256, which is also what says that it follows no links.
pub fn few() -> bool {
    FEW.get().is_some()
}

fn tone((r, g, b): Rgb) -> Color {
    if FEW.get().is_some() { Color::Indexed(nearest(r, g, b)) } else { Color::Rgb(r, g, b) }
}

/// The closest of the 240 fixed colours: the 6x6x6 cube or the ramp of greys.
fn nearest(r: u8, g: u8, b: u8) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let off = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
    let step = |v: u8| (0..6).min_by_key(|&i| off(STEPS[i], v)).unwrap_or(0);
    let (x, y, z) = (step(r), step(g), step(b));
    let cube = off(STEPS[x], r) + off(STEPS[y], g) + off(STEPS[z], b);
    let ramp = |i: u8| 8 + 10 * i;
    let i = (0..24u8).min_by_key(|&i| off(ramp(i), r) + off(ramp(i), g) + off(ramp(i), b)).unwrap_or(0);
    let gray = off(ramp(i), r) + off(ramp(i), g) + off(ramp(i), b);
    if gray <= cube { 232 + i } else { (16 + 36 * x + 6 * y + z) as u8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slope_runs_from_dim_gold_through_amber_to_pale_gold() {
        assert_eq!(slope(0.0), Color::Rgb(0x7a, 0x62, 0x38));
        assert_eq!(slope(0.5), Color::Rgb(0xf2, 0xb1, 0x4a));
        assert_eq!(slope(1.0), Color::Rgb(0xff, 0xe6, 0xb8));
        // Half way to the middle is half way between its two colours.
        assert_eq!(slope(0.25), Color::Rgb(0xb6, 0x8a, 0x41));
        assert_eq!(slope(1.5), Color::Rgb(0xff, 0xe6, 0xb8));
    }

    #[test]
    fn the_nearest_of_256_is_a_gray_for_a_gray() {
        assert_eq!(nearest(0x16, 0x16, 0x16), 233);
        assert_eq!(nearest(0xff, 0xff, 0xff), 231);
        assert_eq!(nearest(0xe5, 0xa6, 0x4b), 179);
    }
}
