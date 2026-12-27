//! A call in words: its name, the document behind it, and what a permission shows
//! before it asks.

use cuacode::code::Fence;
use cuacode::session;
use cuacode::transcript::{describe_args, is_bulky};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::ink;
use crate::markdown::code_line;
use crate::text::{Run, columns, runs_width, untabbed, wrap_plain};

/// A call opened in full.
///
/// The row says what a call cost and one line of what came back; this is the
/// document the worker keeps of it, on the records rather than on the wire, which
/// is why opening one is a round trip.
pub struct Opened {
    pub title: String,
    pub lines: Vec<Line<'static>>,
    pub scroll: u16,
}

/// How long a path may draw before its middle is dropped. A path that fits is
/// left whole, which is what keeps a file in this project reading as `src/view.rs`:
/// where it is, in full, because it is short enough to say.
pub const PATH_MAX: usize = 40;

/// The verb of a call -- what a row *did* -- in the one place its voice is written.
///
/// The accent means one thing in this file, a verb (`CONTRACT.md` section 1), and
/// the bold is the second half of the same sentence: the verb is the one word a row
/// is about. Nothing else on the page is bold, so a call is the only row that
/// shouts, and it shouts one word.
pub fn verb_style() -> Style {
    Style::new().fg(ink::call()).add_modifier(Modifier::BOLD)
}

/// A call's head line, in the shape a call has: `write(src/main.rs)`,
/// `shell(date)`.
///
/// The row's own summary is one `key=value` and it is clipped to forty characters,
/// which leaves the reader guessing at what is actually being run. The call itself
/// is on the row, so the head names what the call did -- the action, when the tool
/// has one, which is why `file(action=write)` reads as `write(...)` -- and puts
/// the whole of the argument that says what it was into the brackets. Nothing is
/// cut: the head wraps like any other row rather than ending in an ellipsis, and
/// the argument it names is the whole of what the call is.
pub fn call_head(name: &str, args: &str, call: &Value) -> String {
    match call_name(name, args, call) {
        (verb, Some(hint)) => format!("{verb}({hint})"),
        (verb, None) => verb,
    }
}

/// A call's name in its two parts: the verb -- what it did -- and the argument
/// that says what it did it to, which is nothing when the verb is all there is.
///
/// Two parts rather than one string because a call's head is drawn in two
/// colours: the verb says a row is a call, and the argument is the thing being
/// called on. `call_head` is the same two parts written as one line, for the
/// places that only have room for one.
pub fn call_name(name: &str, args: &str, call: &Value) -> (String, Option<String>) {
    let verb = call
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or(name)
        .to_string();
    // The action is already the verb in the head, so its value is not said again
    // in the brackets: `file(action=write)` is `write(path)`, and a call whose
    // action is all it has -- `todo(action=plan)` -- is just `plan`.
    let key = summary_key(args);
    let hint = if key.is_empty() {
        None
    } else {
        // Nothing picked, or picked from something that was not an object: the
        // summary is all there is, and it is still better than the bare name.
        call.get(key)
            .and_then(Value::as_str)
            .or_else(|| (!args.is_empty()).then_some(args))
    };
    let hint = hint
        .map(|h| h.lines().next().unwrap_or_default().to_string())
        .map(|h| if is_path(&h) { short_path(&h) } else { h })
        .filter(|h| !h.is_empty());
    (verb, hint)
}

/// The key a call's own one-line summary picked, which is the shared rule for
/// what says what a call was about. It is the head that carries that key's value,
/// so the detail under the head leaves it out rather than saying it twice.
pub fn summary_key(args: &str) -> &str {
    match args.split('=').next().unwrap_or_default() {
        // The action is the verb in the head, so it names no argument there.
        "action" => "",
        key => key,
    }
}

/// Whether a string is a path rather than prose: one that starts at the root or
/// at home -- or, on Windows, at a drive -- and has no space in it. A command
/// that happens to contain a slash is not one, and is left as it was written.
pub fn is_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    // A drive is a letter and a colon. Any second colon - `12:30` - is prose.
    let drive = cfg!(windows) && bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let rooted = matches!(text.chars().next(), Some('/') | Some('~')) || drive;
    rooted && !text.contains(char::is_whitespace)
}

