//! The markdown a model writes, as the runs a terminal row can carry.

use cuacode::code::{Fence, Tone};
use ratatui::style::{Modifier, Style};

use crate::ink;
use crate::text::{Run, clip_runs, push, runs_width, untabbed};

/// The model's own text as the lines a row draws.
///
/// A row renderer, not a markdown implementation: what a model writes and what a
/// terminal row can carry is a set of shapes -- bold, italic, both, strikethrough,
/// code, links, headings, bullets, task lists, quotes, fences, rules and tables.
/// Anything else is drawn as written, because a row that silently dropped
/// something would be lying about the answer. `room` is how wide the row is, which
/// only a rule and a table need.
pub fn formatted(text: &str, style: Style, room: usize) -> Vec<Vec<Run>> {
    // A message often ends on its own newline, and a piece whose last line is
    // nothing draws a blank row between itself and the gap that follows it. The
    // transcript's spacing is `draw`'s to decide, so the one line a final newline
    // made is not drawn. One, and only when it is the last thing in the text: a
    // blank line inside a fence is the code's own.
    let body = text.strip_suffix('\n').unwrap_or(text);
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out = Vec::new();
    let mut fenced = false;
    // What the open fence said it was written in, and what its last line left open:
    // the language is what tells a `#` from an attribute, and a block comment or a
    // triple-quoted string has to stay open into the line after it.
    let mut fence = Fence::default();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        i += 1;
        if let Some(info) = fence_info(trimmed) {
            // The fence is a marker, not a line: what it wraps is what matters, and
            // it is drawn as the code it is. What is left on the markers' line is the
            // language, the one thing that says how to read it.
            fenced = !fenced;
            if fenced {
                fence = Fence::new(info);
            }
            continue;
        }
        if fenced {
            out.push(code_line(&untabbed(line), &mut fence, style.fg(ink::code())));
            continue;
        }
        // A table is a block rather than a line: it is only a table because of the
        // line under it, and its cells are aligned to each other.
        if trimmed.starts_with('|') {
            let mut block = Vec::new();
            while i <= lines.len() && lines[i - 1].trim_start().starts_with('|') {
                block.push(lines[i - 1].trim_start().to_string());
                i += 1;
            }
            out.extend(table(&block, style, room));
            continue;
        }
        if dashed(trimmed) {
            let lead = " ".repeat(indent);
            out.push(vec![(
                format!("{lead}{}", "\u{2500}".repeat(room.saturating_sub(indent))),
                style.fg(ink::rule()),
            )]);
            continue;
        }
        // Quotes nest: one bar per `>` in front of the line.
        if let Some((level, rest)) = quote(trimmed) {
            let mut runs = vec![(
                format!("{}{}", " ".repeat(indent), "\u{2502} ".repeat(level)),
                style.fg(ink::branch()),
            )];
            runs.extend(inline(rest, style.fg(ink::faint())));
            out.push(runs);
            continue;
        }
        if let Some(title) = heading(trimmed) {
            out.push(heading_runs(title, indent, style));
            continue;
        }
        if let Some((number, rest)) = ordered(trimmed) {
            let mut runs = vec![
                (" ".repeat(indent), style),
                (format!("{number}. "), style.fg(ink::quiet())),
            ];
            runs.extend(inline(rest, style));
            out.push(runs);
            continue;
        }
        if let Some(rest) = ["- ", "* ", "+ "]
            .iter()
            .find_map(|mark| trimmed.strip_prefix(mark))
        {
            let (mark, mark_style, rest) = match task(rest) {
                Some((true, what)) => ("\u{2611} ".to_string(), style.fg(ink::done()), what),
                Some((false, what)) => ("\u{2610} ".to_string(), style, what),
                None => ("\u{2022} ".to_string(), style, rest),
            };
            let mut runs = vec![(" ".repeat(indent), style), (mark, mark_style)];
            runs.extend(inline(rest, style));
            out.push(runs);
            continue;
        }
        // A plain line with a row of `=` or `-` under it is a heading, and that row
        // is its marker: the underline is how the oldest markdown wrote one, and a
        // model still writes it. It is read last, so a list item or a quote over a
        // rule stays what it is.
        if let Some(next) = lines.get(i) {
            let under = next.trim();
            let setext = !under.is_empty()
                && (under.chars().all(|c| c == '=')
                    || (under.len() >= 2 && under.chars().all(|c| c == '-')));
            if setext {
                out.push(heading_runs(trimmed, indent, style));
                i += 1;
                continue;
            }
        }
        out.push(inline(line, style));
    }
    out
}

