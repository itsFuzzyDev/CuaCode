//! Every global key, as a named action: what it does, what it is spelled, and the
//! one file that changes it.
//!
//! The table below is the whole of what a keystroke can mean at this screen's own
//! level. `main.rs` asks this map what a key is and runs the action; nothing
//! downstream matches a key code again except the two things that are not
//! bindings at all (see `main.rs`'s `fn key`: AltGr's character, and a newline
//! inside a Windows paste).
//!
//! What is deliberately **not** here is every modal key: the ask panel's
//! y/n/arrows, a picker's rows, an opened call's scrolling, and the `/` `$` `@`
//! menu's own navigation. A config file must not be able to take away the key
//! that answers a permission prompt, so those keys are not bindings and this file
//! cannot reach them.
//!
//! The file is `keys.json` in the state root, next to `config.json`:
//!
//! ```json
//! { "fold": "ctrl+y", "calls": ["ctrl+o", "f2"] }
//! ```
//!
//! A row replaces that action's chords and leaves every other action alone. A row
//! that cannot be read is a complaint on the transcript and nothing else: the
//! defaults stay, and a broken file never stops the screen from opening.

use std::path::Path;

use cuacode_term::keys::{self, Table};
pub use cuacode_term::keys::KeyRow;

/// The name the file is looked for under, in the state root.
pub const FILE: &str = "keys.json";

/// One thing a key can be told to do. One variant per global binding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Send,
    Newline,
    Paste,
    Left,
    WordLeft,
    LineStart,
    Home,
    Right,
    WordRight,
    LineEnd,
    End,
    Backspace,
    WordBack,
    Delete,
    WordDelete,
    KillStart,
    KillEnd,
    Undo,
    Up,
    Down,
    PageUp,
    PageDown,
    Stop,
    Trigger,
    Fold,
    Calls,
    Background,
    Host,
    Detach,
    Quit,
}

/// The table: the action, the name the file calls it, the words `/help` prints
/// beside it, every spelling that means it, and the group that row belongs to.
/// This is the one place a binding is defined; `fn key` runs the action and never
/// names a key again.
///
/// The spellings are in the order a person is meant to read them: the first is the
/// key, and the rest are the other ways the same thing arrives. More than one is
/// the norm rather than the exception, because a terminal reports one spelling or
/// another and none of them is wrong: shift-enter where it reports a shifted key,
/// alt-enter where it maps the key to `1b 0d`, ctrl-j where it reports neither. A
/// mac terminal sends cmd+left as ctrl-a before this program ever sees it, which is
/// why one action can have four.
///
/// The rows are in group order, and that is the order `/help` prints them in: a
/// list of thirty keys with no order is a wall, and the groups are the only thing
/// that makes one findable.
const TABLE: Table<Action> = &[
    (
        Action::Send,
        "send",
        "send",
        &["enter"],
        "the message",
    ),
    (
        Action::Newline,
        "newline",
        "a new line in the message",
        &["shift+enter", "alt+enter", "ctrl+j"],
        "the message",
    ),
    (
        Action::Paste,
        "paste",
        "attach the picture on the clipboard",
        &["ctrl+v"],
        "the message",
    ),
    (
        Action::Trigger,
        "trigger",
        "the menus: commands, skills, files",
        &["/", "$", "@"],
        "the message",
    ),
    (
        Action::Backspace,
        "backspace",
        "a character, or a whole picture",
        &["backspace"],
        "editing",
    ),
    (
        Action::WordBack,
        "word-back",
        "a word back",
        &["ctrl+backspace", "alt+backspace", "ctrl+alt+backspace"],
        "editing",
    ),
    (
        Action::Delete,
        "delete",
        "a character forward",
        &["delete"],
        "editing",
    ),
    (
        Action::WordDelete,
        "word-delete",
        "a word forward",
        &["ctrl+delete", "alt+delete", "ctrl+alt+delete"],
        "editing",
    ),
    (
        Action::KillStart,
        "kill-start",
        "everything before the caret on the line",
        &["cmd+backspace", "ctrl+u"],
        "editing",
    ),
    (
        Action::KillEnd,
        "kill-end",
        "to the end of the line",
        &["cmd+delete", "cmd+k", "ctrl+k"],
        "editing",
    ),
    (
        Action::Undo,
        "undo",
        "put back what the last delete took",
        &["ctrl+y"],
        "editing",
    ),
    (Action::Left, "left", "move the caret", &["left"], "the caret"),
    (
        Action::WordLeft,
        "word-left",
        "a word left",
        &["alt+b", "alt+left", "ctrl+left", "ctrl+alt+left"],
        "the caret",
    ),
    (
        Action::LineStart,
        "line-start",
        "the start of the line",
        &["ctrl+a", "cmd+left"],
        "the caret",
    ),
    (
        Action::Right,
        "right",
        "move the caret",
        &["right"],
        "the caret",
    ),
    (
        Action::WordRight,
        "word-right",
        "a word right",
        &["alt+f", "alt+right", "ctrl+right", "ctrl+alt+right"],
        "the caret",
    ),
    (
        Action::LineEnd,
        "line-end",
        "the end of the line",
        &["ctrl+e", "cmd+right"],
        "the caret",
    ),
    (
        Action::Home,
        "home",
        "the start of the line, or of the conversation",
        &["home"],
        "the caret",
    ),
    (
        Action::End,
        "end",
        "the end of the line, or of the conversation",
        &["end"],
        "the caret",
    ),
    (
        Action::Up,
        "up",
        "a line of the message, or of the conversation",
        &["up"],
        "the conversation",
    ),
    (
        Action::Down,
        "down",
        "a line of the message, or of the conversation",
        &["down"],
        "the conversation",
    ),
    (
        Action::PageUp,
        "page-up",
        "ten lines of the conversation",
        &["pageup"],
        "the conversation",
    ),
    (
        Action::PageDown,
        "page-down",
        "ten lines of the conversation",
        &["pagedown"],
        "the conversation",
    ),
    (
        Action::Stop,
        "stop",
        "stop the round, or empty what you typed",
        &["esc"],
        "the conversation",
    ),
    (
        Action::Fold,
        "fold",
        "every step's calls; thinking one line each",
        &["ctrl+t"],
        "the app",
    ),
    (
        Action::Calls,
        "calls",
        "the calls, to open one in full",
        &["ctrl+o"],
        "the app",
    ),
    (
        Action::Background,
        "background",
        "push the running call into the background",
        &["ctrl+b"],
        "the app",
    ),
    (
        Action::Host,
        "host",
        "the machine this conversation runs on",
        &["ctrl+g"],
        "the app",
    ),
    (
        Action::Detach,
        "detach",
        "let go of the box; it keeps working",
        &["ctrl+d"],
        "the app",
    ),
    (Action::Quit, "quit", "quit", &["ctrl+c"], "the app"),
];

