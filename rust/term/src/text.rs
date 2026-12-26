//! Styled text measured, wrapped and linked, in terminal columns.

use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::ink;

/// One run of text: what it says, and how it is drawn.
pub type Run = (String, Style);

/// A run of a screen line that is a link, and the address it opens.
///
/// A terminal hands a press to the address a cell carries and not to the words a
/// row happens to hold, so the address has to be on the cell: `draw` says where,
/// and `hyperlinks` puts it there once the paragraph has been laid out.
pub struct Link {
    /// The screen line, counted from the first line of the conversation.
    pub line: usize,
    /// The column it starts at, counted from the left edge of the row.
    pub col: usize,
    /// How many columns it covers.
    pub width: usize,
    pub url: String,
}

/// Make a link a link on the terminal's own terms: every cell of it carries the
/// OSC 8 sequence, so a press goes to the address and not to the row under the
/// pointer.
///
/// The sequence opens and closes inside one cell. One that opened in a cell and
/// closed in another would be state the terminal carries between them, and a
/// frame that redrew only part of a link would leave the rest of the screen
/// linked to it.
pub fn hyperlinks(buf: &mut Buffer, area: Rect, scroll: usize, links: &[Link]) {
    for link in links {
        let Some(row) = link.line.checked_sub(scroll) else { continue };
        if row >= area.height as usize {
            continue;
        }
        let y = area.y + row as u16;
        let target: String = target(&link.url).chars().filter(|c| !c.is_control()).collect();
        for col in link.col..link.col + link.width {
            let x = area.x + col as u16;
            if x >= area.right() {
                break;
            }
            let Some(cell) = buf.cell_mut((x, y)) else { continue };
            let glyph = cell.symbol().to_string();
            // The hollow half of a wide glyph is not a cell anything draws in.
            if glyph.is_empty() {
                continue;
            }
            let wide = columns(&glyph);
            let Some(wide) = NonZeroU16::new(wide as u16) else { continue };
            cell.set_symbol(&format!("\u{1b}]8;;{target}\u{1b}\\{glyph}\u{1b}]8;;\u{1b}\\"));
            cell.set_diff_option(CellDiffOption::ForcedWidth(wide));
        }
    }
}

