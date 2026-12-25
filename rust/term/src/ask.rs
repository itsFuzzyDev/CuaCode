//! A question the worker is blocked on: what it holds, and when it may be shown.

use std::time::Duration;

use ratatui::text::Line;

/// An agent has stopped to ask. `fleet` runs this frontend in a pty and draws its
/// screen, but a permission question is raised and answered *inside* here, so
/// without this the control plane never learns the one thing it exists to show:
/// that a pane is blocked on a person.
///
/// OSC 9 is "set the window title" to a terminal that has never heard of us, so a
/// terminal that does not know the sequence does nothing with it, rather than
/// printing a stray string over the screen. It is written to the tty between
/// frames and never through ratatui, so it cannot land in a cell.
///
/// The bytes are a contract with `fleet/src/term.rs`, which reads them back off
/// the emulator's stream: they are written here once, and
/// `the_permission_mark_is_the_bytes_fleet_reads` is what holds both sides to
/// them.
pub fn needs_you() -> &'static str {
    "\u{1b}]9;cua-code-needs-you\u{7}"
}

/// The question has been answered, whichever way: allowed or refused. It goes
/// out on every exit from the prompt, so a pane that is asked twice ends its mark
/// the same way both times.
pub fn answered() -> &'static str {
    "\u{1b}]9;cua-code-needs-you-answer\u{7}"
}

/// A question the worker is blocked on.
///
/// One shape for both kinds: a permission, and a question the model asked with
/// `ask_user`. They arrive on the same envelope, so they are held the same way,
/// and the difference is whether `options` carries anything.
#[derive(Clone)]
pub struct Ask {
    /// The id to answer back under.
    pub id: String,
    /// "question" or "permission", as the worker said. Never inferred here.
    pub kind: String,
    /// What the worker says it wants: `ask_user` for a question, a tool's name
    /// for a permission.
    pub name: String,
    /// What is being asked. For a permission this is the model's own sentence
    /// about why, and empty when there is none.
    pub question: String,
    /// Context the answer needs: the two diffs, the file list, the error.
    pub detail: String,
    /// The answers to pick between. Empty means the binary prompt: y or n.
    pub options: Vec<String>,
    /// Which option the arrows are on. `options.len()` means the free-text row.
    pub picked: usize,
    /// What the person is typing instead of picking. Non-empty means the caret is
    /// here and the arrows do nothing: typing an answer is the point of not
    /// wanting any of the options.
    pub typed: String,
    /// Which question this is, and how many there are: "2 of 3". Zero when the
    /// worker did not say, which is the case for a permission.
    pub n: usize,
    pub of: usize,
    /// How far down the document is scrolled: the call, the reason, the change. The
    /// rows that answer are never scrolled, so this only ever moves what is behind
    /// them. Clamped where the document is folded into the panel.
    pub scroll: usize,
    /// A permission's document: why the gate stopped the call, the call itself as
    /// the row names it, what it would do, and the change it would make. Empty for a
    /// question, which has its question and its detail instead.
    pub body: Vec<Line<'static>>,
}

/// How long the keyboard has to be still before a held prompt is put up.
///
/// A permission arrives in the middle of whatever the person was doing, and taking
/// the keys out of their hands in the middle of a word is what makes a prompt feel
/// thrown at them. The worker is blocked on the answer either way, so the wait costs
/// nothing but the wait.
pub const ASK_AFTER: Duration = Duration::from_secs(3);

impl Ask {
    /// Whether this is a question the model asked rather than a permission.
    ///
    /// From the envelope's own `kind`, which the worker sets. Nothing is inferred:
    /// keying this off the tool name was wrong, because a permission can be raised
    /// for a tool called anything, and keying it off "are there options" was worse,
    /// because the question with no options is exactly the one that needs a text
    /// box. An envelope from an older worker carries no kind, and the fallback is
    /// the question mark being present, which only a question sets.
    pub fn is_question(&self) -> bool { self.kind == "question" }

    /// The row under the cursor, counting the free-text row after the options.
    pub fn rows(&self) -> usize { self.options.len() + 1 }

    pub fn on_custom(&self) -> bool { self.picked >= self.options.len() }

    /// Whether there is a list to move around in. With no options there is only
    /// the text row, and up/down have nothing to do -- so they must not eat the
    /// keys a text field wants.
    pub fn has_choices(&self) -> bool { !self.options.is_empty() }
}
