//! The update button: build the next version beside this one, then restart into it.
//!
//! Nothing the reader has is touched until the new version has been built and has run
//! once. The build is of a second worktree under `rust/target`, so the chat goes on
//! while it happens and a build that fails leaves the checkout where it was.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use cuacode::version::{self, git};
use cuacode::{state_root, worker};
use serde_json::{Value, json};

/// Where an update is.
pub enum Step {
    /// There is one, and this is its number.
    Offered(String),
    Building,
    /// Built and tried. It goes in once nothing is running.
    Ready(Built),
    /// `/restart`: the newest version here is being built and tried.
    Trying,
    /// It opened this chat. It is gone to once nothing is running.
    Tried(PathBuf),
    /// Installing what the new worker needs.
    Installing,
    Failed,
}

/// The build that is running, so that leaving can stop it.
pub type Running = Arc<Mutex<Option<Child>>>;

/// A new version that has been built and has said which one it is.
pub struct Built {
    root: PathBuf,
    target: String,
    binary: PathBuf,
    /// Whether the worker needs something it did not before.
    pub needs: bool,
    /// Held until this process is replaced, which is when the system lets go of it.
    _lock: File,
}

pub fn log_path() -> PathBuf {
    state_root().join("clovi-update.log")
}

/// The checkout an update of this program would change, or why there is none.
fn ours() -> Result<PathBuf, String> {
    let root = version::root().ok_or("Clovi could not find its CuaCode folder")?;
    let same = |a: &Path, b: &Path| a.canonicalize().ok().is_some_and(|a| b.canonicalize().ok() == Some(a));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !same(&exe, &root.join("rust/target/release/clovi")) {
        return Err("this Clovi was not started with `cuacode clovi`. Close it and start it that way".into());
    }
    if !worker::worker_path().is_ok_and(|path| same(&path, &root.join("main.py"))) {
        return Err("this Clovi is using another copy of CuaCode, which this update would not change".into());
    }
    Ok(root)
}

/// The branch updates come from, as `origin/main`, when this checkout can simply move
/// forward along it.
fn upstream(root: &Path) -> Result<String, String> {
    let (remote, branch) = version::upstream(root)?;
    let on = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if on != branch {
        return Err(format!("this copy of CuaCode is on the branch {on}, and updates only come to {branch}. Switch to {branch} first"));
    }
    let tip = format!("{remote}/{branch}");
    git(root, &["merge-base", "--is-ancestor", "HEAD", &tip]).map_err(|_| format!("this copy of CuaCode has commits that {tip} does not"))?;
    Ok(tip)
}

/// The number of the version a click would bring, or why a click would not work. Asked
/// after `version::check`, which is what fetches.
pub fn offer() -> Result<String, String> {
    if cfg!(windows) {
        return Err("Windows cannot replace a program that is open. Close Clovi, then run cuacode doctor --upgrade".into());
    }
    let root = ours()?;
    git(&root, &["rev-list", "--count", &upstream(&root)?])
}

/// Build the new version. Minutes, the first time.
pub fn build(running: &Running) -> Result<Built, String> {
    let log = log_path();
    let mut out = File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let built = ours().and_then(|root| build_in(&root, &mut out, running));
    if let Err(why) = &built {
        let _ = writeln!(out, "\n{STOPPED}{why}");
    }
    built
}

