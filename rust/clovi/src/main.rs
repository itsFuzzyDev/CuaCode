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
mod prose;
mod rail;
mod theme;
mod update;
mod when;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::cursor::Show;
use crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event as Input, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, window_size};
use cuacode::version;
use cuacode_term::launch::{Start, flag, frame_size, opening_message, print_colours, print_frame_text, probe_keys, start_of};
use ratatui::Terminal;
use ratatui::backend::{CrosstermBackend, TestBackend};

use app::{App, FRAME};
use cuacode_term::picture;
use chat::{Chat, Look};

/// A reply arriving is drawn this often.
const STREAMING: Duration = Duration::from_millis(16);
/// How long after the last word it still counts as arriving.
const STREAM_HOLD: Duration = Duration::from_millis(250);
/// A still screen still looks for something new.
const STILL: Duration = Duration::from_millis(500);

/// Says what went wrong in words. An error returned from `main` is printed as a Rust value.
fn main() -> std::process::ExitCode {
    match begin() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn begin() -> io::Result<()> {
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
        return Err(wrong("A message needs a chat to go to. Put the chat's id after --resume, or leave the message out."));
    }
    let home = flag(&args, "--home").map(PathBuf::from);
    theme::install(theme::few_colours());
    let app = match (fixture, flag(&args, "--restore")) {
        (Some(raw), _) => App::replay(&raw),
        (None, Some(file)) => App::resumed(file.into(), home.as_deref()).map_err(io::Error::other)?,
        (None, None) => App::live(None, home.as_deref(), start, opening).map_err(io::Error::other)?,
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
    match result? {
        Some(file) => Err(carry_on(&file, home)),
        None => Ok(()),
    }
}

/// Become the version that was just put in place, in this window. Returns only when that
/// did not work.
fn carry_on(file: &Path, home: Option<PathBuf>) -> io::Error {
    println!("Restarting Clovi. If it does not come back, your message is saved in {}", file.display());
    let Some(root) = cuacode::version::root() else {
        return wrong("Clovi could not find its CuaCode folder, so it did not start again.");
    };
    let mut next = std::process::Command::new(root.join("run.sh"));
    next.arg("clovi").arg("--restore").arg(file);
    if let Some(home) = home {
        next.arg("--home").arg(home);
    }
    next.env("CUACODE_CWD", cuacode::session::working_dir());
    #[cfg(unix)]
    let why = std::os::unix::process::CommandExt::exec(&mut next);
    #[cfg(not(unix))]
    let why = wrong("start Clovi again to continue");
    io::Error::new(why.kind(), format!("Clovi was updated but did not start again: {why}\nTo continue, run: cuacode clovi --restore {}", file.display()))
}

fn wrong(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// The chat as plain text, at a width that suits a pipe.
fn printed(app: &App) -> String {
    let look = Look { open: Some(&app.open), all: app.all, tight: true, now: when::now(), style: app.recent.style(), ..Look::default() };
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
    picture::unload(&mut out);
    let _ = write!(out, "\u{1b}]111\u{7}");
    let _ = execute!(out, DisableMouseCapture, DisableBracketedPaste, LeaveAlternateScreen, Show);
    let _ = disable_raw_mode();
}

/// The screen, until it is closed. A file is what the next version goes on from.
fn run(mut app: App) -> io::Result<Option<PathBuf>> {
    enable_raw_mode()?;
    let mut out = io::stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    // The terminal's own background, so that the padding it keeps around the cells is the
    // same page. Given back by `restore`; a terminal that does not know it ignores it.
    let (r, g, b) = theme::PAGE;
    write!(out, "\u{1b}]11;#{r:02x}{g:02x}{b:02x}\u{7}")?;
    if !theme::few_colours() && picture::drawn_here() {
        icons::load(&mut out)?;
        app.pictures.start();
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
        if app.moving() && spun.elapsed() >= FRAME {
            dirty = true;
        }
        if dirty {
            // The pictures of a frame and the cells that show them are one change.
            if icons::on() {
                execute!(term.backend_mut(), BeginSynchronizedUpdate)?;
                app.cell = window_size().ok().filter(|w| w.width > 0 && w.columns > 0 && w.rows > 0).map(|w| (w.width / w.columns, w.height / w.rows));
            }
            term.draw(|f| draw::draw(f, &mut app))?;
            if icons::on() {
                term.backend_mut().write_all(&std::mem::take(&mut app.strips.out))?;
                execute!(term.backend_mut(), EndSynchronizedUpdate)?;
            }
            dirty = false;
            // Its message is on the screen now, and nowhere else is it needed.
            if let Some(file) = app.restored.take() {
                let _ = std::fs::remove_file(file);
            }
            spun = Instant::now();
        }
        let mut wait = match spoke {
            Some(at) if at.elapsed() < STREAM_HOLD => STREAMING,
            _ if app.expecting() => STREAMING,
            _ if app.moving() => FRAME.saturating_sub(spun.elapsed()),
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
    update::stop(&app.building);
    Ok(app.restart)
}
