//! The palette the terminal frontends draw a model's words in. This one unless a frontend
//! sets another, as Clovi does.
//!
//! It is on graphite: opencode2's, the blue theme opencode advertises --
//! their hues, their aliases, and the one accent on anything you can act on.
//!
//! Every value is quoted from `packages/tui/src/theme/assets/v2/opencode2.json` in
//! the checkout kept under `~/.cuacode/sessions/<id>/notebook/opencode`, and the
//! line it came from is named beside it. Their dark block is `:322-394`: six hues of
//! nine rungs and the three aliases under them, where `accent` and `interactive` are
//! both `$hue.blue` and `neutral` is `$hue.gray` (`:390-392`). That is what makes
//! this the blue one.
//!
//! The page is the thing that is not theirs. opencode2 draws on `#080808` and this
//! screen paints its terminal on `#191919`, the graphite of the pane it sits in, so
//! a rung that separates on their page does not always separate on this one. The two
//! that do not are **derived**, and each says what it measures.
//!
//! Three levels of ink: text, one muted, and the accent.
//! Their aliases have exactly that vocabulary -- `neutral.100`, `neutral.300` and the
//! blue -- so the greys here are their rungs and not a cast of them. Their theme
//! leaves `markdown` and `syntax` on the base's warm literals, which is why a link, a
//! fenced line and a warning are still amber under chrome that is blue.

use std::sync::OnceLock;

use ratatui::style::Color;

/// The tones another frontend draws the same words in. One grey, because a frontend
/// that wants its own rungs of it has its own chrome to put them on; what is shared is
/// the text a model wrote and the panels over a call.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub text: Color,
    pub quiet: Color,
    pub rule: Color,
    pub done: Color,
    pub failed: Color,
    pub code: Color,
    pub link: Color,
    pub warn: Color,
    pub verb: Color,
    /// A thing worth finding that is neither good nor bad news.
    pub accent: Color,
    /// The kinds of work, for what is counted by kind.
    pub read: Color,
    pub run: Color,
    pub think: Color,
    pub edit: Color,
    pub look: Color,
}

static OTHER: OnceLock<Palette> = OnceLock::new();

/// Draw in these from here on. Once, before the first frame; a second call does
/// nothing. A frontend that never calls it gets the palette below.
pub fn set(palette: Palette) {
    let _ = OTHER.set(palette);
}

fn or(pick: fn(&Palette) -> Color, own: Color) -> Color {
    OTHER.get().map_or(own, pick)
}