/// A cell's symbol with its link sequence taken off: what the cell draws, without
/// the terminal's spelling of where a press on it goes.
///
/// Only `--frame` asks this. A frame is read as a layout, and an escape in the
/// middle of a row is not layout. The sequence ends at a backslash after an ESC,
/// which a URL does not hold.
pub fn without_link(symbol: &str) -> String {
    let mut out = String::new();
    let mut rest = symbol;
    while let Some(at) = rest.find('\u{1b}') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        rest = match after.find('\\') {
            Some(end) => &after[end + 1..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// What the terminal is handed for a link: an address as it stands, and a path
/// made into a `file://` one, because a terminal opens the schemes it knows and a
/// path is not one of them.
pub fn target(url: &str) -> String {
    if is_url(url) {
        return url.to_string();
    }
    let path = match url.strip_prefix("~/") {
        Some(rest) => cuacode::home_dir().map(|home| format!("{}/{rest}", home.display())),
        None => None,
    };
    let path = path.as_deref().unwrap_or(url);
    if path.starts_with('/') {
        // A space ends an address in some openers, and `%20` is how a URL says one.
        return format!("file://{}", path.replace(' ', "%20"));
    }
    url.to_string()
}

/// Whether a run of text is an address rather than a label: a scheme, a colon and
/// something after it, and no space anywhere in it.
pub fn is_url(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, rest)| {
        !rest.is_empty()
            && !text.contains(char::is_whitespace)
            && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

/// Whether a run is a link's own words: the colour a link is drawn in, underlined.
pub fn is_link(style: &Style) -> bool {
    style.fg == Some(ink::link()) && style.add_modifier.contains(Modifier::UNDERLINED)
}

/// Where every run of one line goes, for the runs that are links.
///
/// A link is drawn as its label and then its address in brackets, so the run after
/// the label is the address. An autolink has no second half: it is its own.
pub fn link_urls(runs: &[Run]) -> Vec<Option<&str>> {
    let mut out = vec![None; runs.len()];
    let mut i = 0;
    while i < runs.len() {
        if !is_link(&runs[i].1) {
            i += 1;
            continue;
        }
        let start = i;
        while i < runs.len() && is_link(&runs[i].1) {
            i += 1;
        }
        let written = runs
            .get(i)
            .and_then(|(text, _)| text.strip_prefix(" ("))
            .and_then(|text| text.strip_suffix(')'));
        let itself = i == start + 1 && is_url(&runs[start].0);
        let url = if itself { Some(runs[start].0.as_str()) } else { written };
        if let Some(url) = url {
            for slot in &mut out[start..i] {
                *slot = Some(url);
            }
            // The address is where it goes and is worth a press as much as the
            // label is, so it carries the link too.
            // What only comes after an address is not.
            if let Some(slot) = out.get_mut(i).filter(|_| written == Some(url)) {
                *slot = Some(url);
            }
        }
    }
    out
}

/// Wrap runs onto lines of at most `width` columns, on words.
///
/// A word belongs to whichever run it was written in, so its style comes with it,
/// and so does the space in front of it: a space is not a run of its own, and one
/// dropped between two runs is the difference between `is two` and `istwo`.
///
/// A word is the characters between two spaces, not the run they arrived in: a
/// styled word, a link and a swept one all arrive in pieces, and a piece is not a
/// word. Grouping them back is what keeps a highlight -- one run per character, and
/// so not one word among them -- from wrapping in the middle of a word.
///
/// Columns, not characters: a wide glyph is two of the width it takes up, and a
/// line counted in characters draws past the edge it was wrapped to. Everything
/// here that measures a word measures it in columns for that reason.
pub fn wrap_runs(runs: &[Run], urls: &[Option<&str>], width: usize) -> Vec<Wrapped> {
    // A line with nothing on it is still a line: it is the gap between two
    // paragraphs, and dropping it would run them together.
    if runs.is_empty() {
        return vec![Wrapped { runs: Vec::new(), links: Vec::new() }];
    }
    let mut fill = Filling::new(width);
    // The word being read, in the parts it arrived in.
    let mut word: Vec<Bit> = Vec::new();
    for (n, (text, style)) in runs.iter().enumerate() {
        let url = urls.get(n).copied().flatten();
        for chunk in text.split_inclusive(' ') {
            let part = chunk.trim_end_matches(' ');
            let trailed = part.len() < chunk.len();
            if !part.is_empty() {
                word.push(Bit { text: part, style: *style, url });
            }
            if trailed {
                if !word.is_empty() {
                    fill.word(&word);
                    word.clear();
                }
                // The spaces go with the run they were written in: one in front of
                // a label is not part of the label, and a link that covered it would
                // answer a press on the gap before the word.
                fill.pending += 1;
                fill.pending_style = *style;
                fill.pending_url = url;
            }
        }
    }
    if !word.is_empty() {
        fill.word(&word);
    }
    // Nothing but spaces, or a run with no words in it, is an empty line and not no line.
    if !fill.line.is_empty() || fill.out.is_empty() {
        fill.out.push(Wrapped { runs: fill.line, links: fill.links });
    }
    fill.out
}

/// One part of a word: what a run contributed to it, and how that part is drawn.
pub struct Bit<'a> {
    pub text: &'a str,
    pub style: Style,
    pub url: Option<&'a str>,
}

/// The line `wrap_runs` is filling, and the spaces waiting for the next word.
pub struct Filling<'a> {
    pub out: Vec<Wrapped>,
    pub line: Vec<Run>,
    pub links: Vec<(usize, usize, String)>,
    pub used: usize,
    /// How many spaces have been seen and not yet put anywhere. They are written
    /// in front of the next word, and taken by a wrap, which is the one place they
    /// were a separator rather than part of the line.
    ///
    /// A count, and not a flag: a code line's indent and a box's padding are runs
    /// of spaces, and a row that collapsed them would be lying about the two
    /// things this drawing is for. Only the space *between* two words is one space.
    ///
    /// The style is the one the spaces were written in, not the next word's: a
    /// space in front of a link is not part of the link, and drawn in the link's
    /// underline it is a line running on past the word it belongs to.
    pub pending: usize,
    pub pending_style: Style,
    pub pending_url: Option<&'a str>,
    pub width: usize,
}

impl<'a> Filling<'a> {
    pub fn new(width: usize) -> Filling<'a> {
        Filling {
            out: Vec::new(),
            line: Vec::new(),
            links: Vec::new(),
            used: 0,
            pending: 0,
            pending_style: Style::new(),
            pending_url: None,
            width,
        }
    }

    pub fn break_line(&mut self) {
        self.out.push(Wrapped { runs: std::mem::take(&mut self.line), links: std::mem::take(&mut self.links) });
        self.used = 0;
        self.pending = 0;
    }

    /// One whole word, with the spaces in front of it: broken to the next line when
    /// it does not fit, and split when it is longer than a line by itself.
    ///
    /// The room a split gets is what is left of the line: a row that had already
    /// spent its indent splitting at the full width would draw the indent's worth of
    /// columns past the edge.
    pub fn word(&mut self, word: &[Bit<'a>]) {
        let wide: usize = word.iter().map(|bit| columns(bit.text)).sum();
        if self.used + self.pending + wide > self.width && !self.line.is_empty() {
            self.break_line();
        }
        if self.pending > 0 {
            if let Some(url) = self.pending_url {
                record(&mut self.links, self.used, self.pending, url);
            }
            push(&mut self.line, &" ".repeat(self.pending), self.pending_style);
            self.used += self.pending;
            self.pending = 0;
        }
        for bit in word {
            let mut text = bit.text;
            while columns(text) > self.width.saturating_sub(self.used).max(1) {
                let cut = split_at(text, self.width.saturating_sub(self.used).max(1));
                let (head, rest) = text.split_at(cut);
                let wide = columns(head);
                if let Some(url) = bit.url {
                    record(&mut self.links, self.used, wide, url);
                }
                push(&mut self.line, head, bit.style);
                self.break_line();
                text = rest;
            }
            let wide = columns(text);
            if let Some(url) = bit.url {
                record(&mut self.links, self.used, wide, url);
            }
            push(&mut self.line, text, bit.style);
            self.used += wide;
        }
    }
}

/// The same wrap where nothing on the line is a link: a code block's lines and the
/// detail panel's, which are not markdown and have no address on them.
pub fn wrap_plain(runs: &[Run], width: usize) -> Vec<Vec<Run>> {
    wrap_runs(runs, &[], width).into_iter().map(|wrapped| wrapped.runs).collect()
}

/// The runs of one screen line, and the columns of it that are links.
pub struct Wrapped {
    pub runs: Vec<Run>,
    /// `(column, width, address)` for each link on the line, in order.
    pub links: Vec<(usize, usize, String)>,
}

/// One link run's columns on a line, joined to the one before it when they touch
/// and go to the same place: a label is one link even when it is several words.
pub fn record(links: &mut Vec<(usize, usize, String)>, at: usize, wide: usize, url: &str) {
    if wide == 0 {
        return;
    }
    if let Some((last_at, last_wide, last_url)) = links.last_mut() {
        if last_url == url && *last_at + *last_wide == at {
            *last_wide += wide;
            return;
        }
    }
    links.push((at, wide, url.to_string()));
}

/// A line of code with its tabs turned into the spaces they stand for.
///
/// A tab is a character a file counts and the terminal does not paint: ratatui
/// drops a control character rather than expanding it to a tab stop, so a `\t`
/// indent would draw as no indent at all. Four columns is the width a tab is
/// counted as here, and it has to happen before anything measures a line, because
/// a tab that reached the screen would take its indent with it.
///
/// ponytail: one fixed width, not the stop a terminal would advance to. Nothing
/// drawn here is column-aligned through a tab, so a real tab stop would be code
/// spent on a case this file does not have.
pub fn untabbed(line: &str) -> String {
    line.replace('\t', "    ")
}

/// How many terminal columns a string draws in.
///
/// The one measurement this file wraps by. It is the same table ratatui lays a
/// line out by, so a line wrapped to a width is a line drawn in that width: a
/// character counted as one and painted as two is exactly the overflow this
/// replaced.
///
/// A control character counts one here and is dropped when painted, so a line with
/// a tab in it draws a column narrower than this says. Narrower is the safe way to
/// be wrong; over is not.
pub fn columns(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// How many bytes of `text` to take to fill `room` columns without going past it.
///
/// Never zero for a non-empty string: a glyph two columns wide in one column of
/// room still has to be taken whole, because half a glyph is not a cell and not
/// taking it would be a loop that never advances.
pub fn split_at(text: &str, room: usize) -> usize {
    let mut at = 0;
    let mut wide = 0;
    for ch in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if wide + w > room {
            break;
        }
        wide += w;
        at += ch.len_utf8();
    }
    if at == 0 {
        text.chars().next().map_or(0, char::len_utf8)
    } else {
        at
    }
}

/// Add text to the run being built, continuing the style it follows if it shares it.
pub fn push(line: &mut Vec<Run>, text: &str, style: Style) {
    match line.last_mut() {
        Some((last, styled)) if *styled == style => last.push_str(text),
        _ => line.push((text.to_string(), style)),
    }
}

/// How wide runs draw: their text in columns, which is what the screen counts.
pub fn runs_width(runs: &[Run]) -> usize {
    runs.iter().map(|(text, _)| columns(text)).sum()
}

/// Runs cut to `most` columns, with a mark that something was cut.
pub fn clip_runs(runs: &[Run], most: usize) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut used = 0;
    for (text, style) in runs {
        if used >= most {
            break;
        }
        let room = most - used;
        let wide = columns(text);
        if wide <= room {
            push(&mut out, text, *style);
            used += wide;
            continue;
        }
        // One column of the room goes to the mark, so the ellipsis is inside the
        // width rather than one column past it. `split_at` answers in bytes, which
        // is what a prefix of the string needs.
        let cut = &text[..split_at(text, room.saturating_sub(1))];
        push(&mut out, &format!("{cut}\u{2026}"), *style);
        used = most;
    }
    out
}

/// One line of text, cut to `most` characters with a mark that it was cut.
pub fn clip(text: &str, most: usize) -> String {
    let text = text.trim();
    if columns(text) <= most {
        return text.to_string();
    }
    let head = &text[..split_at(text, most.saturating_sub(1))];
    format!("{head}\u{2026}")
}

/// A panel's lines wrapped to a width, so its scroll offset counts what is on the
/// screen. Wrapped here rather than in the widget for the same reason the
/// transcript's own lines are: an offset that counted unwrapped lines would scroll
/// to the wrong place the moment a line ran past the box.
pub fn wrap_lines(lines: &[Line<'static>], width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for line in lines {
        let runs: Vec<Run> = line
            .spans
            .iter()
            .map(|s| (s.content.to_string(), s.style))
            .collect();
        for wrapped in wrap_plain(&runs, width) {
            out.push(Line::from(
                wrapped
                    .into_iter()
                    .map(|(text, style)| Span::styled(text, style))
                    .collect::<Vec<_>>(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_no_words_is_still_a_line() {
        for empty in ["", "   "] {
            assert_eq!(wrap_plain(&[(empty.to_string(), Style::new())], 20).len(), 1, "{empty:?}");
        }
        // And what fits its width to the last cell does not gain one.
        assert_eq!(wrap_plain(&[("abcd ".to_string(), Style::new())], 4).len(), 1);
    }
}
