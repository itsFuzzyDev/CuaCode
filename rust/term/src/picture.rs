//! Pictures in the cells, on a terminal that draws them: what a message has with it, small
//! beside the words, and one of them large.
//!
//! The kitty graphics protocol, with its placeholder characters: a picture is sent once
//! under a number, and a cell holding the placeholder in that number's colour shows its
//! part of it. To everything else here a picture is only text, so it scrolls, clips and
//! disappears with the cells it is in. That is also how it is known what is on the screen:
//! a picture is read and sent when a frame first has its cells in it, and never before.

use std::cell::RefCell;
use std::io::{self, Cursor, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use cuacode::attach::{Shown, Source, base64};
use cuacode::transcript::{Row, Transcript};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};

use crate::ink;
use crate::text::{Run, clip, columns};

/// The most columns and rows a picture beside the words takes.
const SMALL: (u16, u16) = (48, 10);
/// What a cell is taken to be where the terminal does not say, in pixels.
const CELL: (u16, u16) = (10, 20);
/// More pixels than this is not opened. A small file can say it is any size.
const MOST: u64 = 100_000_000;

/// The number of the first picture, out of the way of whatever else has drawn here.
const FIRST: u32 = 0xc1_1000;
/// How many numbers have been given out, for taking the pictures back at the end.
static GIVEN: AtomicU32 = AtomicU32::new(0);

pub const HOLDER: char = '\u{10eeee}';
/// The most rows or columns a picture can have.
pub(crate) const MARKS: u16 = 297;
/// Placeholders say which row and column of the picture they are by these, in this order:
/// https://sw.kovidgoyal.net/kitty/graphics-protocol/#unicode-placeholders
#[rustfmt::skip]
const PLACE: [u32; MARKS as usize] = [
    0x0305, 0x030d, 0x030e, 0x0310, 0x0312, 0x033d, 0x033e, 0x033f, 0x0346, 0x034a, 0x034b, 0x034c, 0x0350, 0x0351, 0x0352, 0x0357, 0x035b, 0x0363,
    0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369, 0x036a, 0x036b, 0x036c, 0x036d, 0x036e, 0x036f, 0x0483, 0x0484, 0x0485, 0x0486, 0x0487, 0x0592,
    0x0593, 0x0594, 0x0595, 0x0597, 0x0598, 0x0599, 0x059c, 0x059d, 0x059e, 0x059f, 0x05a0, 0x05a1, 0x05a8, 0x05a9, 0x05ab, 0x05ac, 0x05af, 0x05c4,
    0x0610, 0x0611, 0x0612, 0x0613, 0x0614, 0x0615, 0x0616, 0x0617, 0x0657, 0x0658, 0x0659, 0x065a, 0x065b, 0x065d, 0x065e, 0x06d6, 0x06d7, 0x06d8,
    0x06d9, 0x06da, 0x06db, 0x06dc, 0x06df, 0x06e0, 0x06e1, 0x06e2, 0x06e4, 0x06e7, 0x06e8, 0x06eb, 0x06ec, 0x0730, 0x0732, 0x0733, 0x0735, 0x0736,
    0x073a, 0x073d, 0x073f, 0x0740, 0x0741, 0x0743, 0x0745, 0x0747, 0x0749, 0x074a, 0x07eb, 0x07ec, 0x07ed, 0x07ee, 0x07ef, 0x07f0, 0x07f1, 0x07f3,
    0x0816, 0x0817, 0x0818, 0x0819, 0x081b, 0x081c, 0x081d, 0x081e, 0x081f, 0x0820, 0x0821, 0x0822, 0x0823, 0x0825, 0x0826, 0x0827, 0x0829, 0x082a,
    0x082b, 0x082c, 0x082d, 0x0951, 0x0953, 0x0954, 0x0f82, 0x0f83, 0x0f86, 0x0f87, 0x135d, 0x135e, 0x135f, 0x17dd, 0x193a, 0x1a17, 0x1a75, 0x1a76,
    0x1a77, 0x1a78, 0x1a79, 0x1a7a, 0x1a7b, 0x1a7c, 0x1b6b, 0x1b6d, 0x1b6e, 0x1b6f, 0x1b70, 0x1b71, 0x1b72, 0x1b73, 0x1cd0, 0x1cd1, 0x1cd2, 0x1cda,
    0x1cdb, 0x1ce0, 0x1dc0, 0x1dc1, 0x1dc3, 0x1dc4, 0x1dc5, 0x1dc6, 0x1dc7, 0x1dc8, 0x1dc9, 0x1dcb, 0x1dcc, 0x1dd1, 0x1dd2, 0x1dd3, 0x1dd4, 0x1dd5,
    0x1dd6, 0x1dd7, 0x1dd8, 0x1dd9, 0x1dda, 0x1ddb, 0x1ddc, 0x1ddd, 0x1dde, 0x1ddf, 0x1de0, 0x1de1, 0x1de2, 0x1de3, 0x1de4, 0x1de5, 0x1de6, 0x1dfe,
    0x20d0, 0x20d1, 0x20d4, 0x20d5, 0x20d6, 0x20d7, 0x20db, 0x20dc, 0x20e1, 0x20e7, 0x20e9, 0x20f0, 0x2cef, 0x2cf0, 0x2cf1, 0x2de0, 0x2de1, 0x2de2,
    0x2de3, 0x2de4, 0x2de5, 0x2de6, 0x2de7, 0x2de8, 0x2de9, 0x2dea, 0x2deb, 0x2dec, 0x2ded, 0x2dee, 0x2def, 0x2df0, 0x2df1, 0x2df2, 0x2df3, 0x2df4,
    0x2df5, 0x2df6, 0x2df7, 0x2df8, 0x2df9, 0x2dfa, 0x2dfb, 0x2dfc, 0x2dfd, 0x2dfe, 0x2dff, 0xa66f, 0xa67c, 0xa67d, 0xa6f0, 0xa6f1, 0xa8e0, 0xa8e1,
    0xa8e2, 0xa8e3, 0xa8e4, 0xa8e5, 0xa8e6, 0xa8e7, 0xa8e8, 0xa8e9, 0xa8ea, 0xa8eb, 0xa8ec, 0xa8ed, 0xa8ee, 0xa8ef, 0xa8f0, 0xa8f1, 0xaab0, 0xaab2,
    0xaab3, 0xaab7, 0xaab8, 0xaabe, 0xaabf, 0xaac1, 0xfe20, 0xfe21, 0xfe22, 0xfe23, 0xfe24, 0xfe25, 0xfe26, 0x10a0f, 0x10a38, 0x1d185, 0x1d186, 0x1d187,
    0x1d188, 0x1d189, 0x1d1aa, 0x1d1ab, 0x1d1ac, 0x1d1ad, 0x1d242, 0x1d243, 0x1d244,
];

