//! What a launch asks for, and the ways to look at a screen without a person in front
//! of it: one frame as text, one frame as colours, and the bytes a key sends.

use std::io::{self, Read};

use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};

use crate::text;

/// What the launch asked for before the first frame.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Start {
    /// A new conversation, straight away. What no flag at all means.
    Fresh,
    /// Come up and ask which conversation to carry on with.
    Ask,
    /// Carry on with the one that was named.
    This(String),
}

pub fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Every flag whose value is the word after it, so the message walk can step
/// over that word rather than reading it as words to send. Bare switches are
/// not here: they take nothing, and skipping a word that follows one would eat
/// the first word of the message.
///
/// `--resume` and its aliases are values because when one follows it is the id,
/// and a launch that resumes must not also send the id as a message. A bare
/// `-r` with a message right after it is the one combination this reads wrong,
/// and it reads wrong in the flag parsing itself.
pub const WITH_VALUE: &[&str] = &["--fixture", "--home", "--resume", "-r", "--continue", "-c", "--restore", "--fallback"];

/// The message to open the conversation with, from the launch itself, so a
/// session can be handed something to do without a person typing it.
///
/// The first argument that is not a flag starts it, and the words after it are
/// part of it: the message is a sentence, not a word. When it is one word and
/// that word names a file, it is the file's contents -- which is what makes
/// `clovi prompt.txt` mean what it reads like. A word that names no file is a
/// word, and nothing says so: `clovi why is this failing` is a sentence.
pub fn opening_message(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        if arg.starts_with('-') {
            i += if WITH_VALUE.contains(&arg) { 2 } else { 1 };
            continue;
        }
        break;
    }
    let rest = &args[i.min(args.len())..];
    if rest.len() == 1 {
        if let Ok(text) = std::fs::read_to_string(&rest[0]) {
            return nonempty(text);
        }
    }
    nonempty(rest.join(" "))
}

/// A message that carries nothing is not one: a blank prompt.txt would send a
/// turn the model cannot answer.
pub fn nonempty(text: String) -> Option<String> {
    (!text.trim().is_empty()).then_some(text)
}

/// Read the command line for the one flag that changes what the launch does.
///
/// A bare `--resume` is "show me the list"; an id after it, or `--resume=<id>`,
/// is that conversation. `--continue` and `-c` are the same question under the
/// name people reach for first. Both frontends read it the same way, because
/// they are one program as far as the person typing at them is concerned.
pub fn start_of(args: &[String]) -> Start {
    let (mut resume, mut id) = (false, None);
    for (i, arg) in args.iter().enumerate() {
        if matches!(arg.as_str(), "--resume" | "-r" | "--continue" | "-c") {
            resume = true;
            // A following flag is not an id.
            if let Some(next) = args.get(i + 1) {
                if !next.starts_with('-') {
                    id = Some(next.clone());
                }
            }
        } else if let Some(rest) = arg.strip_prefix("--resume=") {
            resume = true;
            id = Some(rest.to_string());
        }
    }
    match (resume, id) {
        (false, _) => Start::Fresh,
        (true, Some(id)) => Start::This(id),
        (true, None) => Start::Ask,
    }
}

/// The size a `--frame` draws at: `--frame 120x40`, or 100 by 30.
pub fn frame_size(args: &[String]) -> (u16, u16) {
    let given = args
        .iter()
        .position(|a| a == "--frame")
        .and_then(|at| args.get(at + 1))
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    given.unwrap_or((100, 30))
}

/// The frame as characters, the way the test backend writes it, with the link
/// sequence a cell carries taken out: an escape in the middle of a row is not
/// layout, and this printing is how a layout is read.
pub fn print_frame_text(buffer: &Buffer) {
    for cells in buffer.content.chunks(buffer.area.width as usize) {
        let mut row = String::from("\"");
        let mut skip = 0u16;
        for cell in cells {
            let glyph = text::without_link(cell.symbol());
            if skip == 0 {
                row.push_str(&glyph);
            }
            skip = skip.max(text::columns(&glyph) as u16).saturating_sub(1);
        }
        row.push('"');
        println!("{row}");
    }
}

/// The same frame, one letter a cell, the letter standing for the colour that
/// cell is painted in, with the legend under it.
///
/// A test buffer carries no style in its text, so a colour can only be checked
/// off the cells themselves. `#` marks a bold cell, `*` a reversed one.
pub fn print_colours(buffer: &Buffer) {
    let area = buffer.area;
    let mut keys: Vec<(Color, Color, Modifier)> = Vec::new();
    let mut grid: Vec<Vec<usize>> = Vec::new();
    for y in area.top()..area.bottom() {
        let mut row = Vec::new();
        for x in area.left()..area.right() {
            let (fg, bg, modifier) = match buffer.cell((x, y)) {
                Some(cell) => (cell.fg, cell.bg, cell.modifier),
                None => (Color::Reset, Color::Reset, Modifier::empty()),
            };
            let style = (fg, bg, modifier & (Modifier::BOLD | Modifier::REVERSED));
            let at = match keys.iter().position(|k| *k == style) {
                Some(at) => at,
                None => {
                    keys.push(style);
                    keys.len() - 1
                }
            };
            row.push(at);
        }
        grid.push(row);
    }
    let letter = |i: usize| (b'a' + (i % 26) as u8) as char;
    for row in &grid {
        println!("{}", row.iter().map(|i| letter(*i)).collect::<String>());
    }
    println!();
    for (i, (fg, bg, m)) in keys.iter().enumerate() {
        let mark = if m.contains(Modifier::BOLD) {
            "#"
        } else if m.contains(Modifier::REVERSED) {
            "*"
        } else {
            " "
        };
        let show = |c: &Color| match c {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            other => format!("{other:?}"),
        };
        println!("{} {mark} fg {}  bg {}", letter(i), show(fg), show(bg));
    }
}

/// Print what this terminal sends, byte by byte, until ctrl-c.
///
/// The one thing a key that does not work needs is the bytes the terminal
/// actually sent, and they cannot be guessed: shift-enter is its own sequence in
/// the kitty protocol, a different one in xterm's modifyOtherKeys, and plain
/// enter's single byte in a terminal that has neither. One that has the key
/// mapped to a sequence sends whatever the mapping says, which is how VS Code
/// comes to send `1b 0d` (escape, carriage return) for shift-enter.
pub fn probe_keys() -> io::Result<()> {
    // What the terminal claims, printed first because the wait for an answer is
    // where a keypress would otherwise be eaten: the query reads the terminal
    // itself and drops what it does not recognise. It is a different question
    // from the one this tool answers, and a terminal that claims yes can still
    // send something else for shift-enter. The bytes below are the truth.
    let claims = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
    let does = if claims { "says" } else { "does not say" };
    println!("This terminal {does} that it supports the extended keyboard protocol.");
    println!("Press keys to see what they send. Press ctrl+c to stop.\n");
    enable_raw_mode()?;
    let result = loop {
        let mut buf = [0u8; 64];
        match io::stdin().read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                let got = &buf[..n];
                if got.contains(&3) {
                    break Ok(());
                }
                let hex: Vec<String> = got.iter().map(|b| format!("{b:02x}")).collect();
                let shown: String = got
                    .iter()
                    .map(|b| match b {
                        27 => "\\e".to_string(),
                        32..=126 => (*b as char).to_string(),
                        _ => ".".to_string(),
                    })
                    .collect();
                println!("{:<32} {shown}", hex.join(" "));
            }
            Err(e) => break Err(e),
        }
    };
    disable_raw_mode()?;
    result
}
