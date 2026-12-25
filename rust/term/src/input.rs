//! What the keyboard and the clipboard hand over, read for what was meant.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cuacode::attach;

/// Whether this key is AltGr's character rather than a ctrl or alt binding.
///
/// Windows reports AltGr as ctrl+alt and puts the character the layout made in
/// the same event: `AltGr+Q` is `@` on a German keyboard. So those two
/// modifiers are not asking for a binding there, they are how that character
/// was reached, and spending them on one is how a typed character goes missing.
///
/// The character is what tells the two apart. AltGr's level carries symbols and
/// accented letters -- `@ { [ ] } \ ~` and the currency and letter forms beside
/// them -- and never a plain ASCII letter or digit, which is what a ctrl or alt
/// binding is spelled with. So ctrl+alt+backspace and ctrl+alt+the arrows stay
/// bindings, and `\` typed on a German keyboard lands in the message.
///
/// ponytail: a layout whose AltGr level makes an ASCII letter or digit would be
/// read as a binding instead. None of the ones I know do, and the alternative is
/// asking Windows which layout is on the keyboard on every keystroke.
pub fn altgr(k: KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && matches!(k.code, KeyCode::Char(c) if !c.is_ascii_alphanumeric())
}

/// A pasted block split the way a shell would split it, which is how a terminal hands
/// over dropped files: backslash-escaped spaces and quoted strings are its two ways of
/// saying that a space is part of a name.
pub fn shell_words(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let trimmed = text.trim();
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), '\\') => {
                // On Windows a backslash is a separator, not an escape: a
                // quoted `C:\shots\one.png` has to keep every one of them.
                if cfg!(windows) {
                    current.push('\\');
                } else if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            (Some(_), _) => current.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => {
                // The same on an unquoted path: `C:\shots\one.png` is one
                // token, and eating each separator leaves a name no disk has.
                if cfg!(windows) {
                    current.push('\\');
                } else if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() {
                    paths.push(std::mem::take(&mut current));
                }
            }
            (None, _) => current.push(c),
        }
    }
    if !current.is_empty() {
        paths.push(current);
    }
    paths
}

/// The picture paths in a pasted block, if every token in it is one.
///
/// All or nothing on purpose: a paste that is mostly prose with a filename in it
/// is prose.
pub fn paths_as_images(text: &str) -> Option<Vec<attach::Image>> {
    let paths = shell_words(text);
    if paths.is_empty() || !paths.iter().all(|p| attach::looks_like_image(p)) {
        return None;
    }
    let mut out = Vec::new();
    for path in paths {
        let path = expand_tilde(&path);
        match attach::read_file(&path) {
            Ok(image) => out.push(image),
            // Every path named a picture and one of them could not be read: the
            // paste is that file's failure rather than the user's, so nothing is
            // attached and the text stands as it was typed.
            Err(_) => return None,
        }
    }
    Some(out)
}

/// `~/shot.png`, which is how a path is usually written and never how the disk
/// spells it.
pub fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = cuacode::home_dir() {
            // Joined, not formatted: a Windows home already ends in a drive and
            // joins with the separator the rest of the path is checked against.
            return home.join(rest).display().to_string();
        }
    }
    path.to_string()
}
