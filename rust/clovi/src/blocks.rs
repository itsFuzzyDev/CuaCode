//! A reply cut into the pieces that are laid out differently: prose, code on a ground of
//! its own, and tables.

use cuacode::code::{Fence, Tone};
use cuacode_term::markdown::{fence_info, inline, quote, rule_cell};
use cuacode_term::text::{Link, Run, runs_width, untabbed, wrap_runs};
use ratatui::style::{Modifier, Style};

use crate::prose::{self, Refs};
use crate::theme;

#[derive(Debug, PartialEq)]
pub enum Piece {
    Prose(String),
    /// The language it says it is in, and its lines.
    Code(String, Vec<String>),
    /// Its rows, the one of dashes included.
    Table(Vec<String>),
}

/// The pieces in order. Code whose end has not arrived is code all the same, so a reply
/// does not change shape while it is being written.
pub fn pieces(text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut prose = String::new();
    let close = |prose: &mut String, out: &mut Vec<Piece>| {
        let said = std::mem::take(prose);
        let said = said.trim_matches('\n');
        if !said.trim().is_empty() {
            out.push(Piece::Prose(said.to_string()));
        }
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let mut at = 0;
    // Whether what is set in belongs to a list, and is not code for being set in.
    let mut listed = false;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        let trimmed = line.trim_start();
        if let Some(info) = fence_info(trimmed) {
            close(&mut prose, &mut out);
            // A block in a list is indented with the list, and its code is not.
            let indent = line.len() - trimmed.len();
            let end = (at..lines.len()).find(|&n| fence_info(lines[n].trim_start()).is_some()).unwrap_or(lines.len());
            let strip = |l: &str| l[l.char_indices().find(|(i, c)| *i >= indent || !c.is_whitespace()).map_or(l.len(), |(i, _)| i)..].to_string();
            let mut code: Vec<String> = lines[at..end].iter().map(|l| strip(l)).collect();
            while code.last().is_some_and(|l| l.trim().is_empty()) {
                code.pop();
            }
            let lang = info.split_whitespace().next().unwrap_or("").to_string();
            out.push(Piece::Code(lang, code));
            at = end + 1;
        } else if line.starts_with("    ") && !trimmed.is_empty() && !listed && (at < 2 || lines[at - 2].trim().is_empty()) {
            close(&mut prose, &mut out);
            let mut end = (at..lines.len()).find(|&n| !lines[n].starts_with("    ") && !lines[n].trim().is_empty()).unwrap_or(lines.len());
            while lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            out.push(Piece::Code(String::new(), lines[at - 1..end].iter().map(|l| l.get(4..).unwrap_or("").to_string()).collect()));
            at = end;
        } else if line.contains('|') && !trimmed.starts_with('>') && lines.get(at).is_some_and(|next| ruled(next)) {
            close(&mut prose, &mut out);
            let end = (at..lines.len()).find(|&n| !lines[n].contains('|')).unwrap_or(lines.len());
            out.push(Piece::Table(lines[at - 1..end].iter().map(|l| l.trim().to_string()).collect()));
            at = end;
        } else {
            if !trimmed.is_empty() && (trimmed.len() == line.len() || prose::item(trimmed)) {
                listed = prose::item(trimmed);
            }
            prose.push_str(line);
            prose.push('\n');
        }
    }
    close(&mut prose, &mut out);
    out
}

/// How much of a text that is still being written is drawn the same whatever comes after
/// it: all before the last whole line that starts something of its own. `None` when there
/// is no such line yet.
pub fn sure(text: &str) -> Option<usize> {
    let whole = text.rfind('\n')? + 1;
    let (mut at, mut found, mut fenced, mut before) = (0, None, false, "");
    // The last line with something on it, and whether anything before this one is drawn.
    let (mut words, mut drawn) = ("", false);
    // Whether a list may still be going on, which neither code nor a table ends.
    let mut listed = false;
    // Whether a line of nothing but spaces came since, which is not always drawn.
    let mut spaces = false;
    for line in text[..whole].split_inclusive('\n') {
        let said = &line[..line.len() - 1];
        let fence = fence_info(said.trim_start()).is_some();
        // Not what goes on with the list, the table or the quote above it, nor what could
        // be the underline of a heading or a divider.
        let own = said.starts_with(|c: char| !c.is_whitespace())
            && (fence || said.contains(char::is_alphanumeric))
            && !(listed && (fence || said.contains('|')))
            && !(said.contains('|') && before.contains('|'))
            && !(said.starts_with('>') && before.trim_start().starts_with('>'))
            // A line that can turn out to be nothing stays with the words on both sides of it.
            && !said.starts_with('<')
            && !words.contains('<')
            && !silent(words)
            && !silent(said)
            && !spaces;
        if own && !fenced && drawn {
            found = Some(at);
        }
        spaces = said.trim().is_empty() && (spaces || !said.is_empty());
        if !said.trim().is_empty() {
            words = said;
            drawn |= !silent(said);
        }
        let trimmed = said.trim_start();
        if !fenced && !fence && !trimmed.is_empty() && (trimmed.len() == said.len() || prose::item(trimmed)) {
            listed = prose::item(trimmed) || (listed && said.contains('|'));
        }
        fenced ^= fence;
        (before, at) = (said, at + line.len());
    }
    found
}