/// Whether this terminal draws them. Nothing answers that without a round trip through
/// the keyboard, so the ones known to are named. tmux swallows pictures.
pub fn drawn_here() -> bool {
    draws(|name| std::env::var(name).unwrap_or_default().to_lowercase())
}

fn draws(var: impl Fn(&str) -> String) -> bool {
    let (term, program) = (var("TERM"), var("TERM_PROGRAM"));
    // iTerm2 took pictures long before it took the placeholders, which came with 3.7.
    let iterm = program == "iterm.app" && {
        let version = var("TERM_PROGRAM_VERSION");
        let mut parts = version.split('.').map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().unwrap_or(0));
        (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (3, 7)
    };
    let known = iterm || program == "ghostty" || term.contains("ghostty") || term.contains("kitty") || !var("KITTY_WINDOW_ID").is_empty();
    known && var("TMUX").is_empty() && !term.starts_with("tmux") && !term.starts_with("screen")
}

/// The first of `n` numbers that nothing else here has.
pub(crate) fn fresh(n: u32) -> u32 {
    FIRST + GIVEN.fetch_add(n, Ordering::Relaxed)
}

/// Give the terminal a picture under a number, to be shown over this many cells.
pub fn send(out: &mut impl Write, id: u32, (wide, high): (u16, u16), kind: &str, bytes: &[u8]) -> io::Result<()> {
    let data = base64(bytes);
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

/// Take one back.
pub fn forget(out: &mut impl Write, id: u32) {
    let _ = write!(out, "\u{1b}_Gq=2,a=d,d=I,i={id}\u{1b}\\");
}

/// Take back every one this process gave, on the way out.
pub fn unload(out: &mut impl Write) {
    (0..GIVEN.load(Ordering::Relaxed)).for_each(|n| forget(out, FIRST + n));
}

/// The text of the cell that shows this row and column of a picture.
pub fn holder(row: u16, col: u16) -> String {
    let mark = |n: u16| PLACE.get(n as usize).and_then(|&c| char::from_u32(c)).unwrap_or(' ');
    [HOLDER, mark(row), mark(col)].iter().collect()
}

/// The colour a cell has to be to show the picture with this number.
pub fn number(id: u32) -> Style {
    Style::new().fg(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8))
}

/// The picture a message being written shows: the last one before the caret, or the first.
pub fn beside(images: impl Iterator<Item = (usize, Shown)>, caret: usize) -> Option<Shown> {
    let mut found = None;
    for (at, image) in images {
        if found.is_none() || at < caret {
            found = Some(image);
        }
    }
    found
}

