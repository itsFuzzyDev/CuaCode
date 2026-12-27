//! What a model writes around its markdown, put into the markdown `cuacode_term` draws:
//! links by reference, bare addresses, the few HTML tags that turn up in a reply, and
//! what stands inside a quote. Text goes in and text comes out. Code is never touched.

use std::collections::HashMap;
use std::path::Path;

use cuacode_term::markdown::{autolink, code_span, dashed, fence_info, link, ordered, quote, task};
use cuacode_term::text::{Run, is_url};
use ratatui::style::{Modifier, Style};

use crate::theme;

/// Where `[this][ref]` goes, by what is in the second brackets.
pub type Refs = HashMap<String, String>;

/// `[ref]: https://example.com "title"` on a line of its own.
pub fn definition(line: &str) -> Option<(String, String)> {
    let (name, rest) = line.trim().strip_prefix('[')?.split_once("]:")?;
    let to = rest.split_whitespace().next()?.trim_matches(['<', '>']);
    (!name.starts_with('^') && !name.contains(']')).then(|| (name.to_lowercase(), to.to_string()))
}

pub fn refs(text: &str) -> Refs {
    text.lines().filter_map(definition).collect()
}

/// A stretch of prose in plain markdown.
pub fn plain(text: &str, refs: &Refs) -> String {
    let mut out: Vec<String> = Vec::new();
    // Inside a block of code that is quoted.
    let mut quoted = false;
    let mut blank = true;
    for line in text.split('\n') {
        if definition(line).is_some() {
            continue;
        }
        let trimmed = line.trim();
        // Under a blank line it is a divider, and under words it makes them a heading.
        if blank && dashed(trimmed) {
            out.push("***".into());
            continue;
        }
        blank = trimmed.is_empty();
        let Some((level, inside)) = quote(trimmed) else {
            quoted = false;
            out.extend(words(line, refs).split('\n').map(String::from));
            continue;
        };
        let bars = ">".repeat(level);
        if fence_info(inside).is_some() {
            quoted = !quoted;
        } else if quoted && !inside.is_empty() {
            out.push(format!("{bars} `` {inside} ``"));
        } else {
            out.push(format!("{bars} {}", within(inside, refs)));
        }
    }
    // The parser drops the line right under a row of bars, so it gets an empty one to drop.
    let row = |line: &str| line.trim_start().starts_with('|');
    for at in (1..out.len()).rev() {
        if row(&out[at - 1]) && !row(&out[at]) {
            out.insert(at, String::new());
        }
    }
    out.join("\n")
}

/// One line of a quote, where a list or a heading is only words to the parser.
fn within(line: &str, refs: &Refs) -> String {
    for (said, name) in [("NOTE", "Note"), ("TIP", "Tip"), ("IMPORTANT", "Important"), ("WARNING", "Warning"), ("CAUTION", "Caution")] {
        if line.eq_ignore_ascii_case(&format!("[!{said}]")) {
            return format!("**{name}**");
        }
    }
    if let Some(item) = ["- ", "* ", "+ "].iter().find_map(|mark| line.strip_prefix(mark)) {
        return match task(item) {
            Some((done, what)) => format!("{} {}", if done { '☑' } else { '☐' }, words(what, refs)),
            None => format!("• {}", words(item, refs)),
        };
    }
    let title = line.trim_start_matches('#');
    if title.len() < line.len() && title.starts_with(' ') {
        return format!("**{}**", words(title.trim(), refs));
    }
    words(line, refs)
}

/// One line, or one cell of a table.
pub fn words(line: &str, refs: &Refs) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        let whole = |used: usize| rest[..used].to_string();
        let (said, used) = if rest.starts_with('\\') {
            let used = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            (whole(used), used)
        } else if let Some((_, used)) = code_span(rest) {
            (whole(used), used)
        } else if let Some((label, url, used)) = link(rest) {
            // Not looked into for addresses: its label is often the address itself.
            let shown = rest.starts_with('!') && label.is_empty();
            (if shown { format!("[{url}](<{url}>)") } else { whole(used) }, used)
        } else if let Some((_, used)) = autolink(rest) {
            (whole(used), used)
        } else if let Some(found) = referred(rest, refs).or_else(|| note(rest)).or_else(|| tag(rest)).or_else(|| entity(rest)) {
            found
        } else if let Some(found) = bare(&line[..at], rest) {
            found
        } else {
            let used = rest.chars().next().map_or(1, char::len_utf8);
            (whole(used), used)
        };
        out.push_str(&said);
        at += used;
    }
    out
}

/// `[words][ref]`, `[ref][]` and `[ref]`, when there is such a reference.
fn referred(rest: &str, refs: &Refs) -> Option<(String, usize)> {
    let label = rest.strip_prefix('[')?.split(']').next()?;
    let first = label.len() + 2;
    let second = rest.get(first..)?.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(name, _)| name);
    let name = second.filter(|n| !n.is_empty()).unwrap_or(label);
    let to = refs.get(&name.to_lowercase())?;
    Some((format!("[{label}](<{to}>)"), first + second.map_or(0, |n| n.len() + 2)))
}

