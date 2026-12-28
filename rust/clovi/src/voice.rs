//! Talking to the chat: hold the right option key, say it and let go.
//!
//! A helper of its own does the listening (`native/mac/voice`), in whatever app somebody is.
//! This starts it, reads what it heard, one JSON object a line, and decides what is done with
//! it. The helper ends when its stdin closes, which is when `Voice` is dropped and also when
//! this program ends in any other way.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use cuacode_term::ask::{Ask, Press as Pressed};
use serde_json::{Value, json};

/// Where the script is that builds the helper and says where it is.
pub const BUILD: &str = "native/mac/voice/build.sh";
/// How long the helper gets to end once its stdin is closed.
const LEAVE: Duration = Duration::from_secs(1);
/// A key says that this is the chat last used, and no more often than this.
const CLAIM_EVERY: Duration = Duration::from_secs(2);
/// The most names the helper is given to listen for.
const NAMES: usize = 60;

// ---- what is done with it

/// What there is on the screen for the words to be about.
pub struct Now<'a> {
    pub ask: Option<&'a Ask>,
    /// It came up while somebody was already talking, so what they said is not about it.
    pub newer: bool,
    pub running: bool,
    /// Something is in the message already, or something that is open has the keys.
    pub busy: bool,
}

#[derive(Debug, PartialEq)]
pub enum Do {
    /// Answer the question with this option.
    Pick(usize),
    /// Answer it with the words.
    Answer,
    /// Say no to what a tool asks for.
    Refuse,
    Stop,
    Send,
    /// Add them to the message, for the person to send.
    Write,
    /// Nothing. A yes is not taken by ear for what a tool asks for.
    Leave,
}

const YES: &[&str] = &["yes", "yeah", "yep", "sure", "ok", "okay"];
const NO: &[&str] = &["no", "nope"];

pub fn decide(said: &str, send: bool, now: &Now) -> Do {
    let words = bare(said);
    if !send {
        return Do::Write;
    }
    match now.ask {
        Some(_) if now.newer => Do::Write,
        Some(ask) if ask.is_question() => match pick(&words, &ask.options) {
            // An answer that is half typed is not thrown away for this one.
            _ if !ask.typed.is_empty() => Do::Write,
            Some(n) => Do::Pick(n),
            None if !ask.words => Do::Write,
            None => Do::Answer,
        },
        Some(_) if words == "no" => Do::Refuse,
        Some(_) if YES.contains(&words.as_str()) => Do::Leave,
        Some(_) => Do::Write,
        None if now.running && ["stop", "cancel", "stop it"].contains(&words.as_str()) => Do::Stop,
        None if now.busy => Do::Write,
        None => Do::Send,
    }
}

/// The answer to this question, or none where there is none to send. It says that it was
/// spoken, so that the worker can tell what was only heard from what was pressed.
pub fn answer(ask: &mut Ask, does: &Do, said: &str) -> Option<Value> {
    let key = match does {
        Do::Pick(n) => {
            ask.picked = *n;
            KeyCode::Enter
        }
        Do::Answer => {
            (ask.picked, ask.typed) = (ask.options.len(), said.to_string());
            KeyCode::Enter
        }
        _ => KeyCode::Esc,
    };
    let Pressed::Answer(mut body) = ask.key(key.into()) else { return None };
    if matches!(does, Do::Pick(_) | Do::Answer) {
        body["voice"] = true.into();
    }
    Some(body)
}

/// The one option these words are. A yes or a no is the one option that starts with one.
fn pick(words: &str, options: &[String]) -> Option<usize> {
    let only = |is: &dyn Fn(&str) -> bool| {
        let mut all = options.iter().enumerate().filter(|(_, option)| is(&bare(option))).map(|(n, _)| n);
        all.next().filter(|_| all.next().is_none())
    };
    only(&|option| option == words).or_else(|| {
        let same = [YES, NO].into_iter().find(|all| all.contains(&words))?;
        only(&|option| option.split(' ').next().is_some_and(|first| same.contains(&first)))
    })
}

