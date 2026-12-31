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
    Watch,
    Workers,
    StopWorker,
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
    (Action::Picture, "picture", "paste an image", &["ctrl+v"], "The message"),
    (Action::Undo, "undo", "undo the last deletion", &["ctrl+z", "ctrl+y"], "The message"),
    (Action::Stop, "stop", "stop, or clear the message", &["esc"], "The chat"),
    (Action::Steps, "steps", "open or close every step", &["ctrl+t"], "The chat"),
    (Action::Background, "background", "move the running command to the background", &["ctrl+b"], "The chat"),
    (Action::Watch, "watch", "change the size of the window being watched, or hide it", &["ctrl+o"], "The chat"),
    (Action::Workers, "subagents", "see the subagents, or go back to the chat", &["ctrl+p"], "The chat"),
    (Action::StopWorker, "stop-subagent", "stop the subagent that is open or chosen", &["ctrl+x"], "The chat"),
    (Action::AskUp, "message-up", "go to the message before", &["alt+up"], "The chat"),
    (Action::AskDown, "message-down", "go to the message after", &["alt+down"], "The chat"),
    (Action::PageUp, "page-up", "scroll up", &["pageup"], "The chat"),
    (Action::PageDown, "page-down", "scroll down", &["pagedown"], "The chat"),
    (Action::Host, "host", "choose the computer this chat runs on", &["ctrl+g"], "The app"),
    (Action::Detach, "detach", "disconnect from the other computer, which keeps working", &["ctrl+d"], "The app"),
    (Action::Quit, "quit", "clear the message, then quit", &["ctrl+c"], "The app"),
    (Action::Up, "up", "up a line, then older messages", &["up"], "Moving the cursor"),
    (Action::Down, "down", "down a line, then newer messages", &["down"], "Moving the cursor"),
    (Action::Home, "home", "start of the line, or top of the chat", &["home"], "Moving the cursor"),
    (Action::End, "end", "end of the line, or bottom of the chat", &["end"], "Moving the cursor"),
    (Action::Left, "left", "left", &["left"], "Moving the cursor"),
    (Action::Right, "right", "right", &["right"], "Moving the cursor"),
    (Action::WordLeft, "word-left", "a word left", &["alt+left", "alt+b", "ctrl+left", "ctrl+alt+left"], "Moving the cursor"),
    (Action::WordRight, "word-right", "a word right", &["alt+right", "alt+f", "ctrl+right", "ctrl+alt+right"], "Moving the cursor"),
    (Action::LineStart, "line-start", "start of the line", &["ctrl+a", "cmd+left"], "Moving the cursor"),
    (Action::LineEnd, "line-end", "end of the line", &["ctrl+e", "cmd+right"], "Moving the cursor"),
    (Action::Backspace, "backspace", "delete a character, or a whole attachment", &["backspace"], "Deleting"),
    (Action::Delete, "delete", "delete the next character", &["delete"], "Deleting"),
    (Action::WordBack, "word-back", "delete the word before", &["alt+backspace", "ctrl+backspace", "ctrl+w", "ctrl+alt+backspace"], "Deleting"),
    (Action::WordDelete, "word-delete", "delete the word after", &["alt+delete", "ctrl+delete", "ctrl+alt+delete"], "Deleting"),
    (Action::KillStart, "kill-start", "delete to the start of the line", &["ctrl+u", "cmd+backspace"], "Deleting"),
    (Action::KillEnd, "kill-end", "delete to the end of the line", &["ctrl+k", "cmd+k", "cmd+delete"], "Deleting"),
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
