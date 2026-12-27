//! Selecting text in the chat, and handing it to the clipboard.

use std::io::Write;
use std::process::{Command, Stdio};

use ratatui::text::Line;

use cuacode_term::text::columns;

use crate::chat::{Drawn, Part};
use crate::icons::is_picture;

/// Two places in the chat, each a line and a column, in the order they were reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Select {
    pub from: (usize, usize),
    pub to: (usize, usize),
}

impl Select {
    /// The columns of one line that are in it, or nothing.
    pub fn on(&self, line: usize) -> Option<(usize, usize)> {
        let (a, b) = if self.from <= self.to { (self.from, self.to) } else { (self.to, self.from) };
        if line < a.0 || line > b.0 {
            return None;
        }
        Some((if line == a.0 { a.1 } else { 0 }, if line == b.0 { b.1 + 1 } else { usize::MAX }))
    }

    /// The words selected, without the marks in the margin, and with the lines that were
    /// only broken to fit put back together.
    pub fn text(&self, lines: &[Drawn]) -> String {
        let mut out = String::new();
        let mut first = true;
        for (at, drawn) in lines.iter().enumerate() {
            let Some((from, to)) = self.on(at) else { continue };
            // The air around a filled stretch is one blank line and never two.
            if drawn.ground.as_ref().is_some_and(|g| g.part != Part::Middle) && out.ends_with('\n') {
                continue;
            }
            let said = part(&drawn.line, from.max(drawn.lead), to);
            match drawn.joined.filter(|_| !first) {
                Some(gap) => out.push_str(gap),
                None if !first => {
                    out.truncate(out.trim_end_matches(' ').len());
                    out.push('\n');
                }
                None => {}
            }
            out.push_str(&said);
            first = false;
        }
        // A drag often starts or ends in the air around the words, which is none of them.
        let mut said = out.trim_end();
        while let Some((_, rest)) = said.split_once('\n').filter(|(line, _)| line.trim().is_empty()) {
            said = rest;
        }
        said.to_string()
    }
}

/// The text between two columns.
fn part(line: &Line, from: usize, to: usize) -> String {
    let mut at = 0;
    let mut out = String::new();
    for span in &line.spans {
        // An icon among the words is none of them.
        if is_picture(&span.content) {
            at += columns(&span.content);
            continue;
        }
        for c in span.content.chars() {
            if at >= from && at < to {
                out.push(c);
            }
            at += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        }
    }
    out
}

/// Put text on the clipboard. What comes back is for the terminal to be sent, when it is
/// the terminal that has to do it: over ssh the clipboard is on the other end.
/// Hand an address to whatever opens addresses here.
pub fn browse(url: &str) -> bool {
    let (tool, first): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let none = std::process::Stdio::null;
    let started = std::process::Command::new(tool).args(first).arg(url).stdin(none()).stdout(none()).stderr(none()).spawn();
    // Waited for on the side, or it stays in the list of processes as a dead one.
    started.map(|mut child| std::thread::spawn(move || child.wait())).is_ok()
}

pub fn copy(text: &str) -> Option<String> {
    let away = ["SSH_TTY", "SSH_CONNECTION"].iter().any(|v| std::env::var_os(v).is_some());
    let tools: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["pbcopy"]]
    } else if cfg!(windows) {
        &[&["clip"]]
    } else {
        &[&["wl-copy"], &["xclip", "-selection", "clipboard"]]
    };
    if !away && tools.iter().any(|tool| give(tool, text)) {
        return None;
    }
    Some(format!("\u{1b}]52;c;{}\u{7}", cuacode::attach::base64(text.as_bytes())))
}

fn give(tool: &[&str], text: &str) -> bool {
    let child = Command::new(tool[0]).args(&tool[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = child else { return false };
    // Dropped at the end of the statement, which is what tells the tool that was all.
    let wrote = child.stdin.take().is_some_and(|mut to| to.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && wrote
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, lead: usize, joined: Option<&'static str>) -> Drawn {
        Drawn { line: Line::from(text.to_string()), row: 0, press: None, lead, joined, ground: None, glow: None }
    }

    #[test]
    fn a_copy_is_the_words_and_not_the_layout() {
        let lines = [
            line("● one two", 2, None),
            line("  three", 2, Some(" ")),
            line("  /a/long/pa", 2, None),
            line("  th", 2, Some("")),
        ];
        let all = Select { from: (3, 9), to: (0, 0) };
        assert_eq!(all.text(&lines), "one two three\n/a/long/path", "dragged upwards");
        assert_eq!(Select { from: (0, 6), to: (1, 3) }.text(&lines), "two th");
        assert_eq!(Select { from: (0, 2), to: (0, 4) }.text(&lines), "one");
        let airy = [line("", 0, None), line("  ", 2, None), line("    set in", 2, None), line("", 0, None), line("  more", 2, None), line("", 0, None)];
        assert_eq!(Select { from: (0, 0), to: (5, 9) }.text(&airy), "  set in\n\nmore", "none of the air around it");
    }
}
