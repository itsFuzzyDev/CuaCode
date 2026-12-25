//! Real pictures in the cells, on a terminal that draws them: the provider's mark, the
//! file, and the send button.
//!
//! The kitty graphics protocol, with its placeholder characters: a picture is sent once
//! under a number, and a cell holding the placeholder in that number's colour shows its
//! part of it. To everything else here an icon is only text, so it scrolls, clips and
//! disappears with the cells it is in.

use std::io::{self, Write};
use std::sync::OnceLock;

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Style};

use crate::theme;

static ON: OnceLock<()> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Icon(u8);

macro_rules! icons {
    ($($name:literal),*) => {
        const ALL: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../icons/", $name, ".png")))),*];
    };
}
icons!(
    "file", "send", "send-off", "stop", "anthropic", "deepseek", "gemini", "groq", "mistral", "nvidia", "ollama", "openai", "openrouter",
    "together", "xai", "copy", "copy-on", "copied"
);

/// The columns and rows an icon takes. The buttons are the only ones over one row.
const SMALL: (u16, u16) = (2, 1);
pub const BUTTON: (u16, u16) = (4, 2);

/// Placeholders say which row and column of the picture they are by these.
const PLACE: [char; 4] = ['\u{305}', '\u{30d}', '\u{30e}', '\u{310}'];

/// The picture by this name, on a terminal that shows them.
pub fn named(name: &str) -> Option<Icon> {
    ON.get()?;
    let name = if name.eq_ignore_ascii_case("google") { "gemini" } else { name };
    ALL.iter().position(|(n, _)| n.eq_ignore_ascii_case(name)).map(|n| Icon(n as u8))
}

/// Whether this terminal draws them. Nothing answers that without a round trip through
/// the keyboard, so the ones known to are named. tmux swallows pictures.
pub fn drawn_here() -> bool {
    let var = |name: &str| std::env::var(name).unwrap_or_default().to_lowercase();
    let term = var("TERM");
    let known = var("TERM_PROGRAM") == "ghostty" || term.contains("ghostty") || term.contains("kitty") || !var("KITTY_WINDOW_ID").is_empty();
    known && var("TMUX").is_empty() && !term.starts_with("tmux") && !term.starts_with("screen")
}

fn id(n: usize) -> u32 {
    // Out of the way of whatever else has drawn in this terminal.
    0xc1_0700 + n as u32
}

/// Give the terminal the pictures. From here on [`named`] finds them.
pub fn load(out: &mut impl Write) -> io::Result<()> {
    for (n, (name, png)) in ALL.iter().enumerate() {
        let (wide, high) = if n < 4 && *name != "file" { BUTTON } else { SMALL };
        let data = cuacode::attach::base64(png);
        let mut parts = data.as_bytes().chunks(4096).peekable();
        let mut first = true;
        while let Some(part) = parts.next() {
            let more = u8::from(parts.peek().is_some());
            write!(out, "\u{1b}_G")?;
            if std::mem::take(&mut first) {
                write!(out, "q=2,a=T,U=1,f=100,i={},c={wide},r={high},", id(n))?;
            }
            write!(out, "m={more};")?;
            out.write_all(part)?;
            write!(out, "\u{1b}\\")?;
        }
    }
    let _ = ON.set(());
    out.flush()
}

/// Take them back, on the way out.
pub fn unload(out: &mut impl Write) {
    if ON.get().is_some() {
        for n in 0..ALL.len() {
            let _ = write!(out, "\u{1b}_Gq=2,a=d,d=I,i={}\u{1b}\\", id(n));
        }
    }
}

pub fn put(buf: &mut Buffer, x: u16, y: u16, Icon(n): Icon, (wide, high): (u16, u16)) {
    let id = id(n.into());
    let style = Style::new().fg(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8));
    for row in 0..high {
        for col in 0..wide {
            if let Some(cell) = buf.cell_mut((x + col, y + row)) {
                let symbol: String = ['\u{10eeee}', PLACE[row as usize], PLACE[col as usize]].iter().collect();
                cell.set_symbol(&symbol).set_style(style);
            }
        }
    }
}

/// A provider's mark, or a dot in its colour where there are no pictures or none of it.
pub fn provider(buf: &mut Buffer, x: u16, y: u16, name: &str) {
    match named(name) {
        Some(icon) => put(buf, x, y, icon, SMALL),
        None => {
            buf.set_string(x, y, "●", Style::new().fg(theme::provider(name)));
        }
    }
}

/// What a copy button is drawn as, and how wide that is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Copy {
    Resting,
    Pointed,
    Done,
}

/// The columns a copy button takes, which where there are no pictures is a word.
pub fn copy_width() -> u16 {
    if ON.get().is_some() { SMALL.0 } else { 6 }
}

pub fn copy(buf: &mut Buffer, x: u16, y: u16, state: Copy) {
    let (name, word, colour) = match state {
        Copy::Resting => ("copy", "  copy", theme::faint()),
        Copy::Pointed => ("copy-on", "  copy", theme::bright()),
        Copy::Done => ("copied", "copied", theme::green()),
    };
    match named(name) {
        Some(icon) => put(buf, x, y, icon, SMALL),
        None => {
            buf.set_string(x, y, word, Style::new().fg(colour));
        }
    }
}

/// The file beside the message, or a plus.
pub fn file(buf: &mut Buffer, x: u16, y: u16) {
    match named("file") {
        Some(icon) => put(buf, x, y, icon, SMALL),
        None => {
            buf.set_string(x, y, "+", Style::new().fg(theme::gray()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_out_in_pieces_a_terminal_takes() {
        let mut out = Vec::new();
        load(&mut out).unwrap();
        let said = String::from_utf8(out).unwrap();
        let parts: Vec<&str> = said.split_terminator("\u{1b}\\").collect();
        assert_eq!(parts.iter().filter(|p| p.contains("a=T")).count(), ALL.len());
        assert_eq!(parts.iter().filter(|p| p.contains("m=0;")).count(), ALL.len());
        assert!(parts.iter().all(|p| p.starts_with("\u{1b}_G") && p.split_once(';').unwrap().1.len() <= 4096));
        for (n, (name, _)) in ALL.iter().enumerate() {
            assert_eq!(said.contains(&format!("i={},c=4,r=2,", id(n))), ["send", "send-off", "stop"].contains(name), "{name}");
        }
    }
}
