//! `/restart`: the same chat, in the newest version of this program.
//!
//! The newest version is whatever this checkout has, built first if the source is newer.
//! It is tried before this one leaves: started out of sight with a copy of the chat. One
//! that does not get as far as a picture is not gone to. One that breaks later goes back to
//! the version it came from, which leaves a copy of itself for that.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use cuacode::session::Session;
use cuacode::{state_root, version};
use cuacode_term::launch::Start;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::app::App;
use crate::update::{Restore, Running, cargo};

/// How long a version may take to show a chat. The longest ones take a few seconds.
const PATIENCE: Duration = Duration::from_secs(40);

/// What the source of this program is made of, as `run.sh` has it.
const SOURCE: [&str; 5] = ["rust/clovi/src", "rust/clovi/Cargo.toml", "rust/src", "rust/term/src", "rust/Cargo.toml"];

/// Where the version on the disk is, once it is built and has been tried with this chat.
pub fn newest(session: &str, home: Option<&Path>, running: &Running) -> Result<PathBuf, String> {
    let root = version::root().ok_or("Clovi could not find its CuaCode folder")?;
    let binary = root.join("rust/target/release/clovi");
    let log = state_root().join("clovi-restart.log");
    let out = File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let made = binary.metadata().and_then(|m| m.modified()).ok();
    if made.is_none_or(|made| SOURCE.iter().any(|name| newer(&root.join(name), made))) {
        cargo(&root.join("rust"), &root.join("rust/target"), Stdio::null(), &out, running)
            .map_err(|why| if why == "stopped" { why } else { format!("the newest version does not build. {} says why", log.display()) })?;
    }
    let from = home.map_or_else(state_root, Path::to_path_buf);
    tried(&binary, &from, session, &out, PATIENCE + Duration::from_secs(5)).map_err(|why| {
        let said = fs::read_to_string(&log).unwrap_or_default();
        let last = said.lines().rev().find(|l| !l.trim().is_empty() && !l.contains("RUST_BACKTRACE")).unwrap_or("").trim();
        if last.is_empty() { why } else { format!("{why} ({last})") }
    })?;
    let _ = fs::remove_file(log);
    Ok(binary)
}

fn newer(path: &Path, than: SystemTime) -> bool {
    if path.is_dir() {
        return fs::read_dir(path).is_ok_and(|all| all.flatten().any(|e| newer(&e.path(), than)));
    }
    path.metadata().and_then(|m| m.modified()).is_ok_and(|at| at > than)
}

/// Start this version out of sight with a copy of the chat, and wait for it to say it is fine.
fn tried(binary: &Path, from: &Path, session: &str, out: &File, patience: Duration) -> Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let home = from.join(format!("clovi-try-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let result = copied(from, &home, session).map_err(io).and_then(|()| {
        let mut child = Command::new(binary)
            .args(["--try", session])
            .env("CUACODE_HOME", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(out.try_clone().map_err(io)?)
            .spawn()
            .map_err(|e| format!("the newest version does not start: {e}"))?;
        let until = Instant::now() + patience;
        loop {
            match child.try_wait().map_err(io)? {
                Some(status) if status.success() => return Ok(()),
                Some(_) => return Err("the newest version could not open this chat".into()),
                None if Instant::now() > until => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the newest version did not open this chat in time".into());
                }
                None => std::thread::sleep(Duration::from_millis(30)),
            }
        }
    });
    let _ = fs::remove_dir_all(&home);
    result
}

