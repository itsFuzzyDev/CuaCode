//! A question the worker is blocked on: what it holds, and when it may be shown.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cuacode::wire::Event;
use ratatui::text::Line;
use serde_json::{Value, json};

use crate::call::ask_body;
use crate::input::altgr;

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
    /// What a permission would let it do, in words: `run npm test`.
    pub call: String,
    /// What is being asked. For a permission this is the model's own sentence
    /// about why, and empty when there is none.
    pub question: String,
    /// Context the answer needs: the two diffs, the file list, the error.
    pub detail: String,
    /// The answers to pick between. Empty means the binary prompt: y or n.
    pub options: Vec<String>,
    /// Whether it can be answered in words too. Some have only the answers they list.
    pub words: bool,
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
    pub fn rows(&self) -> usize { self.options.len() + usize::from(self.words) }

    pub fn on_custom(&self) -> bool { self.picked >= self.options.len() }

    /// Whether there is a list to move around in. With no options there is only
    /// the text row, and up/down have nothing to do -- so they must not eat the
    /// keys a text field wants.
    pub fn has_choices(&self) -> bool { !self.options.is_empty() }

    /// The question in a `permission` envelope, whichever of the two kinds it is.
    pub fn from_event(ev: &Event) -> Ask {
        let name = ev.env.data.get("name").and_then(|v| v.as_str()).unwrap_or("?").to_string();
        // A question the model asked arrives on this same envelope, carrying
        // the question and the answers to pick between. A permission carries
        // neither, so this is the whole of the difference the screen needs.
        let question = ev.env.data.get("question").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let options: Vec<String> = ev
            .env
            .data
            .get("options")
            .and_then(|v| v.as_array())
            .map(|rows| rows.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let words = options.is_empty() || ev.env.data.get("typed").and_then(|v| v.as_bool()) != Some(false);
        let kind = ev.env.data.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
        // No kind means an older worker; the question mark is the one field only
        // a question carries, so it is the honest fallback.
        let kind = if kind.is_empty() {
            if ev.env.data.get("question").is_some() { "question".to_string() }
            else { "permission".to_string() }
        } else { kind };
        let asked = Ask { id: ev.env.id.clone(), kind, call: cuacode::steps::to_do(&name, &ev.env.data["args"]), name, question,
                          detail: ev.env.data.get("detail").and_then(|v| v.as_str())
                              .unwrap_or("").to_string(),
                          // Zero is the first option when there is one, and the
                          // text row when there is not: rows() is options+1, so
                          // picked 0 with no options is already past the list.
                          options, words, picked: 0, typed: String::new(),
                          n: ev.env.data.get("n").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                          of: ev.env.data.get("of").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
                          scroll: 0, body: Vec::new() };
        // A permission is the same panel with two answers and no list of its own:
        // the rows are the decision, and the document behind them is what the
        // decision is about. Refusing on a clipped line is refusing blind.
        if asked.is_question() {
            asked
        } else {
            let body = ask_body(&asked.name, &ev.env.data);
            Ask {
                options: vec!["allow".to_string(), "refuse".to_string()],
                body,
                ..asked
            }
        }
    }

    /// One key while the panel is up. A question can be answered with one of its
    /// options or in the person's own words; a permission is two rows and nothing
    /// else, with y and n for the hands that already know them.
    pub fn key(&mut self, k: KeyEvent) -> Press {
        let gr = altgr(k);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL) && !gr;
        let alt = k.modifiers.contains(KeyModifiers::ALT) && !gr;
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let cmd = k.modifiers.contains(KeyModifiers::SUPER);
        if self.is_question() {
            self.question_key(k, ctrl, alt, shift, cmd)
        } else {
            self.permission_key(k, ctrl, alt)
        }
    }

    fn question_key(&mut self, k: KeyEvent, ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Press {
        // Nothing to type into, so what would start an answer does nothing.
        let types = match k.code {
            KeyCode::Char(c) => !c.is_ascii_digit() && (c == 'j' && ctrl || !ctrl && !alt && !cmd),
            KeyCode::Enter => shift || alt,
            KeyCode::Backspace => true,
            _ => false,
        };
        if !self.words && types {
            return Press::Held;
        }
        match k.code {
            // Arrows only move among real choices. A question with no
            // options has no list, and swallowing up/down there just
            // removes keys from a text field for no reason.
            KeyCode::Up if self.has_choices() && self.typed.is_empty() => {
                self.picked = self.picked.saturating_sub(1);
                Press::Held
            }
            KeyCode::Down if self.has_choices() && self.typed.is_empty() => {
                self.picked = (self.picked + 1).min(self.rows() - 1);
                Press::Held
            }
            // A new line in the answer, in the spellings a terminal
            // actually sends: shift-enter where it reports a shifted key,
            // alt-enter where it maps the key to `1b 0d`, and ctrl-j
            // everywhere, since raw mode makes 0x0A a key of its own.
            // Enter is the answer, so a break is only ever a modified
            // form -- and it is what makes a two-paragraph answer one.
            KeyCode::Enter if shift || alt => {
                if !self.on_custom() {
                    self.picked = self.options.len();
                }
                self.typed.push('\n');
                Press::Held
            }
            KeyCode::Char('j') if ctrl => {
                if !self.on_custom() {
                    self.picked = self.options.len();
                }
                self.typed.push('\n');
                Press::Held
            }
            KeyCode::Enter => {
                if self.on_custom() {
                    // The typed answer, or nothing worth sending.
                    let said = self.typed.trim().to_string();
                    if said.is_empty() { return Press::Held; }
                    Press::Answer(json!({ "answer": said }))
                } else {
                    Press::Answer(json!({ "choice": self.options[self.picked] }))
                }
            }
            KeyCode::Esc if !self.typed.is_empty() => {
                // Escape backs out of what was typed before it backs out of
                // the question: the first thing escape means is "undo that",
                // the second is "never mind".
                self.typed.clear();
                Press::Held
            }
            KeyCode::Esc => Press::Answer(json!({ "answer": "" })),
            KeyCode::Backspace => {
                self.typed.pop();
                Press::Held
            }
            // A digit picks that option straight away, but only while the
            // list is what has the cursor: once someone is typing an answer
            // that happens to contain a number, the number is text.
            KeyCode::Char(c) if c.is_ascii_digit() && self.typed.is_empty()
                && self.has_choices() && !self.on_custom() =>
            {
                let i = c.to_digit(10).unwrap_or(0) as usize;
                if i >= 1 && i <= self.options.len() {
                    self.picked = i - 1;
                }
                Press::Held
            }
            KeyCode::Char(c) if !ctrl && !alt && !cmd => {
                // Any other character is the first character of a custom
                // answer, and from then on this is a text field.
                if !self.on_custom() {
                    self.picked = self.options.len();
                }
                self.typed.push(c);
                Press::Held
            }
            code => Press::Other(code),
        }
    }

    fn permission_key(&mut self, k: KeyEvent, ctrl: bool, alt: bool) -> Press {
        match k.code {
            KeyCode::Up => {
                self.picked = 0;
                Press::Held
            }
            KeyCode::Down => {
                self.picked = 1;
                Press::Held
            }
            KeyCode::Char(c @ ('1' | '2')) if !ctrl && !alt => {
                self.picked = usize::from(c == '2');
                Press::Held
            }
            // The document behind the rows, the same keys a call's panel takes:
            // a diff cut off at the pane is the one thing a person deciding on a
            // write has to be able to reach.
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(10);
                Press::Held
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(10);
                Press::Held
            }
            KeyCode::Home => {
                self.scroll = 0;
                Press::Held
            }
            KeyCode::Enter => Press::Answer(json!({ "allow": self.picked == 0 })),
            // Bare letters only: ctrl-y is undo in the field, and must not allow a call.
            KeyCode::Char('y') if !ctrl && !alt => Press::Answer(json!({ "allow": true })),
            KeyCode::Char('n') if !ctrl && !alt => Press::Answer(json!({ "allow": false })),
            KeyCode::Esc => Press::Answer(json!({ "allow": false })),
            code => Press::Other(code),
        }
    }

    /// What was picked or typed, for the line that is left once the panel is gone.
    pub fn answer(&self) -> String {
        if self.on_custom() {
            self.typed.trim().to_string()
        } else {
            self.options.get(self.picked).cloned().unwrap_or_default()
        }
    }
}

/// What a key did to the panel.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// It was the panel's own, and the question still stands.
    Held,
    /// The reply to send the worker.
    Answer(Value),
    /// Not the panel's.
    Other(KeyCode),
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuacode::wire;

    #[test]
    fn a_permission_is_allowed_by_a_bare_y_and_nothing_near_it() {
        let line = r#"{"type":"permission","id":"p","data":{"name":"shell","args":{"command":"ls"}}}"#;
        let mut ask = Ask::from_event(&wire::parse(line).unwrap());
        let press = |ask: &mut Ask, c, mods| ask.key(KeyEvent::new(KeyCode::Char(c), mods));
        assert!(matches!(press(&mut ask, 'y', KeyModifiers::CONTROL), Press::Other(_)));
        assert_eq!(press(&mut ask, 'y', KeyModifiers::NONE), Press::Answer(json!({"allow": true})));
        assert_eq!(ask.key(KeyCode::Esc.into()), Press::Answer(json!({"allow": false})));
        ask.key(KeyCode::Down.into());
        assert_eq!(ask.key(KeyCode::Enter.into()), Press::Answer(json!({"allow": false})));
    }
}
