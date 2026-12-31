//! A page of figures the worker wrote, `/context` and `/usage`: its words and numbers as
//! they came, in columns. `handler/page.py` says what the rows are.

use std::time::{Duration, Instant};

use cuacode::wire::Event;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::ink;
use crate::text::{clip, columns};

/// The widest the whole page is worth being: a figure is read across from its name.
const WIDE: usize = 96;
/// The longest bar, and the shortest one that is still a comparison.
const BAR: (usize, usize) = (24, 6);
const GAP: usize = 3;

/// Keeps an open page in step with the chat: asked for again when something it counts has
/// changed, and no more often than this.
const EVERY: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Fresh {
    asked: Option<Instant>,
    changed: bool,
}

impl Fresh {
    /// The page was just asked for.
    pub fn asked(&mut self) {
        (self.asked, self.changed) = (Some(Instant::now()), false);
    }

    /// Note an event that moves the figures.
    pub fn hear(&mut self, ev: &Event) {
        self.changed |= matches!(ev.state(), "usage" | "tool_output" | "done" | "cancelled" | "error" | "compacting");
    }

    /// When to ask again. None with nothing new to say.
    pub fn due(&self) -> Option<Instant> {
        self.asked.filter(|_| self.changed).map(|at| at + EVERY)
    }
}

fn tone(name: &str) -> Color {
    if let Some(step) = name.strip_prefix("fixed-").and_then(|n| n.parse::<u8>().ok()) {
        return darker(ink::code(), step);
    }
    match name {
        "chat" => ink::accent(),
        "fixed" => ink::code(),
        "good" => ink::done(),
        "warn" => ink::warn(),
        "quiet" => ink::quiet(),
        "read" => ink::read(),
        "run" => ink::run(),
        "think" => ink::think(),
        "edit" => ink::edit(),
        "look" => ink::look(),
        _ => ink::text(),
    }
}

/// The same colour, a step darker each time. A terminal with few colours has the one.
fn darker(colour: Color, steps: u8) -> Color {
    let part = |c: u8| (f32::from(c) * (1.0 - 0.12 * f32::from(steps.min(4)))).round() as u8;
    match colour {
        Color::Rgb(r, g, b) => Color::Rgb(part(r), part(g), part(b)),
        other => other,
    }
}