/// A path as a row has room for it: relative to the directory this conversation
/// is in, `~` for home, and the middle of a long one dropped between its first
/// part and its last two.
///
/// The least informative part of a path is all of it but the end: someone reading
/// `write(~/.cuacode/sessions/20260917-172453-ea54/notebook/SESSION_BREAKDOWN.md)`
/// is looking for the file, and the directories on the way there are a wall of
/// grey that in a list is cut off at the edge anyway -- which is how a row came to
/// say `write(~/sessions/2026` and never name anything at all.
///
/// Nothing is lost: what a call was run with is in full in its panel, one
/// keypress away, and that is the copy with the room for it.
pub fn short_path(path: &str) -> String {
    let home = cuacode::home_dir().map(|p| p.display().to_string());
    let short = if let Some(rest) = inside(path, &session::working_dir()) {
        rest
    } else if let Some(rest) = home.as_deref().and_then(|home| inside(path, home)) {
        format!("~/{rest}")
    } else {
        path.to_string()
    };
    let parts: Vec<&str> = short.split('/').collect();
    // A path that fits is left whole, and one with nowhere to cut is not cut: the
    // answer to a long path is not a shorter lie about where the file is.
    if short.chars().count() <= PATH_MAX || parts.len() <= 4 {
        return short;
    }
    // Where it is, in the shape of a path still: the root or the home above it,
    // then the gap, then the last two -- the file, and the folder holding it.
    let head = if short.starts_with('/') { "" } else { parts[0] };
    format!(
        "{head}/\u{2026}/{}/{}",
        parts[parts.len() - 2],
        parts[parts.len() - 1]
    )
}

/// What is left of a path below a directory, or nothing when it is not below it.
/// Empty rather than a prefix of nothing: a path that *is* the directory has no
/// shorter name, and one that merely starts with the same letters is somewhere
/// else entirely.
pub fn inside(path: &str, root: &str) -> Option<String> {
    if root.is_empty() {
        return None;
    }
    let rest = path.strip_prefix(root)?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let rest = rest.trim_start_matches('/');
    (!rest.is_empty()).then(|| rest.to_string())
}

/// A call's argument as the two things it is when it names a path: the way there
/// and the file at the end of it. The file is what a reader is looking for, so it
/// is drawn in the row's own colour and the directories behind it are drawn in
/// `faint`, which is one rung quieter rather than a second colour.
///
/// One run for everything that is not one word with a slash in it: a command, a
/// flag, a number. A command is text with a meaning of its own, and splitting it
/// at its last slash would say `ls -la /var/` and `log` were two things.
pub fn arg_runs(hint: &str, colour: Color) -> Vec<Run> {
    let one_word = !hint.contains(char::is_whitespace) && !hint.ends_with('/');
    match one_word.then(|| hint.rfind('/')).flatten() {
        Some(at) if at + 1 < hint.len() => vec![
            (hint[..=at].to_string(), Style::new().fg(ink::faint())),
            (hint[at + 1..].to_string(), Style::new().fg(colour)),
        ],
        _ => vec![(hint.to_string(), Style::new().fg(colour))],
    }
}

