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

#[cfg(not(test))]
static ON: OnceLock<()> = OnceLock::new();
// Tests run beside each other, and one that loads the pictures is not to change the rest.
#[cfg(test)]
thread_local!(static ON: OnceLock<()> = const { OnceLock::new() });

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
const PLACE: [char; 5] = ['\u{305}', '\u{30d}', '\u{30e}', '\u{310}', '\u{312}'];

/// The picture by this name, on a terminal that shows them.
pub fn named(name: &str) -> Option<Icon> {
    on().then_some(())?;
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
        send(out, id(n), (wide, high), "f=100", png)?;
    }
    #[cfg(not(test))]
    let _ = ON.set(());
    #[cfg(test)]
    let _ = ON.with(|on| on.set(()));
    out.flush()
}

/// Whether there are pictures here.
pub fn on() -> bool {
    #[cfg(not(test))]
    return ON.get().is_some();
    #[cfg(test)]
    ON.with(|on| on.get().is_some())
}

fn send(out: &mut impl Write, id: u32, (wide, high): (u16, u16), kind: &str, bytes: &[u8]) -> io::Result<()> {
    let data = cuacode::attach::base64(bytes);
    let mut parts = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(part) = parts.next() {
        let more = u8::from(parts.peek().is_some());
        write!(out, "\u{1b}_G")?;
        if std::mem::take(&mut first) {
            write!(out, "q=2,a=T,U=1,{kind},i={id},c={wide},r={high},")?;
        }
        write!(out, "m={more};")?;
        out.write_all(part)?;
        write!(out, "\u{1b}\\")?;
    }
    Ok(())
}

/// The pictures of the rail, one for each row of it and one to change it with: a new one
/// is sent under the other number, and the cells go over to it in the same frame.
#[derive(Default)]
pub struct Strips {
    sent: Vec<(Vec<Line>, bool)>,
    /// What the terminal has to be given with the frame that was just drawn.
    pub out: Vec<u8>,
}

/// A line in a strip, in pixels: its middle, its length from the right, its thickness.
pub type Line = (i32, u16, u16, Color);

/// The number of the first strip, and how many there are.
const STRIPS: (usize, usize) = (0x100, 512);

impl Strips {
    /// Draw this row of the rail at `x`, `y`, five cells of `cell` pixels.
    pub fn put(&mut self, buf: &mut Buffer, (x, y): (u16, u16), row: usize, cell: (u16, u16), lines: Vec<Line>) {
        if 2 * row + 1 >= STRIPS.1 {
            return;
        }
        if self.sent.len() <= row {
            self.sent.resize(row + 1, (Vec::new(), false));
        }
        let (was, other) = &mut self.sent[row];
        let new = *was != lines;
        if new {
            *other = !*other;
            was.clone_from(&lines);
        }
        let n = STRIPS.0 + 2 * row + usize::from(*other);
        if new {
            let (wide, high) = (5 * cell.0, cell.1);
            let packed = miniz_oxide::deflate::compress_to_vec_zlib(&strip(wide, high, &lines), 1);
            send(&mut self.out, id(n), (5, 1), &format!("f=24,o=z,s={wide},v={high}"), &packed).ok();
        }
        place(buf, x, y, id(n), (5, 1));
    }
}

/// Lines with round ends on the page, as the bytes of a picture.
fn strip(wide: u16, high: u16, lines: &[Line]) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 * wide as usize * high as usize);
    for y in 0..high {
        for x in 0..wide {
            let mut colour = theme::page();
            for &(middle, long, thick, tone) in lines {
                let round = f32::from(thick) / 2.0;
                let (from, to) = (f32::from(wide) - f32::from(long) + round, f32::from(wide) - round);
                let (px, py) = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                let away = (px - px.clamp(from.min(to), to)).hypot(py - middle as f32);
                colour = theme::mix(colour, tone, round + 0.5 - away);
            }
            let Color::Rgb(r, g, b) = colour else { continue };
            out.extend([r, g, b]);
        }
    }
    out
}

/// Take them back, on the way out.
pub fn unload(out: &mut impl Write) {
    if on() {
        for n in (0..ALL.len()).chain(STRIPS.0..STRIPS.0 + STRIPS.1) {
            let _ = write!(out, "\u{1b}_Gq=2,a=d,d=I,i={}\u{1b}\\", id(n));
        }
    }
}

pub fn put(buf: &mut Buffer, x: u16, y: u16, Icon(n): Icon, size: (u16, u16)) {
    place(buf, x, y, id(n.into()), size);
}

fn place(buf: &mut Buffer, x: u16, y: u16, id: u32, (wide, high): (u16, u16)) {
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
    if on() { SMALL.0 } else { 6 }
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
    fn a_strip_is_sent_when_it_changes_and_under_its_other_number() {
        let white = Color::Rgb(255, 255, 255);
        let bytes = strip(80, 34, &[(17, 48, 4, white)]);
        assert_eq!(bytes.len(), 80 * 34 * 3);
        let at = |x: usize, y: usize| bytes[3 * (y * 80 + x)];
        assert_eq!([at(60, 16), at(60, 17), at(60, 10), at(60, 24), at(20, 17)], [255, 255, theme::PAGE.0, theme::PAGE.0, theme::PAGE.0]);
        if let Some(folder) = std::env::var_os("SHOTS") {
            let rail: Vec<u8> = (0..6).flat_map(|row| {
                // Two at rest, four on the screen, the one being read, one at rest.
                let lines = (0..8).map(|k| {
                    let (long, thick, tone) = match k { 6 => (80, 4, white), 2..6 => (64, 3, theme::mix(theme::faint(), white, 0.5)), _ => (48, 2, theme::faint()) };
                    (k * 24 + 17 - row * 34, long, thick, tone)
                });
                strip(80, 34, &lines.collect::<Vec<_>>())
            }).collect();
            let head = b"P6 80 204 255\n".to_vec();
            std::fs::write(std::path::Path::new(&folder).join("rail.ppm"), [head, rail].concat()).unwrap();
        }
        let (mut strips, mut buf) = (Strips::default(), Buffer::empty(ratatui::layout::Rect::new(0, 0, 9, 3)));
        let mut put = |long| {
            strips.put(&mut buf, (2, 1), 0, (16, 34), vec![(17, long, 2, white)]);
            (buf[(2, 1)].fg, std::mem::take(&mut strips.out).len())
        };
        let (first, second, third) = (put(48), put(48), put(64));
        assert!(first.1 > 0 && second == (first.0, 0) && third.1 > 0 && third.0 != first.0);
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 1);
        assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&packed).unwrap(), bytes);
        // Eight thousand bytes of pixels, and a rail is many of these many times a second.
        assert!(third.1 < 600, "{}", third.1);
    }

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
