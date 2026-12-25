//! Key bindings: how a chord is spelled, what a table of actions binds, and the file
//! that rebinds them. The actions are each frontend's own, and so is the file.

use std::fmt;
use std::path::Path;

use crossterm::event::{KeyCode, KeyModifiers};

/// A frontend's actions: the action, the name its file calls it, the words `/help`
/// prints beside it, every spelling that means it, and the group it is listed under.
pub type Table<A> = &'static [(A, &'static str, &'static str, &'static [&'static str], &'static str)];

/// One spelling of a key: the key itself and the modifiers held with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chord {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl Chord {
    /// Whether a key event is this chord.
    ///
    /// A character already carries its own case, and a terminal may or may not
    /// report the shift that made it: kitty reports shift on `/` and xterm sends
    /// the bare character. So a chord on a character asks about ctrl, alt and cmd
    /// and ignores shift, which is the only reading where `/` opens the menu on
    /// both. A named key is compared exactly, because there the modifiers are the
    /// whole difference between enter and shift-enter.
    fn fits(&self, code: KeyCode, mods: KeyModifiers) -> bool {
        if self.code != code {
            return false;
        }
        if matches!(code, KeyCode::Char(_)) {
            let held = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
            (self.mods & held) == (mods & held)
        } else {
            self.mods == mods
        }
    }
}

/// Read a chord the way a person writes it: `ctrl+t`, `alt+enter`, `f1`, `/`,
/// `shift+ctrl+space`. Modifiers in any order, joined by `+`, no spaces.
///
/// The error carries the text it could not read, because that text is what the
/// complaint has to quote: a row that says `ctrl+nope` is not helped by being told
/// that something was refused.
pub fn parse(text: &str) -> Result<Chord, String> {
    let mut mods = KeyModifiers::empty();
    let mut rest = text;
    while let Some((head, tail)) = rest.split_once('+') {
        mods |= match head.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "option" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            "cmd" | "super" | "meta" => KeyModifiers::SUPER,
            _ => return Err(text.to_string()),
        };
        rest = tail;
    }
    let code = code_of(rest).ok_or_else(|| text.to_string())?;
    Ok(Chord { code, mods })
}

/// The key at the end of a chord's spelling.
fn code_of(name: &str) -> Option<KeyCode> {
    let named = match name.to_ascii_lowercase().as_str() {
        "space" => Some(KeyCode::Char(' ')),
        "esc" | "escape" => Some(KeyCode::Esc),
        "enter" | "return" => Some(KeyCode::Enter),
        "tab" => Some(KeyCode::Tab),
        "backspace" => Some(KeyCode::Backspace),
        "delete" | "del" => Some(KeyCode::Delete),
        "insert" | "ins" => Some(KeyCode::Insert),
        "home" => Some(KeyCode::Home),
        "end" => Some(KeyCode::End),
        "pageup" | "pgup" => Some(KeyCode::PageUp),
        "pagedown" | "pgdn" => Some(KeyCode::PageDown),
        "up" => Some(KeyCode::Up),
        "down" => Some(KeyCode::Down),
        "left" => Some(KeyCode::Left),
        "right" => Some(KeyCode::Right),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    // f1 to f12, and the bare `f` is still a character.
    if let Some(n) = name.to_ascii_lowercase().strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        if (1..=12).contains(&n) {
            return Some(KeyCode::F(n));
        }
    }
    // One character and no more: `/`, `@`, `a`.
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(KeyCode::Char(c)),
        _ => None,
    }
}

/// A chord written back in the spelling `parse` reads, so the file and `/help`
/// and this type all say the same thing.
impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods.contains(KeyModifiers::CONTROL) {
            f.write_str("ctrl+")?;
        }
        if self.mods.contains(KeyModifiers::ALT) {
            f.write_str("alt+")?;
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            f.write_str("shift+")?;
        }
        if self.mods.contains(KeyModifiers::SUPER) {
            f.write_str("cmd+")?;
        }
        f.write_str(&key_name(self.code))
    }
}

fn key_name(code: KeyCode) -> String {
    match code {
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Esc => "esc".to_string(),
        KeyCode::Enter => "enter".to_string(),
        KeyCode::Tab => "tab".to_string(),
        KeyCode::Backspace => "backspace".to_string(),
        KeyCode::Delete => "delete".to_string(),
        KeyCode::Insert => "insert".to_string(),
        KeyCode::Home => "home".to_string(),
        KeyCode::End => "end".to_string(),
        KeyCode::PageUp => "pageup".to_string(),
        KeyCode::PageDown => "pagedown".to_string(),
        KeyCode::Up => "up".to_string(),
        KeyCode::Down => "down".to_string(),
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".to_string(),
        KeyCode::F(n) => format!("f{n}"),
        // No binding is spelled on any other key. A chord on one would still print
        // something rather than nothing, so a mistake in a file is visible.
        other => format!("{other:?}").to_ascii_lowercase(),
    }
}

/// What every action is bound to.
#[derive(Clone, Debug)]
pub struct Keymap<A: 'static> {
    table: Table<A>,
    pub bound: Vec<Bound<A>>,
}