/// The summary without the pair the head above it already carries.
///
/// A row's head names what a call was on -- `write(~/.cuacode/x.md)` -- and the
/// summary the worker sent repeats it, because the summary does not know what the
/// head had room for. Reading `created \u{b7} path ~/.cuacode/x.md \u{b7} written
/// 7977` under a head that says the path is reading it twice. The list behind
/// ctrl-o puts the same summary beside the same head, so it is left out there too.
pub fn call_result(args: &str, summary: &str) -> String {
    let key = summary_key(args);
    if key.is_empty() {
        return summary.to_string();
    }
    let said = format!("{key} ");
    summary
        .split(" \u{b7} ")
        // The directory a call ran in is the header's business, and the panel has
        // the whole result object: on a row it is the longest part of the line and
        // the least worth a column of it, and a path long enough to wrap turns one
        // row into two that read like separate results.
        .filter(|part| !part.starts_with(&said) && !part.trim_start().starts_with("cwd "))
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

/// One side of a call -- what it was run with, or what came back -- as the lines
/// a detail shows them in.
///
/// The action is the verb in the title and is never drawn here, and `skip` is what
/// the other side has already said. What is left is the input the row itself never
/// had room for: a file's content, the edits to apply, a command's output.
///
/// The one-line facts come first and the boxes after them: a path under a wall of
/// its own code reads as a caption at the bottom of the page, and the document is
/// what the panel was opened for.
pub fn fields(value: &Value, skip: &[&str], room: usize) -> Vec<Vec<Run>> {
    let Value::Object(map) = value else {
        return value_lines(value, 0, room);
    };
    let (mut said, mut shown) = (Vec::new(), Vec::new());
    for (key, value) in map {
        if key == "action" || skip.contains(&key.as_str()) || value.as_str() == Some("") {
            continue;
        }
        if document(key, value) {
            shown.extend(pair(key, value, 0, room));
        } else {
            said.extend(pair(key, value, 0, room));
        }
    }
    said.extend(shown);
    said
}

/// Whether a key's value is a document, which is the one thing a box is for. The
/// list is the row's own (`transcript::is_bulky`), so a body cannot be a document
/// in its row and a measurement in its panel.
pub fn document(key: &str, value: &Value) -> bool {
    is_bulky(key) && matches!(value, Value::String(_))
}

/// One key and its value as the lines they take: on the key's line when it is a
/// fact, in a box of its own when it is a document, under it when it is a list or
/// an object.
pub fn pair(key: &str, value: &Value, indent: usize, room: usize) -> Vec<Vec<Run>> {
    let pad = " ".repeat(indent);
    let name = Style::new().fg(ink::branch());
    let code = Style::new().fg(ink::code());
    match value {
        // A flag that is off is the default and a command that exited zero has
        // nothing to report, so neither earns a line. The row's own `phrase` drops
        // the same two, which is what keeps `truncated  false` off every file that
        // was not cut short.
        Value::Bool(false) => return Vec::new(),
        Value::Number(n) if matches!(key, "code" | "exit_code") && n.as_i64() == Some(0) => {
            return Vec::new();
        }
        _ => {}
    }
    match value {
        // What a call changed comes back as a unified diff, and a diff is read by
        // its colours: a line that went is red, a line that came is green. The
        // one block whose lines are not all drawn in the same colour.
        Value::String(s) if key == "diff" => diff_block(s, room, indent),
        // A document is a box and never a bare line: a file's content, an edit's
        // old and new. `key  value` beside a boxed copy of the same kind of thing
        // is two shapes for one idea, and a one-line document is still a document.
        Value::String(s) if s.contains('\n') || is_bulky(key) => {
            let lines = document_lines(s);
            if lines.is_empty() {
                return Vec::new();
            }
            let title = format!("{key}, {}", lines_n(lines.len()));
            code_block(&title, &lines, room, indent)
        }
        _ => match one_line(value) {
            Some(text) => vec![vec![(format!("{pad}{key}  "), name), (text, code)]],
            None => {
                let mut out = vec![vec![(format!("{pad}{key}"), name)]];
                out.extend(value_lines(value, indent + 2, room));
                out
            }
        },
    }
}

/// A document's own lines, with any trailing blank ones dropped: a file that ends
/// in a newline must not end in a line of box.
pub fn document_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `3 lines`, or `1 line`, which a box's edge says about what it holds.
pub fn lines_n(n: usize) -> String {
    if n == 1 {
        "1 line".to_string()
    } else {
        format!("{n} lines")
    }
}

/// One line of a block: the number in its gutter, if it has one, and the runs it
/// draws in.
pub type Body = (Option<usize>, Vec<Run>);

/// A titled block: one quiet row saying what it is and how much of it there is,
/// then the lines themselves.
///
/// `CONTRACT.md` section 4 draws no borders, so the block has no frame and no
/// edge: its title row and the gutter are what say where it begins, and a code
/// line's own indentation is the block's left edge. A body that carries numbers
/// gets them in the gutter with two spaces after them, not a rule: a vertical mark
/// belongs to the composer's rail and to nothing else.
///
/// Nothing is clipped. A line that runs past the room wraps under its own gutter,
/// because the point of showing a call's input is to read it.
pub fn framed(title: &str, body: &[Body], room: usize, indent: usize) -> Vec<Vec<Run>> {
    let pad = " ".repeat(indent);
    let room = room.saturating_sub(indent).max(1);
    let line_no = Style::new().fg(ink::faint());
    // The gutter is as wide as the longest number in it, and two columns wider for
    // the gap after it.
    let digits = body
        .iter()
        .filter_map(|(n, _)| *n)
        .max()
        .map_or(0, |n| n.to_string().len());
    let gutter = if digits == 0 { 0 } else { digits + 2 };
    let mut out = vec![vec![(
        format!("{pad}{title}"),
        Style::new().fg(ink::faint()),
    )]];
    for (number, runs) in body {
        // Wrapped here rather than left to the row, so every line of the block keeps
        // the gutter. Only the first part carries the number: a continuation is the
        // same line of the file, and numbering it again would say it was another one.
        for (k, part) in wrap_plain(runs, room.saturating_sub(gutter).max(1))
            .into_iter()
            .enumerate()
        {
            let head = match (number, k) {
                (Some(n), 0) => format!("{n:>digits$}  "),
                _ => " ".repeat(gutter),
            };
            let mut line = vec![(pad.clone(), Style::new()), (head, line_no)];
            line.extend(part);
            out.push(line);
        }
    }
    out
}

/// A document as the lines of a box, each in the colours a line of code reads in,
/// numbered from one unless the text carries its own numbers.
///
/// The file tool answers a read with `7\tcode` on every line, and those digits are
/// not the file: they are its offset, and drawing them as part of the line puts
/// the number in the file's own colour and loses the column they were meant to
/// hold. They are taken out here and handed to the gutter.
pub fn body_of(lines: &[String]) -> Vec<Body> {
    // The whole block has to agree before the numbers are believed: a file of
    // tab-separated columns starting with one is not the file tool's answer, and
    // eating its first column would be worse than drawing a number it had.
    let numbered: Vec<Option<(&str, &str)>> = lines
        .iter()
        .map(|line| {
            line.split_once('\t').filter(|(n, _)| {
                !n.is_empty() && n.len() <= 6 && n.chars().all(|c| c.is_ascii_digit())
            })
        })
        .collect();
    let counts = numbered.iter().all(Option::is_some)
        && numbered.windows(2).all(|w| match (w[0], w[1]) {
            (Some((a, _)), Some((b, _))) => a
                .parse::<usize>()
                .ok()
                .zip(b.parse::<usize>().ok())
                .is_some_and(|(a, b)| b == a + 1),
            _ => false,
        });
    // A document here has no language to be read by, so its box is read by the
    // generic shapes -- but still as one block, so a `/*` left open on a line keeps
    // colouring the lines under it.
    let mut fence = Fence::default();
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| match numbered[i].filter(|_| counts) {
            Some((n, text)) => (
                n.parse::<usize>().ok(),
                code_line(&untabbed(text), &mut fence, Style::new().fg(ink::code())),
            ),
            None => (
                Some(i + 1),
                code_line(&untabbed(line), &mut fence, Style::new().fg(ink::code())),
            ),
        })
        .collect()
}

