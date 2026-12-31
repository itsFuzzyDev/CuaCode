//! Notifications, for somebody who is in another app: when one is sent, what it says and how
//! it gets on the screen. What decides is plain functions. `main.rs` sends what comes out.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cuacode_term::markdown::formatted;
use ratatui::style::Style;
use serde_json::{Value, json};

use crate::pill::dots;
use crate::prose;

/// How long there is to answer, or to come back, before one is sent. A turn that goes on by
/// itself within this is not over either.
const GRACE: Duration = Duration::from_secs(1);
/// The same one is not sent twice within this.
const AGAIN: Duration = Duration::from_secs(60);
/// No more than so many in so long, whatever goes on. A script that fails over and over would
/// otherwise have somebody turn all of them off for the terminal.
const MOST: (usize, Duration) = (10, Duration::from_secs(600));
/// About how much of an answer or a question is in one, and of the name of a chat.
const BODY: usize = 140;
const TITLE: usize = 80;
/// The title where the chat has no name, or where that is not to be shown.
const NAMELESS: &str = "Clovi";

// ---- the settings

/// When one kind of them is sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    /// While the terminal is not the window somebody is in.
    #[default]
    Away,
    Always,
    Off,
}

impl When {
    /// The one kept under this name. One that is not known is as good as none.
    fn of(name: &str) -> When {
        [When::Always, When::Off].into_iter().find(|when| when.name() == name).unwrap_or_default()
    }

    fn name(self) -> &'static str {
        match self {
            When::Away => "away",
            When::Always => "always",
            When::Off => "off",
        }
    }

    pub fn said(self) -> &'static str {
        if self == When::Away { "when I'm away" } else { self.name() }
    }

    fn next(self) -> When {
        match self {
            When::Away => When::Always,
            When::Always => When::Off,
            When::Off => When::Away,
        }
    }
}

/// The names of the settings, in the file and on their rows.
pub const DONE: &str = "notify_done";
pub const NEEDS: &str = "notify_needs";
pub const WORDS: &str = "notify_words";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub done: When,
    pub needs: When,
    /// Whether it says what the answer or the question is, and in which chat.
    pub words: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { done: When::Away, needs: When::Away, words: true }
    }
}

impl Settings {
    /// What the settings file says. Anything it does not say is the default.
    pub fn read(file: &Value) -> Settings {
        let when = |key: &str| When::of(file[key].as_str().unwrap_or(""));
        Settings { done: when(DONE), needs: when(NEEDS), words: file[WORDS].as_bool().unwrap_or(true) }
    }

    /// Turn one of them on to its next choice. Returns what to keep under its name.
    pub fn step(&mut self, key: &str) -> Value {
        let when = match key {
            DONE => &mut self.done,
            NEEDS => &mut self.needs,
            _ => {
                self.words = !self.words;
                return json!(self.words);
            }
        };
        *when = when.next();
        json!(when.name())
    }

    /// How they are, in a few words.
    pub fn said(&self) -> &'static str {
        match (self.done, self.needs) {
            (done, needs) if done == needs => done.said(),
            (_, When::Off) => "only when it is done",
            (When::Off, _) => "only when it needs you",
            (When::Always, _) => "when I'm away, always when it is done",
            _ => "when I'm away, always when it needs you",
        }
    }

    fn when(&self, news: &News) -> When {
        if matches!(news, News::Done(_) | News::Failed(_)) { self.done } else { self.needs }
    }
}

// ---- when

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// A turn is over, with its answer.
    Done(String),
    /// A turn failed, with the reason in a few words.
    Failed(String),
    Question(String),
    /// The name of the tool it wants to use.
    Permission(String),
    /// What an agent that this chat has started waits for, and which one.
    Worker(String),
}

/// Whether this is sent now.
fn wanted(news: &News, away: bool, settings: &Settings) -> bool {
    match settings.when(news) {
        When::Away => away,
        When::Always => true,
        When::Off => false,
    }
}

struct Held {
    since: Instant,
    /// The question it is about, and none for a turn that is over.
    ask: Option<String>,
    news: News,
}