impl<A: PartialEq> PartialEq for Keymap<A> {
    fn eq(&self, other: &Self) -> bool {
        self.bound == other.bound
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Bound<A> {
    pub action: A,
    pub chords: Vec<Chord>,
}

/// What the table says with no file: the bindings this screen shipped with.
pub fn defaults<A: Copy + PartialEq>(table: Table<A>) -> Keymap<A> {
    Keymap {
        table,
        bound: table
            .iter()
            .map(|row| Bound {
                action: row.0,
                chords: row
                    .3
                    .iter()
                    .map(|text| parse(text).expect("a default chord that does not parse is a bug"))
                    .collect(),
            })
            .collect(),
    }
}

/// One row of the key list: the group it belongs under, the one key that is it,
/// every other spelling of that key, and what it does.
///
/// One key and a tail rather than every chord in the key column: an action with
/// four spellings printed as four is the keymap dumped on the page, and what a
/// person reads is the key and the fact that there are other ways.
#[derive(Debug)]
pub struct KeyRow {
    pub group: &'static str,
    pub key: String,
    pub also: String,
    pub what: &'static str,
}

impl<A: Copy + PartialEq> Keymap<A> {
    /// The action a key event is, if it is any of them.
    pub fn action(&self, code: KeyCode, mods: KeyModifiers) -> Option<A> {
        self.bound
            .iter()
            .find(|bound| bound.chords.iter().any(|chord| chord.fits(code, mods)))
            .map(|bound| bound.action)
    }

    /// The rows `/help` prints, in the table's order and therefore in groups. An
    /// action a file left with no key of its own is left out: a row with nothing
    /// beside it is not a key list.
    pub fn rows(&self) -> Vec<KeyRow> {
        self.table
            .iter()
            .filter_map(|row| {
                let bound = self.bound.iter().find(|b| b.action == row.0)?;
                let (key, rest) = bound.chords.split_first()?;
                Some(KeyRow {
                    group: row.4,
                    key: key.to_string(),
                    also: rest.iter().map(Chord::to_string).collect::<Vec<_>>().join(", "),
                    what: row.2,
                })
            })
            .collect()
    }

    /// Bind one action. Whatever else held one of these chords lets go of it, which
    /// is what rebinding means: a file can move ctrl-y without having to say who
    /// used to have it.
    fn set(&mut self, action: A, chords: Vec<Chord>) {
        for bound in &mut self.bound {
            if bound.action != action {
                bound.chords.retain(|chord| !chords.contains(chord));
            }
        }
        match self.bound.iter_mut().find(|bound| bound.action == action) {
            Some(bound) => bound.chords = chords,
            None => self.bound.push(Bound { action, chords }),
        }
    }
}

/// The keymap at `path`, and everything wrong with the file it came from.
///
/// No file is the defaults in silence: nobody changed anything, and a screen that
/// greeted every launch with a line about a file that is not there would be
/// noise. A file that is there and cannot be read, or cannot be understood, is
/// not silence: it says what it could not do and leaves the defaults standing, so
/// the worst a broken file does is cost a line of the transcript.
///
/// ponytail: the file is read once, at launch, and never watched. Editing it
/// takes the next start, which is the same deal `config.json` offers and needs no
/// thread, no stamp and no partial read of a file being saved.
pub fn load<A: Copy + PartialEq>(path: &Path, table: Table<A>) -> (Keymap<A>, Vec<String>) {
    let mut map = defaults(table);
    let mut said = Vec::new();
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (map, said),
        Err(e) => {
            said.push(format!("Could not read {}, so the default keys are used: {e}", path.display()));
            return (map, said);
        }
    };
    let parsed: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(e) => {
            said.push(format!("{} is not valid JSON, so the default keys are used: {e}", path.display()));
            return (map, said);
        }
    };
    let Some(rows) = parsed.as_object() else {
        said.push(format!("{} must be a JSON object, so the default keys are used", path.display()));
        return (map, said);
    };
    // What this file has already claimed. The defaults are not in here: taking a
    // chord off a default is what an override is for. Two rows of the file on one
    // chord is ambiguous, and there the later row is the one refused, so the first
    // reading of the file is the one that holds.
    let mut claimed: Vec<(Chord, &str)> = Vec::new();
    for (name, value) in rows {
        let Some(action) = table.iter().find(|row| row.1 == name).map(|row| row.0) else {
            said.push(format!("In {}, `{name}` is not the name of an action, so it was skipped.", path.display()));
            continue;
        };
        let spellings: Option<Vec<&str>> = match value {
            serde_json::Value::String(one) => Some(vec![one.as_str()]),
            serde_json::Value::Array(list) => list.iter().map(serde_json::Value::as_str).collect(),
            _ => None,
        };
        let Some(spellings) = spellings else {
            said.push(format!("In {}, `{name}` must be a key such as ctrl+t, or a list of keys. It was not changed.", path.display()));
            continue;
        };
        let mut chords = Vec::new();
        let mut refused = false;
        for text in spellings {
            match parse(text) {
                Ok(chord) => chords.push(chord),
                Err(text) => {
                    said.push(format!("In {}, `{text}` is not a key, so `{name}` was not changed.", path.display()));
                    refused = true;
                }
            }
        }
        if chords.is_empty() {
            if !refused {
                said.push(format!("In {}, `{name}` has no key, so it was not changed.", path.display()));
            }
            continue;
        }
        for chord in &chords {
            if let Some((_, other)) = claimed.iter().find(|(taken, _)| taken == chord) {
                said.push(format!(
                    "In {}, `{chord}` is set for both `{other}` and `{name}`. Only `{other}` was changed.",
                    path.display()
                ));
                refused = true;
            }
        }
        if refused {
            continue;
        }
        claimed.extend(chords.iter().map(|chord| (*chord, name.as_str())));
        map.set(action, chords);
    }
    (map, said)
}