struct Slot {
    id: u32,
    image: Shown,
    /// The most cells it was given.
    room: (u16, u16),
    large: bool,
    /// The cells it takes, or nothing where it cannot be read.
    cells: Option<(u16, u16)>,
    /// How big it is, in its own pixels.
    size: (u32, u32),
    state: State,
}

enum State {
    /// Nobody has looked at it yet.
    Resting,
    Reading,
    Read(Pixels),
    Sent,
}

/// A picture at the size it is shown, packed.
pub(crate) struct Pixels {
    wide: u32,
    high: u32,
    bytes: Vec<u8>,
}

impl Pixels {
    pub(crate) fn send(&self, out: &mut impl Write, id: u32, cells: (u16, u16)) {
        let _ = send(out, id, cells, &format!("f=32,o=z,s={},v={}", self.wide, self.high), &self.bytes);
    }
}

/// The one shown large, and the others it was sent with.
struct Large {
    images: Vec<Shown>,
    at: usize,
}

type Answer = (u32, Option<Pixels>);

/// Every picture this screen has had to do with.
#[derive(Default)]
pub struct Pictures(RefCell<Inner>);

#[derive(Default)]
struct Inner {
    /// The pixels of a cell. Nothing on a terminal that shows no pictures.
    cell: Option<(u16, u16)>,
    slots: Vec<Slot>,
    line: Option<(Sender<Answer>, Receiver<Answer>)>,
    reading: usize,
    /// How many turned out not to be readable, each of which changes what is laid out.
    lost: usize,
    /// Numbers the terminal can forget.
    gone: Vec<u32>,
    /// Where each picture was in the last frame.
    seen: Vec<(u32, Rect)>,
    /// The one over the message, and its close button.
    float: Option<(Rect, Rect, Shown)>,
    /// The ones that were closed there.
    closed: Vec<Source>,
    large: Option<Large>,
}

impl Pictures {
    /// Begin, on a terminal that shows them.
    pub fn start(&self) {
        let told = ratatui::crossterm::terminal::window_size().ok().filter(|w| w.width > 0 && w.columns > 0 && w.rows > 0);
        self.start_with(told.map_or(CELL, |w| ((w.width / w.columns).max(1), (w.height / w.rows).max(1))));
    }

    pub fn start_with(&self, cell: (u16, u16)) {
        self.0.borrow_mut().cell = Some(cell);
    }

    pub fn on(&self) -> bool {
        self.cell().is_some()
    }

    /// The pixels of a cell, on a terminal that shows pictures.
    pub fn cell(&self) -> Option<(u16, u16)> {
        self.0.borrow().cell
    }

    pub fn lost(&self) -> usize {
        self.0.borrow().lost
    }

    /// Whether one is being read, which is when to look for it often.
    pub fn busy(&self) -> bool {
        self.0.borrow().reading > 0
    }

    /// Take in what has been read. Whether to draw.
    pub fn arrived(&self) -> bool {
        let mut inner = self.0.borrow_mut();
        let got: Vec<Answer> = inner.line.iter().flat_map(|(_, rx)| rx.try_iter()).collect();
        inner.reading -= got.len();
        let any = !got.is_empty();
        for (id, pixels) in got {
            let Some(slot) = inner.slots.iter_mut().find(|s| s.id == id) else { continue };
            match pixels {
                Some(pixels) => slot.state = State::Read(pixels),
                None => {
                    slot.cells = None;
                    inner.lost += 1;
                }
            }
        }
        any
    }

    /// These pictures in their frames, side by side while they fit, as lines of a chat.
    pub fn gallery(&self, images: &[Shown], width: usize) -> Vec<Vec<Run>> {
        let mut inner = self.0.borrow_mut();
        let room = (SMALL.0.min(width.saturating_sub(2) as u16), SMALL.1);
        let mut out: Vec<Vec<Run>> = Vec::new();
        // Where the row being filled starts, and how wide it is by now.
        let (mut top, mut used) = (0, 0);
        for image in images {
            let Some((id, cells, _)) = inner.slot(image, room, false) else { continue };
            let framed = framed(id, cells, cells.0, Vec::new(), Vec::new(), Vec::new(), ink::rule());
            let wide = cells.0 as usize + 2;
            if used > 0 && used + 1 + wide > width {
                (top, used) = (out.len(), 0);
            }
            let start = if used > 0 { used + 1 } else { 0 };
            for (n, runs) in framed.into_iter().enumerate() {
                if top + n == out.len() {
                    out.push(Vec::new());
                }
                let line = &mut out[top + n];
                let short = start - line.iter().map(|(t, _)| columns(t)).sum::<usize>();
                if short > 0 {
                    line.push((" ".repeat(short), Style::new()));
                }
                line.extend(runs);
            }
            used = start + wide;
        }
        out
    }