fn build_in(root: &Path, out: &mut File, running: &Running) -> Result<Built, String> {
    let place = root.join("rust/target/next");
    fs::create_dir_all(&place).map_err(|e| format!("{}: {e}", place.display()))?;
    let lock = File::create(place.join("lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => "another window is updating".to_string(),
        TryLockError::Error(e) => e.to_string(),
    })?;
    let (remote, _) = version::upstream(root)?;
    git(root, &["fetch", "--quiet", &remote])?;
    let target = git(root, &["rev-parse", &upstream(root)?])?;
    let _ = writeln!(out, "updating {} to {target}", root.display());
    in_the_way(root, &target)?;

    // One left behind by an update that was cut off, and then a new one.
    let tree = place.join("tree");
    clear(root, &tree);
    let at = tree.to_str().ok_or("this folder's name is not text")?;
    git(root, &["worktree", "add", "--quiet", "--detach", at, &target])?;
    let binary = compile(&tree, &place, &lock, out, running);
    let needs = git(root, &["diff", "--quiet", "HEAD", &target, "--", "requirements.txt"]).is_err();
    clear(root, &tree);
    let binary = binary?;

    let said = Command::new(&binary).arg("--version").stdin(Stdio::null()).output().map_err(|e| format!("the new version does not start: {e}"))?;
    let said = String::from_utf8_lossy(&said.stdout).trim().to_string();
    let _ = writeln!(out, "built {said}");
    let sha = said.strip_prefix("clovi ").and_then(|id| id.split_once('.')).map_or("", |(_, sha)| sha);
    if sha.is_empty() || !target.starts_with(sha) {
        return Err(format!("the new version should be {target} but says it is {said:?}"));
    }
    Ok(Built { root: root.to_path_buf(), target, binary, needs, _lock: lock })
}

/// Anything of the reader's that moving to `target` would run into.
fn in_the_way(root: &Path, target: &str) -> Result<(), String> {
    let names = |args: &[&str]| git(root, args).map(|out| out.split('\0').filter(|n| !n.is_empty()).map(str::to_string).collect::<Vec<_>>());
    if git(root, &["rev-parse", "HEAD"])? == target {
        return Err("you already have the newest version".into());
    }
    // The new version is built without them, so it would not be what is on the disk.
    if !git(root, &["status", "--porcelain", "--", "rust"])?.is_empty() {
        return Err("there are uncommitted changes under rust/. Stash them, then run /update again".into());
    }
    let theirs = names(&["diff", "--name-only", "--no-renames", "-z", "HEAD", target])?;
    if let Some(name) = names(&["diff", "--name-only", "--no-renames", "-z", "HEAD"])?.iter().find(|n| theirs.contains(n)) {
        return Err(format!("{name} is changed here and in the update"));
    }
    let added = names(&["diff", "--name-only", "--no-renames", "--diff-filter=A", "-z", "HEAD", target])?;
    if let Some(name) = added.iter().find(|n| root.join(n).symlink_metadata().is_ok()) {
        return Err(format!("{name} is in the update, and there is already a file by that name here"));
    }
    Ok(())
}

fn clear(root: &Path, tree: &Path) {
    let _ = fs::remove_dir_all(tree);
    let _ = git(root, &["worktree", "prune"]);
}

fn compile(tree: &Path, place: &Path, lock: &File, out: &File, running: &Running) -> Result<PathBuf, String> {
    // The lock goes along, so that a build which outlives this program still has it.
    let lock = lock.try_clone().map_err(|e| e.to_string())?;
    cargo(&tree.join("rust"), place, lock.into(), out, running)?;
    Ok(place.join("release/clovi"))
}