/// What there is to tell, until it is told or there is no need to.
#[derive(Default)]
pub struct Notices {
    /// The terminal said that somebody left it. Until it says anything they are taken to be here.
    away: bool,
    held: Vec<Held>,
    /// The last ones that were sent, and when.
    sent: Vec<(Instant, Note)>,
    /// What is to be sent, between two frames.
    pub out: Vec<Note>,
}

impl Notices {
    /// The worker waits for an answer.
    pub fn asked(&mut self, ask: &str, news: News, now: Instant) {
        self.held.push(Held { since: now, ask: Some(ask.to_string()), news });
    }

    /// It has one.
    pub fn answered(&mut self, ask: &str) {
        self.held.retain(|held| held.ask.as_deref() != Some(ask));
    }

    /// The agent waits for no answer any more. The ones it has started can.
    pub fn unasked(&mut self) {
        self.held.retain(|held| held.ask.is_none() || matches!(held.news, News::Worker(_)));
    }

    /// A turn is over, with nothing to tell where somebody stopped it. Only the last one
    /// counts, so what was sent during a turn makes it one notification and not two.
    pub fn ended(&mut self, news: Option<News>, now: Instant) {
        self.held.retain(|held| held.ask.is_some());
        self.held.extend(news.map(|news| Held { since: now, ask: None, news }));
    }

    /// The chat it was about is not the one here now.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    pub fn left(&mut self) {
        self.away = true;
    }

    /// Somebody is back and can see what there is.
    pub fn back(&mut self, settings: &Settings) {
        self.away = false;
        self.held.retain(|held| settings.when(&held.news) == When::Always);
    }

    pub fn waiting(&self) -> bool {
        !self.held.is_empty()
    }

    /// When there is something to decide. `busy` is a turn that runs, or something that was
    /// sent and has not been read or run, and then nothing is over yet.
    pub fn due(&self, busy: bool) -> Option<Instant> {
        self.held.iter().filter(|held| held.ask.is_some() || !busy).map(|held| held.since + GRACE).min()
    }

    /// Decide on what is due. All of it is dealt with, sent or not.
    pub fn look(&mut self, now: Instant, busy: bool, title: &str, settings: &Settings) {
        let due = |held: &mut Held| (held.ask.is_some() || !busy) && held.since + GRACE <= now;
        for held in self.held.extract_if(.., due) {
            if wanted(&held.news, self.away, settings) {
                let note = said(&held.news, title, settings.words);
                self.sent.retain(|(at, _)| now.saturating_duration_since(*at) < MOST.1);
                let again = self.sent.iter().any(|(at, sent)| *sent == note && now.saturating_duration_since(*at) < AGAIN);
                if !again && self.sent.len() < MOST.0 {
                    self.sent.push((now, note.clone()));
                    self.out.push(note);
                }
            }
        }
    }
}

// ---- what it says

/// A notification. Its text comes from a model and from web pages, and `Note::new` is the only
/// way to make one, so there is never anything in it that a terminal acts on.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    title: String,
    body: String,
}

impl Note {
    fn new(title: &str, body: &str) -> Note {
        // Counted as well as measured: characters that take no room could go on for ever.
        let short = |text: &str, room: usize| dots(&clean(text).chars().take(4 * room).collect::<String>(), room);
        let title = short(title, TITLE);
        Note { title: if title.is_empty() { NAMELESS.into() } else { title }, body: short(body, BODY) }
    }

    /// The one the settings send.
    pub fn test() -> Note {
        Note::new(NAMELESS, "This is a test")
    }
}