/// The style of one tone of a line of code, in the palette the row already has.
///
/// What is said *about* the code is `faint`, a string is the green of a thing that is
/// done, a keyword is the link's blue, and a number is the row's own white, so the
/// vocabulary costs `ink` nothing. The blue is a keyword's here and nothing is
/// clickable inside a fence: a fence never goes through `inline`.
pub fn code_tone(tone: Tone, base: Style) -> Style {
    match tone {
        // The block's own words are the caller's colour: the transcript's code is
        // amber, and a command in a permission is the row's white, because that panel
        // is a decision and not a listing.
        Tone::Plain => base,
        Tone::Comment => base.fg(ink::faint()),
        Tone::String => base.fg(ink::done()),
        Tone::Keyword => base.fg(ink::link()),
        Tone::Number => base.fg(ink::text()),
    }
}

/// One line inside a fence, in the few tones a terminal reads code by.
///
/// Which tone a run is belongs here, because it is the palette's; which run is which
/// tone belongs to `cuacode::code`, because both frontends draw the same code and a
/// second vocabulary is how two panes end up disagreeing about what a comment is.
pub fn code_line(text: &str, fence: &mut Fence, base: Style) -> Vec<Run> {
    fence
        .line(text)
        .into_iter()
        .map(|(run, tone)| (run.to_string(), code_tone(tone, base)))
        .collect()
}

/// The text of a heading line, or nothing if it is not one: `#` through `######`,
/// and only with the space after them that markdown asks for.
pub fn heading(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    (1..=6)
        .contains(&hashes)
        .then(|| line[hashes..].strip_prefix(' '))
        .flatten()
}

/// A heading's line, drawn as the prose it still is: its own markers are read, and
/// the closing hashes of an ATX heading are its marker and not its words.
pub fn heading_runs(title: &str, indent: usize, style: Style) -> Vec<Run> {
    let title = title.trim_end();
    // A closing run of `#` is a marker only when a space stands before it: `## C#`
    // is a language and not a heading's tail.
    let hashes = title.chars().rev().take_while(|c| *c == '#').count();
    let title = if hashes > 0 && hashes < title.len() {
        let before = title[..title.len() - hashes].chars().next_back();
        if before == Some(' ') {
            title[..title.len() - hashes].trim_end()
        } else {
            title
        }
    } else {
        title
    };
    let mut runs = Vec::new();
    if indent > 0 {
        push(&mut runs, &" ".repeat(indent), style);
    }
    runs.extend(inline(title, style.add_modifier(Modifier::BOLD)));
    runs
}

/// An ordered list item: the number as it was written, and what it says.
///
/// One to nine digits, a `.` or a `)`, and a space. The digit cap is markdown's own,
/// and it is what keeps a year or `2.5` from starting a list.
pub fn ordered(line: &str) -> Option<(&str, &str)> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let rest = line[digits..].strip_prefix(['.', ')'])?;
    Some((&line[..digits], rest.strip_prefix(' ')?))
}

/// A quote's depth and what is quoted: one `>` per level, spaces allowed between
/// them.
pub fn quote(line: &str) -> Option<(usize, &str)> {
    let mut level = 0;
    let mut rest = line;
    while let Some(after) = rest.strip_prefix('>') {
        level += 1;
        rest = after.trim_start_matches([' ', '\t']);
    }
    (level > 0).then_some((level, rest))
}

/// A task list item: whether the box is ticked, and what it says.
pub fn task(rest: &str) -> Option<(bool, &str)> {
    rest.strip_prefix("[ ] ").map(|r| (false, r)).or_else(|| {
        rest.strip_prefix("[x] ")
            .or_else(|| rest.strip_prefix("[X] "))
            .map(|r| (true, r))
    })
}