/// `[^1]` as the small figure it stands for, in the text and in front of the note.
fn note(rest: &str) -> Option<(String, usize)> {
    let (name, after) = rest.strip_prefix("[^")?.split_once(']')?;
    let small = raised(name, true)?;
    let colon = usize::from(after.starts_with(':'));
    Some((small, name.len() + 3 + colon))
}

fn raised(text: &str, up: bool) -> Option<String> {
    let set = if up { ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'] } else { ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'] };
    let small: Option<String> = text.chars().map(|c| c.to_digit(10).map(|d| set[d as usize])).collect();
    small.filter(|s| !s.is_empty())
}

/// An address with nothing around it. What ends the sentence is not part of it.
fn bare(before: &str, rest: &str) -> Option<(String, usize)> {
    if before.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '/') {
        return None;
    }
    let web = rest.starts_with("https://") || rest.starts_with("http://");
    if !web && !rest.starts_with("www.") {
        return None;
    }
    let mut url = &rest[..rest.find(|c: char| c.is_whitespace() || "<>`\"|".contains(c)).unwrap_or(rest.len())];
    loop {
        let shut = url.ends_with(')') && url.matches(')').count() > url.matches('(').count();
        let Some(less) = url.strip_suffix(['.', ',', ';', ':', '!', '?', '\'', '*', '_', ']']).or_else(|| url.strip_suffix(')').filter(|_| shut)) else { break };
        url = less;
    }
    if url.split_once("//").map_or(url.strip_prefix("www.").unwrap_or(""), |(_, host)| host).is_empty() {
        return None;
    }
    Some((if web { format!("<{url}>") } else { format!("[{url}](<https://{url}>)") }, url.len()))
}

/// The tags that say something in markdown, as that, and the ones that say nothing in a
/// terminal, gone. Any other `<` is a comparison or a type and stays.
fn tag(rest: &str) -> Option<(String, usize)> {
    if let Some(after) = rest.strip_prefix("<!--") {
        return after.find("-->").map(|end| (String::new(), end + 7));
    }
    rest.strip_prefix('<')?.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()).then_some(())?;
    let end = rest.find('>')?;
    let inside = rest[1..end].trim_end_matches('/').trim();
    let name = inside.trim_start_matches('/').split_whitespace().next()?.to_ascii_lowercase();
    let attr = |key: &str| {
        let from = inside.find(&format!("{key}="))? + key.len() + 1;
        let mark = inside[from..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
        inside[from + 1..].split(mark).next().map(String::from)
    };
    let closed = |name: &str| rest[end + 1..].find(&format!("</{name}>")).map(|at| (rest[end + 1..end + 1 + at].to_string(), end + 1 + at + name.len() + 3));
    let said = match name.as_str() {
        "br" => "\n".into(),
        "hr" => "\n\n***\n".into(),
        "b" | "strong" => "**".into(),
        "i" | "em" => "*".into(),
        "s" | "del" | "strike" => "~~".into(),
        "code" | "kbd" | "tt" | "samp" => "`".into(),
        "a" if !inside.starts_with('/') => {
            let (label, used) = closed("a")?;
            return Some((format!("[{label}](<{}>)", attr("href")?), used));
        }
        "img" => {
            let src = attr("src")?;
            format!("![{}](<{src}>)", attr("alt").filter(|a| !a.is_empty()).unwrap_or("image".into()))
        }
        "sup" | "sub" if !inside.starts_with('/') => match closed(&name).and_then(|(text, used)| Some((raised(&text, name == "sup")?, used))) {
            Some(small) => return Some(small),
            None => String::new(),
        },
        "sup" | "sub" | "u" | "p" | "div" | "span" | "small" | "center" | "font" | "details" | "summary" | "mark" | "ins" => String::new(),
        _ => return None,
    };
    Some((said, end + 1))
}

/// `&lt;` and the like. A character that would be markdown is kept from being it.
fn entity(rest: &str) -> Option<(String, usize)> {
    let name = &rest.strip_prefix('&')?[..rest.find(';').filter(|&at| at < 12)? - 1];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        "reg" => '®',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "rarr" => '→',
        "larr" => '←',
        "times" => '×',
        "bull" => '•',
        "middot" => '·',
        "deg" => '°',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = digits.strip_prefix(['x', 'X']).map_or_else(|| digits.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
            char::from_u32(code).filter(|c| !c.is_control())?
        }
    };
    Some((if "\\`*_[]<>~#|".contains(c) { format!("\\{c}") } else { c.to_string() }, name.len() + 2))
}

/// Whether what follows this line, set in from it, belongs to a list.
pub fn item(line: &str) -> bool {
    ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark)) || ordered(line).is_some()
}