/// A block of code: the box above, in the colours a line of code reads in.
pub fn code_block(title: &str, lines: &[String], room: usize, indent: usize) -> Vec<Vec<Run>> {
    framed(title, &body_of(lines), room, indent)
}

/// What a call changed, as a diff is read: the line that went in the colour of a
/// failure, the line that came in the colour of a thing that is done, which is
/// what those two lines are.
///
/// The file names and the hunk markers are dim, because they say what the change
/// is against rather than being the change, and the lines kept only for context
/// are fainter still. The two colours are the point.
pub fn diff_block(text: &str, room: usize, indent: usize) -> Vec<Vec<Run>> {
    let lines = document_lines(text);
    if lines.is_empty() {
        return Vec::new();
    }
    // A diff is not numbered: its line numbers are the hunk header's, and a gutter
    // counting the block would be a second set saying something else.
    let body: Vec<Body> = lines
        .iter()
        .map(|line| {
            (
                None,
                vec![(untabbed(line), Style::new().fg(diff_ink(line)))],
            )
        })
        .collect();
    framed(
        &format!("diff, {}", lines_n(lines.len())),
        &body,
        room,
        indent,
    )
}

/// The colour of one line of a unified diff, from the marker it leads with.
pub fn diff_ink(line: &str) -> Color {
    if line.starts_with("---") || line.starts_with("+++") || line.starts_with("@@") {
        ink::dim()
    } else if line.starts_with('-') {
        ink::failed()
    } else if line.starts_with('+') {
        ink::done()
    } else {
        ink::faint()
    }
}