/// One line without control characters, escape and what ends a sequence among them. The ones
/// that turn the direction of the words around go too, or it could be read as something else.
fn clean(text: &str) -> String {
    let space = |c: char| if c.is_whitespace() { ' ' } else { c };
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let kept: String = text.chars().map(space).filter(|&c| !c.is_control() && !turns(c)).collect();
    kept.split(' ').filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// What there is to say about this in the chat with this name. Without `words` it says neither
/// what it is about nor which chat it is.
fn said(news: &News, title: &str, words: bool) -> Note {
    let body = match news {
        News::Done(_) if !words => "Done".into(),
        News::Failed(_) if !words => "It stopped".into(),
        _ if !words => "Needs you".into(),
        News::Done(answer) => Some(opening(answer)).filter(|line| !line.is_empty()).unwrap_or("Done".into()),
        News::Failed(why) if clean(why).is_empty() => "It stopped".into(),
        News::Failed(why) => format!("It stopped: {why}"),
        News::Question(question) if clean(question).is_empty() => "Needs you".into(),
        News::Question(asks) | News::Worker(asks) => asks.clone(),
        News::Permission(tool) => format!("It wants to use {tool}"),
    };
    Note::new(if words { title } else { NAMELESS }, &body)
}

/// The first line of an answer that has words in it, as the chat would draw it.
fn opening(answer: &str) -> String {
    // As wide as a table can want to be, so that nothing in one is cut.
    let lines = formatted(&prose::plain(answer, &prose::refs(answer)), Style::new(), 4 * BODY);
    // A link is only its words, also on a screen that writes out where it goes.
    let mut texts = lines.into_iter().map(|runs| {
        let (runs, urls) = prose::linked(runs);
        let address = |text: &str, url: &Option<String>| url.is_some() && text.starts_with(" (");
        runs.iter().zip(&urls).filter(|((text, _), url)| !address(text, url)).map(|((text, _), _)| text.as_str()).collect::<String>()
    });
    let line = texts.find(|text| text.contains(char::is_alphanumeric)).unwrap_or_default();
    // The mark of a list or of a quote.
    line.trim_start_matches([' ', '•', '☐', '☑', '│']).to_string()
}

// ---- how

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The terminal shows it: `ESC ] 777 ; notify ; TITLE ; BODY BEL`.
    Titled,
    /// iTerm2 does: `ESC ] 9 ; TITLE: BODY BEL`.
    Plain,
    /// The Mac shows it.
    Mac,
    Nowhere,
}

/// How one is shown from here. `local` is a chat on this computer.
pub fn way(local: bool) -> Way {
    ways(|name| std::env::var(name).unwrap_or_default().to_lowercase(), cfg!(target_os = "macos"), local)
}

/// The terminals known to show them are named, as in `picture::drawn_here`. tmux keeps what it
/// does not know to itself. Over ssh the Mac this runs on is not the one somebody is at.
fn ways(var: impl Fn(&str) -> String, mac: bool, local: bool) -> Way {
    let (term, program) = (var("TERM"), var("TERM_PROGRAM"));
    let tmux = !var("TMUX").is_empty() || term.starts_with("tmux") || term.starts_with("screen");
    let titled = ["ghostty", "wezterm"].contains(&program.as_str())
        || ["ghostty", "kitty", "wezterm"].iter().any(|name| term.contains(name))
        // Kitty does not name its program, so with a name it is another one, started from kitty.
        || (program.is_empty() && !var("KITTY_WINDOW_ID").is_empty());
    let ssh = ["SSH_TTY", "SSH_CONNECTION"].iter().any(|name| !var(name).is_empty());
    if !tmux && program == "iterm.app" {
        Way::Plain
    } else if !tmux && titled {
        Way::Titled
    } else if mac && local && !ssh {
        Way::Mac
    } else {
        Way::Nowhere
    }
}

/// What the terminal is sent, where it is the terminal that shows it.
fn sequence(way: Way, note: &Note) -> Option<String> {
    // What is between two of these is one part of the sequence.
    let (title, body) = (note.title.replace(';', ","), &note.body);
    match way {
        Way::Titled => Some(format!("\u{1b}]777;notify;{title};{body}\u{7}")),
        Way::Plain => Some(format!("\u{1b}]9;{title}: {body}\u{7}")),
        Way::Mac | Way::Nowhere => None,
    }
}

/// The script is always this one. The words are its arguments and never a part of it.
const SCRIPT: [&str; 7] = ["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)", "-e", "end run", "--"];