/// The runs of a line and where each of them goes. The address after a link's words is
/// taken away, since pointing at them says it, except where nothing can be pointed at.
pub fn linked(runs: Vec<Run>) -> (Vec<Run>, Vec<Option<String>>) {
    let is_link = |style: &Style| style.add_modifier.contains(Modifier::UNDERLINED);
    let (mut out, mut urls): (Vec<Run>, Vec<Option<String>>) = (Vec::new(), Vec::new());
    let mut from = 0;
    for (text, style) in runs {
        if is_link(&style) {
            out.push((text, style));
            urls.push(None);
            continue;
        }
        let written = text.strip_prefix(" (").and_then(|t| t.strip_suffix(')')).filter(|_| from < out.len()).map(String::from);
        let shown = written.is_some();
        close(&out, &mut urls, from, written.clone());
        if !shown || theme::few() {
            out.push((text, style));
            urls.push(written.map(|url| address(&url)));
        }
        from = out.len();
    }
    close(&out, &mut urls, from, None);
    (out, urls)
}

/// Every run from `from` on is one link, and goes where it says or is itself an address.
fn close(runs: &[Run], urls: &mut [Option<String>], from: usize, to: Option<String>) {
    if from >= runs.len() {
        return;
    }
    let said: String = runs[from..].iter().map(|(t, _)| t.as_str()).collect();
    let to = to.or_else(|| is_url(&said).then(|| said.clone())).or_else(|| said.contains('@').then(|| format!("mailto:{said}")));
    let to = to.map(|url| address(&url));
    urls[from..].iter_mut().for_each(|slot| slot.clone_from(&to));
}

/// An address as it is, and a file by where it is, without the line it was named with.
fn address(url: &str) -> String {
    if url.contains("://") || url.starts_with("mailto:") {
        return url.to_string();
    }
    let path = url.split('#').next().unwrap_or(url);
    let path = path.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':' || c == '-');
    let path = if path.is_empty() || !url[path.len()..].starts_with([':', '#']) { url.split('#').next().unwrap_or(url) } else { path };
    if path.starts_with(['/', '~']) { path.to_string() } else { Path::new(&cuacode::session::working_dir()).join(path).display().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_around_the_markdown_becomes_markdown() {
        let all = refs("[1]: https://e.com/ref \"title\"\n[Docs]: <https://e.com/docs>\n[^1]: a note");
        for (text, want) in [
            ("see [ref][1], [docs][] and [Docs]", "see [ref](<https://e.com/ref>), [docs](<https://e.com/docs>) and [Docs](<https://e.com/docs>)"),
            ("[not one] and a[0]", "[not one] and a[0]"),
            ("at https://e.com/a_b?q=1, or (https://e.com/x_(y)).", "at <https://e.com/a_b?q=1>, or (<https://e.com/x_(y)>)."),
            ("www.e.com. xhttps://e.com", "[www.e.com](<https://www.e.com>). xhttps://e.com"),
            ("<https://e.com> [a](https://e.com) `https://e.com`", "<https://e.com> [a](https://e.com) `https://e.com`"),
            ("**https://e.com**", "**<https://e.com>**"),
            ("<b>x</b> <kbd>y</kbd> E=mc<sup>2</sup> H<sub>2</sub>O", "**x** `y` E=mc² H₂O"),
            ("<a href=\"https://e.com\">there</a> <!-- no --><span class=\"q\">s</span>", "[there](<https://e.com>) s"),
            ("Vec<String> and a < b > c, `<b>`", "Vec<String> and a < b > c, `<b>`"),
            ("a &amp; b &lt;b&gt; &#42; &nope; R&D;", "a & b \\<b\\> \\* &nope; R&D;"),
            ("a note[^1] \\[1] \\https", "a note¹ \\[1] \\https"),
        ] {
            assert_eq!(words(text, &all), want, "{text}");
        }
    }

    #[test]
    fn a_line_is_read_by_what_it_is_in() {
        let none = Refs::new();
        for (text, want) in [
            ("a\n\n---\n\nb", "a\n\n***\n\nb"),
            ("Title\n---", "Title\n---"),
            ("> - one\n> - [x] two\n> # Three", "> • one\n> ☑ two\n> **Three**"),
            ("> [!NOTE]\n> ```sh\n> ls *a*\n> ```\n> x", "> **Note**\n> `` ls *a* ``\n> x"),
            ("a<br>b", "a\nb"),
            ("[1]: https://e.com\nx", "x"),
        ] {
            assert_eq!(plain(text, &none), want, "{text}");
        }
    }

    #[test]
    fn a_file_is_where_it_is_and_an_address_is_itself() {
        let here = Path::new(&cuacode::session::working_dir()).to_path_buf();
        assert_eq!(address("src/main.rs:12"), here.join("src/main.rs").display().to_string());
        assert_eq!(address("main.rs:12-20"), here.join("main.rs").display().to_string());
        assert_eq!(address("/a/b2"), "/a/b2");
        assert_eq!(address("/a/b.rs#L12"), "/a/b.rs");
        assert_eq!(address("https://e.com:80#x"), "https://e.com:80#x");
    }
}