/// The page a report has under `which`, in `room` columns: `page`, or the `more` that goes
/// under it. None when there is none, which is a worker from before it wrote them.
pub fn page(report: &Value, which: &str, room: usize) -> Option<Vec<Line<'static>>> {
    let rows = report.get(which)?.as_array()?;
    let room = room.min(WIDE);
    let said = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    // Bars of a whole have columns of their own. The rest of the page has one set, so that
    // figures line up from group to group.
    let (whole, rest): (Vec<&Value>, Vec<&Value>) = rows.iter().partition(|r| r.get("track").is_some());
    let (whole, rest) = (Columns::of(&whole, room), Columns::of(&rest, room));

    let bold = |colour: Color| Style::new().fg(colour).add_modifier(Modifier::BOLD);
    let line = |row: &Value| -> Vec<Line<'static>> {
        let track = row.get("track").is_some();
        let Columns { name, value, note, bar } = if track { whole } else { rest };
        let colour = tone(&said(row, "tone"));
        if row.get("say").is_some() {
            let style = if said(row, "tone") == "strong" { bold(colour) } else { Style::new().fg(colour) };
            let (left, right) = (said(row, "say"), said(row, "right"));
            // What is at the far end goes when there is no room for both.
            let between = room.saturating_sub(columns(&left) + columns(&right));
            if right.is_empty() || between < GAP {
                return vec![Line::styled(left, style)];
            }
            return vec![Line::from(vec![Span::styled(left, style), Span::raw(" ".repeat(between)), Span::styled(right, Style::new().fg(ink::text()))])];
        }
        if let Some(totals) = row.get("stats").and_then(Value::as_array) {
            return stats(totals, row.get("spark").and_then(Value::as_array).map_or(&[], Vec::as_slice), room);
        }
        if let Some(parts) = row.get("meter").and_then(Value::as_array) {
            return vec![meter(parts, row.get("mark").and_then(Value::as_f64), room)];
        }
        let figure = format!("{:>value$}", said(row, "value"));
        if row.get("head").is_some() {
            // One with no figure has the row to itself.
            let head = clip(&said(row, "head"), if said(row, "value").is_empty() { room } else { name + 2 });
            let pad = " ".repeat((name + 2 + GAP).saturating_sub(columns(&head)));
            let mut out = vec![Span::styled(head, bold(colour))];
            if !said(row, "value").is_empty() {
                out.extend([Span::raw(pad), Span::styled(figure, bold(ink::text()))]);
            }
            // What it means goes when there is no room to say it.
            let beside = said(row, "note");
            if !beside.is_empty() && out.iter().map(Span::width).sum::<usize>() + GAP + columns(&beside) <= room {
                let colour = if said(row, "tone") == "warn" { ink::warn() } else { ink::quiet() };
                out.push(Span::styled(" ".repeat(GAP) + &beside, Style::new().fg(colour)));
            }
            return vec![Line::from(out)];
        }
        if row.get("row").is_none() {
            return vec![Line::default()];
        }
        let swatch = row.get("swatch").is_some();
        let drawn = bar.zip(row.get("bar").and_then(Value::as_f64)).map(|(wide, share)| {
            let drawn = blocks(share, wide);
            let rest = wide - columns(&drawn).min(wide);
            [Span::styled(drawn, Style::new().fg(colour)), Span::styled(if track { "\u{2591}".repeat(rest) } else { String::new() }, Style::new().fg(ink::rule()))]
        });
        let label = clip(&said(row, "row"), name);
        let pad = " ".repeat(name + GAP - columns(&label));
        let lead = if swatch { Span::styled("\u{2588} ", Style::new().fg(colour)) } else { Span::raw("  ") };
        let mut out = vec![lead, Span::styled(label, Style::new().fg(if swatch { ink::text() } else { ink::dim() })), Span::raw(pad)];
        if track && let Some(drawn) = drawn.clone() {
            out.extend(drawn);
            out.push(Span::raw(" ".repeat(GAP)));
        }
        out.push(Span::styled(figure, Style::new().fg(ink::text())));
        let beside = said(row, "note");
        let fits = 2 + name + 2 * GAP + value + columns(&beside) <= room;
        if note > 0 || (row.get("bar").is_none() && !beside.is_empty() && fits) {
            let pad = " ".repeat(note - columns(&beside).min(note));
            // A share is a figure and lines up on its right. Words line up on their left.
            let (front, back) = if beside.ends_with('%') { (pad, String::new()) } else { (String::new(), pad) };
            out.push(Span::styled(format!("{}{front}{beside}{back}", " ".repeat(GAP)), Style::new().fg(ink::quiet())));
        }
        if let Some(drawn) = drawn.filter(|_| !track) {
            out.push(Span::raw(" ".repeat(GAP)));
            out.extend(drawn);
        }
        vec![Line::from(out)]
    };
    Some(rows.iter().flat_map(line).collect())
}

/// How wide each column is, for the rows that share them.
#[derive(Clone, Copy)]
struct Columns {
    name: usize,
    value: usize,
    /// None is 0, and so is a note there is no room for.
    note: usize,
    bar: Option<usize>,
}

impl Columns {
    fn of(rows: &[&Value], room: usize) -> Columns {
        let wide = |row: &Value, key: &str| columns(row.get(key).and_then(Value::as_str).unwrap_or(""));
        let widest = |key: &str| rows.iter().map(|r| wide(r, key)).max().unwrap_or(0);
        let value = widest("value");
        // A heading's note is after its figure and is in no column. Where there are bars, only a
        // note that has one beside it is, so that no other note pushes the bars away.
        let barred = rows.iter().any(|r| r.get("bar").is_some());
        let mut note = rows.iter().filter(|r| r.get("row").is_some() && (!barred || r.get("bar").is_some())).map(|r| wide(r, "note")).max().unwrap_or(0);
        let name = widest("row").max(rows.iter().filter(|r| wide(r, "value") > 0).map(|r| wide(r, "head")).max().unwrap_or(0));
        let mut name = name.min(room.saturating_sub(2 + GAP + value)).max(1);
        // A long name gives way to the bars, where there is width enough for both.
        if barred {
            let beside = 2 + 3 * GAP + value + note + BAR.0 / 2;
            name = if room >= beside + 24 { name.min(room - beside) } else { name };
        }
        if name + 2 + 2 * GAP + value + note > room {
            // The name first: what is counted matters more than what is said beside it.
            let left = room.saturating_sub(2 + 2 * GAP + value + note);
            if left >= 16 { name = left } else { note = 0 }
        }
        let used = 2 + name + GAP + value + if note > 0 { GAP + note } else { 0 };
        let bar = Some(room.saturating_sub(used + GAP).min(BAR.0)).filter(|&n| n >= BAR.1);
        Columns { name, value, note, bar }
    }
}