/// This screen's bindings.
pub type Keymap = keys::Keymap<Action>;

/// What the table says with no file: the bindings this screen shipped with.
pub fn defaults() -> Keymap {
    keys::defaults(TABLE)
}

/// The keymap at `path`, and everything wrong with the file it came from.
pub fn load(path: &Path) -> (Keymap, Vec<String>) {
    keys::load(path, TABLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers};
    use cuacode_term::keys::{Chord, parse};

    use KeyCode::{Char, F};

    const CONTROL: KeyModifiers = KeyModifiers::CONTROL;

    /// A file in the temp dir, named after this process so two test runs do not
    /// read each other's.
    fn file(name: &str, body: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("quik-keys-{}-{name}.json", std::process::id()));
        std::fs::write(&path, body).expect("write the test file");
        path
    }

    /// A chord is read the way a person writes it, and written back the same way.
    #[test]
    fn a_good_chord_parses_and_reads_back_as_itself() {
        assert_eq!(parse("ctrl+t"), Ok(Chord { code: KeyCode::Char('t'), mods: CONTROL }));
        assert_eq!(parse("/"), Ok(Chord { code: KeyCode::Char('/'), mods: KeyModifiers::NONE }));
        assert_eq!(parse("space"), Ok(Chord { code: KeyCode::Char(' '), mods: KeyModifiers::NONE }));
        assert_eq!(parse("f1"), Ok(Chord { code: KeyCode::F(1), mods: KeyModifiers::NONE }));
        // Modifiers in any order, and the same chord either way.
        assert_eq!(parse("alt+shift+enter"), parse("shift+alt+enter"));
        for text in ["ctrl+t", "alt+enter", "shift+enter", "ctrl+shift+enter", "f12", "/", "@", "space", "esc"] {
            let chord = parse(text).expect(text);
            assert_eq!(chord.to_string(), text, "a chord is spelled the way it is read");
            assert_eq!(parse(&chord.to_string()), Ok(chord));
        }
    }

    /// A spelling it cannot read comes back as the text it could not read.
    #[test]
    fn a_bad_chord_is_refused_with_its_own_text() {
        for text in ["", "ctrl+", "hyper+t", "ctrl+nope", "f13", "ab", "ctrl t"] {
            assert_eq!(parse(text), Err(text.to_string()), "{text}");
        }
    }

    /// A file that rebinds one action moves that action and leaves the rest alone,
    /// including the chord it used to have and the action that used to have the new
    /// one.
    #[test]
    fn a_file_rebinds_one_action_and_leaves_the_rest() {
        let path = file("one", r#"{ "fold": "ctrl+y" }"#);
        let (map, said) = load(&path);
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(map.action(Char('y'), CONTROL), Some(Action::Fold));
        assert_eq!(map.action(Char('t'), CONTROL), None, "fold's old key stayed");
        assert_eq!(map.action(Char('o'), CONTROL), Some(Action::Calls), "another action moved");
        assert_eq!(map.action(Char('u'), CONTROL), Some(Action::KillStart));
        // The list a second spelling is for: one action, two keys.
        let path = file("two", r#"{ "calls": ["ctrl+o", "f2"] }"#);
        let (map, said) = load(&path);
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(map.action(F(2), KeyModifiers::NONE), Some(Action::Calls));
        assert_eq!(map.action(Char('o'), CONTROL), Some(Action::Calls));
        // The first spelling is the key and f2 is the other way: a row is one key
        // with a tail, not every chord it has.
        let calls = map.rows().into_iter().find(|row| row.key == "ctrl+o").expect("no calls row");
        assert_eq!(calls.also, "f2");
    }

    /// A name nobody has is a complaint, not a panic, and not a change.
    #[test]
    fn a_file_naming_an_action_nobody_has_complains_and_changes_nothing() {
        let path = file("nobody", r#"{ "frobnicate": "ctrl+x" }"#);
        let (map, said) = load(&path);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("frobnicate"), "{said:?}");
        assert_eq!(map, defaults());
    }

    /// A chord two rows both want is refused for the second of them: the first
    /// reading of the file is the one that holds, and the other action keeps what
    /// it had.
    #[test]
    fn two_rows_on_one_chord_are_complained_about_and_the_second_is_refused() {
        let path = file("twice", r#"{ "calls": "ctrl+y", "fold": "ctrl+y" }"#);
        let (map, said) = load(&path);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("ctrl+y"), "{said:?}");
        // The file is read in name order, so `calls` gets there first.
        assert_eq!(map.action(Char('y'), CONTROL), Some(Action::Calls));
        assert_eq!(map.action(Char('t'), CONTROL), Some(Action::Fold));
    }

    /// A file that is not the shape wanted, or not a file, is the defaults and one
    /// line each: never a screen that does not open.
    #[test]
    fn a_broken_file_is_the_defaults_and_a_complaint() {
        for body in ["{ not json", "[]", r#"{ "fold": 7 }"#, r#"{ "fold": [] }"#, r#"{ "fold": ["ctrl+t", "nope"] }"#] {
            let path = file("broken", body);
            let (map, said) = load(&path);
            assert_eq!(map, defaults(), "{body}");
            assert!(!said.is_empty(), "{body}");
        }
        // No file at all is not a complaint.
        let (map, said) = load(std::path::Path::new("/nonexistent/keys.json"));
        assert_eq!(map, defaults());
        assert!(said.is_empty(), "{said:?}");
    }

    /// The table itself: every action has rows, no chord is in two, and no two
    /// actions answer to one name.
    #[test]
    fn the_table_is_one_binding_per_key_and_one_name_per_action() {
        let map = defaults();
        let mut seen: Vec<(Chord, Action)> = Vec::new();
        for bound in &map.bound {
            assert!(!bound.chords.is_empty(), "{:?} has no key", bound.action);
            for chord in &bound.chords {
                if let Some((_, other)) = seen.iter().find(|(c, _)| c == chord) {
                    panic!("{chord} is on both {other:?} and {:?}", bound.action);
                }
                seen.push((*chord, bound.action));
            }
        }
        let mut names: Vec<&str> = Vec::new();
        for row in TABLE {
            assert!(!names.contains(&row.1), "{} is two actions", row.1);
            names.push(row.1);
            assert_eq!(TABLE.iter().filter(|other| other.1 == row.1).count(), 1, "{}", row.1);
        }
        // Every key the table names is a row in the list `/help` prints.
        assert_eq!(map.rows().len(), TABLE.len());
    }
}
