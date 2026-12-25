//! Clovi: one chat with CuaCode, in a terminal.

mod app;
mod blocks;
mod chat;
mod composer;
mod copy;
mod draw;
mod icons;
mod keys;
mod menu;
mod pill;
mod rail;
mod theme;

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::cursor::Show;
use crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event as Input, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};
use cuacode::version;
use cuacode_term::launch::{Start, flag, frame_size, opening_message, print_colours, print_frame_text, probe_keys, start_of};
use ratatui::Terminal;
use ratatui::backend::{CrosstermBackend, TestBackend};

use app::{App, SPIN_EVERY};
use chat::{Chat, Look};

/// A reply arriving is drawn this often.
const STREAMING: Duration = Duration::from_millis(16);
/// How long after the last word it still counts as arriving.
const STREAM_HOLD: Duration = Duration::from_millis(250);
/// A still screen still looks for something new.
const STILL: Duration = Duration::from_millis(500);

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--version") || has("-V") {
        println!("clovi {}", version::ID);
        return Ok(());
    }
    if has("--keys") {
        return probe_keys();
    }
    let fixture = flag(&args, "--fixture").map(std::fs::read_to_string).transpose()?;
    if has("--print") || has("--frame") {
        let raw = fixture.ok_or_else(|| wrong("--print and --frame need --fixture <path>"))?;
        let mut app = App::replay(&raw);
        app.all = has("--open");
        if has("--print") {
            print!("{}", printed(&app));
            return Ok(());
        }
        theme::install(false);
        let (w, h) = frame_size(&args);
        let mut term = Terminal::new(TestBackend::new(w, h)).map_err(io::Error::other)?;
        term.draw(|f| draw::draw(f, &mut app)).map_err(io::Error::other)?;
        match has("--colour") {
            true => print_colours(term.backend().buffer()),
            false => print_frame_text(term.backend().buffer()),
        }
        return Ok(());
    }

    let (start, opening) = (start_of(&args), opening_message(&args));
    if start == Start::Ask && opening.is_some() {
        return Err(wrong("--resume without an id asks which chat, so a message has nowhere to go. Name the chat or drop the message."));
    }
    let home = flag(&args, "--home").map(PathBuf::from);
    theme::install(theme::few_colours());
    let app = match fixture {
        Some(raw) => App::replay(&raw),
        None => App::live(None, home.as_deref(), start, opening).map_err(io::Error::other)?,
    };
    // A panic anywhere puts the terminal back before it says anything, or its message is
    // written onto a screen that is about to go.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        hook(info);
    }));
    let result = run(app);
    restore();
    result
}

fn wrong(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// The chat as plain text, at a width that suits a pipe.
fn printed(app: &App) -> String {
    let look = Look { open: Some(&app.open), all: app.all, tight: true, ..Look::default() };
    let lines = Chat::build(&app.log, &look, 100).lines;
    lines.iter().map(|l| l.line.to_string().trim_end().to_string() + "\n").collect()
}

/// Give the terminal back. Harmless to do twice, and nothing here can be left half done:
/// every step is tried whatever became of the one before.
fn restore() {
    let mut out = io::stdout();
    #[cfg(not(target_os = "windows"))]
    let _ = execute!(out, event::PopKeyboardEnhancementFlags);
    icons::unload(&mut out);
    let _ = write!(out, "\u{1b}]111\u{7}");
    let _ = execute!(out, DisableMouseCapture, DisableBracketedPaste, LeaveAlternateScreen, Show);
    let _ = disable_raw_mode();
}

fn run(mut app: App) -> io::Result<()> {
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    // The terminal's own background, so that the padding it keeps around the cells is the
    // same page. Given back by `restore`; a terminal that does not know it ignores it.
    let (r, g, b) = theme::PAGE;
    write!(out, "\u{1b}]11;#{r:02x}{g:02x}{b:02x}\u{7}")?;
    if !theme::few_colours() && icons::drawn_here() {
        icons::load(&mut out)?;
    }
    // What makes shift+enter arrive as itself. A terminal that does not know it ignores
    // it, and ctrl+j is a new line everywhere.
    #[cfg(not(target_os = "windows"))]
    execute!(out, event::PushKeyboardEnhancementFlags(event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    let mut term = Terminal::new(CrosstermBackend::new(out))?;
    // Held for as long as the screen is up, and checked every pass: another program on a
    // Windows console can change how input arrives.
    let mut console = cuacode::console::Claim::take();
    let mut spoke: Option<Instant> = None;
    let mut dirty = true;
    let mut spun = Instant::now();
    while !app.quit {
        console.reassert();
        if app.pump() {
            spoke = Some(Instant::now());
            dirty = true;
        }
        if !app.mark.is_empty() {
            // To the terminal itself and between frames, so it is never part of a cell.
            let marks = std::mem::take(&mut app.mark).concat();
            term.backend_mut().write_all(marks.as_bytes())?;
            term.backend_mut().flush()?;
        }
        if app.moving() && spun.elapsed() >= SPIN_EVERY {
            dirty = true;
        }
        if dirty {
            term.draw(|f| draw::draw(f, &mut app))?;
            dirty = false;
            spun = Instant::now();
        }
        let mut wait = match spoke {
            Some(at) if at.elapsed() < STREAM_HOLD => STREAMING,
            _ if app.moving() => SPIN_EVERY.saturating_sub(spun.elapsed()),
            _ => STILL,
        };
        let due = app.due();
        if let Some(due) = due {
            wait = wait.min(due.saturating_duration_since(Instant::now()));
        }
        // All of what is waiting before the next frame: a mouse crossing the screen is a
        // hundred events and one picture.
        while event::poll(std::mem::take(&mut wait))? {
            dirty = true;
            match event::read() {
                Ok(Input::Key(k)) if k.kind != KeyEventKind::Release => {
                    #[cfg(target_os = "windows")]
                    {
                        app.paste_burst |= cuacode_term::winpaste::pending_key_presses() > 0;
                    }
                    app.key(k);
                    #[cfg(target_os = "windows")]
                    {
                        app.paste_burst = cuacode_term::winpaste::pending_key_presses() > 0;
                    }
                }
                Ok(Input::Mouse(m)) => app.mouse(m),
                Ok(Input::Paste(text)) => app.paste(&text),
                // A sequence nobody knows is no reason to stop.
                Ok(_) | Err(_) => {}
            }
            if app.quit {
                break;
            }
        }
        dirty |= due.is_some_and(|at| at <= Instant::now());
    }
    if let Some(sess) = &mut app.sess {
        sess.close();
    }
    Ok(())
}