/// Totals side by side, each under its name, and a small chart after the last. One to a line
/// where they do not fit.
fn stats(totals: &[Value], spark: &[Value], room: usize) -> Vec<Line<'static>> {
    let said = |total: &Value, at: usize| total.get(at).and_then(Value::as_str).unwrap_or("").to_string();
    let (quiet, bold) = (Style::new().fg(ink::quiet()), Style::new().fg(ink::text()).add_modifier(Modifier::BOLD));
    let chart: String = spark.iter().filter_map(Value::as_f64).map(|n| {
        // Something is seen for what is there at all, and a day with nothing is a gap.
        let step = (n.clamp(0.0, 1.0) * 8.0).round() as usize;
        [' ', '\u{2581}', '\u{2582}', '\u{2583}', '\u{2584}', '\u{2585}', '\u{2586}', '\u{2587}', '\u{2588}'][if n > 0.0 { step.max(1) } else { 0 }]
    }).collect();
    let chart = Span::styled(chart, Style::new().fg(ink::accent()));
    let cell = totals.iter().map(|t| columns(&said(t, 0)).max(columns(&said(t, 1)))).max().unwrap_or(0) + 2 * GAP;
    if cell * totals.len() + chart.width() > room {
        let mut lines: Vec<Line<'static>> = totals.iter().map(|t| Line::from(vec![Span::styled(format!("{:<cell$}", said(t, 0)), quiet), Span::styled(said(t, 1), bold)])).collect();
        lines.push(Line::from(chart));
        return lines;
    }
    let across = |at: usize, style: Style| totals.iter().map(|t| Span::styled(format!("{:<cell$}", said(t, at)), style)).collect::<Vec<_>>();
    let mut values = across(1, bold);
    values.push(chart);
    vec![Line::from(across(0, quiet)), Line::from(values)]
}

/// A bar to an eighth of a cell. What is there at all is seen, and what is not is not.
fn blocks(share: f64, wide: usize) -> String {
    let eighths = (share.clamp(0.0, 1.0) * wide as f64 * 8.0).round() as usize;
    let eighths = if share > 0.0 { eighths.max(1) } else { 0 };
    let part = ["", "\u{258f}", "\u{258e}", "\u{258d}", "\u{258c}", "\u{258b}", "\u{258a}", "\u{2589}"][eighths % 8];
    "\u{2588}".repeat(eighths / 8) + part
}