/// A home with the settings and this one chat in it, for nobody else to read. What the chat
/// only reads, which can be very large, is linked to.
fn copied(from: &Path, home: &Path, session: &str) -> io::Result<()> {
    let chat = Path::new("sessions").join(session);
    fs::create_dir_all(home.join(&chat))?;
    #[cfg(unix)]
    fs::set_permissions(home, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    for name in ["config.json", "clovi.json", crate::keys::FILE] {
        if from.join(name).is_file() {
            fs::copy(from.join(name), home.join(name))?;
        }
    }
    if session.is_empty() {
        return Ok(());
    }
    for entry in fs::read_dir(from.join(&chat))?.flatten() {
        let to = home.join(&chat).join(entry.file_name());
        if entry.path().is_dir() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(entry.path(), to)?;
        } else if entry.path().extension() != Some(OsStr::new("pid")) {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// The other side of that: open the chat, draw it and say how it went.
pub fn trial(session: &str) -> Result<(), String> {
    let start = if session.is_empty() { Start::Fresh } else { Start::This(session.to_string()) };
    let mut app = App::live(None, None, start, None)?;
    let until = Instant::now() + PATIENCE;
    let mut open = false;
    while !open {
        if Instant::now() > until {
            return Err("its worker did not answer".into());
        }
        std::thread::sleep(Duration::from_millis(10));
        for ev in app.sess.as_mut().map(Session::drain).unwrap_or_default() {
            if ev.env.kind == "status" && ev.state() == "error" {
                let said = ev.env.data.get("error").and_then(serde_json::Value::as_str).unwrap_or("its worker stopped");
                return Err(said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or(said).trim().to_string());
            }
            // The end of an old chat, or that there is a new one.
            open |= ev.state() == if session.is_empty() { "ready" } else { "done" };
            app.feed(ev);
        }
    }
    for (w, h) in [(120, 40), (50, 20)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).map_err(|e| e.to_string())?;
        term.draw(|f| crate::draw::draw(f, &mut app)).map_err(|e| e.to_string())?;
    }
    if let Some(sess) = &mut app.sess {
        sess.close();
    }
    Ok(())
}

/// The copies programs that are open have left of themselves.
fn copies() -> Option<PathBuf> {
    Some(version::root()?.join("rust/target/kept"))
}

/// Copy this program, before a build puts another in its place. Nothing depends on it: with
/// no copy there is only nothing to go back to.
pub fn keep() -> Option<PathBuf> {
    let place = copies()?;
    fs::create_dir_all(&place).ok()?;
    let now = SystemTime::now();
    // Ones whose program was killed, and so did not take them away.
    for old in fs::read_dir(&place).ok()?.flatten() {
        let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|at| now.duration_since(at).ok());
        if age.is_some_and(|age| age > Duration::from_secs(3 * 24 * 3600)) {
            let _ = fs::remove_file(old.path());
        }
    }
    let stamp = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis();
    let to = place.join(format!("clovi-{}-{stamp}", std::process::id()));
    fs::copy(std::env::current_exe().ok()?, &to).ok()?;
    let _ = File::options().append(true).open(&to).and_then(|f| f.set_modified(now));
    Some(to)
}

/// Remove a copy, and nothing that is not one.
pub fn drop_copy(path: &Path) {
    if copies().is_some_and(|place| path.parent() == Some(&place)) {
        let _ = fs::remove_file(path);
    }
}

/// Become this program, in this window. Returns only when that did not work.
pub fn become_one(binary: &Path, file: &Path, home: Option<&Path>, back: Option<&Path>) -> io::Error {
    let mut next = Command::new(binary);
    next.arg("--restore").arg(file);
    if let Some(home) = home {
        next.arg("--home").arg(home);
    }
    if let Some(back) = back {
        next.arg("--fallback").arg(back);
    }
    next.env("CUACODE_CWD", cuacode::session::working_dir());
    #[cfg(unix)]
    return std::os::unix::process::CommandExt::exec(&mut next);
    #[cfg(not(unix))]
    io::Error::other("start Clovi again to continue")
}

/// Go back to the version this one came from, with what there is of the chat. Returns only
/// when that did not work.
pub fn go_back(to: &Path, mut kept: Restore, why: &str, home: Option<&Path>) -> io::Error {
    kept.broke = why.to_string();
    match kept.write() {
        Ok(file) => become_one(to, &file, home, None),
        Err(why) => io::Error::other(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_anywhere_in_the_source_is_newer() {
        let dir = std::env::temp_dir().join(format!("clovi-newer-{}", std::process::id()));
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/b/c.rs"), "").unwrap();
        let now = SystemTime::now();
        assert!(newer(&dir, now - Duration::from_secs(60)));
        assert!(!newer(&dir, now + Duration::from_secs(60)));
        assert!(!newer(&dir.join("not there"), now - Duration::from_secs(60)));
        fs::remove_dir_all(dir).unwrap();
    }

    /// A version is tried with a copy of the chat, and none of the chat itself is written to.
    #[cfg(unix)]
    #[test]
    fn a_version_that_does_not_open_the_chat_is_not_gone_to() {
        let from = std::env::temp_dir().join(format!("clovi-tried-{}", std::process::id()));
        let _ = fs::remove_dir_all(&from);
        fs::create_dir_all(from.join("sessions/s1/archive")).unwrap();
        for (name, said) in [("config.json", "{}"), ("sessions/s1/meta.json", "kept"), ("sessions/s1/worker.pid", "1"), ("sessions/s1/archive/a", "old")] {
            fs::write(from.join(name), said).unwrap();
        }
        let version = |name: &str, does: &str| {
            let path = from.join(name);
            fs::write(&path, format!("#!/bin/sh\n{does}\n")).unwrap();
            fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            path
        };
        let out = File::create(from.join("log")).unwrap();
        let trying = |binary: &Path, ms: u64| tried(binary, &from, "s1", &out, Duration::from_millis(ms));
        let good = r#"cd "$CUACODE_HOME/sessions/$2" && test "$1 $(cat meta.json archive/a)" = "--try keptold" && test ! -e worker.pid && echo changed > meta.json"#;
        // A test beside this one can fork while a script is open to be written, and then it
        // cannot be run for a moment.
        let good = version("good", good);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(trying(&good, 20_000), Ok(()));
        assert_eq!(fs::read_to_string(from.join("sessions/s1/meta.json")).unwrap(), "kept");
        assert!(trying(&version("crashes", "echo oh no >&2; exit 101"), 20_000).unwrap_err().contains("could not open this chat"));
        assert!(trying(&version("hangs", "exec sleep 60"), 200).unwrap_err().contains("in time"));
        assert!(trying(&from.join("not there"), 200).unwrap_err().contains("does not start"));
        let left = fs::read_dir(&from).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("clovi-try"));
        assert!(!left, "the copy is still there");
        fs::remove_dir_all(from).unwrap();
    }

    #[test]
    fn only_a_copy_of_ours_is_removed() {
        let file = std::env::temp_dir().join(format!("clovi-mine-{}", std::process::id()));
        fs::write(&file, "").unwrap();
        drop_copy(&file);
        assert!(file.exists());
        fs::remove_file(file).unwrap();
    }
}