/// A value that belongs on its key's own line: a short string, a number, a bool,
/// null. `None` for the three that are a block of their own.
pub fn one_line(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.contains('\n') => Some(s.clone()),
        Value::String(_) | Value::Array(_) | Value::Object(_) => None,
        other => Some(other.to_string()),
    }
}

/// One value as the lines a detail draws it in: a string is the lines it has, in
/// the code colour; an object is its keys and an array its items; a scalar is
/// itself.
///
/// Never JSON. A file's content escaped onto one line, with `\n` where the breaks
/// were, is the document this whole path exists to read, and pretty-printing only
/// makes it longer.
pub fn value_lines(value: &Value, indent: usize, room: usize) -> Vec<Vec<Run>> {
    let pad = " ".repeat(indent);
    let mark = Style::new().fg(ink::branch());
    let code = Style::new().fg(ink::code());
    match value {
        Value::String(s) => s
            .split('\n')
            .map(|line| vec![(format!("{pad}{line}"), code)])
            .collect(),
        Value::Array(items) if items.is_empty() => vec![vec![(format!("{pad}[]"), mark)]],
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                match one_line(item) {
                    Some(text) => out.push(vec![(format!("{pad}- {text}"), code)]),
                    None => {
                        out.push(vec![(format!("{pad}-"), mark)]);
                        out.extend(value_lines(item, indent + 2, room));
                    }
                }
            }
            out
        }
        Value::Object(map) => map
            .iter()
            .flat_map(|(k, v)| pair(k, v, indent, room))
            .collect(),
        other => vec![vec![(format!("{pad}{other}"), code)]],
    }
}

/// A call in full, as the worker keeps it: the arguments and the result, past the
/// summary a row carries.
///
/// The title carries the index the worker found it by and how many calls there are,
/// because that index is what a reader following a run would ask for next. `room`
/// is how wide the box it lands in is, which a code block is sized to; the lines
/// are wrapped by `wrap_lines` to the same width, so scrolling counts what is on
/// the screen.
///
/// The path the title carries is not drawn again under it: the panel is what the
/// title had no room for.
pub fn call_detail(data: &Value, room: usize) -> Opened {
    let name = data.get("name").and_then(Value::as_str).unwrap_or("?");
    let index = data.get("index").and_then(Value::as_i64).unwrap_or(-1);
    let total = data.get("total").and_then(Value::as_i64).unwrap_or(0);
    let args = data.get("args").cloned().unwrap_or(Value::Null);
    // The row's own head, so a panel and the row it was opened from say the same
    // thing about what the call was run on.
    let title = format!(
        "{} #{index} of {total}",
        call_head(name, &describe_args(&args), &args)
    );
    // A call the records no longer hold -- the run was rewound away -- says so
    // rather than showing another call's arguments.
    if let Some(why) = data.get("unavailable").and_then(Value::as_str) {
        return Opened {
            title,
            lines: vec![Line::from(why.to_string())],
            scroll: 0,
        };
    }
    let result = data.get("result").map(unwrap_result);
    // A document appears once, under the label that owns it. The path is the
    // title's, and a diff is the coloured copy of the very edits the arguments
    // spell out in prose, so the diff owns them where there is one.
    let mut skip = vec!["path"];
    if result.is_some_and(|r| r.get("diff").is_some()) {
        skip.extend(["content", "edits"]);
    }
    let mut lines = Vec::new();
    section(&mut lines, "args", fields(&args, &skip, room));
    if let Some(result) = result {
        // The wrapper every tool answers one level down is not a fact, the path is
        // the title's, and a document's line count is the box's own title. What is
        // left is what the call did.
        let result_skip = if document("content", result.get("content").unwrap_or(&Value::Null)) {
            vec!["path", "lines"]
        } else {
            vec!["path"]
        };
        section(&mut lines, "result", fields(result, &result_skip, room));
    }
    Opened {
        title,
        lines,
        scroll: 0,
    }
}