    /// Whether this one would be shown over the message.
    pub fn floats(&self, image: &Shown) -> bool {
        let mut inner = self.0.borrow_mut();
        !inner.closed.contains(&image.source) && inner.slot(image, SMALL, false).is_some()
    }

    /// Show one in the lower right corner of `over`, with a button that closes it.
    pub fn float(&self, buf: &mut Buffer, over: Rect, image: &Shown, pointer: Option<Position>) {
        let mut inner = self.0.borrow_mut();
        if inner.closed.contains(&image.source) || over.width < 12 || over.height < 5 {
            return;
        }
        let room = (SMALL.0.min(over.width - 2), SMALL.1.min(over.height - 2));
        let Some((id, cells, _)) = inner.slot(image, room, false) else { return };
        // A tiny picture still has a frame its button fits on.
        let wide = cells.0.max(6) + 2;
        let at = Rect { x: over.right() - wide, y: over.bottom() - cells.1 - 2, width: wide, height: cells.1 + 2 };
        let close = Rect { x: at.right() - 5, y: at.y, width: 4, height: 1 };
        let on = |rect: Rect| pointer.is_some_and(|p| rect.contains(p));
        let edge = if on(at) && !on(close) { ink::dim() } else { ink::rule() };
        let head = vec![(image.name.clone(), Style::new().fg(ink::quiet()))];
        let button = vec![("\u{2715}".to_string(), Style::new().fg(if on(close) { ink::text() } else { ink::dim() }))];
        let foot = vec![("click to enlarge".to_string(), Style::new().fg(if edge == ink::rule() { ink::quiet() } else { ink::dim() }))];
        paint(buf, at, framed(id, cells, wide - 2, head, button, foot, edge));
        inner.float = Some((at, close, image.clone()));
    }

    /// Whether one is shown large.
    pub fn is_large(&self) -> bool {
        self.0.borrow().large.is_some()
    }

    /// Put the large one away.
    pub fn shut(&self) {
        let mut inner = self.0.borrow_mut();
        inner.large = None;
        inner.sweep(None);
    }

    /// Show this one large, and let the arrows go to the ones that were sent with it.
    pub fn enlarge(&self, image: &Shown, log: &Transcript, draft: &[Shown]) {
        let mut inner = self.0.borrow_mut();
        let has = |all: &[Shown]| all.iter().position(|i| i.source == image.source).map(|at| (all.to_vec(), at));
        let sent = || log.rows.iter().rev().find_map(|row| if let Row::User { images, .. } = row { has(images) } else { None });
        let (images, at) = has(draft).or_else(sent).unwrap_or_else(|| (vec![image.clone()], 0));
        inner.large = Some(Large { images, at });
    }

    /// Draw the large one over all of `over`, when there is one.
    pub fn large(&self, buf: &mut Buffer, over: Rect) {
        let mut inner = self.0.borrow_mut();
        let Some((image, at, of)) = inner.large.as_ref().map(|l| (l.images[l.at].clone(), l.at + 1, l.images.len())) else { return };
        let room = (over.width.saturating_sub(2).min(MARKS), over.height.saturating_sub(2).min(MARKS));
        let slot = if room.0 < 10 || room.1 < 3 { None } else { inner.slot(&image, room, true) };
        inner.sweep(slot.map(|(id, ..)| id));
        let Some((id, cells, size)) = slot else {
            inner.large = None;
            return;
        };
        Clear.render(over, buf);
        // Room for what the frame says, however small the picture is.
        let wide = cells.0.max(44).min(room.0) + 2;
        let high = cells.1 + 2;
        let on = Rect { x: over.x + (over.width - wide) / 2, y: over.y + (over.height - high) / 2, width: wide, height: high };
        let quiet = Style::new().fg(ink::quiet());
        let head = vec![(image.name.clone(), Style::new().fg(ink::text())), (format!("  {} \u{d7} {}", size.0, size.1), quiet)];
        let foot = if of > 1 { vec![(format!("{at} of {of}   \u{2190} \u{2192}"), Style::new().fg(ink::dim()))] } else { Vec::new() };
        paint(buf, on, framed(id, cells, wide - 2, head, vec![("esc to close".to_string(), quiet)], foot, ink::rule()));
        inner.float = None;
    }