/// A fence's info string, when the line is a fence: three backticks or tildes, or a
/// line of nothing but two backticks.
///
/// CommonMark wants three, but a model quoting a block inside a block writes two,
/// and a line with nothing on it but backticks is never prose. The two-tick form has
/// to be the whole line: ` ``x`` ` at the start of one is a code span.
pub fn fence_info(line: &str) -> Option<&str> {
    let ticks = line.chars().take_while(|c| *c == '`').count();
    if ticks >= 3 {
        return Some(&line[ticks..]);
    }
    let tildes = line.chars().take_while(|c| *c == '~').count();
    if tildes >= 3 {
        return Some(&line[tildes..]);
    }
    (ticks >= 2 && line.chars().all(|c| c == '`')).then_some("")
}

/// One cell of the row of dashes under a table's header, with the colons that say
/// which way its column is aligned: `---`, `:---`, `---:` and `:---:` are all one.
pub fn rule_cell(cell: &str) -> bool {
    let cell = cell.strip_prefix(':').unwrap_or(cell);
    let cell = cell.strip_suffix(':').unwrap_or(cell);
    !cell.is_empty() && cell.chars().all(|c| c == '-')
}

/// A rule: three or more of the same `-`, `*` or `_`, spaces allowed between them.
pub fn dashed(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && "-*_".contains(marks[0]) && marks.iter().all(|c| *c == marks[0])
}

/// A markdown table as the lines a row draws: cells padded to the widest in their
/// column, the header bold, and the rule under it drawn like one.
///
/// ponytail: the columns are shared out of the row's width rather than measured
/// against the text, and a cell longer than its share is cut. A table that must
/// keep every character belongs in the overlay, where the width is not a row's.
pub fn table(block: &[String], style: Style, room: usize) -> Vec<Vec<Run>> {
    let mut rows: Vec<Vec<Vec<Run>>> = Vec::new();
    let mut rule = None;
    for (n, line) in block.iter().enumerate() {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        // The row of dashes under the first one is markdown for "this is a table",
        // and is drawn as the rule it stands for.
        if n == 1 && cells.iter().all(|c| rule_cell(c)) {
            rule = Some(cells.len());
            continue;
        }
        let header = rule.is_none() && n == 0 && block.len() > 1;
        let style = if header {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        };
        rows.push(cells.iter().map(|cell| inline(cell, style)).collect());
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return rows
            .into_iter()
            .map(|row| row.into_iter().flatten().collect())
            .collect();
    }
    // Three columns of every four belong to the cells; the rest is the separators.
    let cap = ((room.saturating_sub(3 * columns)) / columns).max(4);
    let mut widths = vec![0usize; columns];
    for row in &rows {
        for (n, cell) in row.iter().enumerate() {
            widths[n] = widths[n].max(runs_width(cell).min(cap));
        }
    }
    let separator = Style::new().fg(ink::branch());
    let mut out = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let mut runs: Vec<Run> = Vec::new();
        for (col, width) in widths.iter().enumerate() {
            if col > 0 {
                push(&mut runs, " \u{2502} ", separator);
            }
            let cell = row
                .get(col)
                .map(|c| clip_runs(c, *width))
                .unwrap_or_default();
            let used = runs_width(&cell);
            runs.extend(cell);
            // The last column is not padded: a row ending in spaces is a row with a
            // ragged right edge nobody can see and every writer has to allow for.
            if col + 1 < columns {
                push(&mut runs, &" ".repeat(width.saturating_sub(used)), style);
            }
        }
        out.push(runs);
        if n == 0 && rule.is_some() {
            let across: usize = widths.iter().sum::<usize>() + 3 * (columns - 1);
            out.push(vec![("\u{2500}".repeat(across), separator)]);
        }
    }
    out
}