/// The same call, built from the row rather than from the worker.
///
/// The wire carries a call's arguments whole, so opening one can say what it was
/// run with at once, before the worker has been asked for its own record. It is
/// also the whole panel for a replay, where there is no worker to ask at all.
/// The result is the row's summary here and the worker's document when it lands.
pub fn call_from_row(
    name: &str,
    args: &str,
    call: &Value,
    result: Option<&str>,
    room: usize,
) -> Opened {
    let mut lines = Vec::new();
    // The path is the head's. A row's summary is one line of prose, so there is no
    // document here to own anything else.
    section(&mut lines, "args", fields(call, &["path"], room));
    if let Some(r) = result.filter(|r| !r.is_empty()) {
        section(
            &mut lines,
            "result",
            fields(&Value::String(r.to_string()), &[], room),
        );
    }
    Opened {
        title: call_head(name, args, call),
        lines,
        scroll: 0,
    }
}

/// Every tool answers one level down, as `{"result": {...}}`, so the shape worth
/// drawing is inside that key and not the wrapper: a panel that drew the wrapper
/// would say `result` twice and one of them would not be a fact. A string behind
/// that key is unwrapped too, or the same thing happens a line lower.
pub fn unwrap_result(result: &Value) -> &Value {
    match result.get("result") {
        Some(inner) if inner.is_object() || inner.is_string() => inner,
        _ => result,
    }
}

/// A labelled block of a panel: what it is, the lines it holds, and a blank line
/// under it. A block with nothing in it is left out rather than drawn empty.
pub fn section(lines: &mut Vec<Line<'static>>, label: &str, body: Vec<Vec<Run>>) {
    if body.is_empty() {
        return;
    }
    lines.push(Line::from(Span::styled(
        format!("{label}:"),
        Style::new().fg(ink::quiet()),
    )));
    for line in body {
        lines.push(Line::from(
            line.into_iter()
                .map(|(text, style)| Span::styled(text, style))
                .collect::<Vec<_>>(),
        ));
    }
    lines.push(Line::from(""));
}

/// A permission's document: what answering one needs to be answerable.
///
/// A yes or a no on a clipped line is a blind one, so everything the worker said
/// about the call is here: why the gate stopped it, the call itself as the row
/// names it, what the call says it would do, and the change it would make. The
/// panel draws it above the two rows that answer it, so the decision comes after
/// the evidence and never instead of it.
pub fn ask_body(name: &str, data: &Value) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    // The call as the row names it, in the row's own two tones: the verb says what it
    // would do and the bracket says what it would do it to. The arguments were a
    // pretty-printed json blob here, which put `{ "command": "rm x" }` where the person
    // needs `shell(rm x)` -- the same thing the row above already says. It carries no
    // label: `the call:` read as a tool called "the call".
    //
    // What comes first, because it is what is being allowed; the reason it was stopped
    // is the answer to the question the call raises, so it sits under it.
    let args = data.get("args").cloned().unwrap_or(Value::Null);
    let (verb, hint) = call_name(name, &describe_args(&args), &args);
    // A short argument reads on the call's own line, the way a row names it. A long
    // one, or one with lines in it, is the block under it: a `&&` chain wrapped into
    // a paragraph is the thing nobody can read before saying yes to it.
    let long = hint
        .as_deref()
        .is_some_and(|h| h.contains('\n') || columns(h) > INLINE_ARG);
    let mut call = vec![Span::styled(verb, verb_style())];
    if let Some(hint) = hint.as_deref().filter(|_| !long) {
        call.push(Span::styled(format!("({hint})"), Style::new().fg(ink::text())));
    }
    lines.push(Line::from(call));
    if long {
        lines.extend(command_block(hint.as_deref().unwrap_or_default()));
    }
    // The reason the gate stopped it, as prose. `why:` over one sentence read as a form
    // field, and the sentence is what is being weighed.
    if let Some(note) = data
        .get("note")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
    {
        lines.push(Line::from(""));
        lines.extend(
            note.lines()
                .map(|line| Line::from(Span::styled(line.to_string(), Style::new().fg(ink::text())))),
        );
    }
    // What it would do and the change it would make, in the order a person reads them
    // and with no label over either: a sentence under the call is the call's own
    // consequence, and a diff is a diff by its colours.
    if let Some(preview) = data.get("preview") {
        if let Some(summary) = preview.get("summary").and_then(Value::as_str) {
            lines.extend(
                summary
                    .lines()
                    .map(|line| Line::from(Span::styled(line.to_string(), Style::new().fg(ink::quiet())))),
            );
        }
        if let Some(diff) = preview.get("diff").and_then(Value::as_str) {
            if lines.last().is_some_and(|line| !line.to_string().trim().is_empty()) {
                lines.push(Line::from(""));
            }
            // The colours the panel gives a diff, in the one place a person is asked
            // to read it before saying yes.
            lines.extend(diff.lines().map(|line| {
                Line::from(Span::styled(
                    line.to_string(),
                    Style::new().fg(diff_ink(line)),
                ))
            }));
        }
    }
    lines
}