/// Build this program from `source` into `target`, in a way that [`stop`] can end.
pub fn cargo(source: &Path, target: &Path, stdin: Stdio, out: &File, running: &Running) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let child = Command::new("cargo")
        .args(["build", "--release", "-p", "cuacode-clovi"])
        .current_dir(source)
        .env("CARGO_TARGET_DIR", target)
        .stdin(stdin)
        .stdout(out.try_clone().map_err(io)?)
        .stderr(out.try_clone().map_err(io)?)
        .spawn()
        .map_err(|e| format!("cargo: {e}"))?;
    *running.lock().unwrap() = Some(child);
    let status = loop {
        match running.lock().unwrap().as_mut().map(Child::try_wait) {
            Some(Ok(None)) => {}
            Some(Ok(Some(status))) => break status,
            Some(Err(e)) => return Err(io(e)),
            None => return Err("stopped".into()),
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    running.lock().unwrap().take();
    if status.success() { Ok(()) } else { Err("the new version does not build".into()) }
}

/// Stop a build that is running.
pub fn stop(running: &Running) {
    if let Some(mut child) = running.lock().unwrap().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Install what the new worker needs, with the worker's own Python.
pub fn install(built: Built) -> Result<Built, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut out = OpenOptions::new().append(true).open(log_path()).map_err(io)?;
    // As they will be, out of the commit: the checkout has not moved yet.
    let list = built.root.join("rust/target/next/requirements.txt");
    fs::write(&list, git(&built.root, &["show", &format!("{}:requirements.txt", built.target)])? + "\n").map_err(io)?;
    let python = worker::python(&built.root.join("main.py"))?;
    let status = Command::new(python)
        .args(["-m", "pip", "install", "--disable-pip-version-check", "-r"])
        .arg(list)
        .stdin(Stdio::null())
        .stdout(out.try_clone().map_err(io)?)
        .stderr(out.try_clone().map_err(io)?)
        .status()
        .map_err(io)?;
    if status.success() {
        return Ok(Built { needs: false, ..built });
    }
    let why = "the Python packages the new version needs could not be installed";
    let _ = writeln!(out, "\n{STOPPED}{why}");
    Err(why.into())
}

/// Put the new version in place of this one. Quick, and only with nothing running.
pub fn swap(built: &Built) -> Result<(), String> {
    let result = swap_in(built);
    if result.is_ok() {
        // It is only there to say why an update failed, and this one did not.
        let _ = fs::remove_file(log_path());
    }
    if let (Err(why), Ok(mut out)) = (&result, OpenOptions::new().append(true).open(log_path())) {
        let _ = writeln!(out, "\n{STOPPED}{why}");
    }
    result
}

fn swap_in(built: &Built) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let release = built.root.join("rust/target/release");
    let next = release.join("clovi.next");
    fs::copy(&built.binary, &next).map_err(io)?;
    // Asked again: files may have been changed while it was building.
    in_the_way(&built.root, &built.target)?;
    git(&built.root, &["merge", "--ff-only", "--quiet", &built.target])?;
    // `run.sh` builds again when the source is newer than the program, and the source is
    // from this very moment. Should either of these fail, that is what puts it right.
    File::options().append(true).open(&next).and_then(|f| f.set_modified(SystemTime::now())).map_err(io)?;
    fs::rename(&next, release.join("clovi")).map_err(io)
}

/// What the next version has to know to carry on from here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Restore {
    pub session: String,
    pub draft: Value,
    pub place: Option<(usize, usize)>,
    pub host: String,
    /// The version that wrote this.
    pub from: String,
    /// What the version that wrote it broke on, which is why this one is back.
    pub broke: String,
}