/// A line that is never drawn: where a link goes, or the fence of code in a quote.
fn silent(line: &str) -> bool {
    prose::definition(line).is_some() || quote(line.trim()).is_some_and(|(_, inside)| fence_info(inside).is_some())
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = if line.ends_with("\\|") { line } else { line.strip_suffix('|').unwrap_or(line) };
    let mut out = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let last = out.len() - 1;
        match c {
            '\\' if chars.peek() == Some(&'|') => out[last].extend(chars.next()),
            '|' => out.push(String::new()),
            c => out[last].push(c),
        }
    }
    out.iter().map(|c| c.trim().to_string()).collect()
}

fn ruled(line: &str) -> bool {
    line.contains('|') && cells(line).iter().all(|c| rule_cell(c))
}

/// A line of code in its colours.
pub fn code(lines: &[String], lang: &str) -> Vec<Vec<Run>> {
    if matches!(lang, "diff" | "patch") {
        let colour = |l: &str| match l.chars().next() {
            Some('+') => theme::green(),
            Some('-') => theme::red(),
            Some('@') => theme::gray(),
            _ => theme::text(),
        };
        return lines.iter().map(|l| vec![(untabbed(l).to_string(), Style::new().fg(colour(l)))]).collect();
    }
    let mut fence = Fence::new(lang);
    let tone = |tone| match tone {
        Tone::Plain => theme::text(),
        Tone::Comment => theme::gray(),
        Tone::String => theme::green(),
        Tone::Keyword => theme::code(),
        Tone::Number => theme::bright(),
    };
    let paint = |l: &String| fence.line(&untabbed(l)).into_iter().map(|(said, t)| (said.to_string(), Style::new().fg(tone(t)))).collect();
    lines.iter().map(paint).collect()
}

/// A command in its colours: what is run, its options, and what is quoted.
pub fn command(text: &str) -> Vec<Run> {
    let text = untabbed(text);
    let (mut out, mut starts): (Vec<Run>, bool) = (Vec::new(), true);
    for (said, tone) in Fence::new("sh").line(&text) {
        if tone == Tone::String || tone == Tone::Comment {
            let colour = if tone == Tone::String { theme::green() } else { theme::gray() };
            out.push((said.to_string(), Style::new().fg(colour)));
            starts = false;
            continue;
        }
        for word in said.split_inclusive(' ') {
            let bare = word.trim();
            let joins = matches!(bare, "|" | "||" | "&&" | ";" | "&" | "do" | "then");
            let colour = match bare {
                _ if joins => theme::gray(),
                "" => theme::soft(),
                _ if starts => theme::code(),
                _ if bare.starts_with('-') => theme::gray(),
                _ => theme::soft(),
            };
            out.push((word.to_string(), Style::new().fg(colour)));
            if !bare.is_empty() {
                starts = joins || bare.ends_with(';');
            }
        }
    }
    out
}

/// A run of a reply with the weight it has here: bold is white, and code in a sentence
/// stands on a ground of its own.
pub fn weigh((text, style): Run) -> Run {
    let style = if style.fg == Some(theme::code()) {
        style.bg(theme::raised())
    } else if style.add_modifier.contains(Modifier::BOLD) && style.fg == Some(theme::text()) {
        style.fg(theme::bright())
    } else {
        style
    };
    (text, style)
}

