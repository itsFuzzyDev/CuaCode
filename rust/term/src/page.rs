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
    match name {
        "chat" => ink::accent(),
        "fixed" => ink::code(),
        "good" => ink::done(),
        "warn" => ink::warn(),
        "quiet" => ink::quiet(),
        _ => ink::text(),
    }
}

/// The page under `page` in a report, in `room` columns. None when there is none, which is
/// a worker from before it wrote them.
pub fn page(report: &Value, room: usize) -> Option<Vec<Line<'static>>> {
    let rows = report.get("page")?.as_array()?;
    let room = room.min(WIDE);
    let said = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    // One set of columns for the whole page, so that figures line up from group to group.
    let widest = |key: &str| rows.iter().map(|r| columns(&said(r, key))).max().unwrap_or(0);
    let value = widest("value");
    let mut note = widest("note");
    let name = widest("row").max(rows.iter().filter(|r| said(r, "value") != "").map(|r| columns(&said(r, "head"))).max().unwrap_or(0));
    let mut name = name.min(room.saturating_sub(2 + GAP + value)).max(1);
    // A long name gives way to the bars, where there is width enough for both.
    if rows.iter().any(|r| r.get("bar").is_some()) {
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

    let bold = |colour: Color| Style::new().fg(colour).add_modifier(Modifier::BOLD);
    let line = |row: &Value| -> Vec<Line<'static>> {
        let colour = tone(&said(row, "tone"));
        if row.get("say").is_some() {
            let style = if said(row, "tone") == "strong" { bold(colour) } else { Style::new().fg(colour) };
            return vec![Line::styled(said(row, "say"), style)];
        }
        if let Some(parts) = row.get("meter").and_then(Value::as_array) {
            return vec![meter(parts, row.get("mark").and_then(Value::as_f64), room)];
        }
        let figure = format!("{:>value$}", said(row, "value"));
        if row.get("head").is_some() {
            // One with no figure has the row to itself.
            let head = clip(&said(row, "head"), if said(row, "value").is_empty() { room } else { name + 2 });
            let pad = " ".repeat((name + 2 + GAP).saturating_sub(columns(&head)));
            return vec![Line::from(vec![Span::styled(head, bold(colour)), Span::raw(pad), Span::styled(figure, bold(ink::text()))])];
        }
        if row.get("row").is_none() {
            return vec![Line::default()];
        }
        let label = clip(&said(row, "row"), name);
        let pad = " ".repeat(name + GAP - columns(&label));
        let mut out = vec![Span::raw("  "), Span::styled(label, Style::new().fg(ink::dim())), Span::raw(pad), Span::styled(figure, Style::new().fg(ink::text()))];
        if note > 0 {
            let beside = said(row, "note");
            let pad = " ".repeat(note - columns(&beside).min(note));
            // A share is a figure and lines up on its right. Words line up on their left.
            let (front, back) = if beside.ends_with('%') { (pad, String::new()) } else { (String::new(), pad) };
            out.push(Span::styled(format!("{}{front}{beside}{back}", " ".repeat(GAP)), Style::new().fg(ink::quiet())));
        }
        if let (Some(wide), Some(share)) = (bar, row.get("bar").and_then(Value::as_f64)) {
            out.push(Span::raw(" ".repeat(GAP)));
            let drawn = blocks(share, wide);
            let rest = wide - columns(&drawn).min(wide);
            out.push(Span::styled(drawn, Style::new().fg(colour)));
            if row.get("track").is_some() {
                out.push(Span::styled("\u{2591}".repeat(rest), Style::new().fg(ink::rule())));
            }
        }
        vec![Line::from(out)]
    };
    Some(rows.iter().flat_map(line).collect())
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
            let lines: Vec<String> = page(&report, room).unwrap().iter().map(Line::to_string).collect();
            assert!(lines.iter().skip(1).all(|l| columns(l) <= room), "{room}: {lines:#?}");
            let ends = |figure: &str| lines.iter().find_map(|l| l.find(figure).map(|at| columns(&l[..at]) + figure.len())).unwrap();
            assert_eq!(ends("707k"), ends("168k"), "{lines:#?}");
            assert_eq!(ends("707k"), ends("3.6k"), "{lines:#?}");
            assert!(lines[1].contains('\u{2502}'));
            assert!(lines[6].starts_with("A heading with no figure"), "{lines:#?}");
        }
        let wide: Vec<String> = page(&report, 96).unwrap().iter().map(Line::to_string).collect();
        assert!(wide[5].ends_with('\u{258f}') && wide[7].trim_end().ends_with("0%"), "{wide:#?}");
        assert!(page(&json!({}), 80).is_none());
    }
}