/// A line with its inline markers gone: `***both***`, `**bold**`, `*italic*`,
/// `__bold__`, `_italic_`, `~~struck~~`, `` `code` ``, `[a link](where)`,
/// `[a link](<where it goes>)`, `![alt](src)` and `<https://autolink>`.
///
/// The parse is recursive, because markdown nests: a bold run holds a code span, a
/// link's label holds both. An unclosed marker is left as written rather than
/// swallowed, and a `\` in front of a marker makes it the character it is.
pub fn inline(text: &str, base: Style) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut plain = String::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        // A backslash takes the marker after it as a character: `\*` is an asterisk
        // and not the start of an emphasis nobody closed.
        if let Some((lit, used)) = escape(rest) {
            plain.push(lit);
            at += used;
            continue;
        }
        // `<https://x>` is a link whose label is the address, so nothing is said
        // twice: there is no second spelling of it to print beside it.
        if let Some((url, used)) = autolink(rest) {
            if !plain.is_empty() {
                push(&mut out, &std::mem::take(&mut plain), base);
            }
            push(&mut out, url, linked(base));
            at += used;
            continue;
        }
        // A code span is what is between the ticks, verbatim: no marker inside it is
        // a marker, which is the whole reason it exists.
        if let Some((code, used)) = code_span(rest) {
            if !plain.is_empty() {
                push(&mut out, &std::mem::take(&mut plain), base);
            }
            push(&mut out, code, base.fg(ink::code()));
            at += used;
            continue;
        }
        // A link is two markers, not one: the label and where it goes. The address
        // is kept beside the label unless the label already is the address, because
        // a link you cannot read the target of is a dead end in a terminal.
        if let Some((label, url, used)) = link(rest) {
            if !plain.is_empty() {
                push(&mut out, &std::mem::take(&mut plain), base);
            }
            out.extend(inline(label, linked(base)));
            if url != label {
                push(&mut out, &format!(" ({url})"), base.fg(ink::quiet()));
            }
            at += used;
            continue;
        }
        if let Some((start, end, style, used)) = emphasis(text, at, base) {
            if !plain.is_empty() {
                push(&mut out, &std::mem::take(&mut plain), base);
            }
            out.extend(inline(&text[start..end], style));
            at = used;
            continue;
        }
        let ch = rest.chars().next().expect("a position inside the text");
        plain.push(ch);
        at += ch.len_utf8();
    }
    if !plain.is_empty() {
        push(&mut out, &plain, base);
    }
    out
}

/// The two things a link is drawn in: the address's colour, and the underline that
/// says it is one.
pub fn linked(base: Style) -> Style {
    base.fg(ink::link()).add_modifier(Modifier::UNDERLINED)
}

/// A backslash and the marker it takes as a character.
pub fn escape(rest: &str) -> Option<(char, usize)> {
    let after = rest.strip_prefix('\\')?;
    let ch = after.chars().next()?;
    "\\`*_{}[]()<>#+-.!|~'\"".contains(ch).then_some((ch, 1 + ch.len_utf8()))
}

/// `<...>` where the inside is an address or a mailbox: what it says, and how many
/// bytes the brackets and all took.
///
/// A scheme is a letter followed by letters, digits, `+`, `.` or `-`, and a mailbox
/// is the one shape with an `@` and no colon. Anything else inside brackets is a
/// comparison or a tag and is left as written.
pub fn autolink(rest: &str) -> Option<(&str, usize)> {
    let inside = rest.strip_prefix('<')?;
    let end = inside.find('>')?;
    let url = &inside[..end];
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    let is_url = url.split_once(':').is_some_and(|(scheme, rest)| {
        !scheme.is_empty()
            && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
            && !rest.is_empty()
    });
    let is_mail = !is_url && url.contains('@') && !url.contains(':');
    if !is_url && !is_mail {
        return None;
    }
    // A mailbox is written `mailto:someone`, and the door is not part of the name.
    Some((url.strip_prefix("mailto:").unwrap_or(url), end + 2))
}

/// A code span: a run of backticks, what is between it and the same run again.
///
/// A run of two holds a backtick, which is how a markdown writer writes one. One
/// space on each end of the content is the fence's padding and is not the code's.
pub fn code_span(rest: &str) -> Option<(&str, usize)> {
    let ticks = rest.chars().take_while(|c| *c == '`').count();
    if ticks == 0 {
        return None;
    }
    let fence = "`".repeat(ticks);
    let mut from = ticks;
    while let Some(found) = rest[from..].find(&fence) {
        let at = from + found;
        let before = rest[..at].chars().next_back();
        let after = rest[at + ticks..].chars().next();
        // Part of a longer run is that run's fence, not this one's.
        if before == Some('`') || after == Some('`') {
            from = at + ticks;
            continue;
        }
        let mut code = &rest[ticks..at];
        if code.len() >= 2
            && code.starts_with(' ')
            && code.ends_with(' ')
            && !code.trim().is_empty()
        {
            code = &code[1..code.len() - 1];
        }
        return Some((code, at + ticks));
    }
    None
}