/// A table in a box, at most `room` wide. A cell too long for its column goes on under
/// itself: what a table says is worth more than its height. `None` when there are more
/// columns than there is room to show.
pub fn table(rows: &[String], room: usize, refs: &Refs) -> Option<(Vec<Vec<Run>>, Vec<Link>)> {
    const LEAST: usize = 6;
    let marks = cells(rows.get(1)?);
    let count = marks.len();
    let avail = room.checked_sub(3 * count + 1)?;
    if avail < LEAST * count {
        return None;
    }
    // How much of what is left over in a cell goes in front of its words, in halves.
    let before: Vec<usize> = marks.iter().map(|m| if !m.ends_with(':') { 0 } else if m.starts_with(':') { 1 } else { 2 }).collect();
    let body = rows.iter().enumerate().filter(|(n, _)| *n != 1).map(|(n, row)| {
        let style = if n == 0 { Style::new().fg(theme::bright()).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme::text()) };
        let mut row = cells(row);
        row.resize(count, String::new());
        let cell = |cell: &String| {
            let (runs, urls) = prose::linked(inline(&prose::words(cell, refs).replace('\n', " "), style));
            (runs.into_iter().map(weigh).collect::<Vec<Run>>(), urls)
        };
        row.iter().map(cell).collect()
    });
    let body: Vec<Vec<(Vec<Run>, Vec<Option<String>>)>> = body.collect();
    let mut widths: Vec<usize> = (0..count).map(|c| body.iter().map(|row| runs_width(&row[c].0)).max().unwrap_or(0).clamp(1, avail)).collect();
    // Taken from the widest until it fits, which leaves a column of short words whole.
    while widths.iter().sum::<usize>() > avail {
        *widths.iter_mut().max()? -= 1;
    }
    let line = Style::new().fg(theme::line());
    let across = |left: &str, mid: &str, right: &str| {
        let bars: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
        vec![(format!("{left}{}{right}", bars.join(mid)), line)]
    };
    let mut out = vec![across("╭", "┬", "╮")];
    let mut links = Vec::new();
    let laid: Vec<Vec<_>> = body.iter().map(|row| row.iter().zip(&widths).map(|((runs, urls), w)| wrap_runs(runs, &urls.iter().map(Option::as_deref).collect::<Vec<_>>(), *w)).collect()).collect();
    // Rows that take more than one line need something between them to stay rows.
    let tall = laid[1..].iter().flatten().any(|cell| cell.len() > 1);
    for (n, row) in laid.into_iter().enumerate() {
        if n == 1 || (n > 1 && tall) {
            out.push(across("├", "┼", "┤"));
        }
        let height = row.iter().map(Vec::len).max().unwrap_or(1).max(1);
        for k in 0..height {
            let mut runs: Vec<Run> = vec![("│ ".into(), line)];
            let mut col = 2;
            for (c, cell) in row.iter().enumerate() {
                let part = cell.get(k);
                let used = part.map_or(0, |p| runs_width(&p.runs));
                let pad = widths[c].saturating_sub(used);
                let before = pad * before[c] / 2;
                runs.push((" ".repeat(before), Style::new()));
                if let Some(part) = part {
                    links.extend(part.links.iter().map(|(at, width, url)| Link { line: out.len(), col: col + before + at, width: *width, url: url.clone() }));
                    runs.extend(part.runs.iter().cloned());
                }
                runs.push((" ".repeat(pad - before), Style::new()));
                runs.push((if c + 1 == count { " │" } else { " │ " }.into(), line));
                col += widths[c] + 3;
            }
            out.push(runs);
        }
    }
    out.push(across("╰", "┴", "╯"));
    Some((out, links))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(runs: &[Run]) -> String {
        runs.iter().map(|(t, _)| t.as_str()).collect()
    }

    #[test]
    fn a_reply_is_cut_where_its_shape_changes() {
        let said = "one\n\n  ```rs\n  fn a() {\n    b\n  ```\n\n| a | b |\n|---|--:|\n| 1 | 2 |\ntwo\n```\nopen";
        assert_eq!(
            pieces(said),
            [
                Piece::Prose("one".into()),
                Piece::Code("rs".into(), vec!["fn a() {".into(), "  b".into()]),
                Piece::Table(vec!["| a | b |".into(), "|---|--:|".into(), "| 1 | 2 |".into()]),
                Piece::Prose("two".into()),
                Piece::Code(String::new(), vec!["open".into()]),
            ]
        );
    }

    #[test]
    fn a_table_is_never_wider_than_its_room_and_loses_no_words() {
        let rows = ["| File | n |", "| --- | ---: |", "| `a` \\| b | 7 |", "| one two three four | 12 |"].map(String::from);
        let (wide, _) = table(&rows, 60, &Refs::new()).unwrap();
        let wide: Vec<String> = wide.iter().map(|l| text(l)).collect();
        assert_eq!(wide[3], "│ a | b              │  7 │");
        assert_eq!(wide.len(), 6);
        for room in 19..60 {
            let (lines, _) = table(&rows, room, &Refs::new()).unwrap();
            let all: Vec<String> = lines.iter().map(|l| text(l)).collect();
            let width = all[0].chars().count();
            assert!(width <= room && all.iter().all(|l| l.chars().count() == width), "{room} {all:#?}");
            for word in ["one", "two", "three", "four"] {
                assert!(all.iter().any(|l| l.contains(word)), "{room} {word}");
            }
        }
        assert!(table(&rows, 12, &Refs::new()).is_none());
    }
}