impl Restore {
    /// Written for this user alone, since a message can hold anything.
    pub fn write(&self) -> Result<PathBuf, String> {
        let path = state_root().join(format!("clovi-restore-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let body = json!({ "session": self.session, "draft": self.draft, "place": self.place, "host": self.host, "from": version::ID, "broke": self.broke });
        let written = open.open(&path).and_then(|mut f| f.write_all(body.to_string().as_bytes()));
        written.map(|()| path.clone()).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Restore, String> {
        let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value = serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = |key: &str| v[key].as_str().unwrap_or("").to_string();
        let place = v["place"][0].as_u64().zip(v["place"][1].as_u64()).map(|(a, b)| (a as usize, b as usize));
        Ok(Restore { session: text("session"), draft: v["draft"].clone(), place, host: text("host"), from: text("from"), broke: text("broke") })
    }
}

/// What `cuacode doctor` says about this checkout, after why the last update failed if it
/// did.
pub fn doctor() -> Vec<String> {
    let mut lines = fs::read_to_string(log_path()).map(|log| failure(&log)).unwrap_or_default();
    match version::root() {
        Some(root) => match Command::new(root.join("run.sh")).arg("doctor").stdin(Stdio::null()).output() {
            Ok(out) => {
                let said = if out.status.success() { out.stdout } else { out.stderr };
                lines.extend(String::from_utf8_lossy(&said).lines().map(str::to_string));
            }
            Err(e) => lines.push(format!("cuacode doctor could not be run: {e}")),
        },
        None => lines.push("Clovi could not find its CuaCode folder.".into()),
    }
    lines
}

const STOPPED: &str = "The update stopped: ";

/// Why an update failed, out of everything it wrote down: the reason, and what led to it
/// without the lines about what went well.
fn failure(log: &str) -> Vec<String> {
    let Some((before, why)) = log.rsplit_once(STOPPED) else { return Vec::new() };
    let fine = ["Compiling", "Finished", "Requirement already", "updating ", "built ", "Downloading", "Downloaded", "Updating", "Locking"];
    let led: Vec<&str> = before.lines().filter(|l| !l.trim().is_empty() && !fine.iter().any(|f| l.trim_start().starts_with(f))).collect();
    let mut lines = vec![format!("The last update could not be installed: {}.", why.trim().trim_end_matches('.')), String::new()];
    if !led.is_empty() {
        lines.extend(led[led.len().saturating_sub(12)..].iter().map(|l| format!("  {l}")));
        lines.push(String::new());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A checkout with an update waiting: `kept` changes in it and `new` is added.
    fn waiting(name: &str) -> (PathBuf, String) {
        let root = std::env::temp_dir().join(format!("clovi-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("rust")).unwrap();
        let run = |args: &[&str]| git(&root, &[&["-c", "user.name=t", "-c", "user.email=t@t"], args].concat()).unwrap();
        run(&["init", "--quiet", "--initial-branch=main"]);
        fs::write(root.join("kept"), "one").unwrap();
        fs::write(root.join("mine"), "one").unwrap();
        run(&["add", "."]);
        run(&["commit", "--quiet", "-m", "one"]);
        fs::write(root.join("kept"), "two").unwrap();
        fs::write(root.join("new"), "two").unwrap();
        run(&["add", "."]);
        run(&["commit", "--quiet", "-m", "two"]);
        let target = run(&["rev-parse", "HEAD"]);
        run(&["reset", "--quiet", "--hard", "HEAD~1"]);
        (root, target)
    }

    #[test]
    fn an_update_goes_round_nothing_of_the_readers() {
        let (root, target) = waiting("way");
        let ask = || in_the_way(&root, &target);
        assert_eq!(ask(), Ok(()));
        fs::write(root.join("mine"), "changed").unwrap();
        assert_eq!(ask(), Ok(()), "a file the update leaves alone");
        fs::write(root.join("kept"), "changed").unwrap();
        assert!(ask().unwrap_err().starts_with("kept is changed"));
        fs::write(root.join("kept"), "one").unwrap();
        fs::write(root.join("new"), "mine").unwrap();
        assert!(ask().unwrap_err().starts_with("new is in the update"));
        fs::remove_file(root.join("new")).unwrap();
        fs::write(root.join("rust/x"), "").unwrap();
        assert!(ask().unwrap_err().contains("rust/"));
        fs::remove_file(root.join("rust/x")).unwrap();
        git(&root, &["merge", "--quiet", "--ff-only", &target]).unwrap();
        assert!(ask().unwrap_err().contains("newest"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_update_says_why_and_not_what_went_well() {
        let log = "updating /x to abc\n   Compiling a v1\nerror: expected `;`\n  --> src/a.rs:1\n\nThe update stopped: the new version does not build\n";
        let said = failure(log);
        assert_eq!(said, ["The last update could not be installed: the new version does not build.", "", "  error: expected `;`", "    --> src/a.rs:1", ""]);
        assert!(failure("updating /x to abc\n   Compiling a v1\n").is_empty());
    }
}