    /// A press of the button. Whether it was on a picture, and so has been dealt with.
    pub fn press(&self, at: Position, log: &Transcript, draft: &[Shown]) -> bool {
        if self.is_large() {
            self.shut();
            return true;
        }
        let found = {
            let mut inner = self.0.borrow_mut();
            match inner.float.clone() {
                Some((_, close, image)) if close.contains(at) => {
                    inner.closed.push(image.source);
                    return true;
                }
                Some((whole, _, image)) if whole.contains(at) => Some(image),
                _ => {
                    let id = inner.seen.iter().find(|(_, rect)| rect.contains(at)).map(|(id, _)| *id);
                    inner.slots.iter().find(|s| Some(s.id) == id).map(|s| s.image.clone())
                }
            }
        };
        found.inspect(|image| self.enlarge(image, log, draft)).is_some()
    }

    /// A key while one is large. Whether it was about that: any other key puts the picture
    /// away and is still that key.
    pub fn key(&self, code: KeyCode) -> bool {
        {
            let mut inner = self.0.borrow_mut();
            let Some(large) = &mut inner.large else { return false };
            let all = large.images.len();
            match code {
                KeyCode::Left => large.at = (large.at + all - 1) % all,
                KeyCode::Right => large.at = (large.at + 1) % all,
                _ => {}
            }
        }
        if !matches!(code, KeyCode::Left | KeyCode::Right) {
            self.shut();
        }
        matches!(code, KeyCode::Left | KeyCode::Right | KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | ' '))
    }

    /// Look through a finished frame for pictures: read the ones that are new to the screen,
    /// and return what the terminal has to be given to show the ones that have been read.
    pub fn notice(&self, buf: &Buffer) -> Vec<u8> {
        let mut inner = self.0.borrow_mut();
        let inner = &mut *inner;
        let mut out = Vec::new();
        inner.gone.drain(..).for_each(|id| forget(&mut out, id));
        inner.seen.clear();
        if inner.slots.is_empty() {
            return out;
        }
        for (n, cell) in buf.content.iter().enumerate() {
            let Color::Rgb(r, g, b) = cell.fg else { continue };
            if !cell.symbol().starts_with(HOLDER) {
                continue;
            }
            let id = u32::from_be_bytes([0, r, g, b]);
            let (x, y) = buf.pos_of(n);
            let here = Rect { x, y, width: 1, height: 1 };
            // The same picture can be on the screen twice, which is two places to press.
            let near = |rect: &Rect| rect.right() >= x && rect.x <= x && rect.bottom() >= y;
            match inner.seen.iter_mut().find(|(seen, rect)| *seen == id && near(rect)) {
                Some((_, rect)) => *rect = rect.union(here),
                None => inner.seen.push((id, here)),
            }
        }
        // It can be pressed for as long as it is drawn.
        let seen = &inner.seen;
        inner.float.take_if(|(whole, ..)| !seen.iter().any(|(_, rect)| rect.intersects(*whole)));
        let tx = inner.line.get_or_insert_with(channel).0.clone();
        for (id, _) in &inner.seen {
            let Some(slot) = inner.slots.iter_mut().find(|s| s.id == *id) else { continue };
            let Some(cells) = slot.cells else { continue };
            match &slot.state {
                // One large one at a time: a window being resized asks for many.
                State::Resting if !slot.large || inner.reading == 0 => {
                    slot.state = State::Reading;
                    inner.reading += 1;
                    let (tx, id, image, cell) = (tx.clone(), *id, slot.image.clone(), inner.cell.unwrap_or(CELL));
                    std::thread::spawn(move || {
                        // A picture that is broken in a way its reader did not expect is
                        // one that cannot be shown, and an answer has to come either way.
                        let read = std::panic::catch_unwind(|| read(&image, cells, cell)).ok().flatten();
                        let _ = tx.send((id, read));
                    });
                }
                State::Read(pixels) => {
                    pixels.send(&mut out, *id, cells);
                    slot.state = State::Sent;
                }
                _ => {}
            }
        }
        out
    }
}

impl Inner {
    /// The number, the cells and the size of a picture given this much room.
    fn slot(&mut self, image: &Shown, room: (u16, u16), large: bool) -> Option<(u32, (u16, u16), (u32, u32))> {
        let cell = self.cell?;
        let known = self.slots.iter().position(|s| s.room == room && s.large == large && s.image.source == image.source);
        let at = known.unwrap_or_else(|| {
            let id = fresh(1);
            let size = measure(image);
            // Large is for seeing more, so a small one is drawn at twice its size.
            let cells = size.map(|size| fit(size, room, cell, if large { 2.0 } else { 1.0 }));
            self.slots.push(Slot { id, image: image.clone(), room, large, cells, size: size.unwrap_or_default(), state: State::Resting });
            self.slots.len() - 1
        });
        let slot = &self.slots[at];
        slot.cells.map(|cells| (slot.id, cells, slot.size))
    }

