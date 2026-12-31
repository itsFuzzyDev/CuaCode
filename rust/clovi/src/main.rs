//! Clovi: one chat with CuaCode, in a terminal.

mod app;
mod blocks;
mod chat;
mod composer;
mod copy;
mod draw;
mod icons;
mod keys;
mod kids;
mod menu;
mod notify;
mod pill;
mod prose;
mod rail;
mod restart;
mod theme;
mod update;
mod voice;
mod watch;
mod when;

use std::io::{self, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crossterm::cursor::Show;
use crossterm::event::{self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, Event as Input, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, window_size};
use cuacode::version;
use cuacode_term::launch::{Start, flag, frame_size, opening_message, print_colours, print_frame_text, probe_keys, start_of};
use ratatui::Terminal;
use ratatui::backend::{CrosstermBackend, TestBackend};

use app::{App, FRAME};
use update::Restore;
use voice::Voice;
use cuacode_term::picture;
use chat::{Chat, Look};

/// A reply arriving is drawn this often.
const STREAMING: Duration = Duration::from_millis(16);
/// How long after the last word it still counts as arriving.
const STREAM_HOLD: Duration = Duration::from_millis(250);
/// How often the voice helper is listened to while nobody talks, which is how late the screen
/// can be to say that somebody does.
const HEARING: Duration = Duration::from_millis(100);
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
    if let Some(session) = flag(&args, "--try") {
        return restart::trial(&session).map_err(io::Error::other);
    }
    // The version this one took over from, for as long as this one runs.
    let back = flag(&args, "--fallback").map(PathBuf::from).filter(|path| path.is_file());
    let file = flag(&args, "--restore").map(PathBuf::from).filter(|_| fixture.is_none());
    let came = file.as_ref().and_then(|file| Restore::read(file).ok()).unwrap_or_default();
    let started = match (fixture, file) {
        (Some(raw), _) => Ok(App::replay(&raw)),
        (None, Some(file)) => App::resumed(file, home.as_deref()),
        (None, None) => App::live(None, home.as_deref(), start, opening).map(|mut app| {
            // Set by `run.sh` and `run.cmd` for whoever asked for a screen that is gone.
            if let Some(from) = std::env::var("CUACODE_MOVED_FROM").ok().filter(|from| !from.is_empty()) {
                let keys = cuacode::state_root().join("keys.json").is_file();
                let keys = if keys { " It does not read keys.json, so put the keys you changed in clovi-keys.json." } else { "" };
                app.say(format!("Clovi has replaced {from}. Your chats are all here, under /resume.{keys}"));
            }
            app
        }),
    };
    let mut app = match (started, &back) {
        (Ok(app), _) => app,
        (Err(why), Some(back)) => return Err(restart::go_back(back, came, &why, home.as_deref())),
        (Err(why), None) => return Err(io::Error::other(why)),
    };
    // A panic anywhere puts the terminal back before it says anything, or its message is
    // written onto a screen that is about to go.
    static BROKE: Mutex<String> = Mutex::new(String::new());
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The screen goes on without a thread, one that met a broken picture for example.
        if std::thread::current().name() != Some("main") {
            return;
        }
        restore();
        if let Ok(mut broke) = BROKE.lock() {
            *broke = info.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        }
        hook(info);
    }));
    let own = std::thread::spawn(restart::keep);
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| run(&mut app)));
    restore();
    let own = own.join().ok().flatten();
    let forget = |copy: &Option<PathBuf>| copy.iter().for_each(|copy| restart::drop_copy(copy));
    let result = match (result, &back) {
        (Ok(result), _) => result,
        (Err(_), Some(back)) => {
            forget(&own);
            // One that broke before its chat was here only has what it was given.
            let now = app.kept();
            let kept = if now.session.is_empty() { came } else { now };
            if let Some(sess) = &mut app.sess {
                sess.close();
            }
            app.voice.take().into_iter().for_each(Voice::close);
            let why = BROKE.lock().map(|broke| broke.clone()).unwrap_or_default();
            return Err(restart::go_back(back, kept, &why, home.as_deref()));
        }
        (Err(panic), None) => {
            forget(&own);
            std::panic::resume_unwind(panic);
        }
    };
    forget(&back);
    match result {
        Ok(Some(file)) => Err(match &app.into {
            Some(binary) => {
                let why = restart::become_one(binary, &file, home.as_deref(), own.as_deref());
                io::Error::new(why.kind(), format!("Clovi did not start again: {why}\nTo continue, run: cuacode clovi --restore {}", file.display()))
            }
            None => carry_on(&file, home, own),
        }),
        Ok(None) => {
            forget(&own);
            Ok(())
        }
        Err(e) => {
            forget(&own);
            Err(e)
        }
    }
}

/// Become the version that was just put in place, in this window. Returns only when that
/// did not work.
fn carry_on(file: &Path, home: Option<PathBuf>, back: Option<PathBuf>) -> io::Error {
    println!("Restarting Clovi. If it does not come back, your message is saved in {}", file.display());
    let Some(root) = cuacode::version::root() else {
        return wrong("Clovi could not find its CuaCode folder, so it did not start again.");
    };
    let mut next = std::process::Command::new(root.join("run.sh"));
    next.arg("clovi").arg("--restore").arg(file);
    for (name, path) in [("--home", home), ("--fallback", back)] {
        if let Some(path) = path {
            next.arg(name).arg(path);
        }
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
    let _ = execute!(out, DisableFocusChange, DisableMouseCapture, DisableBracketedPaste, LeaveAlternateScreen, Show);
    let _ = disable_raw_mode();
}

/// The screen, until it is closed. A file is what the next version goes on from.
fn run(app: &mut App) -> io::Result<Option<PathBuf>> {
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
    // Of several chats, the one last used is the one that is talked to, and somebody who is
    // in another app is told when there is something to see here.
    execute!(term.backend_mut(), EnableFocusChange)?;
    app.wake_voice();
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
        for note in std::mem::take(&mut app.notices.out) {
            app.mark.extend(notify::send(notify::way(app.host.is_none()), &note));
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
            term.draw(|f| draw::draw(f, app))?;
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
            _ if app.expecting() || app.talking() => STREAMING,
            _ if app.moving() => FRAME.saturating_sub(spun.elapsed()),
            _ if app.voice.is_some() => HEARING,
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
                Ok(Input::FocusGained) => app.focus(true),
                Ok(Input::FocusLost) => app.focus(false),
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
    app.voice.take().into_iter().for_each(Voice::close);
    update::stop(&app.building);
    Ok(app.restart.take())
}
