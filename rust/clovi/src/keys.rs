//! What a key means on this screen, and `~/.cuacode/clovi-keys.json`, which changes it.
//!
//! Its own file, not quik's `keys.json`: the two screens do different things, and each
//! would complain about the names only the other has. The keys of a panel or a menu are
//! not here, so no file can take away the key that refuses a command.

use std::path::Path;

use cuacode_term::keys::{self, Table};

pub const FILE: &str = "clovi-keys.json";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Send,
    Newline,
    Picture,
    Stop,
    Steps,
    Background,
    Host,
    Detach,
    Quit,
    AskUp,
    AskDown,
    PageUp,
    PageDown,
    Up,
    Down,
    Home,
    End,
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Backspace,
    Delete,
    WordBack,
    WordDelete,
    KillStart,
    KillEnd,
    Undo,
}

const TABLE: Table<Action> = &[
    (Action::Send, "send", "send", &["enter"], "The message"),
    (Action::Newline, "newline", "a new line", &["shift+enter", "alt+enter", "ctrl+j"], "The message"),
    (Action::Picture, "picture", "attach the picture on the clipboard", &["ctrl+v"], "The message"),
    (Action::Undo, "undo", "bring back what was deleted", &["ctrl+z", "ctrl+y"], "The message"),
    (Action::Stop, "stop", "stop the run, or clear the text", &["esc"], "The chat"),
    (Action::Steps, "steps", "open or close every step", &["ctrl+t"], "The chat"),
    (Action::Background, "background", "move the running command to the background", &["ctrl+b"], "The chat"),
    (Action::AskUp, "message-up", "the message before", &["alt+up"], "The chat"),
    (Action::AskDown, "message-down", "the message after", &["alt+down"], "The chat"),
    (Action::PageUp, "page-up", "scroll up", &["pageup"], "The chat"),
    (Action::PageDown, "page-down", "scroll down", &["pagedown"], "The chat"),
    (Action::Host, "host", "pick the machine it runs on", &["ctrl+g"], "The app"),
    (Action::Detach, "detach", "let go of another machine, which carries on", &["ctrl+d"], "The app"),
    (Action::Quit, "quit", "clear the text, then quit", &["ctrl+c"], "The app"),
    (Action::Up, "up", "a line up, then older messages", &["up"], "The caret"),
    (Action::Down, "down", "a line down, then newer messages", &["down"], "The caret"),
    (Action::Home, "home", "the start of the line, or of the chat", &["home"], "The caret"),
    (Action::End, "end", "the end of the line, or of the chat", &["end"], "The caret"),
    (Action::Left, "left", "left", &["left"], "The caret"),
    (Action::Right, "right", "right", &["right"], "The caret"),
    (Action::WordLeft, "word-left", "a word left", &["alt+left", "alt+b", "ctrl+left", "ctrl+alt+left"], "The caret"),
    (Action::WordRight, "word-right", "a word right", &["alt+right", "alt+f", "ctrl+right", "ctrl+alt+right"], "The caret"),
    (Action::LineStart, "line-start", "the start of the line", &["ctrl+a", "cmd+left"], "The caret"),
    (Action::LineEnd, "line-end", "the end of the line", &["ctrl+e", "cmd+right"], "The caret"),
    (Action::Backspace, "backspace", "a character, or a whole chip", &["backspace"], "Deleting"),
    (Action::Delete, "delete", "a character forward", &["delete"], "Deleting"),
    (Action::WordBack, "word-back", "a word back", &["alt+backspace", "ctrl+backspace", "ctrl+w", "ctrl+alt+backspace"], "Deleting"),
    (Action::WordDelete, "word-delete", "a word forward", &["alt+delete", "ctrl+delete", "ctrl+alt+delete"], "Deleting"),
    (Action::KillStart, "kill-start", "to the start of the line", &["ctrl+u", "cmd+backspace"], "Deleting"),
    (Action::KillEnd, "kill-end", "to the end of the line", &["ctrl+k", "cmd+k", "cmd+delete"], "Deleting"),
];

pub type Keymap = keys::Keymap<Action>;

pub fn defaults() -> Keymap {
    keys::defaults(TABLE)
}

pub fn load(path: &Path) -> (Keymap, Vec<String>) {
    keys::load(path, TABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_does_two_things() {
        let map = defaults();
        let mut seen = Vec::new();
        for bound in &map.bound {
            assert!(!bound.chords.is_empty(), "{:?}", bound.action);
            for chord in &bound.chords {
                assert!(!seen.contains(chord), "{chord} is bound twice");
                seen.push(*chord);
            }
        }
        assert_eq!(map.bound.len(), TABLE.len());
    }
}