    /// Let go of every large one but this.
    fn sweep(&mut self, but: Option<u32>) {
        let gone = &mut self.gone;
        self.slots.retain(|s| {
            let stays = !s.large || Some(s.id) == but;
            if !stays {
                gone.push(s.id);
            }
            stays
        });
    }
}

/// The cells a picture of this size takes, keeping its shape.
pub(crate) fn fit((wide, high): (u32, u32), room: (u16, u16), cell: (u16, u16), most: f64) -> (u16, u16) {
    let (wide, high) = (f64::from(wide) / f64::from(cell.0), f64::from(high) / f64::from(cell.1));
    let by = (f64::from(room.0) / wide).min(f64::from(room.1) / high).min(most);
    let cells = |n: f64, room: u16| ((n * by - 0.01).ceil() as u16).clamp(1, room);
    (cells(wide, room.0), cells(high, room.1))
}

fn open(bytes: &[u8]) -> Option<(impl ImageDecoder + '_, (u32, u32), Orientation)> {
    let mut decoder = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (wide, high) = decoder.dimensions();
    if wide == 0 || high == 0 || u64::from(wide) * u64::from(high) > MOST {
        return None;
    }
    // A photo is often on its side, with a note that says so.
    let side = matches!(turned, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH);
    Some((decoder, if side { (high, wide) } else { (wide, high) }, turned))
}

/// How big a picture is. Its start says, nearly always.
fn measure(image: &Shown) -> Option<(u32, u32)> {
    let size = |bytes: Vec<u8>| std::panic::catch_unwind(|| open(&bytes).map(|(_, size, _)| size)).ok().flatten();
    size(image.head()?).or_else(|| size(image.bytes()?))
}

fn read(image: &Shown, cells: (u16, u16), cell: (u16, u16)) -> Option<Pixels> {
    shrink(&image.bytes()?, |_| cells, cell, true).map(|(_, pixels)| pixels)
}

/// A picture at the size it is shown, in the middle of its cells. How many those are is
/// asked once its own size is known. One smaller than they are is made larger here where it can
/// `grow`, and by the terminal otherwise, which is less to send.
pub(crate) fn shrink(bytes: &[u8], cells: impl FnOnce((u32, u32)) -> (u16, u16), cell: (u16, u16), grow: bool) -> Option<((u16, u16), Pixels)> {
    let (decoder, (wide, high), turned) = open(bytes)?;
    let cells = cells((wide, high));
    let mut whole = DynamicImage::from_decoder(decoder).ok()?;
    whole.apply_orientation(turned);
    let (mut across, mut down) = (u32::from(cells.0) * u32::from(cell.0), u32::from(cells.1) * u32::from(cell.1));
    let mut by = (f64::from(across) / f64::from(wide)).min(f64::from(down) / f64::from(high));
    if by > 1.0 && !grow {
        // A page of the same shape, so that nothing is stretched.
        (across, down) = ((f64::from(across) / by).round() as u32, (f64::from(down) / by).round() as u32);
        by = 1.0;
    }
    let to = |n: u32, most: u32| ((f64::from(n) * by).round() as u32).clamp(1, most);
    let (wide, high) = (to(wide, across), to(high, down));
    let small = imageops::resize(&whole.into_rgba8(), wide, high, imageops::FilterType::Triangle);
    let mut page = RgbaImage::new(across, down);
    imageops::replace(&mut page, &small, i64::from((across - wide) / 2), i64::from((down - high) / 2));
    Some((cells, Pixels { wide: across, high: down, bytes: miniz_oxide::deflate::compress_to_vec_zlib(&page, 1) }))
}