/// Lower case and without punctuation.
fn bare(said: &str) -> String {
    let said = said.to_lowercase().replace(['\'', '’'], "");
    said.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The words for a message, where they are never more than words. The worker runs a `/` at the
/// start as a command and loads a skill for a `$` before a name, and `@` opens the list of
/// files. In quotes none of them does. An amount of money is left as it is.
pub fn plain(said: &str) -> String {
    let quoted = |(n, word): (usize, &str)| {
        let money = || word[1..].chars().all(|c| c.is_ascii_digit() || c.is_ascii_punctuation() && !"-_".contains(c));
        let sign = word.starts_with('@') || word.starts_with('$') && !money() || n == 0 && word.starts_with('/');
        if sign { format!("\"{word}\"") } else { word.to_string() }
    };
    said.split(' ').enumerate().map(quoted).collect::<Vec<_>>().join(" ")
}

// ---- the settings

/// The names of the settings, in the file and on their rows.
pub const KEY: &str = "voice_key";
pub const HOW: &str = "voice_how";
pub const SEND: &str = "voice_send";
pub const POINT: &str = "voice_point";
pub const MIC: &str = "voice_mic";
pub const BACKGROUND: &str = "voice_background";

/// The keys it can be, by what they are called here and to the helper. All of them do nothing
/// when they are pressed alone, except where macOS has been told that fn does.
pub const KEYS: [&str; 4] = ["right option", "right command", "right control", "fn"];

/// What is done about what else is playing while somebody talks, as the helper is told it.
pub const BACKGROUNDS: [&str; 3] = ["play", "mute", "pause"];

/// A microphone, by what macOS knows it by and what it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub id: String,
    pub name: String,
}