/// A `[label](where)` at the front of `rest`: the two, and how many bytes they took.
///
/// The destination is written two ways and both are markdown: bare, where it ends at
/// the first space that starts a title, or in angle brackets, which is how an address
/// with a space in it, or a wiki link's own parentheses, is written at all. The title
/// is read and not drawn: a row has one line for the address and the address is what
/// a terminal reads.
///
/// An image is the same shape with a `!` in front, and is drawn as its alt text and
/// its address: a terminal row has nowhere to put a picture.
pub fn link(rest: &str) -> Option<(&str, &str, usize)> {
    let bang = usize::from(rest.starts_with('!'));
    let inside = rest[bang..].strip_prefix('[')?;
    let close = bracket(inside)?;
    let label = &inside[..close];
    let after = inside.get(close + 1..)?.strip_prefix('(')?;
    let (url, used) = if let Some(angled) = after.strip_prefix('<') {
        let end = angled.find('>')?;
        (&angled[..end], 1 + end + 1)
    } else {
        let mut depth = 0usize;
        let mut end = after.len();
        for (at, ch) in after.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = at;
                    break;
                }
                ')' => depth -= 1,
                c if c.is_whitespace() => {
                    end = at;
                    break;
                }
                _ => {}
            }
        }
        (&after[..end], end)
    };
    // What is left before the `)` is the title, if any, and it has to be one: a line
    // of prose that happens to hold `]` and `(` is not a link.
    let tail = &after[used..];
    let shut = tail.find(')')?;
    let title = tail[..shut].trim();
    let titled = title.is_empty()
        || (title.len() >= 2
            && ((title.starts_with('"') && title.ends_with('"'))
                || (title.starts_with('\'') && title.ends_with('\''))
                || (title.starts_with('(') && title.ends_with(')'))));
    if !titled {
        return None;
    }
    let url = url.trim();
    (!label.is_empty() && !url.is_empty()).then_some((
        label,
        url,
        bang + 1 + close + 1 + 1 + used + shut + 1,
    ))
}

/// The `]` that closes a `[`, counting the ones a label holds inside it.
pub fn bracket(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut escaped = false;
    for (at, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' if depth == 0 => return Some(at),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// An emphasis run starting at `at`: where its words are, the style they take, and
/// where the run ends.
///
/// Longest marker first, so `***` is not read as bold `**` followed by a stray
/// asterisk. A marker only opens on a word and only closes on one, which is the
/// rule that keeps `api_key` an identifier instead of an italic `key`, and a run
/// that never closes is not a run at all.
pub fn emphasis(text: &str, at: usize, base: Style) -> Option<(usize, usize, Style, usize)> {
    let marks: [(&str, Modifier); 7] = [
        ("***", Modifier::BOLD | Modifier::ITALIC),
        ("___", Modifier::BOLD | Modifier::ITALIC),
        ("**", Modifier::BOLD),
        ("__", Modifier::BOLD),
        ("~~", Modifier::CROSSED_OUT),
        ("*", Modifier::ITALIC),
        ("_", Modifier::ITALIC),
    ];
    for (mark, modifier) in marks {
        let rest = &text[at..];
        if !rest.starts_with(mark) {
            continue;
        }
        let ch = mark.chars().next().expect("a mark is a char");
        let opens = rest[mark.len()..]
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace());
        // Underscore in the middle of a word is part of the word.
        let inner = ch == '_'
            && text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
        if !opens || inner {
            continue;
        }
        let start = at + mark.len();
        let mut from = start;
        while let Some(found) = text[from..].find(mark) {
            let stop = from + found;
            let before = text[..stop].chars().next_back();
            let after = text[stop + mark.len()..].chars().next();
            // A longer run of the same character is that run's marker, not this
            // one's, and a closer may not follow a space.
            let longer = before == Some(ch) || after == Some(ch);
            let spaced = before.is_none_or(char::is_whitespace);
            let word = ch == '_' && after.is_some_and(char::is_alphanumeric);
            if stop > start && !longer && !spaced && !word {
                return Some((start, stop, base.add_modifier(modifier), stop + mark.len()));
            }
            from = stop + mark.len();
        }
    }
    None
}