/// opencode2 `text.base` (`$hue.neutral.100`, `:12`, `#ffffff` at `:325`). The
/// prose, and the mark in front of it: **17.6:1** on `PAGE`.
pub fn text() -> Color {
    or(|p| p.text, Color::Rgb(0xff, 0xff, 0xff))
}
/// A thought, and every grey the header speaks in: `$hue.neutral.200` (`:326`),
/// the rung their ramp keeps between the text and the muted tone, which is what a
/// thought is. **8.1:1**.
pub fn dim() -> Color {
    or(|p| p.quiet, Color::Rgb(0xb0, 0xb0, 0xb0))
}
/// opencode2 `text.muted` (`$hue.neutral.300`, `:13`, `#808080` at `:327`). A
/// label that is meant to be found rather than read: **4.5:1**.
pub fn faint() -> Color {
    or(|p| p.quiet, Color::Rgb(0x80, 0x80, 0x80))
}
/// The same tone as `faint`, and the same rung: opencode2 has one muted and gives
/// a row's tail the grey it gives a label. That is rule 6 of this screen's law --
/// text, quiet, accent, and nothing invented between them.
pub fn quiet() -> Color {
    or(|p| p.quiet, Color::Rgb(0x80, 0x80, 0x80))
}
/// The corner a row's detail hangs from: `quiet`'s tone, because the corner and
/// the detail under it are one thing and a rung of its own would be a second grey
/// saying the same sentence.
pub fn branch() -> Color {
    or(|p| p.quiet, Color::Rgb(0x80, 0x80, 0x80))
}
/// The plate behind the line you typed. **Derived**: opencode2's
/// `background.raised.high` is `#202020` (`:331`) on a `#080808` page, which is
/// 1.08:1 here and no plate at all on a page this light, so this holds the
/// separation this screen already draws a plate at: **1.6:1**. The line on it
/// reads 10.9:1.
pub fn bar() -> Color {
    or(|p| p.rule, Color::Rgb(0x3d, 0x3d, 0x3d))
}
/// The two rules the input sits between, and a panel's edge: opencode2's
/// `scrollbar.base` (`:97`), the hairline rung of their ramp, **2.8:1**. Their
/// `border.base` (`#484848`, `:94`) is the same kind of value but lands at 1.9:1
/// on `#191919`, and the box's two rules would go soft against the page.
pub fn rule() -> Color {
    or(|p| p.rule, Color::Rgb(0x60, 0x60, 0x60))
}
/// A row that finished: opencode2's `feedback.success` (`:47`), which is
/// `$hue.green.400` (`#9ee77a` at `:383`). **11.9:1**.
pub fn done() -> Color {
    or(|p| p.done, Color::Rgb(0x9e, 0xe7, 0x7a))
}
/// A row that failed: `feedback.error` (`:41`), which is `$hue.red.400`
/// (`#ef6c6c` at `:372`). **5.9:1**.
pub fn failed() -> Color {
    or(|p| p.failed, Color::Rgb(0xef, 0x6c, 0x6c))
}
/// Code, inline and fenced: `syntax.type` (`:130`), the warm amber their theme
/// leaves on the base while the chrome goes blue. Their `markdown.code` is the
/// green `done` already has, and a fenced line that read as a finished call would
/// be one tone saying two things. **10.2:1**.
pub fn code() -> Color {
    or(|p| p.code, Color::Rgb(0xe5, 0xc0, 0x7b))
}
/// A link: `markdown.link`, the literal `#fab283` their theme inherits from the
/// base and does not blue -- opencode2's markdown stays warm under blue chrome.
/// **9.9:1**.
pub fn link() -> Color {
    or(|p| p.link, Color::Rgb(0xfa, 0xb2, 0x83))
}
/// Something to act on rather than something broken: `feedback.warning` (`:44`),
/// a literal in the file rather than a rung. **8.8:1**.
pub fn warn() -> Color {
    or(|p| p.warn, Color::Rgb(0xf5, 0xa7, 0x42))
}
/// A call to another agent, or a message from one: `$hue.purple.400` (`:361`).
/// Green is a tool that finished and red is one that failed; neither is true of a
/// peer, and opencode2's third hue is this one. **5.8:1**.
pub fn peer() -> Color {
    or(|p| p.quiet, Color::Rgb(0xa3, 0x83, 0xe2))
}
/// The verb of a call, what a row *did*: `$hue.blue.400` (`:339`), the tone both
/// `accent` and `interactive` name (`:390-391`) and the one their theme puts on
/// everything you can act on. **6.5:1**.
pub fn call() -> Color {
    or(|p| p.verb, Color::Rgb(0x76, 0x99, 0xfe))
}
/// News that is neither good nor bad, and a bar of what is counted: the same blue.
pub fn accent() -> Color {
    or(|p| p.accent, Color::Rgb(0x76, 0x99, 0xfe))
}
/// The kinds of work, for what is counted by kind. These are ours, and a frontend that has
/// colours for them sets its own.
pub fn read() -> Color {
    or(|p| p.read, Color::Rgb(0x6f, 0xcf, 0xcb))
}
pub fn run() -> Color {
    or(|p| p.run, Color::Rgb(0xf0, 0xa0, 0x6c))
}
pub fn think() -> Color {
    or(|p| p.think, Color::Rgb(0xb9, 0xa3, 0xf7))
}
pub fn edit() -> Color {
    or(|p| p.edit, Color::Rgb(0x7f, 0xd8, 0x8f))
}
pub fn look() -> Color {
    or(|p| p.look, Color::Rgb(0xf2, 0x9a, 0xc9))
}
/// A call in flight: the same accent. opencode2 spends one hue on "live" and it is
/// the blue, so the band over a thought is the text tone and the band over a call
/// is this -- one hue, and the motion is what tells the two halves apart.
pub fn running() -> Color {
    call()
}