impl Mic {
    fn read(kept: &Value) -> Option<Mic> {
        let text = |key: &str| kept[key].as_str().filter(|said| !said.is_empty()).map(|said| said.split(char::is_control).collect::<String>());
        Some(Mic { id: text("id")?, name: text("name")? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// One of `KEYS`.
    pub key: &'static str,
    /// The key is pressed to begin and again to stop, where it is otherwise held.
    pub press: bool,
    /// Words go to the chat by themselves, and otherwise to the message box.
    pub send: bool,
    /// What the mouse is on goes along with them.
    pub point: bool,
    /// The microphone, or none for the one of the system.
    pub mic: Option<Mic>,
    /// One of `BACKGROUNDS`.
    pub background: &'static str,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { key: KEYS[0], press: false, send: true, point: true, mic: None, background: BACKGROUNDS[0] }
    }
}

impl Settings {
    pub fn read(file: &Value) -> Settings {
        let on = |key: &str| file[key].as_bool().unwrap_or(true);
        let key = KEYS.into_iter().find(|key| file[KEY] == *key).unwrap_or(KEYS[0]);
        let background = BACKGROUNDS.into_iter().find(|way| file[BACKGROUND] == *way).unwrap_or(BACKGROUNDS[0]);
        Settings { key, press: file[HOW] == "press", send: on(SEND), point: on(POINT), mic: Mic::read(&file[MIC]), background }
    }

    /// Turn one on to its next choice, and give what is kept of it. `mics` are the ones there are.
    pub fn step(&mut self, key: &str, mics: &[Mic]) -> Value {
        let next = |all: &[&'static str], now: &str| all[(all.iter().position(|one| *one == now).unwrap_or(0) + 1) % all.len()];
        match key {
            KEY => {
                self.key = next(&KEYS, self.key);
                return json!(self.key);
            }
            BACKGROUND => {
                self.background = next(&BACKGROUNDS, self.background);
                return json!(self.background);
            }
            MIC => {
                // The one of the system comes first, and after the last, and after one that is gone.
                let at = match &self.mic {
                    None => Some(0),
                    Some(mic) => mics.iter().position(|one| one.id == mic.id).map(|at| at + 1),
                };
                self.mic = at.and_then(|at| mics.get(at)).cloned();
                return self.mic.as_ref().map_or(Value::Null, |mic| json!({ "id": mic.id, "name": mic.name }));
            }
            _ => {}
        }
        let slot = match key {
            HOW => &mut self.press,
            SEND => &mut self.send,
            _ => &mut self.point,
        };
        *slot = !*slot;
        if key == HOW { json!(if *slot { "press" } else { "hold" }) } else { json!(*slot) }
    }

    /// What to do now that it is on.
    pub fn how(&self) -> String {
        let key = self.key;
        if self.press { format!("Dictation is on. Press the {key} key, talk, and press it again.") } else { format!("Dictation is on. Hold the {key} key, talk, and let go.") }
    }
}

// ---- the helper

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Ready,
    Listening,
    /// So far, while the key is down.
    Words(String),
    /// All of it, and whether it is to be sent.
    Said(String, bool),
    Dropped,
    /// What the mouse was on while they talked. It comes right before the words it goes with.
    Pointed(Value),
    /// The microphones there are, and what the one of the system is called.
    Mics(Vec<Mic>, String),
    /// It has ended, and what there is to say about that.
    Broke(String),
}

fn parse(line: &str) -> Option<Heard> {
    let event: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| {
        let said = event[key].as_str().unwrap_or("");
        said.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
    };
    Some(match event["event"].as_str()? {
        "ready" => Heard::Ready,
        "listening" => Heard::Listening,
        "words" => Heard::Words(text("text")),
        "said" if text("text").is_empty() => Heard::Dropped,
        "said" => Heard::Said(text("text"), event["send"].as_bool().unwrap_or(false)),
        "dropped" => Heard::Dropped,
        "pointed" if event["at"].is_object() => Heard::Pointed(event["at"].clone()),
        "mics" => Heard::Mics(event["all"].as_array()?.iter().filter_map(Mic::read).collect(), text("system")),
        "error" if text("say").is_empty() => Heard::Broke(STOPPED.into()),
        "error" => Heard::Broke(text("say")),
        _ => return None,
    })
}

const OLD: &str = "The CuaCode this chat runs on has no voice yet. Update it first.";
const STOPPED: &str = "Voice stopped by itself. /voice turns it on again.";

pub struct Voice {
    /// What the helper is told. When this goes, the helper does.
    orders: Option<Sender<Order>>,
    heard: Receiver<Heard>,
    /// The file that says which of several chats was last used, and when this one last did.
    last: PathBuf,
    claimed: Instant,
    named: String,
    pub ready: bool,
    /// It was turned on by hand just now, and not left on from before.
    pub asked: bool,
    /// What has been said so far, while somebody talks.
    pub words: Option<String>,
    /// The question that was open when they began.
    pub about: Option<String>,
    /// What they pointed at, for the message that is about to be sent.
    pub pointed: Option<Value>,
    pub mics: Vec<Mic>,
    /// What the microphone of the system is called.
    pub system: String,
}

#[derive(Clone)]
enum Order {
    /// The folder the chat is in, for its names.
    Folder(PathBuf),
    /// Say this in the pill, for somebody who is in another app.
    Show(&'static str),
    /// How talking works from now on.
    Set(Settings),
}

impl Voice {
    /// Building the helper can take a minute, so all of it is on a thread.
    pub fn start(build: PathBuf, state: PathBuf, asked: bool) -> Voice {
        let ((orders, rx), (tx, heard)) = (channel(), channel());
        let last = state.join("voice-chat");
        std::thread::spawn(move || {
            if let Err(why) = hold(&build, &state, asked, &rx, &tx) {
                let _ = tx.send(Heard::Broke(why));
            }
        });
        let mut voice = Voice { orders: Some(orders), heard, last, claimed: Instant::now(), named: String::new(), ready: false, asked, words: None, about: None, pointed: None, mics: Vec::new(), system: String::new() };
        voice.claim();
        voice
    }

    /// What has arrived since the last look.
    pub fn hear(&mut self) -> Vec<Heard> {
        let all: Vec<Heard> = self.heard.try_iter().collect();
        for one in &all {
            match one {
                Heard::Ready => self.ready = true,
                Heard::Listening => (self.words, self.pointed) = (Some(String::new()), None),
                Heard::Words(words) => self.words = Some(words.clone()),
                Heard::Pointed(at) => self.pointed = Some(at.clone()),
                Heard::Mics(all, system) => (self.mics, self.system) = (all.clone(), system.clone()),
                Heard::Said(..) | Heard::Dropped | Heard::Broke(_) => self.words = None,
            }
        }
        all
    }

    /// Have it listen for the names in this folder too, once for each folder.
    pub fn names_in(&mut self, folder: String) {
        if self.ready && self.named != folder {
            self.tell(Order::Folder(PathBuf::from(&folder)));
            self.named = folder;
        }
    }

    fn tell(&self, order: Order) {
        // Nobody to tell is a helper that has ended, and that is said by `hear`.
        self.orders.iter().for_each(|tx| drop(tx.send(order.clone())));
    }

    pub fn set(&self, how: Settings) {
        self.tell(Order::Set(how));
    }

    pub fn show(&self, said: &'static str) {
        self.tell(Order::Show(said));
    }

    /// This is the chat last used, so what is said is for it.
    pub fn claim(&mut self) {
        self.claimed = Instant::now();
        let pid = std::process::id().to_string();
        let part = self.last.with_extension(&pid);
        // Without it every chat with voice on takes itself for the one, and the helper sees to
        // it that only one listens.
        if fs::write(&part, pid).and_then(|()| fs::rename(&part, &self.last)).is_err() {
            let _ = fs::remove_file(part);
        }
    }

    pub fn key(&mut self) {
        if self.claimed.elapsed() > CLAIM_EVERY {
            self.claim();
        }
    }

    /// End the helper and wait until it has gone, before this program does.
    pub fn close(mut self) {
        self.orders = None;
        // Longer than it has itself: one that does not end is ended by a thread of this program.
        let until = Instant::now() + LEAVE * 2;
        // One that is still being built is never started.
        while self.ready && self.heard.recv_timeout(until.saturating_duration_since(Instant::now())).is_ok() {}
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        // This chat goes on without voice, and the key is then for the others.
        if fs::read_to_string(&self.last).is_ok_and(|pid| pid.trim() == std::process::id().to_string()) {
            let _ = fs::remove_file(&self.last);
        }
    }
}

/// Start the helper and keep it for as long as there is somebody to hear from it.
fn hold(build: &Path, state: &Path, asked: bool, orders: &Receiver<Order>, heard: &Sender<Heard>) -> Result<(), String> {
    let program = built(build)?;
    // It was turned off in the meantime.
    if matches!(orders.try_recv(), Err(TryRecvError::Disconnected)) {
        return Ok(());
    }
    let mut child = Command::new(program)
        .arg("--chat")
        .arg(std::process::id().to_string())
        .arg("--state")
        .arg(state)
        // It opens System Settings where macOS is in the way, and only for somebody who asked.
        .args(asked.then_some("--asked"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Voice did not start: {e}."))?;
    if let (Some(mut stdin), Some(out)) = (child.stdin.take(), child.stdout.take()) {
        let tx = heard.clone();
        std::thread::spawn(move || read(BufReader::new(out), &tx));
        for order in orders {
            let line = match order {
                Order::Folder(folder) => json!({ "op": "names", "names": names(&folder) }),
                Order::Show(said) => json!({ "op": "show", "text": said }),
                Order::Set(how) => json!({ "op": "set", "key": how.key, "press": how.press, "send": how.send, "point": how.point, "mic": how.mic.map(|mic| mic.id), "background": how.background }),
            };
            let _ = writeln!(stdin, "{line}");
        }
    }
    // Its stdin is closed now, which is what ends it.
    let until = Instant::now() + LEAVE;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// The helper this script builds, or the sentence it says instead.
fn built(script: &Path) -> Result<PathBuf, String> {
    if !script.is_file() {
        return Err(OLD.into());
    }
    let out = Command::new("bash").arg(script).stdin(Stdio::null()).output().map_err(|e| format!("Voice could not be built: {e}."))?;
    let last = |said: &[u8]| String::from_utf8_lossy(said).lines().rev().map(str::trim).find(|l| !l.is_empty()).map(str::to_string);
    if out.status.success() {
        last(&out.stdout).map(PathBuf::from).ok_or_else(|| "Voice could not be built.".into())
    } else {
        Err(last(&out.stderr).unwrap_or_else(|| "Voice could not be built.".into()))
    }
}

/// Pass on what it says until it ends, which is said too.
fn read(out: impl BufRead, heard: &Sender<Heard>) {
    for said in out.lines().map_while(Result::ok).filter_map(|line| parse(&line)) {
        let over = matches!(said, Heard::Broke(_));
        if heard.send(said).is_err() || over {
            return;
        }
    }
    let _ = heard.send(Heard::Broke(STOPPED.into()));
}

/// What the folder is called, and the files in it.
fn names(folder: &Path) -> Vec<String> {
    let mut files: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    files.sort();
    folder.file_name().map(|name| name.to_string_lossy().into_owned()).into_iter().chain(files).take(NAMES).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use cuacode::wire;

    pub fn asking(data: Value) -> Ask {
        Ask::from_event(&wire::parse(&json!({ "type": "permission", "id": "p", "data": data }).to_string()).unwrap())
    }

    fn question(options: &[&str]) -> Ask {
        asking(json!({ "kind": "question", "name": "ask_user", "question": "Which?", "options": options }))
    }

    #[test]
    fn an_answer_to_a_question_says_that_it_was_spoken() {
        let said = |does: Do| answer(&mut question(&["Yes, for longer", "No"]), &does, "only today");
        assert_eq!(said(Do::Pick(0)), Some(json!({ "choice": "Yes, for longer", "voice": true })));
        assert_eq!(said(Do::Answer), Some(json!({ "answer": "only today", "voice": true })));
        // A no to a tool is only ever a no.
        let mut tool = asking(json!({ "name": "shell", "args": { "command": "ls" } }));
        assert_eq!(answer(&mut tool, &Do::Refuse, "no"), Some(json!({ "allow": false })));
    }

    fn about(ask: &Ask, said: &str) -> Do {
        decide(said, true, &Now { ask: Some(ask), newer: false, running: true, busy: false })
    }

    #[test]
    fn a_question_is_answered_with_an_option_only_when_it_is_the_only_one() {
        let ask = question(&["Yes, delete it", "No, keep it", "Don't know"]);
        for (said, does) in [
            ("yes delete it.", Do::Pick(0)),
            ("Yeah.", Do::Pick(0)),
            ("OK", Do::Pick(0)),
            ("Nope!", Do::Pick(1)),
            ("don’t know", Do::Pick(2)),
            ("yes but keep a copy", Do::Answer),
            ("delete it", Do::Answer),
        ] {
            assert_eq!(about(&ask, said), does, "{said}");
        }
        // Two that start with a yes are for the person to tell apart, unless one is only that.
        assert_eq!(about(&question(&["Yes, once", "Yes, always", "No"]), "yes"), Do::Answer);
        assert_eq!(about(&question(&["Yes", "Yes, always"]), "yes"), Do::Pick(0));
        assert_eq!(about(&question(&["Notes", "Yesterday"]), "no"), Do::Answer);
        assert_eq!(about(&question(&[]), "the blue one"), Do::Answer);
        let mut typing = question(&["Yes", "No"]);
        typing.typed = "only if".into();
        assert_eq!(about(&typing, "yes"), Do::Write);
    }

    #[test]
    fn a_tool_is_never_allowed_by_ear() {
        let ask = asking(json!({ "name": "shell", "args": { "command": "rm -rf build" } }));
        assert_eq!(about(&ask, "No."), Do::Refuse);
        for said in ["yes", "Allow", "allow it", "y", "okay", "no wait yes", "stop", "refuse", "1"] {
            assert!(matches!(about(&ask, said), Do::Leave | Do::Write), "{said}");
        }
    }

    #[test]
    fn a_question_that_came_up_meanwhile_is_not_answered() {
        let (ask, tool) = (question(&["Yes", "No"]), asking(json!({ "name": "shell" })));
        for (ask, said) in [(&ask, "yes"), (&ask, "the blue one"), (&tool, "no"), (&tool, "yes")] {
            assert_eq!(decide(said, true, &Now { ask: Some(ask), newer: true, running: true, busy: false }), Do::Write);
        }
    }

    #[test]
    fn words_stop_a_turn_or_are_sent_or_wait_in_the_message() {
        let with = |said: &str, send, running, busy| decide(said, send, &Now { ask: None, newer: false, running, busy });
        for said in ["Stop.", "cancel", "Stop it!"] {
            assert_eq!(with(said, true, true, true), Do::Stop);
        }
        assert_eq!(with("stop the server", true, true, false), Do::Send);
        assert_eq!(with("stop", true, false, false), Do::Send);
        assert_eq!(with("check the tests", true, false, true), Do::Write);
        // Not to be sent is not to be acted on.
        let (ask, tool) = (question(&["Yes", "No"]), asking(json!({ "name": "shell" })));
        assert_eq!(with("stop", false, true, false), Do::Write);
        assert_eq!(decide("yes", false, &Now { ask: Some(&ask), newer: false, running: true, busy: false }), Do::Write);
        assert_eq!(decide("no", false, &Now { ask: Some(&tool), newer: false, running: true, busy: false }), Do::Write);
    }

    #[test]
    fn words_are_only_words() {
        assert_eq!(plain("/compact the chat"), "\"/compact\" the chat");
        assert_eq!(plain("use $ship and @main.rs"), "use \"$ship\" and \"@main.rs\"");
        assert_eq!(plain("$3d-model"), "\"$3d-model\"");
        for said in ["it costs $5,000.", "look in src/main.rs", "mail me@example.com", "and /tmp too"] {
            assert_eq!(plain(said), said);
        }
    }

    #[test]
    fn a_line_is_read_and_an_unknown_one_is_not() {
        assert_eq!(parse(r#"{"event":"ready"}"#), Some(Heard::Ready));
        assert_eq!(parse(r#"{"event":"words","text":" so\nfar "}"#), Some(Heard::Words("so far".into())));
        assert_eq!(parse(r#"{"event":"said","text":"go","send":true}"#), Some(Heard::Said("go".into(), true)));
        assert_eq!(parse(r#"{"event":"said","text":"go"}"#), Some(Heard::Said("go".into(), false)), "not sent unless it says so");
        assert_eq!(parse(r#"{"event":"said","text":" ","send":true}"#), Some(Heard::Dropped));
        assert_eq!(parse(r#"{"event":"pointed","at":{"app":"Safari"}}"#), Some(Heard::Pointed(json!({ "app": "Safari" }))));
        for line in ["", "{", "[]", r#"{"event":"pointed"}"#, r#"{"event":"level","at":3}"#, r#"{"text":"go"}"#] {
            assert_eq!(parse(line), None, "{line}");
        }
    }

    #[test]
    fn the_microphones_come_one_after_another_and_then_the_one_of_the_system() {
        let line = r#"{"event":"mics","all":[{"id":"a","name":"Desk"},{"id":"b","name":"Headphones"},{"name":"no id"}],"system":"Desk"}"#;
        let Some(Heard::Mics(mics, system)) = parse(line) else { panic!("it is not read") };
        assert_eq!((mics.len(), system.as_str()), (2, "Desk"));
        let mut set = Settings::default();
        let mut next = |mics: &[Mic]| {
            let kept = set.step(MIC, mics);
            // What is kept is read again as the same.
            assert_eq!(Settings::read(&json!({ MIC: kept })), set);
            set.mic.clone().map(|mic| mic.id)
        };
        assert_eq!([next(&mics), next(&mics), next(&mics), next(&mics)], [Some("a".into()), Some("b".into()), None, Some("a".into())]);
        assert_eq!(next(&mics[1..]), None, "one that is not connected any more");
        assert_eq!(next(&[]), None);
    }

    /// A folder of its own with a script that builds, and what it builds, which is `does`.
    #[cfg(unix)]
    pub fn stand_in(name: &str, does: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("clovi-voice-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (build, program) = (dir.join("build.sh"), dir.join("helper"));
        fs::write(&program, format!("#!/bin/sh\ncd \"$4\"\n{does}\n")).unwrap();
        fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        fs::write(&build, format!("echo compiling\necho a warning >&2\necho '{}'\n", program.display())).unwrap();
        // A test beside this one can fork while a script is open to be written, and then it
        // cannot be run for a moment.
        std::thread::sleep(Duration::from_millis(50));
        (dir, build)
    }

    #[cfg(unix)]
    pub fn until(what: &str, mut is: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_helper_is_built_read_told_names_and_ended() {
        let does = r#"echo "$1 $2 $3" > args
echo '{"event":"ready"}'
echo 'not json'
echo '{"event":"listening"}'
echo '{"event":"words","text":"check the"}'
while read -r line; do echo "$line" >> told; done
echo gone > gone"#;
        let (dir, build) = stand_in("reads", does);
        let mut voice = Voice::start(build, dir.clone(), false);
        assert_eq!(fs::read_to_string(dir.join("voice-chat")).unwrap(), std::process::id().to_string());
        let mut all = Vec::new();
        until("the words", || {
            all.extend(voice.hear());
            all.len() == 3
        });
        assert_eq!(all, [Heard::Ready, Heard::Listening, Heard::Words("check the".into())]);
        assert_eq!((voice.ready, voice.words.as_deref()), (true, Some("check the")));
        assert_eq!(fs::read_to_string(dir.join("args")).unwrap().trim(), format!("--chat {} --state", std::process::id()));

        let told = || fs::read_to_string(dir.join("told")).unwrap_or_default();
        let project = dir.join("shop");
        fs::create_dir_all(project.join("src")).unwrap();
        (0..80).for_each(|n| fs::write(project.join(format!("page{n:02}.rs")), "").unwrap());
        fs::write(project.join(".env"), "").unwrap();
        for _ in 0..2 {
            voice.names_in(project.display().to_string());
        }
        voice.names_in(dir.join("elsewhere").display().to_string());
        until("both folders", || told().lines().count() == 2);
        let first: Value = serde_json::from_str(told().lines().next().unwrap()).unwrap();
        let names = first["names"].as_array().unwrap();
        assert_eq!((first["op"].as_str(), names.len(), names[0].as_str(), names[1].as_str()), (Some("names"), NAMES, Some("shop"), Some("page00.rs")));

        // Gone by the time this is back, and the key is for another chat now.
        voice.close();
        assert!(dir.join("gone").exists());
        assert!(!dir.join("voice-chat").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_ends_or_does_not_build_says_why_once() {
        let all = |build: PathBuf, dir: &Path| {
            let mut voice = Voice::start(build, dir.to_path_buf(), false);
            let mut all = Vec::new();
            until("the end", || {
                all.extend(voice.hear());
                matches!(all.last(), Some(Heard::Broke(_)))
            });
            std::thread::sleep(Duration::from_millis(50));
            all.extend(voice.hear());
            assert_eq!(voice.words, None);
            all
        };
        let (dir, build) = stand_in("says", r#"echo '{"event":"listening"}'; echo '{"event":"error","say":"No microphone here."}'; exit 1"#);
        assert_eq!(all(build, &dir), [Heard::Listening, Heard::Broke("No microphone here.".into())]);
        fs::remove_dir_all(&dir).unwrap();
        let (dir, build) = stand_in("ends", r#"echo '{"event":"ready"}'"#);
        assert_eq!(all(build.clone(), &dir), [Heard::Ready, Heard::Broke(STOPPED.into())]);
        fs::write(&build, "echo compiling\necho 'Voice needs a newer Mac.' >&2\nexit 1\n").unwrap();
        assert_eq!(all(build, &dir), [Heard::Broke("Voice needs a newer Mac.".into())]);
        assert_eq!(all(dir.join("none.sh"), &dir), [Heard::Broke(OLD.into())]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_that_does_not_end_when_it_is_told_to_is_gone_all_the_same() {
        // Not told by its stdin: it never reads that.
        let (dir, build) = stand_in("stays", r#"echo $$ > pid; echo '{"event":"ready"}'; exec sleep 60"#);
        let mut voice = Voice::start(build, dir.clone(), false);
        until("it is ready", || {
            voice.hear();
            voice.ready
        });
        voice.close();
        let pid = fs::read_to_string(dir.join("pid")).unwrap();
        let there = Command::new("kill").args(["-0", pid.trim()]).stderr(Stdio::null()).status().unwrap().success();
        assert!(!there, "this program ends right after, and nobody would be left to end it");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_turned_off_while_it_is_built_is_never_started() {
        let (dir, build) = stand_in("late", "echo > started; cat");
        let script = fs::read_to_string(&build).unwrap();
        fs::write(&build, format!("sleep 0.2\necho > built.now\n{script}").replace("built.now", &dir.join("built").display().to_string())).unwrap();
        drop(Voice::start(build, dir.clone(), true));
        until("the build", || dir.join("built").exists());
        std::thread::sleep(Duration::from_millis(200));
        assert!(!dir.join("started").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