/// How long an argument may be before a decision draws it as a block instead of on
/// the call's own line.
pub const INLINE_ARG: usize = 44;

/// A long argument as the block it is: one row per line of it, toned the way a shell
/// fence is toned, cut at a fixed measure and hung two cells in.
///
/// A command is not prose and does not read as one. It arrived as a wrapped
/// paragraph in a single colour, where a `sed` expression and the flag beside it
/// looked the same, so the one thing a person is being asked to allow was the one
/// thing on the panel they had to parse. Here the strings are green and the words
/// are the row's white, which is what makes a chain of `&&` readable at a glance.
pub fn command_block(text: &str) -> Vec<Line<'static>> {
    // ponytail: one fixed measure. The panel is as wide as its content, so this is
    // where its width comes from, and it fits an 80-cell pane with the gutter.
    const MEASURE: usize = 68;
    let mut fence = Fence::new("sh");
    let mut out: Vec<Line<'static>> = Vec::new();
    for line in text.lines() {
        // A chain breaks where the shell breaks it: at the `&&`, never between a flag
        // and the thing it takes. A wrapped paragraph cut after `sed -i` reads as a
        // command nobody would type, and it is exactly what somebody is deciding on.
        let mut row: Vec<Run> = Vec::new();
        let mut used = 0usize;
        for part in chain(line) {
            let runs = code_line(&home_in(&part), &mut fence, Style::new().fg(ink::text()));
            let wide = runs_width(&runs);
            if used > 0 && used + 1 + wide > MEASURE {
                out.extend(cut_row(std::mem::take(&mut row), MEASURE));
                used = 0;
            }
            if used > 0 {
                row.push((" ".to_string(), Style::new()));
                used += 1;
            }
            row.extend(runs);
            used += wide;
        }
        out.extend(cut_row(row, MEASURE));
    }
    out
}

/// One row of a command at the block's own indent, and what does not fit hangs two
/// cells further in: a continuation that starts on the same column as the chain
/// under it reads as another command.
pub fn cut_row(runs: Vec<Run>, measure: usize) -> Vec<Line<'static>> {
    wrap_plain(&runs, measure)
        .into_iter()
        .enumerate()
        .map(|(k, part)| {
            let lead = if k == 0 { "  " } else { "    " };
            let mut spans = vec![Span::styled(lead.to_string(), Style::new())];
            spans.extend(part.into_iter().map(|(text, style)| Span::styled(text, style)));
            Line::from(spans)
        })
        .collect()
}

/// A shell line cut at the operators that join one command to the next, each one
/// keeping the `&&` it ends on. A line with no operator is itself.
pub fn chain(line: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        match rest.find(" && ").or_else(|| rest.find(" || ")) {
            Some(at) => {
                out.push(rest[..at + 3].to_string());
                rest = rest[at + 4..].trim_start();
            }
            None => break,
        }
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// The home directory as `~`, which is the only shortening that is not a lie: thirty
/// cells of `/Users/someone` in front of every path on the panel say nothing about
/// what is being allowed.
pub fn home_in(line: &str) -> String {
    match cuacode::home_dir() {
        Some(home) => line.replace(&home.display().to_string(), "~"),
        None => line.to_string(),
    }
}