/// A picture in the middle of a frame `frame` columns wide inside. `head` and `button` stand in the line over it and
/// `foot` in the one under it, each where there is room.
pub(crate) fn framed(id: u32, (wide, high): (u16, u16), frame: u16, head: Vec<Run>, button: Vec<Run>, foot: Vec<Run>, edge: Color) -> Vec<Vec<Run>> {
    let line = Style::new().fg(edge);
    let holders = |row: u16| (0..wide).map(|col| holder(row, col)).collect::<String>();
    let mut out = vec![Vec::new()];
    let left = frame.saturating_sub(wide) / 2;
    let air = |n: u16| (" ".repeat(n as usize), Style::new());
    out.extend((0..high).map(|row| {
        let side = ("\u{2502}".to_string(), line);
        vec![side.clone(), air(left), (holders(row), number(id)), air(frame.saturating_sub(wide + left)), side]
    }));
    out.push(Vec::new());
    let bar = |ends: [&str; 2], left: Vec<Run>, right: Vec<Run>, wide: usize| {
        let said = |runs: &[Run]| runs.iter().map(|(t, _)| columns(t)).sum::<usize>();
        let gap = |runs: &[Run]| if runs.is_empty() { 0 } else { 3 };
        let room = wide.saturating_sub(said(&right) + gap(&right));
        let mut left = left;
        // What does not fit goes from its end, and with next to nothing left, altogether.
        while !left.is_empty() && said(&left) + 3 > room {
            if left.len() > 1 {
                left.pop();
            } else if room >= 11 {
                left[0].0 = clip(&left[0].0, room - 3);
                break;
            } else {
                left.clear();
            }
        }
        let rest = wide.saturating_sub(said(&left) + gap(&left) + said(&right) + gap(&right));
        let mut runs = vec![(ends[0].to_string(), line)];
        for (n, part) in [left, right].into_iter().enumerate() {
            if n == 1 {
                runs.push(("\u{2500}".repeat(rest), line));
            }
            if !part.is_empty() {
                runs.push((if n == 0 { "\u{2500} " } else { " " }.to_string(), line));
                runs.extend(part);
                runs.push((if n == 0 { " " } else { " \u{2500}" }.to_string(), line));
            }
        }
        runs.push((ends[1].to_string(), line));
        runs
    };
    let last = out.len() - 1;
    let wide = frame as usize;
    out[0] = bar(["\u{256d}", "\u{256e}"], head, button, wide);
    out[last] = bar(["\u{2570}", "\u{256f}"], foot, Vec::new(), wide);
    out
}