/// Shares of one whole end to end, the rest of it empty, and a point marked on it.
fn meter(parts: &[Value], mark: Option<f64>, room: usize) -> Line<'static> {
    let mut cells: Vec<(char, Color)> = Vec::with_capacity(room);
    let mut upto = 0.0;
    for part in parts {
        let share = part.get(0).and_then(Value::as_f64).unwrap_or(0.0);
        upto += share;
        let to = (upto * room as f64).round() as usize;
        let to = if share > 0.0 { to.max(cells.len() + 1) } else { to };
        cells.resize(to.clamp(cells.len(), room.max(cells.len())), ('\u{2588}', tone(part.get(1).and_then(Value::as_str).unwrap_or(""))));
    }
    cells.truncate(room);
    cells.resize(room, ('\u{2591}', ink::rule()));
    if let Some(at) = mark.map(|m| (m * room as f64) as usize).filter(|&at| at < room) {
        cells[at] = ('\u{2502}', ink::warn());
    }
    Line::from(cells.chunk_by(|a, b| a.1 == b.1).map(|run| Span::styled(run.iter().map(|c| c.0).collect::<String>(), Style::new().fg(run[0].1))).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_page_is_asked_for_again_only_when_something_changed() {
        let ev = |state: &str| cuacode::wire::parse(&format!(r#"{{"type":"status","id":"a","data":{{"state":"{state}"}}}}"#)).unwrap();
        let mut fresh = Fresh::default();
        fresh.hear(&ev("usage"));
        assert!(fresh.due().is_none(), "never asked for");
        fresh.asked();
        fresh.hear(&ev("rate"));
        assert!(fresh.due().is_none());
        fresh.hear(&ev("usage"));
        assert!(fresh.due().is_some_and(|at| at > Instant::now()));
        fresh.asked();
        assert!(fresh.due().is_none());
    }

    #[test]
    fn figures_line_up_and_the_page_fits_any_width() {
        let report = json!({ "page": [
            { "say": "738k of 1m tokens used, 70%", "tone": "strong" },
            { "meter": [[0.67, "chat"], [0.001, "fixed"]], "mark": 0.9 },
            {},
            { "head": "This chat", "value": "707k", "tone": "chat" },
            { "row": "Commands and edits it wrote", "value": "168k", "note": "16%", "bar": 1.0, "tone": "chat" },
            { "row": "Your messages", "value": "3.6k", "note": "<1%", "bar": 0.0001, "tone": "chat" },
            { "head": "A heading with no figure", "value": "" },
            { "row": "Nothing", "value": "0", "note": "0%", "bar": 0.0, "tone": "chat" },
        ]});
        for room in [30, 44, 60, 96, 200] {
            let lines: Vec<String> = page(&report, "page", room).unwrap().iter().map(Line::to_string).collect();
            assert!(lines.iter().skip(1).all(|l| columns(l) <= room), "{room}: {lines:#?}");
            let ends = |figure: &str| lines.iter().find_map(|l| l.find(figure).map(|at| columns(&l[..at]) + figure.len())).unwrap();
            assert_eq!(ends("707k"), ends("168k"), "{lines:#?}");
            assert_eq!(ends("707k"), ends("3.6k"), "{lines:#?}");
            assert!(lines[1].contains('\u{2502}'));
            assert!(lines[6].starts_with("A heading with no figure"), "{lines:#?}");
        }
        let wide: Vec<String> = page(&report, "page", 96).unwrap().iter().map(Line::to_string).collect();
        assert!(wide[5].ends_with('\u{258f}') && wide[7].trim_end().ends_with("0%"), "{wide:#?}");
        assert!(page(&json!({}), "page", 80).is_none());
    }

    #[test]
    fn the_short_page_fits_any_width_and_names_the_colours_of_its_bar() {
        let report = json!({ "page": [
            { "say": "64% full", "tone": "strong", "right": "72k left" },
            { "meter": [[0.4, "read"], [0.24, "fixed-2"]], "mark": 0.8 },
            { "row": "Files it read", "value": "80k", "note": "", "tone": "read", "swatch": true },
            { "row": "Setup", "value": "48k", "note": "", "tone": "fixed-2", "swatch": true },
            { "row": "Session", "value": "42% used", "note": "resets in 3h", "bar": 0.42, "tone": "chat", "track": true },
            { "head": "Setup", "value": "26k", "note": "always there", "tone": "strong" },
            { "head": "Ollama", "value": "", "note": "running low", "tone": "warn" },
            { "stats": [["This chat", "1.3m"], ["Today", "142k"], ["Last 7 days", "2.1m"]], "spark": [0.0, 0.01, 1.0] },
        ]});
        for room in [30, 44, 60, 96, 200] {
            let lines = page(&report, "page", room).unwrap();
            let text: Vec<String> = lines.iter().map(Line::to_string).collect();
            assert!(text.iter().all(|l| columns(l) <= room), "{room}: {text:#?}");
            assert_eq!(columns(&text[0]), room.min(WIDE), "{text:#?}");
            assert!(text[5].starts_with("Setup") && text[5].contains("26k") && text[6] == "Ollama   running low", "{text:#?}");
            assert_eq!(lines[6].spans.last().unwrap().style.fg, Some(ink::warn()));
            assert!(text[0].starts_with("64% full") && text[0].ends_with("72k left"));
            // The colour in front of a name is the one its part of the bar has.
            assert_eq!((lines[2].spans[0].style.fg, lines[3].spans[0].style.fg), (Some(ink::read()), Some(tone("fixed-2"))));
            assert_ne!(tone("fixed-2"), tone("fixed"));
            assert_eq!(lines[1].spans[0].style.fg, Some(ink::read()));
            for total in ["1.3m", "142k", "2.1m"] {
                assert!(text.iter().any(|l| l.contains(total)), "{room}: {text:#?}");
            }
            assert!(text.last().unwrap().ends_with(" \u{2581}\u{2588}"), "{room}: {text:#?}");
        }
        let wide: Vec<String> = page(&report, "page", 96).unwrap().iter().map(Line::to_string).collect();
        assert!(wide[4].starts_with("  Session   \u{2588}") && wide[4].find("42% used") > wide[4].find('\u{2591}'), "{wide:#?}");
    }

    #[test]
    fn a_note_with_no_bar_does_not_push_the_bars_away() {
        let report = json!({ "more": [
            { "row": "From cache", "value": "86%", "note": "usually costs less", "tone": "chat" },
            { "row": "Today", "value": "142k", "note": "", "bar": 1.0, "tone": "chat" },
        ]});
        for room in [24, 30, 44, 96] {
            let lines: Vec<String> = page(&report, "more", room).unwrap().iter().map(Line::to_string).collect();
            assert!(lines.iter().all(|l| columns(l) <= room), "{room}: {lines:#?}");
            assert_eq!(lines[0].contains("usually costs less"), room >= 44, "{lines:#?}");
            assert!(lines[1].starts_with("  Today        142k") && (room < 30 || lines[1].contains("142k   \u{2588}")), "{room}: {lines:#?}");
        }
    }
}