fn script(note: &Note) -> Command {
    let mut run = Command::new("/usr/bin/osascript");
    run.args(SCRIPT).args([&note.title, &note.body]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    run
}

/// Show one. What comes back is for the terminal, to be written between two frames.
pub fn send(way: Way, note: &Note) -> Option<String> {
    if way == Way::Mac {
        let mut run = script(note);
        std::thread::spawn(move || run.status());
    }
    sequence(way, note)
}

/// What to say once a test was sent this way.
pub fn tested(way: Way) -> &'static str {
    match way {
        Way::Titled => "Sent. Nothing there? Allow this terminal in the system's notification settings",
        Way::Plain => "Sent. Nothing there? Allow iTerm in the Mac's System Settings, Notifications",
        Way::Mac => "Sent",
        Way::Nowhere => "Not sent. Notifications do not work here",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWAY: Settings = Settings { done: When::Away, needs: When::Away, words: true };

    fn done() -> Option<News> {
        Some(News::Done("All good.".into()))
    }

    /// How many have come out by this many milliseconds after `at`.
    fn sent(notices: &mut Notices, at: Instant, after: u64, busy: bool, settings: &Settings) -> usize {
        notices.look(at + Duration::from_millis(after), busy, "Chat", settings);
        std::mem::take(&mut notices.out).len()
    }

    #[test]
    fn there_are_never_very_many() {
        let (start, settings) = (Instant::now(), Settings::default());
        let mut notices = Notices::default();
        notices.left();
        let mut tell = |at: u64, news: News| {
            let now = start + Duration::from_secs(at);
            notices.ended(Some(news), now);
            notices.look(now + GRACE, false, "Chat", &settings);
            std::mem::take(&mut notices.out).len()
        };
        // The same failure every five seconds for an hour.
        let sent: usize = (0..720).map(|n| tell(5 * n, News::Failed("no answer".into()))).sum();
        assert!((50..=60).contains(&sent), "one a minute at the most: {sent}");
        // Another one every second for ten minutes, after a quiet while.
        let sent: usize = (0..599).map(|n| tell(9000 + n, News::Done(format!("answer {n}")))).sum();
        assert_eq!(sent, MOST.0);
        // And then there are some again.
        assert_eq!(tell(12000, News::Done("the last one".into())), 1);
    }

    #[test]
    fn each_kind_is_sent_when_its_setting_says() {
        let (done, needs) = ([News::Done(String::new()), News::Failed(String::new())], [News::Question(String::new()), News::Permission(String::new())]);
        for (when, here, away) in [(When::Away, false, true), (When::Always, true, true), (When::Off, false, false)] {
            // The other one is set to something else, and does not matter.
            let other = if when == When::Off { When::Always } else { When::Off };
            for news in &done {
                let set = Settings { done: when, needs: other, words: true };
                assert_eq!((wanted(news, false, &set), wanted(news, true, &set)), (here, away));
            }
            for news in &needs {
                let set = Settings { done: other, needs: when, words: true };
                assert_eq!((wanted(news, false, &set), wanted(news, true, &set)), (here, away));
            }
        }
    }

    #[test]
    fn a_turn_that_is_over_is_told_once() {
        let at = Instant::now();
        let mut notices = Notices::default();
        notices.left();
        notices.ended(done(), at);
        assert_eq!(notices.due(false), Some(at + GRACE));
        assert_eq!(sent(&mut notices, at, 500, false, &AWAY), 0, "it can still go on by itself");
        assert_eq!(sent(&mut notices, at, 1000, false, &AWAY), 1);
        assert_eq!(sent(&mut notices, at, 9000, false, &AWAY), 0);
        assert!(notices.due(false).is_none() && !notices.waiting());
    }

    #[test]
    fn nothing_is_over_while_something_that_was_sent_waits() {
        let at = Instant::now();
        let mut notices = Notices::default();
        notices.left();
        notices.ended(done(), at);
        assert_eq!(notices.due(true), None, "nothing to wake up for");
        assert_eq!(sent(&mut notices, at, 5000, true, &AWAY), 0);
        // The next turn is over too, and that is one for both.
        notices.ended(done(), at);
        assert_eq!(sent(&mut notices, at, 5000, false, &AWAY), 1);
        // One that was stopped takes what was held with it.
        notices.ended(done(), at);
        notices.ended(None, at);
        assert_eq!(sent(&mut notices, at, 5000, false, &AWAY), 0);
    }

    #[test]
    fn nobody_is_told_what_they_can_see() {
        let at = Instant::now();
        let mut notices = Notices::default();
        // The terminal has said nothing yet.
        notices.ended(done(), at);
        assert_eq!(sent(&mut notices, at, 1000, false, &AWAY), 0);
        // Back before it was sent, also when they left again.
        notices.left();
        notices.ended(done(), at);
        notices.asked("a", News::Question("Which?".into()), at);
        notices.back(&AWAY);
        notices.left();
        assert_eq!(sent(&mut notices, at, 1000, false, &AWAY), 0);
        // Always is always.
        let always = Settings { done: When::Always, needs: When::Always, words: true };
        notices.ended(done(), at);
        notices.asked("a", News::Question("Which?".into()), at);
        notices.back(&always);
        assert_eq!(sent(&mut notices, at, 1000, false, &always), 2);
    }

    #[test]
    fn a_question_is_told_once_unless_it_is_answered_first() {
        let at = Instant::now();
        let mut notices = Notices::default();
        notices.left();
        notices.asked("a", News::Question("Which?".into()), at);
        notices.asked("b", News::Permission("shell".into()), at);
        notices.answered("a");
        // The turn it belongs to runs, which is no reason to wait.
        assert_eq!(notices.due(true), Some(at + GRACE));
        assert_eq!(sent(&mut notices, at, 900, true, &AWAY), 0);
        assert_eq!(sent(&mut notices, at, 1000, true, &AWAY), 1);
        assert_eq!(sent(&mut notices, at, 9000, true, &AWAY), 0);
        notices.asked("c", News::Permission("shell".into()), at);
        notices.unasked();
        assert_eq!(sent(&mut notices, at, 9000, true, &AWAY), 0);
    }

    #[test]
    fn it_says_what_it_is_about_or_only_that_there_is_something() {
        let read = |news: News, words| {
            let note = said(&news, " Fix the build ", words);
            (note.title, note.body)
        };
        for (news, whole, short) in [
            (News::Done("\n\n---\n\n## All **three** pass\nMore".into()), "All three pass", "Done"),
            (News::Done("...\n".into()), "Done", "Done"),
            (News::Failed("Rate limited".into()), "It stopped: Rate limited", "It stopped"),
            (News::Failed(String::new()), "It stopped", "It stopped"),
            (News::Question("Which one,\nA or B?".into()), "Which one, A or B?", "Needs you"),
            (News::Permission("shell".into()), "It wants to use shell", "Needs you"),
        ] {
            assert_eq!(read(news.clone(), true), ("Fix the build".into(), whole.into()));
            assert_eq!(read(news, false), ("Clovi".into(), short.into()), "the name of the chat says what it is about too");
        }
        assert_eq!(said(&News::Permission("shell".into()), "", true).title, "Clovi");
    }

    #[test]
    fn the_first_words_of_an_answer_are_without_markdown() {
        for (answer, line) in [
            ("**Done.** See [the log](https://a.b/c) and `x.rs`.", "Done. See the log and x.rs."),
            ("- [x] _first_\n- second", "first"),
            ("> * quoted", "quoted"),
            ("1. one", "1. one"),
            ("```sh\nls -la\n```\nThat.", "ls -la"),
            ("***\n| A | B |\n|---|---|\n| 1 | 2 |", "A │ B"),
            ("🎉\n\n$5 is left", "$5 is left"),
            ("すべて完了", "すべて完了"),
            ("", ""),
        ] {
            assert_eq!(clean(&opening(answer)), line, "{answer}");
        }
        let long = said(&News::Done("word ".repeat(100)), "name ".repeat(100).as_str(), true);
        assert!((120..=BODY).contains(&long.body.chars().count()) && long.body.starts_with("word word"), "{}", long.body);
        assert!(long.title.chars().count() <= TITLE);
        // What takes no room has an end as well.
        assert!(said(&News::Question("\u{200b}".repeat(100_000)), "", true).body.chars().count() <= 4 * BODY);
    }

    #[test]
    fn nothing_in_the_words_ends_the_sequence_or_starts_another() {
        let nasty = "a\u{1b}\\b\u{7}c\u{9c}d\u{1b}]52;c;aGk=\u{7}\r\ne\u{0}\u{7f}\u{85}\u{2028}f\u{9d}g\u{202e};h";
        for way in [Way::Titled, Way::Plain] {
            for news in [News::Done(nasty.into()), News::Failed(nasty.into()), News::Question(nasty.into()), News::Permission(nasty.into())] {
                let out = sequence(way, &said(&news, nasty, true)).unwrap();
                let inside = out.strip_prefix("\u{1b}]").and_then(|rest| rest.strip_suffix('\u{7}')).unwrap();
                assert!(!inside.contains(char::is_control) && !inside.contains(['\u{2028}', '\u{202e}']), "{out:?}");
            }
        }
        // A semicolon in the name would make the rest of it the body.
        let note = said(&News::Question("one; two".into()), "a;b", true);
        assert_eq!(sequence(Way::Titled, &note).unwrap(), "\u{1b}]777;notify;a,b;one; two\u{7}");
        assert_eq!(sequence(Way::Plain, &note).unwrap(), "\u{1b}]9;a,b: one; two\u{7}");
        assert_eq!((sequence(Way::Mac, &note), sequence(Way::Nowhere, &note)), (None, None));
    }

    #[test]
    fn the_script_is_the_same_whatever_the_words_are() {
        // Only looked at. Run, it would show one.
        let note = Note::new("-e beep", "\" & (do shell script \"id\") & \"\u{0}");
        let run = script(&note);
        let args: Vec<&str> = run.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(run.get_program(), "/usr/bin/osascript");
        assert_eq!(args[..7], SCRIPT);
        assert_eq!(args[7..], ["-e beep", "\" & (do shell script \"id\") & \""]);
    }

    #[test]
    fn each_terminal_is_told_in_its_own_way() {
        let of = |vars: &[(&str, &str)], mac, local| ways(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()).unwrap_or_default(), mac, local);
        for vars in [
            &[("TERM_PROGRAM", "ghostty"), ("TERM", "xterm-256color")][..],
            &[("TERM", "xterm-ghostty"), ("SSH_TTY", "/dev/pts/1")],
            &[("TERM", "xterm-kitty")],
            &[("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "1")],
            &[("TERM_PROGRAM", "wezterm")],
        ] {
            assert_eq!(of(vars, true, true), Way::Titled, "{vars:?}");
            assert_eq!(of(vars, false, false), Way::Titled, "{vars:?}");
        }
        assert_eq!(of(&[("TERM_PROGRAM", "iterm.app")], true, false), Way::Plain);
        for vars in [
            &[("TERM_PROGRAM", "ghostty"), ("TMUX", "/tmp/tmux,1,0")][..],
            &[("TERM_PROGRAM", "iterm.app"), ("TERM", "screen-256color")],
            &[("TERM_PROGRAM", "tmux"), ("TERM", "tmux-256color")],
            &[("TERM_PROGRAM", "apple_terminal")],
            &[("TERM_PROGRAM", "vscode"), ("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "1")],
            &[],
        ] {
            assert_eq!(of(vars, true, true), Way::Mac, "{vars:?}");
            assert_eq!((of(vars, true, false), of(vars, false, true)), (Way::Nowhere, Way::Nowhere), "{vars:?}");
        }
        assert_eq!(of(&[("TERM_PROGRAM", "apple_terminal"), ("SSH_CONNECTION", "1 2 3 4")], true, true), Way::Nowhere);
    }

    #[test]
    fn the_settings_go_round_and_are_read_back() {
        let mut set = Settings::read(&json!({}));
        assert_eq!(set, AWAY, "a file from before there were any");
        assert_eq!(Settings::read(&json!({ DONE: "sometimes", NEEDS: 3, WORDS: "no" })), AWAY);
        let mut file = json!({});
        for (key, kept) in [(DONE, json!("always")), (DONE, json!("off")), (DONE, json!("away")), (NEEDS, json!("always")), (WORDS, json!(false)), (WORDS, json!(true)), (WORDS, json!(false))] {
            file[key] = set.step(key);
            assert_eq!(file[key], kept);
            assert_eq!(Settings::read(&file), set);
        }
        assert_eq!(set, Settings { done: When::Away, needs: When::Always, words: false });
        // Each way they can be reads differently from the ones next to it.
        let all = [When::Away, When::Always, When::Off];
        for (done, needs) in all.into_iter().flat_map(|a| all.map(|b| (a, b))) {
            let said = Settings { done, needs, words: true }.said();
            assert_eq!(done == needs, said == done.said(), "{said}");
        }
    }
}