pub(crate) fn paint(buf: &mut Buffer, at: Rect, lines: Vec<Vec<Run>>) {
    Clear.render(at, buf);
    for (runs, y) in lines.into_iter().zip(at.y..at.bottom()) {
        let line = Line::from(runs.into_iter().map(|(t, s)| Span::styled(t, s)).collect::<Vec<_>>());
        buf.set_line(at.x, y, &line, at.width);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cuacode::attach::{Image, from_bytes};

    use super::*;

    fn picture(name: &str, wide: u32, high: u32) -> Image {
        let mut out = Cursor::new(Vec::new());
        RgbaImage::from_fn(wide, high, |x, _| image::Rgba([(x % 256) as u8, 0, 0, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        from_bytes(name, out.get_ref()).unwrap()
    }

    fn ready() -> Pictures {
        let pictures = Pictures::default();
        pictures.start_with((10, 20));
        pictures
    }

    fn settle(pictures: &Pictures) {
        let since = Instant::now();
        while pictures.busy() && since.elapsed() < Duration::from_secs(20) {
            pictures.arrived();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn said(buf: &Buffer) -> Vec<String> {
        buf.content.chunks(buf.area.width as usize).map(|row| row.iter().map(|c| if c.symbol().starts_with(HOLDER) { "#" } else { c.symbol() }).collect::<String>().trim_end().to_string()).collect()
    }

    #[test]
    fn pictures_are_for_the_terminals_that_draw_them() {
        let with = |vars: &[(&str, &str)]| draws(|name| vars.iter().find(|(n, _)| *n == name).map_or(String::new(), |(_, v)| (*v).into()));
        let iterm = |version| with(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "iterm.app"), ("TERM_PROGRAM_VERSION", version)]);
        assert!(iterm("3.7.10") && iterm("3.10.0beta1") && iterm("4.0"));
        assert!(!iterm("3.6.9") && !iterm("3.5") && !iterm(""));
        assert!(with(&[("TERM_PROGRAM", "ghostty")]) && with(&[("TERM", "xterm-kitty")]));
        assert!(!with(&[("TERM_PROGRAM", "ghostty"), ("TMUX", "/tmp/x")]) && !with(&[("TERM_PROGRAM", "apple_terminal")]));
    }

    #[test]
    fn a_picture_keeps_its_shape_and_its_room() {
        assert_eq!(fit((2478, 870), (48, 10), (16, 34), 1.0), (48, 8));
        assert_eq!(fit((300, 3000), (48, 10), (10, 20), 1.0), (2, 10));
        assert_eq!(fit((40, 40), (48, 10), (10, 20), 1.0), (4, 2), "one that is small stays small");
        assert_eq!(fit((40, 40), (48, 10), (10, 20), 2.0), (8, 4));
        assert_eq!(fit((9000, 1), (48, 10), (10, 20), 1.0), (48, 1));
    }

    #[test]
    fn nothing_is_drawn_where_the_terminal_draws_no_pictures() {
        let image = Shown::from(&picture("a.png", 400, 200));
        assert!(Pictures::default().gallery(&[image.clone()], 100).is_empty());
        assert!(!Pictures::default().floats(&image));
        let broken = Shown::from(&Image { name: "b.png".into(), b64: "AAAA".into() });
        assert!(ready().gallery(&[broken], 100).is_empty());
    }

    #[test]
    fn they_stand_side_by_side_while_they_fit() {
        let all: Vec<Shown> = [(300, 100), (200, 160), (300, 60)].iter().map(|&(w, h)| Shown::from(&picture("a.png", w, h))).collect();
        let lines = ready().gallery(&all, 60);
        let widths: Vec<usize> = lines.iter().map(|l| l.iter().map(|(t, _)| columns(t)).sum()).collect();
        // Thirty and twenty columns with their edges on the first row, thirty on the next.
        assert_eq!(widths, [vec![55; 10], vec![32; 5]].concat());
    }

    #[test]
    fn one_is_sent_once_when_it_is_first_on_the_screen() {
        let (pictures, image) = (ready(), Shown::from(&picture("a.png", 400, 200)));
        let area = Rect::new(0, 0, 80, 24);
        let empty = Buffer::empty(area);
        assert!(pictures.floats(&image));
        assert!(pictures.notice(&empty).is_empty() && !pictures.busy(), "nobody is looking at it");
        let mut buf = Buffer::empty(area);
        pictures.float(&mut buf, area, &image, None);
        assert!(pictures.notice(&buf).is_empty() && pictures.busy());
        settle(&pictures);
        let sent = String::from_utf8(pictures.notice(&buf)).unwrap();
        assert!(sent.contains("f=32,o=z,s=400,v=200") && sent.contains("c=40,r=10,"), "{}", &sent[..80]);
        assert!(pictures.notice(&buf).is_empty(), "it has it already");
        // What a cell holds says which part of the picture it is.
        let cell = &buf[(39, 13)];
        assert_eq!((cell.symbol(), cell.fg), (holder(0, 0).as_str(), number(pictures.0.borrow().slots[0].id).fg.unwrap()));
        assert_eq!(buf[(78, 22)].symbol(), holder(9, 39));
    }

    #[test]
    fn it_closes_and_it_opens_large() {
        let (log, pictures) = (Transcript::default(), ready());
        let two: Vec<Shown> = [("one.png", 400), ("two.png", 1200)].iter().map(|&(n, w)| Shown::from(&picture(n, w, 200))).collect();
        let area = Rect::new(0, 0, 80, 24);
        let draw = |image: &Shown| {
            let mut buf = Buffer::empty(area);
            pictures.float(&mut buf, area, image, None);
            pictures.large(&mut buf, area);
            pictures.notice(&buf);
            said(&buf)
        };
        let shown = draw(&two[0]);
        assert!(shown[12].trim_start().starts_with("\u{256d}\u{2500} one.png ") && shown[12].ends_with(" \u{2715} \u{2500}\u{256e}"), "{shown:#?}");
        assert!(pictures.press(Position::new(50, 18), &log, &two));
        let shown = draw(&two[0]).join("\n");
        assert!(pictures.is_large() && shown.contains("one.png  400 \u{d7} 200") && shown.contains("1 of 2"), "{shown}");
        assert!(pictures.key(KeyCode::Right));
        assert!(draw(&two[0]).join("\n").contains("two.png  1200 \u{d7} 200"));
        assert_eq!(pictures.0.borrow().slots.iter().filter(|s| s.large).count(), 1, "the one before it is let go");
        assert!(pictures.key(KeyCode::Esc) && !pictures.is_large());
        draw(&two[0]);
        assert!(pictures.press(Position::new(76, 12), &log, &two), "the button");
        assert!(draw(&two[0]).iter().all(String::is_empty) && !pictures.floats(&two[0]) && pictures.floats(&two[1]));
        assert!(!pictures.press(Position::new(50, 18), &log, &two), "nothing is there now");
        // Typing goes on, and takes the picture away.
        pictures.enlarge(&two[1], &log, &two);
        assert!(!pictures.key(KeyCode::Char('h')) && !pictures.is_large());
    }

    #[test]
    fn the_one_by_the_caret_is_the_one_shown() {
        let images = || ["a", "b"].iter().zip([3, 9]).map(|(n, at)| (at, Shown { name: n.to_string(), ..Shown::default() }));
        let name = |caret| beside(images(), caret).unwrap().name;
        assert_eq!([name(0), name(4), name(9), name(10)], ["a", "a", "a", "b"]);
    }
}