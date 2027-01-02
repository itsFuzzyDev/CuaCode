//! One frame. From the top: the header, the chat with its rail, a panel or a list, the
//! pill, and the message.

use std::time::{Duration, Instant};

use cuacode::cache::Cache;
use cuacode::models::{Can, UNKNOWN, readable};
use cuacode::setting::{KEYS, mode_name};
use cuacode::steps::{self, JOIN};
use cuacode::transcript::{Row, wrap_text};
use cuacode::version::News;
use cuacode::wire::Goal;
use cuacode_term::Opened;
use cuacode_term::ask::Ask;
use cuacode_term::text::{Run, columns, hyperlinks, runs_width, wrap_lines};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};

use crate::app::{App, Hit, Place, REST, SPIN_EVERY, View, number};
use crate::composer::Topic;
use crate::chat::{Look, Paint, Part, last_words};
use crate::icons;
use crate::kids::{Group, Line as Entry, Pick};
use crate::menu::{EFFORTS, Item, Kind, Menu, ROWS, Slot};
use crate::update::Step;
use crate::pill::{self, Pill, dots};
use crate::rail;
use crate::theme;
use crate::watch::{self, Size};

/// The columns the rail and the air beside it take. Always kept free, so the text does
/// not wrap differently once there is a first message.
const RAIL: u16 = 8;
const PREVIEW: u16 = 50;

/// The widest the screen's one column gets. Past it a line is too long to read back from,
/// and the rest of the window is left on both sides.
const WIDEST: u16 = 124;
/// From a box's edge to its icons, and from the icons to the text. The chat's marks and
/// words stand on the same two columns.
const PAD: u16 = 2;

/// What a window this size has room for.
struct Fit {
    /// The columns the screen is drawn in.
    across: Rect,
    /// Too narrow for the rail and the margin.
    narrow: bool,
    /// Too small for more than one row of what is waiting, or for a box around the pill.
    flat: bool,
    /// The pill is in the top edge of the message's box, and not in one of its own.
    edge: bool,
    /// Tall enough for air: around the edges, and inside the message box.
    tall: bool,
    header: bool,
    /// The most rows the message gets.
    text: usize,
}

impl Fit {
    fn of(area: Rect, boxed: bool) -> Fit {
        let (w, h) = (area.width, area.height);
        let narrow = w < 60;
        let width = if narrow { w } else { (w - 4).min(WIDEST) };
        Fit {
            across: Rect { x: area.x + (w - width) / 2, width, ..area },
            narrow,
            flat: narrow || h < 24,
            edge: !boxed || narrow || h < 24,
            tall: h >= 28,
            header: h >= 14,
            text: if h < 14 { 1 } else { (h as usize / 3).clamp(1, 10) },
        }
    }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let fit = Fit::of(area, app.boxed);
    // Where the pointer was on the frame before, which is what it is on until this one is up.
    app.over = app.hover.and_then(|at| app.hit(at));
    app.hits.clear();
    let caret = {
        let buf = f.buffer_mut();
        buf.set_style(area, Style::new().bg(theme::page()).fg(theme::text()));
        let caret = frame(buf, area, &fit, app);
        let pictures = app.pictures.notice(buf);
        app.strips.out.extend(pictures);
        if app.watched().is_none() || app.size == Size::Hidden {
            app.strips.out.extend(app.live.stop());
        }
        caret
    };
    if let Some(at) = caret {
        f.set_cursor_position(at);
    }
}

/// Everything, from the bottom up: the message keeps its rows and the chat gets what is
/// left. Returns where the caret goes.
fn frame(buf: &mut Buffer, area: Rect, fit: &Fit, app: &mut App) -> Option<Position> {
    if area.width < 12 || area.height < 4 {
        app.live.watch(None);
        return None;
    }
    let across = fit.across;
    app.draft_width = (across.width as usize).saturating_sub(13).max(1);
    let rows = app.draft.rows(app.draft_width);
    let shown = rows.len().min(fit.text);
    let air = u16::from(fit.tall);
    let mut below = area.bottom() - air;
    let take = |below: &mut u16, height: u16| {
        let height = height.min(*below);
        *below -= height;
        Rect { y: *below, height, ..across }
    };
    // What is heard goes after what is typed, and under it where that leaves too little room.
    let left = app.draft_width.saturating_sub(columns_of(app, rows[rows.len() - 1]));
    let under = app.hearing().is_some() && !app.draft.is_empty() && (rows.len() > shown || left < HEARD);
    let chip = chip_rows(fit, app);
    let message = take(&mut below, shown as u16 + 3 + u16::from(under) + chip);
    let pill_at = (!fit.edge && app.pill().is_some()).then(|| take(&mut below, 3));
    let top = if fit.header { 2 + air } else { 0 };
    // A worker and the board say where they are and what leads back.
    let crumbs_at = Rect { y: top, height: 1, ..across };
    let top = if app.view == View::Chat { top } else { top + 1 + air };
    let waiting = steps::waiting(&app.log);
    let waiting_at = (!waiting.is_empty()).then(|| {
        let rows = waiting.len().min(if fit.flat { 1 } else { WAITING });
        take(&mut below, rows as u16)
    });
    // Whatever opens leaves the chat a few rows, so that what it is about can be seen.
    let room = (below.saturating_sub(top) as usize).saturating_sub(if fit.header { 3 } else { 0 });
    let panel = if let Some(ask) = &mut app.prompt {
        let panel = ask_panel(ask, across.width as usize, room);
        Some((take(&mut below, panel.lines.len() as u16 + 2), panel))
    } else {
        None
    };
    let list = app.menu.as_mut().filter(|_| panel.is_none()).map(|m| {
        // A list of models has headings, and room under it for the effort. The settings and
        // the lists with headings are seen whole where they can be.
        let most = match m.kind {
            Kind::Models => 14.min(room.saturating_sub(7)).max(ROWS),
            Kind::Config => 17.min(room.saturating_sub(5)).max(ROWS),
            Kind::Clock | Kind::Computer | Kind::Apps | Kind::Size | Kind::Agents | Kind::Work => 12.min(room.saturating_sub(5)).max(ROWS),
            _ => ROWS,
        };
        let rows = m.slots().len().clamp(1, most);
        // The effort goes with the chat's own model, and has a row and some air of its own.
        m.tuned = m.role.is_none() && m.line.is_none() && m.models.tunes() && m.ready && room >= rows + 7;
        // A picker has a line across the top, its title and the keys, with air between
        // where there is room. A list for a word being typed is only its rows.
        let extra = match m.anchor {
            Some(_) => 0,
            None if m.tuned => 7,
            None if room >= rows + 5 => 5,
            None => 2,
        };
        m.dial = false;
        let height = if let Some(plan) = dial_plan(m, across.width, room) {
            m.dial = true;
            plan.height
        } else {
            (rows + extra).min(room)
        };
        m.fit(if m.dial { rows } else { height.saturating_sub(extra) });
        (take(&mut below, height as u16), extra)
    });

    // The window being watched is over all that. What opens under it comes first, and it is
    // left out for as long as there is no room for both.
    let watching = watch::rows(app, area, across.width, below.saturating_sub(top)).map(|rows| take(&mut below, rows));

    // The last line of the chat keeps clear of whatever is under it. The row between is where
    // a word like `Copied` goes, so that it is never over the text.
    let clear = 1.min(below.saturating_sub(top));
    below -= clear;
    let chat = Rect { y: top, width: across.width - if fit.narrow { 0 } else { RAIL }, height: below.saturating_sub(top), ..across };
    if fit.header {
        header(buf, Rect { y: air, height: 1, ..across }, fit, app);
    }
    if app.view != View::Chat && crumbs_at.y < below {
        crumbs(buf, crumbs_at, fit, app);
    }
    let whole = Rect { width: across.width, ..chat };
    match app.view {
        View::Board if app.opened.is_none() => board(buf, whole, fit, app),
        View::Board => {}
        _ => chat_rows(buf, chat, fit, app),
    }
    if app.log.rows.is_empty() && app.opened.is_none() {
        match app.view {
            View::Chat => recents(buf, whole, fit, app),
            View::Kid(_) => nothing_yet(buf, whole, fit, app),
            View::Board => {}
        }
    }
    let page = app.copying(None);
    let more = app.more_hint();
    if let Some(open) = &mut app.opened {
        opened(buf, Rect { x: across.x, width: across.width, ..chat }, open, page, more, &mut app.hits);
    } else if !fit.narrow {
        rail_marks(buf, chat, across.right(), app);
    }
    if app.opened.is_none() && clear > 0 {
        let end = corner(buf, chat, app);
        if panel.is_none() && list.is_none() {
            cache_pill(buf, chat, end, app);
            untold(buf, chat, end, app);
        }
    }
    if app.opened.is_none() {
        goal_pill(buf, Rect { width: across.width, height: chat.height + clear, ..chat }, fit, app);
    }
    if panel.is_some() {
        app.pictures.shut();
    } else if list.is_none() && app.opened.is_none() && let Some(image) = app.beside() {
        app.pictures.float(buf, Rect { width: across.width, ..chat }, &image, app.hover);
    }
    app.pictures.large(buf, Rect { width: across.width, ..chat });
    if let Some(at) = watching {
        watch::draw(buf, at, app);
    }
    if let Some((at, panel)) = &panel {
        panel.draw(buf, *at, &mut app.hits);
    }
    if let (Some((at, extra)), Some(menu)) = (list, &app.menu) {
        menu_rows(buf, at, menu, extra, area.width < 60, app.born.elapsed(), &mut app.hits);
    }
    if let Some(at) = waiting_at {
        waiting_rows(buf, at, fit, app, &waiting);
    }
    let caret = composer(buf, message, fit, app, &rows, shown, chip > 0);
    if let Some(at) = pill_at.or((fit.edge && message.height >= 4).then_some(message)) {
        let words = pill_row(buf, at, fit, app);
        // Once the picture is hidden this is what the mouse has left to bring it back with.
        if app.watched().is_some() && app.pill() == Some(Pill::Working) {
            app.hits.extend(words.map(|on| (on, Hit::Watch)));
        }
    }
    // The box around how many workers there are stands on the edge, which the pill has just drawn.
    if chip > 0 && let Some((on, _)) = app.hits.iter().find(|(_, hit)| *hit == Hit::Workers) {
        for x in [on.x, on.right() - 1] {
            buf[(x, on.bottom() - 1)].set_symbol("┴");
        }
    }
    caret
}

/// The most rows that say what is waiting.
const WAITING: usize = 3;

/// What was sent and has not been read, the next to go first. The newest is the one a press
/// brings back.
fn waiting_rows(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App, all: &[(String, &'static str)]) {
    let margin = if fit.narrow { 0 } else { PAD };
    let back = app.log.recallable().is_some();
    let hidden = all.len().saturating_sub(at.height as usize);
    for (n, ((said, when), y)) in all[hidden..].iter().zip(at.y..).enumerate() {
        let on = Rect { y, height: 1, ..at };
        let mut note = when.to_string();
        if n == 0 && hidden > 0 {
            note = if fit.narrow { format!("+{hidden} more") } else { format!("{note}  ·  +{hidden} more") };
        }
        let last = hidden + n + 1 == all.len();
        if last && back && !fit.narrow {
            note.push_str("  ·  ↑ to edit");
        }
        let lit = last && back && app.hover.is_some_and(|p| on.contains(p));
        let room = (at.width as usize).saturating_sub(2 * margin as usize + 2 + 3 + columns(&note));
        // It looks the same here as in the message box and in the chat.
        let look = Look { chips: Some(&app.chips), skills: app.skills.as_deref().unwrap_or_default(), ..Look::default() };
        let words = if lit { theme::bright() } else { theme::text() };
        let drawn = |room: usize| Paint::new(said, theme::page(), words).line(&dots(said, room), &look);
        let mut runs = drawn(room);
        // The icon takes room that the words did not have.
        let over = runs_width(&runs).saturating_sub(room);
        if over > 0 {
            runs = drawn(room.saturating_sub(over));
        }
        runs.insert(0, ("> ".into(), Style::new().fg(theme::faint())));
        let end = put_runs(buf, at.x + margin, y, &runs);
        glow(buf, Rect { x: at.x + margin, width: end.saturating_sub(at.x + margin), ..on }, Some(app.born.elapsed()), None);
        put(buf, end + 3, y, &note, theme::gray());
        if last && back {
            app.hits.push((on, Hit::Recall));
        }
    }
}

fn boxed(buf: &mut Buffer, at: Rect, colour: Color) {
    Clear.render(at, buf);
    buf.set_style(at, Style::new().bg(theme::page()));
    edged(buf, at, colour);
}

/// The edge of a box, and nothing inside it.
fn edged(buf: &mut Buffer, at: Rect, colour: Color) {
    let style = Style::new().bg(theme::page()).fg(colour);
    Block::bordered().border_type(BorderType::Rounded).border_style(style).render(at, buf);
}

fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, colour: Color) {
    let room = buf.area.right().saturating_sub(x) as usize;
    buf.set_stringn(x, y, text, room, Style::new().fg(colour));
}

/// Runs one after another from `x`, and the column after the last of them.
fn put_runs(buf: &mut Buffer, mut x: u16, y: u16, runs: &[Run]) -> u16 {
    for (text, style) in runs {
        let room = buf.area.right().saturating_sub(x) as usize;
        x = buf.set_stringn(x, y, text, room, *style).0;
    }
    x
}

/// A soft light going over one row of what is drawn, from left to right and round again.
/// `at` is how long it has been going. What it does not reach keeps its own colour.
fn shimmer(buf: &mut Buffer, on: Rect, light: Color, at: Duration) {
    let travel = f32::from(on.width) + 2.0 * LIGHT;
    let centre = (at.as_secs_f32() * PACE) % travel - LIGHT;
    for x in on.left()..on.right() {
        let away = (f32::from(x - on.x) - centre).abs();
        if away < LIGHT && let Some(cell) = buf.cell_mut((x, on.y)) {
            let bright = 0.5 + 0.5 * (std::f32::consts::PI * away / LIGHT).cos();
            cell.set_fg(theme::mix(cell.fg, light, bright));
        }
    }
}

/// The words that name computer use or subagents and their icon, wherever they are on these rows.
/// `at` is how long it has been going, or none for what is still.
fn glow(buf: &mut Buffer, on: Rect, at: Option<Duration>, new: Option<Duration>) {
    Topic::ALL.into_iter().for_each(|topic| glow_of(buf, on, topic, at, new));
}

/// The colours of one of them flowing through the letters, some of it on the ground behind them.
/// One light goes over computer use now and then. Over subagents go several small ones, each at a
/// pace of its own.
fn glow_of(buf: &mut Buffer, on: Rect, topic: Topic, at: Option<Duration>, new: Option<Duration>) {
    let icon = topic.icon().and_then(|(_, style)| style.fg);
    let hue = match topic {
        Topic::Computer => theme::flowing,
        Topic::Agents => theme::branching,
    };
    let time = at.map_or(0.0, |at| at.as_secs_f32());
    // All white for a moment when they have just been written.
    let flash = new.map_or(0.0, |since| 1.0 - since.as_secs_f32() / 0.6).max(0.0);
    let breath = if at.is_some() { 0.24 + 0.08 * (time * 3.0).sin() } else { 0.16 };
    for y in on.top()..on.bottom() {
        let is = |buf: &Buffer, x: u16| x < on.right() && buf[(x, y)].fg == topic.colour();
        let mut first = None;
        // The letters are read before any of them has another colour.
        let lit: Vec<(u16, bool)> = (on.left()..on.right())
            .filter_map(|x| if is(buf, x) { Some((x, true)) } else { (icon.is_some() && Some(buf[(x, y)].fg) == icon && (is(buf, x + 1) || is(buf, x + 2))).then_some((x, false)) })
            .collect();
        for (x, letter) in lit {
            let along = f32::from(x - *first.get_or_insert(x));
            let colour = hue(along / 4.0 - time * 1.6);
            let cell = &mut buf[(x, y)];
            let ground = if cell.bg == Color::Reset { theme::page() } else { cell.bg };
            cell.set_bg(theme::mix(ground, colour, breath + 0.3 * flash));
            if letter {
                let near = |place: f32, reach: f32| {
                    let away = (along - place).abs();
                    if away < reach { 0.5 + 0.5 * (std::f32::consts::PI * away / reach).cos() } else { 0.0 }
                };
                let light = match topic {
                    _ if at.is_none() => 0.0,
                    Topic::Computer => near((time * 18.0) % 40.0 - 6.0, 5.0),
                    Topic::Agents => [7.0, 11.0, 16.0].map(|pace| near((time * pace) % 16.0 - 2.0, 1.6)).into_iter().fold(0.0, f32::max),
                };
                cell.set_fg(theme::mix(theme::mix(colour, theme::bright(), 0.12), theme::bright(), light.max(flash)));
                cell.modifier.insert(Modifier::BOLD);
            }
        }
    }
}

/// How far the light reaches either side of its middle, and how fast it goes, in columns.
const LIGHT: f32 = 9.0;
const PACE: f32 = 34.0;

/// How long it takes to cross this many columns once.
pub fn crossing(columns: u16) -> Duration {
    Duration::from_secs_f32((f32::from(columns) + 2.0 * LIGHT) / PACE)
}

/// Two lights going round a box, opposite each other.
fn orbit(buf: &mut Buffer, on: Rect, light: Color, at: Duration) {
    let (w, h) = (on.width.saturating_sub(1), on.height.saturating_sub(1));
    let around = f32::from(2 * (w + h)).max(1.0);
    let head = (at.as_secs_f32() * PACE * 0.7) % around;
    let cells = (0..w).map(|n| (on.x + n, on.y))
        .chain((0..h).map(|n| (on.x + w, on.y + n)))
        .chain((0..w).map(|n| (on.x + w - n, on.y + h)))
        .chain((0..h).map(|n| (on.x, on.y + h - n)));
    for (n, at) in cells.enumerate() {
        // Behind the head it fades, in front of it there is nothing.
        let behind = (head - n as f32).rem_euclid(around / 2.0);
        let reach = (around / 4.0).min(14.0);
        if behind < reach && let Some(cell) = buf.cell_mut(at) {
            cell.set_fg(theme::mix(cell.fg, light, 1.0 - behind / reach));
        }
    }
}

/// A light going up one side of a box, over the top and down the other, for one with no bottom of
/// its own. It goes out at the end and comes again.
fn arch(buf: &mut Buffer, on: Rect, light: Color, at: Duration) {
    let (right, foot) = (on.right() - 1, on.bottom() - 1);
    let up = (on.y + 1..foot).rev().map(|y| (on.x, y));
    let down = (on.y + 1..foot).map(|y| (right, y));
    let cells: Vec<_> = up.chain((on.x..=right).map(|x| (x, on.y))).chain(down).collect();
    let reach = 10.0;
    let head = (at.as_secs_f32() * PACE * 0.7) % (cells.len() as f32 + reach);
    for (n, at) in cells.into_iter().enumerate() {
        let behind = head - n as f32;
        if (0.0..reach).contains(&behind) {
            let cell = &mut buf[at];
            cell.set_fg(theme::mix(cell.fg, light, 1.0 - behind / reach));
        }
    }
}

fn bold(colour: Color) -> Style {
    Style::new().fg(colour).add_modifier(Modifier::BOLD)
}

fn header(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App) {
    let runs = [("Clovi".to_string(), bold(theme::bright())), (format!(" {} ", number()), Style::new().fg(theme::gray()))];
    let x = at.x + if fit.narrow { 0 } else { PAD };
    let mut end = put_runs(buf, x, at.y, &runs);
    if app.greeting() {
        shimmer(buf, Rect { x, y: at.y, width: end.saturating_sub(x), height: 1 }, theme::amber(), app.born.elapsed());
    }
    let said = match &app.update {
        Some(Step::Offered(_)) if fit.narrow => "(update)".to_string(),
        Some(Step::Offered(to)) => format!("(Click to update: v{to})"),
        Some(Step::Building | Step::Installing) => "updating...".into(),
        Some(Step::Ready(_)) if fit.narrow => "(updates after)".into(),
        Some(Step::Ready(_)) => "(updates when this finishes)".into(),
        Some(Step::Trying) => "restarting...".into(),
        Some(Step::Tried(_)) if fit.narrow => "(restarts after)".into(),
        Some(Step::Tried(_)) => "(restarts when this finishes)".into(),
        Some(Step::Failed) if fit.narrow => "Update failed".into(),
        Some(Step::Failed) => "Update failed, /doctor to diagnose".into(),
        // A program that is running cannot be replaced there.
        None if cfg!(windows) && matches!(app.news, Some(News::Behind(_))) => "(Update: cuacode doctor --upgrade)".into(),
        None => String::new(),
    };
    if !said.is_empty() {
        put(buf, end, at.y, &said, theme::amber());
        let on = Rect { x: end, y: at.y, width: columns(&said) as u16, height: 1 };
        match &app.update {
            Some(Step::Building | Step::Installing | Step::Trying) => shimmer(buf, on, theme::bright(), app.born.elapsed()),
            Some(Step::Offered(_)) if let Some(since) = app.calling() => shimmer(buf, on, theme::bright(), since),
            _ => {}
        }
        app.hits.push((Rect { x: end, y: at.y, width: columns(&said) as u16, height: 1 }, Hit::Update));
        end += columns(&said) as u16;
    }
    // Where it is working, which is worth knowing and never worth looking at.
    let place = match &app.host {
        Some(host) => format!("{} on {}", app.place_name(), host.name),
        None => app.place_name(),
    };
    let wide = columns(&place) as u16;
    if !fit.narrow && end + wide + 6 < at.right() {
        put(buf, at.right() - PAD - wide, at.y, &place, theme::faint());
    }
}

/// The start of a chat: the last few others, where this one's first words will be.
fn recents(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App) {
    let margin = if fit.narrow { 0 } else { PAD };
    // The list to resume from has these at the top of it.
    let listed = app.menu.as_ref().is_some_and(|m| m.kind == Kind::Sessions);
    if listed || app.recents.is_empty() || at.height < 4 {
        return;
    }
    put(buf, at.x + margin, at.y, "Recent chats", theme::gray());
    let shown = &app.recents[..app.recents.len().min(5).min(at.height as usize - 1)];
    let room = (at.width - 2 * margin) as usize;
    let dates = shown.iter().map(|c| columns(&c.hint)).max().unwrap_or(0) + 3;
    // The titles in one column and the dates in the next, close enough to be read as one row.
    let titles = shown.iter().map(|c| columns(&c.label)).max().unwrap_or(0);
    let first = if fit.narrow { room } else { titles.min(room.saturating_sub(dates)) };
    for (n, chat) in shown.iter().enumerate() {
        let row = Rect { y: at.y + 1 + n as u16, height: 1, ..at };
        let over = app.hover.is_some_and(|p| row.contains(p));
        put(buf, at.x + margin, row.y, &dots(&chat.label, first), if over { theme::bright() } else { theme::soft() });
        if !fit.narrow {
            put(buf, at.x + margin + first as u16 + 3, row.y, &dots(&chat.hint, room.saturating_sub(first + 3)), theme::gray());
        }
        app.hits.push((row, Hit::Resume(n)));
    }
}

// ---- the workers

/// The rows that the border of how many workers there are adds to the message's box.
fn chip_rows(fit: &Fit, app: &App) -> u16 {
    u16::from(!fit.flat && app.view == View::Chat && !app.kids.list.is_empty())
}

/// How many workers there are and whether one needs somebody, in the line under the message.
/// `room` is where it can be. With `border` it has a box, which stands on the edge of the message's.
fn chip(buf: &mut Buffer, room: Rect, border: bool, app: &mut App) {
    if app.view != View::Chat || app.kids.list.is_empty() {
        return;
    }
    let (said, first) = app.kids.summary();
    let (need, busy) = (app.kids.need() > 0, app.kids.busy());
    let said = if columns(&said) as u16 + 4 > room.width { said[..first].to_string() } else { said };
    let wide = columns(&said) as u16 + 4;
    if wide > room.width {
        return;
    }
    let on = if border { Rect { y: room.y - 1, width: wide, height: 3, ..room } } else { Rect { width: wide, ..room } };
    let over = app.hover.is_some_and(|p| on.contains(p));
    let (tone, light) = if need { (theme::amber(), theme::bright()) } else { (theme::worker(), theme::worker()) };
    if border {
        // The line it stands on is the message's, and keeps the colour of that.
        let foot = Rect { y: on.bottom() - 1, height: 1, ..on };
        let line: Vec<_> = foot.positions().map(|at| buf[at].clone()).collect();
        edged(buf, on, if over { theme::gray() } else { theme::line() });
        foot.positions().zip(line).for_each(|(at, cell)| buf[at] = cell);
        if busy {
            arch(buf, on, tone, app.born.elapsed());
        }
    }
    let (x, y) = (on.x + 2, room.y);
    let quiet = if over { theme::bright() } else { theme::text() };
    put(buf, x, y, &said, if busy && !need { theme::worker() } else { quiet });
    if need {
        buf.set_string(x, y, &said[..first], bold(theme::amber()));
    }
    if busy {
        shimmer(buf, Rect { x, y, width: wide - 4, height: 1 }, if need { light } else { theme::bright() }, app.born.elapsed());
    }
    app.hits.push((on, Hit::Workers));
}

/// `This chat · working / Export invoices · needs you`: what is on the screen, and the way back.
fn crumbs(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App) {
    let x = at.x + if fit.narrow { 0 } else { PAD };
    let (group, _) = app.main_state();
    let state = match group {
        Group::Needs => ("needs you", theme::amber()),
        Group::Working => ("working", theme::code()),
        _ => ("ready", theme::gray()),
    };
    let (name, state_here) = match &app.view {
        View::Kid(id) => match app.kids.get(id) {
            Some(kid) => (kid.title.clone(), Some(kid.status())),
            None => (String::new(), None),
        },
        _ => ("Subagents".into(), None),
    };
    let here = columns(&name) + state_here.map_or(0, |(said, _)| columns(said) + 3);
    let wide = at.right().saturating_sub(x + 2) as usize;
    let room = wide.saturating_sub(here + columns(state.0) + 6);
    let over = app.over == Some(Hit::Leave);
    let mut runs: Vec<Run> = vec![("‹ ".into(), Style::new().fg(theme::gray()))];
    if room >= 8 {
        runs.push((dots(&app.main_title(), room), Style::new().fg(if over { theme::bright() } else { theme::soft() })));
        runs.push((JOIN.into(), Style::new().fg(theme::faint())));
        runs.push((state.0.into(), Style::new().fg(state.1)));
        runs.push((" / ".into(), Style::new().fg(theme::faint())));
    }
    let end = put_runs(buf, x, at.y, &runs);
    app.hits.push((Rect { x, width: end - x, ..at }, Hit::Leave));
    let left = at.right().saturating_sub(end) as usize;
    runs = vec![(dots(&name, left.saturating_sub(here - columns(&name))), bold(theme::bright()))];
    if let Some((said, colour)) = state_here {
        runs.push((JOIN.into(), Style::new().fg(theme::faint())));
        runs.push((said.into(), Style::new().fg(colour)));
    }
    put_runs(buf, end, at.y, &runs);
}

/// The chat of a worker that has nothing in it, and why.
fn nothing_yet(buf: &mut Buffer, at: Rect, fit: &Fit, app: &App) {
    let View::Kid(id) = &app.view else { return };
    let said = match app.kids.get(id) {
        _ if app.loading => "Opening...".to_string(),
        Some(kid) => kid.activity(&app.main_title()),
        None => return,
    };
    if at.height > 0 {
        put(buf, at.x + if fit.narrow { 0 } else { PAD }, at.y, &said, theme::gray());
    }
}

/// The words of a line of markdown without its marks.
pub fn flat(text: &str) -> String {
    let rows = cuacode_term::markdown::formatted(text, Style::new(), usize::MAX);
    rows.iter().flatten().map(|(said, _)| said.as_str()).collect()
}

/// The workers and the chat that started them, by what they need from somebody.
fn board(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App) {
    let (group, doing) = app.main_state();
    let lines = app.kids.lines(group);
    let chosen = lines.iter().position(|line| line.pick().as_ref() == Some(&app.kids.at)).unwrap_or(0);
    // The chosen one is on the screen, with the heading over the first of a group.
    let room = at.height as usize;
    let first = (chosen + 2).saturating_sub(room).min(lines.len().saturating_sub(room));
    let now = crate::when::now();
    let title = app.main_title();
    let tick = (app.born.elapsed().as_millis() / SPIN_EVERY.as_millis()) as usize;
    let names = app.kids.list.iter().map(|kid| columns(&kid.title) + if kid.priority { 2 } else { 0 }).chain([columns(&title) + 2]).max().unwrap_or(0);
    let margin = if fit.narrow { 0 } else { PAD };
    let (left, right) = (at.x + margin, at.right() - margin);
    // The names in one column and what they do in the next.
    let named = names.min(((right - left) as usize * 2 / 5).max(12));
    for ((n, line), y) in lines.iter().enumerate().skip(first).take(room).zip(at.y..) {
        let on = Rect { y, height: 1, ..at };
        let pick = match line {
            Entry::Air => continue,
            Entry::Head(group) => {
                buf.set_string(left, y, group.title(), Style::new().fg(theme::gray()));
                continue;
            }
            Entry::More(more) => {
                put(buf, left + 2, y, &format!("+{more} finished"), theme::gray());
                Pick::More
            }
            Entry::Less => {
                put(buf, left + 2, y, "Show less", theme::gray());
                Pick::More
            }
            Entry::Row(pick) => pick.clone(),
        };
        let lit = app.hover.is_some_and(|p| on.contains(p));
        if pick == app.kids.at && app.draft.is_empty() {
            buf.set_style(on, Style::new().bg(theme::band()));
        } else if lit {
            buf.set_style(on, Style::new().bg(theme::raised()));
        }
        app.hits.push((on, Hit::Kid(n)));
        let (group, name, does, age, sign) = match &pick {
            Pick::More => continue,
            Pick::Parent => (group, title.clone(), doing.clone(), app.main_secs().map(steps::clock).unwrap_or_default(), Some(theme::parent())),
            Pick::Kid(id) => {
                let Some(kid) = app.kids.get(id) else { continue };
                (kid.group(), kid.title.clone(), kid.activity(&title), kid.age(app.kids.heard, now), kid.priority.then(theme::priority))
            }
        };
        let status = match &pick {
            Pick::Kid(id) => app.kids.get(id).map(|kid| kid.status()),
            _ => None,
        };
        let colour = status.map_or(group.colour(), |(_, colour)| colour);
        let mark = match group {
            Group::Needs => "◆".to_string(),
            Group::Working => pill::spin(tick).to_string(),
            Group::Queued => "·".into(),
            Group::Over if pick == Pick::Parent => "•".into(),
            Group::Over => match status.map(|(said, _)| said) {
                Some("failed") => "✗".into(),
                Some("stopped") => "■".into(),
                _ => "✓".into(),
            },
        };
        let colour = if pick == Pick::Parent && group == Group::Over { theme::gray() } else { colour };
        put(buf, left, y, &mark, colour);
        let mut x = left + 2;
        if let Some(tone) = sign {
            put(buf, x, y, "▲", tone);
            x += 2;
        }
        let name = dots(&name, named.saturating_sub((x - left - 2) as usize));
        let wide = columns(&name) as u16;
        buf.set_string(x, y, &name, if sign.is_some() { bold(theme::bright()) } else { Style::new().fg(if group == Group::Over { theme::soft() } else { theme::text() }) });
        // The light is for the ones that somebody started: the chat and their own.
        if let Some(tone) = sign && group < Group::Queued {
            shimmer(buf, Rect { x, y, width: wide, height: 1 }, tone, app.born.elapsed());
        }
        let end = right.saturating_sub(columns(&age) as u16);
        put(buf, end, y, &age, theme::gray());
        let x = left + 2 + named as u16 + 3;
        let tone = if group == Group::Needs { theme::amber() } else { theme::gray() };
        put(buf, x, y, &dots(&flat(&does), end.saturating_sub(x + 2) as usize), tone);
    }
}

// ---- the chat

fn chat_rows(buf: &mut Buffer, area: Rect, fit: &Fit, app: &mut App) {
    app.area = area;
    // Held as it was while text is being selected: it must not move under the pointer.
    if !app.selecting() {
        let hold_end = app.after.as_ref().is_some_and(|a| a.pill == Pill::Done);
        let look = Look { open: Some(&app.open), all: app.all, thought: &app.thought, calling: app.pill() == Some(Pill::Working), chips: Some(&app.chips), skills: app.skills.as_deref().unwrap_or_default(), hold_end, tight: fit.narrow, now: crate::when::now(), style: app.recent.style(), pictures: Some(&app.pictures) };
        app.chat.update(&app.log, &look, area.width as usize);
        app.top = app.find();
        // Everything in view is the end of it, wherever it was scrolled to.
        if app.top + area.height as usize >= app.chat.lines.len() {
            app.place = Place::End;
        }
        // Once other words are in their place nothing is marked. The key still copies the ones
        // that were: it was offered, and otherwise that same key would quit.
        if app.held.is_some() && app.select.map(|s| s.text(&app.chat.lines)) != app.held {
            app.select = None;
            // What was copied already is not offered again.
            if app.recent.copy {
                app.held = None;
            }
        }
    }
    let working = app.log.rows.iter().rposition(|r| matches!(r, Row::User { .. })).filter(|_| app.running());
    let shown = app.chat.lines.iter().enumerate().skip(app.top).take(area.height as usize);
    for ((at, drawn), y) in shown.zip(area.y..) {
        let rect = Rect { y, height: 1, ..area };
        if let Some(on) = &drawn.ground {
            let (x, wide) = (area.x + on.from as u16, on.to.min(area.width as usize).saturating_sub(on.from) as u16);
            match on.part {
                Part::Top => put(buf, x, y, &"▄".repeat(wide as usize), on.colour),
                Part::Bottom => put(buf, x, y, &"▀".repeat(wide as usize), on.colour),
                Part::Middle => buf.set_style(Rect { x, width: wide, ..rect }, Style::new().bg(on.colour)),
            }
            let tag = columns(&on.tag);
            // The button that copies is after it, and a message has none.
            let (button, ink) = if matches!(app.log.rows.get(drawn.row), Some(Row::User { .. })) { (0, theme::gray()) } else { (icons::copy_width() + 1, theme::faint()) };
            let edge = (tag as u16 + PAD + button).min(wide);
            if tag > 0 && drawn.line.width() as u16 + 2 <= on.from as u16 + wide - edge {
                put(buf, x + wide - edge, y, &on.tag, ink);
            }
        }
        buf.set_line(area.x, y, &drawn.line, area.width);
        // It moves while the message it is in is being worked on, and is still in the ones before.
        glow(buf, rect, working.filter(|&asked| drawn.row >= asked).map(|_| app.born.elapsed()), None);
        if let Some(light) = drawn.glow {
            let (from, to) = (drawn.lead as u16, (drawn.line.width() as u16).min(area.width));
            shimmer(buf, Rect { x: area.x + from, width: to.saturating_sub(from), ..rect }, light, app.born.elapsed());
        }
        if let Some(press) = drawn.press {
            app.hits.push((rect, Hit::Line(press)));
            // The line a press would open says so by being a step brighter.
            if !app.selecting() && app.hover.is_some_and(|p| rect.contains(p)) {
                for x in area.x..area.right() {
                    if let Some(cell) = buf.cell_mut((x, y)) && cell.fg == theme::gray() {
                        cell.set_fg(theme::text());
                    }
                }
            }
        }
        if let Some((from, to)) = app.select.and_then(|s| s.on(at)) {
            let end = drawn.line.width().min(to) as u16;
            let from = from.max(drawn.lead) as u16;
            if end > from {
                let rect = Rect { x: area.x + from, width: end - from, ..rect };
                buf.set_style(rect, Style::new().bg(theme::marked()));
            }
        }
    }
    for (n, whole) in app.chat.copies.iter().enumerate() {
        let Some(row) = whole.line.checked_sub(app.top).filter(|&row| row < area.height as usize) else { continue };
        let on = Rect { x: area.x + (whole.right as u16).saturating_sub(icons::copy_width()), y: area.y + row as u16, width: icons::copy_width(), height: 1 };
        if on.right() <= area.right() {
            icons::copy(buf, on.x, on.y, app.copying(Some(n)));
            app.hits.push((on, Hit::Copy(Some(n))));
        }
    }
    for (n, link) in app.chat.links.iter().enumerate() {
        let Some(row) = link.line.checked_sub(app.top).filter(|&row| row < area.height as usize) else { continue };
        let x = area.x + (link.col as u16).min(area.width);
        let on = Rect { x, y: area.y + row as u16, width: (link.width as u16).min(area.right() - x), height: 1 };
        app.hits.push((on, Hit::Link(n)));
    }
    hyperlinks(buf, area, app.top, &app.chat.links);
    reply_button(buf, area, app);
}

/// The button by the marked words that answers them. It is where the pointer let go, on the
/// side of the words it was dragged to, and never on them where there is room.
fn reply_button(buf: &mut Buffer, area: Rect, app: &mut App) {
    const WORD: &str = " Reply ";
    let Some(marked) = app.select.filter(|_| app.held.is_some() && app.prompt.is_none() && app.opened.is_none()) else { return };
    let (first, last) = (marked.from.min(marked.to).0, marked.from.max(marked.to).0);
    let (top, bottom) = (app.top, app.top + area.height as usize);
    let wide = columns(WORD) as u16;
    if last < top || first >= bottom || area.width < wide {
        return;
    }
    let (over, under) = (first.checked_sub(1).filter(|&l| l >= top), Some(last + 1).filter(|&l| l < bottom));
    let line = if marked.to < marked.from { over.or(under) } else { under.or(over) }.unwrap_or(bottom - 1);
    // Not left of where the words begin.
    let (lead, end) = app.chat.lines.get(marked.to.0).map_or((0, 0), |l| (l.lead, l.line.width().min(marked.to.1 + 1)));
    let x = (end as u16).saturating_sub(wide / 2).max(lead as u16).min(area.width - wide);
    let on = Rect { x: area.x + x, y: area.y + (line - top) as u16, width: wide, height: 1 };
    let ground = if app.over == Some(Hit::Reply) { theme::bright() } else { theme::text() };
    Clear.render(on, buf);
    buf.set_string(on.x, on.y, WORD, Style::new().fg(theme::page()).bg(ground).add_modifier(Modifier::BOLD));
    app.hits.push((on, Hit::Reply));
}

/// The most columns the warning about the cache takes.
pub const WARNING: u16 = 42;

/// In the empty row over the message, from the left: how long the chat is and that the
/// provider has probably let go of it. `end` is where that row is taken from. With the pointer
/// on it there is more, over the chat.
fn cache_pill(buf: &mut Buffer, chat: Rect, end: u16, app: &mut App) {
    let Some(cache) = app.cache().0 else { return };
    let size = whole(app.snap().context_used);
    let said = match cache {
        Cache::Gone => "Probable cache miss".to_string(),
        Cache::Stale(_) => "Stale session".to_string(),
        Cache::Ends(mins) => format!("Cache likely ends in {mins}m"),
    };
    let x = chat.x + PAD;
    let fits = |words: &String| x as usize + columns(words) < end as usize;
    let Some(words) = [format!(" {size} context{JOIN}{said} "), format!(" {size}{JOIN}{said} ")].into_iter().find(fits) else { return };
    let on = Rect { x, y: chat.bottom(), width: columns(&words) as u16, height: 1 };
    let pointed = app.over == Some(Hit::Cache) && !app.selecting();
    let tone = if cache.is_missed() { theme::amber() } else { theme::gray() };
    Clear.render(on, buf);
    buf.set_style(on, Style::new().bg(if pointed { theme::marked() } else { theme::band() }));
    put_runs(buf, x, on.y, &[(words, Style::new().fg(if pointed { theme::bright() } else { tone }))]);
    if let Some(since) = app.warning().filter(|_| !pointed) {
        shimmer(buf, on, theme::bright(), since);
    }
    app.hits.push((on, Hit::Cache));
    if !pointed {
        return;
    }
    let (about, press) = match cache {
        Cache::Gone => (format!("Your next message will reprocess all {size} tokens."), "This is expensive, click to /compact first."),
        Cache::Stale(hours) => (format!("This is a large session, last used {}.\nYour next message will reprocess all {size} tokens.", cuacode::cache::ago(hours)), "This is expensive, click to /compact first."),
        Cache::Ends(_) => (format!("After that, a message will reprocess all {size} tokens."), "Click to /compact."),
    };
    let wide = about.lines().map(columns).max().unwrap_or(0);
    let width = (wide as u16 + 4).min(chat.width.saturating_sub(PAD));
    let inner = (width as usize).saturating_sub(4);
    let said = |text: &str, colour| wrap_text(text, inner).into_iter().map(move |line| Line::styled(line, Style::new().fg(colour)));
    let lines: Vec<Line> = about.lines().flat_map(|line| said(line, theme::text())).chain(said(press, theme::amber())).collect();
    let height = lines.len() as u16 + 2;
    if inner < 12 || height > chat.height {
        return;
    }
    let at = Rect { x, y: chat.bottom() - height, width, height };
    boxed(buf, at, theme::line());
    for (line, y) in lines.iter().zip(at.y + 1..) {
        buf.set_line(at.x + 2, y, line, inner as u16);
    }
}

/// The subagent news that goes to the agent with the next message, in the same row after the cache
/// pill. Hidden while the agent works, because then it hears the news after its current step.
fn untold(buf: &mut Buffer, chat: Rect, end: u16, app: &App) {
    if app.view != View::Chat || app.running() {
        return;
    }
    let x = app.hits.iter().find(|(_, hit)| *hit == Hit::Cache).map_or(chat.x + PAD, |(on, _)| on.right() + 2);
    let fits = |words: &String| x as usize + columns(words) < end as usize;
    if let Some(words) = app.kids.untold().and_then(|said| said.into_iter().find(fits)) {
        put(buf, x, chat.bottom(), &words, theme::gray());
    }
}

/// The most columns the goal takes, and the box with all of it.
const GOAL: u16 = 44;
const ABOUT_GOAL: u16 = 60;

/// How far across and down `room` this corner is, in thousandths.
pub fn share_of(room: Rect, corner: Position) -> (u16, u16) {
    let share = |at: u16, first: u16, free: u16| {
        let gone = u32::from(at.saturating_sub(first).min(free));
        ((gone * 1000 + u32::from(free) / 2) / u32::from(free.max(1))) as u16
    };
    (share(corner.x, room.x, room.width), share(corner.y, room.y, room.height))
}

/// The corner that is this far across and down `room`.
pub fn corner_at(room: Rect, (across, down): (u16, u16)) -> Position {
    let along = |share: u16, free: u16| ((u32::from(share.min(1000)) * u32::from(free) + 500) / 1000) as u16;
    Position::new(room.x + along(across, room.width), room.y + along(down, room.height))
}

/// The goal, over the chat for as long as it is set. It is where the person dragged it. While nothing
/// works on it, it is amber and says how to resume it. Under the pointer it opens.
fn goal_pill(buf: &mut Buffer, chat: Rect, fit: &Fit, app: &mut App) {
    let goal = app.snap().goal.clone();
    let paused = goal.paused > 0;
    let waits = paused || !app.running();
    let name = match (paused, waits) {
        (true, _) => "Goal paused",
        (_, true) => "Goal waiting",
        _ => "Goal",
    };
    let hint = if waits && !fit.narrow { "  click to resume" } else { "" };

    // The empty row under the name is a part of the room.
    let (pad, over) = (if fit.narrow { 0 } else { PAD }, u16::from(fit.header));
    let room = Rect { x: chat.x + pad, y: chat.y - over, width: chat.width - 2 * pad, height: chat.height + over };
    let most = GOAL.min(room.width.saturating_sub(columns(hint) as u16)) as usize;
    let most = most.saturating_sub(columns(name) + 4);
    if goal.text.is_empty() || most < 8 || room.height == 0 {
        return;
    }
    let words = dots(&goal.words(), most);
    let width = (columns(name) + columns(&words) + columns(hint) + 4) as u16;
    app.goal_room = Rect { width: room.width - width, height: room.height - 1, ..room };
    let corner = corner_at(app.goal_room, app.recent.goal);
    let on = Rect { x: corner.x, y: corner.y, width, height: 1 };

    let dragged = app.goal_drag.is_some_and(|drag| drag.moved);
    let pointed = app.over == Some(Hit::Goal) && !app.selecting();
    let work = theme::work(cuacode::steps::Kind::Think);
    let (name_colour, words_colour) = if waits { (theme::amber(), theme::gray()) } else { (work, theme::text()) };
    let runs = [
        (format!("{name}  "), Style::new().fg(name_colour)),
        (words, Style::new().fg(words_colour)),
        (hint.into(), Style::new().fg(theme::text())),
    ];
    Clear.render(on, buf);
    buf.set_style(on, Style::new().bg(if pointed || dragged { theme::marked() } else { theme::band() }));
    put_runs(buf, on.x + 1, on.y, &runs);
    if goal.checking {
        shimmer(buf, on, theme::bright(), app.born.elapsed());
    }
    app.hits.push((on, Hit::Goal));
    if pointed && !dragged {
        let press = if waits { "Click to resume it" } else { "Click to pause it after this step" };
        about_goal(buf, on, room, &goal, press);
    }
}

/// All there is to say about the goal, in a box under its pill, or over it where there is no room.
/// `press` is what a press does.
fn about_goal(buf: &mut Buffer, pill: Rect, room: Rect, goal: &Goal, press: &str) {
    let width = ABOUT_GOAL.min(room.width);
    let inner = (width as usize).saturating_sub(4);
    let part = |text: &str, most: usize, colour: Color| {
        let mut lines: Vec<String> = text.lines().flat_map(|line| wrap_text(line, inner)).collect();
        if lines.len() > most {
            lines[most - 1] = dots(&format!("{} {} ...", lines[most - 1], lines[most]), inner);
            lines.truncate(most);
        }
        lines.into_iter().map(move |line| Line::styled(line, Style::new().fg(colour)))
    };
    let mut lines: Vec<Line> = part(&goal.text, 6, theme::text()).collect();
    lines.extend(part(&goal.spent(), 1, theme::gray()));
    if !goal.last.is_empty() {
        lines.extend(part(&format!("Still missing: {}", goal.last), 4, theme::soft()));
    }
    lines.extend(part(&format!("{press}, or drag to move it. /goal clear ends it."), 3, theme::gray()));

    let height = lines.len() as u16 + 2;
    let under = pill.y + 1;
    let y = if under + height <= room.bottom() { under } else { pill.y.saturating_sub(height) };
    if y < room.y || y + height > room.bottom() {
        return;
    }
    let at = Rect { x: pill.x.min(room.right() - width), y, width, height };
    boxed(buf, at, theme::line());
    for (line, y) in lines.iter().zip(at.y + 1..) {
        buf.set_line(at.x + 2, y, line, inner as u16);
    }
}

/// A word in the empty row under the chat, just left of the rail. Returns where it starts.
fn corner(buf: &mut Buffer, chat: Rect, app: &mut App) -> u16 {
    let more = app.place != Place::End && app.log.rows.len() > app.seen;
    let (word, hit) = match &app.flash {
        Some((word, _)) => (word.clone(), None),
        // Where a link goes, for as long as the pointer is on it.
        None if let Some(url) = app.pointed() => (url.to_string(), None),
        None if more => ("↓ new".to_string(), Some(Hit::Newest)),
        None => return chat.right(),
    };
    let said = format!(" {} ", dots(&word, chat.width.saturating_sub(4) as usize));
    let wide = columns(&said) as u16;
    let at = Rect { x: chat.right().saturating_sub(wide), y: chat.bottom(), width: wide, height: 1 };
    Clear.render(at, buf);
    buf.set_string(at.x, at.y, said, Style::new().fg(theme::bright()).bg(theme::band()));
    app.hits.extend(hit.map(|hit| (at, hit)));
    at.x
}

fn rail_marks(buf: &mut Buffer, chat: Rect, right: u16, app: &mut App) {
    let starts: Vec<usize> = app.chat.asks.iter().map(|&(_, line)| line).collect();
    let height = chat.height as usize;
    let now = app.went().or_else(|| rail::current(&starts, app.top, height, app.place == Place::End));
    let view = rail::in_view(&starts, app.chat.lines.len(), app.top, height);
    let cell = app.cell.filter(|_| icons::on());
    let over = match app.over {
        Some(Hit::Rail(n)) if !app.selecting() => Some(n),
        _ => None,
    };
    app.rail.step(starts.len(), height, cell.is_some(), now, view, over, Instant::now());
    let x = right.saturating_sub(rail::FULL as u16);
    app.hits.extend(app.rail.rows.iter().enumerate().map(|(n, &(row, _))| (Rect { x, y: chat.y + row, width: 5, height: 1 }, Hit::Rail(n))));
    let tone = |mark: &rail::Mark| theme::mix(theme::mix(theme::page(), theme::faint(), mark.wide / 3.0), theme::bright(), mark.lit());
    if let Some((wide, high)) = cell {
        let tall = f32::from(high);
        let mut strips: Vec<Vec<icons::Line>> = vec![Vec::new(); chat.height as usize];
        for mark in &app.rail.marks {
            // On whole pixels, or a thin line is a blurred one.
            let middle = (mark.at * tall).round() as i32;
            let thick = ((tall / 17.0 * (1.0 + mark.lit())).round() as u16).max(1);
            let reach = i32::from(thick / 2) + 1;
            let line = |row: i32| (middle - row * i32::from(high), (mark.wide * f32::from(wide)) as u16, thick, tone(mark));
            for row in (middle - reach).max(0) / i32::from(high)..=(middle + reach) / i32::from(high) {
                if let Some(strip) = strips.get_mut(row as usize) {
                    strip.push(line(row));
                }
            }
        }
        for (row, lines) in strips.into_iter().enumerate().filter(|(_, lines)| !lines.is_empty()) {
            app.strips.put(buf, (x, chat.y + row as u16), row, (wide, high), lines);
        }
    } else {
        for mark in &app.rail.marks {
            // Half a column is as fine as characters go.
            let halves = (mark.wide * 2.0).round() as usize;
            let (half, whole) = if mark.lit() > 0.5 { ("╺", "━") } else { ("╶", "─") };
            let said = format!("{}{}", half.repeat(halves % 2), whole.repeat(halves / 2));
            put(buf, right - columns(&said) as u16, chat.y + mark.at as u16, &said, tone(mark));
        }
    }
    if let Some(n) = over.filter(|_| app.rested + REST <= Instant::now()) {
        let (row, messages) = app.rail.rows[n.min(app.rail.rows.len() - 1)];
        preview(buf, chat, right.saturating_sub(7), chat.y + row, messages, app);
    }
}

/// The start of a message and of what was answered, beside its mark.
fn preview(buf: &mut Buffer, chat: Rect, right: u16, mark: u16, (from, until): (usize, usize), app: &App) {
    let width = PREVIEW.min(right.saturating_sub(chat.x));
    let ask = app.railed.filter(|&(_, ask)| (from..until).contains(&ask)).map_or(from, |(_, ask)| ask);
    let row = app.chat.asks[ask].0;
    let Row::User { text, images, .. } = &app.log.rows[row] else { return };
    let inner = (width as usize).saturating_sub(4);
    let asked = if text.is_empty() { cuacode::attach::names(images).join(" ") } else { text.clone() };
    let mut lines = head(&asked, inner, 2, theme::bright());
    let end = app.chat.asks.get(ask + 1).map_or(app.log.rows.len(), |&(row, _)| row);
    let reply = app.log.rows[row + 1..end].iter().find_map(|r| match r {
        Row::Content { text, .. } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    if let Some(reply) = reply {
        lines.push(Line::default());
        lines.extend(head(&reply.replace("**", "").replace('`', ""), inner, 3, theme::gray()));
    }
    if until - from > 1 {
        lines.push(Line::default());
        lines.push(Line::styled(format!("+{} more", until - from - 1), Style::new().fg(theme::gray())));
    }
    let height = lines.len() as u16 + 2;
    if inner < 12 || height > chat.height {
        return;
    }
    let y = (mark + 1).saturating_sub(height / 2).clamp(chat.y, chat.bottom() - height);
    let at = Rect { x: right - width, y, width, height };
    boxed(buf, at, theme::line());
    for (line, y) in lines.iter().zip(at.y + 1..) {
        buf.set_line(at.x + 2, y, line, inner as u16);
    }
}

/// The first rows of a text, saying so when there were more.
fn head(text: &str, width: usize, rows: usize, colour: Color) -> Vec<Line<'static>> {
    let said: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut all = wrap_text(&said, width);
    if all.len() > rows {
        all.truncate(rows);
        let last = format!("{}...", all[rows - 1].trim_end());
        all[rows - 1] = if columns(&last) > width { dots(&last, width) } else { last };
    }
    all.into_iter().map(|line| Line::styled(line, Style::new().fg(colour))).collect()
}

// ---- panels

/// A page over the chat, laid out the way a picker is.
fn opened(buf: &mut Buffer, at: Rect, open: &mut Opened, copy: icons::Copy, more: Option<&str>, hits: &mut Vec<(Rect, Hit)>) {
    if at.height < 4 {
        return;
    }
    Clear.render(at, buf);
    buf.set_style(at, Style::new().bg(theme::page()));
    let (x, inner) = (at.x + PAD, at.width - 2 * PAD);
    let close = "esc to close";
    buf.set_string(x, at.y, dots(&open.title, (inner as usize).saturating_sub(close.len() + 2)), bold(theme::bright()));
    let corner = Rect { x: at.right() - PAD - close.len() as u16, y: at.y, width: close.len() as u16, height: 1 };
    put(buf, corner.x, corner.y, close, theme::gray());
    hits.push((corner, Hit::Close));
    let button = Rect { x: corner.x.saturating_sub(icons::copy_width() + 2), width: icons::copy_width(), ..corner };
    if button.x > x + columns(&open.title) as u16 {
        icons::copy(buf, button.x, button.y, copy);
        hits.push((button, Hit::Copy(None)));
    }
    let lines = wrap_lines(&open.lines, inner as usize);
    // A row under the title, and one at the end for what is below it.
    let rows = at.height - 3;
    let last = (lines.len() as u16).saturating_sub(rows);
    open.scroll = open.scroll.min(last);
    for (line, y) in lines.iter().skip(open.scroll as usize).zip(at.y + 2..at.bottom() - 1) {
        buf.set_line(x, y, line, inner);
    }
    if open.scroll < last {
        put(buf, x, at.bottom() - 1, &format!("{} more lines, scroll down", last - open.scroll), theme::gray());
    }
    if let Some(more) = more {
        // Right under a short page, and across from what is below a long one.
        let wide = columns(more) as u16;
        let on = match last {
            0 => Rect { x, y: (at.y + 3 + lines.len() as u16).min(at.bottom() - 1), width: wide, height: 1 },
            _ => Rect { x: at.right() - PAD - wide, y: at.bottom() - 1, width: wide, height: 1 },
        };
        put(buf, on.x, on.y, more, theme::gray());
        hits.push((on, Hit::More));
    }
}

/// A question laid out: its rows, and which of them answer it.
struct Panel {
    lines: Vec<Line<'static>>,
    /// The rows that answer, and with what.
    answers: Vec<(usize, usize)>,
    /// Which of the answers the keys are on.
    picked: usize,
    title: String,
    width: u16,
}

/// As wide as what it says, and no taller than the room. What is cut is what is being
/// asked about, which scrolls. The answers are always there.
fn ask_panel(ask: &mut Ask, width: usize, room: usize) -> Panel {
    let most = width.saturating_sub(4).clamp(8, 100);
    let (white, gray) = (Style::new().fg(theme::bright()), Style::new().fg(theme::gray()));
    let plain = |text: &str, style: Style| -> Vec<Line<'static>> {
        text.split('\n').flat_map(|l| wrap_text(l, most)).map(|l| Line::styled(l, style)).collect()
    };
    let mut body = Vec::new();
    if ask.is_question() {
        body.extend(plain(&ask.question, white));
        if !ask.detail.is_empty() {
            body.push(Line::default());
            body.extend(plain(&ask.detail, gray));
        }
    } else {
        body = wrap_lines(&ask.body, most);
        while body.last().is_some_and(|l| l.width() == 0) {
            body.pop();
        }
    }
    let mut foot = Vec::new();
    let mut answers = Vec::new();
    let named = ask.options.iter().map(|o| columns(o)).max().unwrap_or(0);
    for (n, option) in ask.options.iter().enumerate() {
        let on = n == ask.picked;
        let key = match (ask.is_question(), n) {
            (true, _) => "",
            (_, 0) => "    y",
            _ => "    n",
        };
        for (k, line) in wrap_text(option, most.saturating_sub(2)).into_iter().enumerate() {
            answers.push((foot.len(), n));
            let mark = if on && k == 0 { "> " } else { "  " };
            let amber = Style::new().fg(theme::amber());
            let line = if key.is_empty() { line } else { format!("{line:<named$}") };
            foot.push(Line::from(vec![
                Span::styled(mark, amber),
                Span::styled(line, if on { white } else { gray }),
                Span::styled(key, gray),
            ]));
        }
    }
    if ask.is_question() && ask.words {
        let on = ask.on_custom();
        if ask.typed.is_empty() {
            foot.push(Line::from(vec![Span::styled(if on { "> " } else { "  " }, white), Span::styled("Type an answer", gray)]));
        } else {
            let typed = ask.typed.split('\n').flat_map(|l| wrap_text(l, most.saturating_sub(3))).collect::<Vec<_>>();
            // The end of it, which is where it is being typed.
            let from = typed.len().saturating_sub(4);
            for (k, line) in typed[from..].iter().enumerate() {
                let last = from + k + 1 == typed.len();
                foot.push(Line::styled(format!("{}{line}{}", if k == 0 { "> " } else { "  " }, if last { "▏" } else { "" }), white));
            }
        }
    }
    let rows = room.saturating_sub(foot.len() + 3).max(1);
    let cut = body.len() > rows;
    ask.scroll = ask.scroll.min(body.len().saturating_sub(rows));
    let mut lines: Vec<Line> = body.into_iter().skip(ask.scroll).take(rows).collect();
    if cut {
        lines.push(Line::styled("Press pageup or pagedown to see the rest", gray));
    } else if !lines.is_empty() {
        lines.push(Line::default());
    }
    answers.iter_mut().for_each(|(row, _)| *row += lines.len());
    lines.extend(foot);
    let title = match (ask.is_question(), ask.name.as_str()) {
        (true, _) if ask.of > 1 => format!("Question {} of {}", ask.n, ask.of),
        (true, _) => "Question".into(),
        (_, "shell") => "Run this command?".into(),
        (_, "file") => "Allow this change?".into(),
        (_, name) => format!("Allow {name}?"),
    };
    let widest = lines.iter().map(Line::width).max().unwrap_or(0).max(columns(&title) + 4);
    Panel { answers, picked: ask.picked, title, width: widest.min(most) as u16 + 4, lines }
}

impl Panel {
    fn draw(&self, buf: &mut Buffer, at: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let at = Rect { width: self.width.min(at.width), ..at };
        boxed(buf, at, theme::amber());
        put(buf, at.x + PAD, at.y, &dots(&format!(" {} ", self.title), at.width.saturating_sub(4) as usize), theme::amber());
        let inside = Rect { x: at.x + 2, y: at.y + 1, width: at.width.saturating_sub(4), height: at.height.saturating_sub(2) };
        for (n, (line, y)) in self.lines.iter().zip(inside.y..inside.bottom()).enumerate() {
            if self.answers.contains(&(n, self.picked)) {
                buf.set_style(Rect { x: at.x + 1, y, width: at.width.saturating_sub(2), height: 1 }, Style::new().bg(theme::band()));
            }
            buf.set_line(inside.x, y, line, inside.width);
        }
        for &(row, n) in &self.answers {
            hits.push((Rect { y: inside.y + row as u16, height: 1, ..inside }, Hit::Answer(n)));
        }
    }
}

// ---- lists

/// The effort picker drawn as a dial: each level is one section of a slope rising from
/// left to right, lit up to the level being chosen.
struct DialPlan {
    /// Columns in each section.
    col: usize,
    /// Rows the longest sentence takes.
    lines: usize,
    /// Rows the picker takes, title and keys included.
    height: usize,
}

/// How the effort picker lays itself out as a dial in this much width and room, or `None`
/// for the plain list: each section needs 9 to 11 columns with a blank column between
/// them, and the body needs six rows beside the title and the keys.
fn dial_plan(menu: &Menu, width: u16, room: usize) -> Option<DialPlan> {
    if menu.kind != Kind::Efforts || menu.anchor.is_some() || menu.shown.is_empty() {
        return None;
    }
    let inside = width.saturating_sub(2 * PAD) as usize;
    let sections = menu.shown.len();
    let col = (9..=11).rev().find(|&w| sections * w + (sections - 1) <= inside)?;
    // Room for the longest sentence, so that sliding from one to the next moves nothing.
    let lines = (0..sections).filter_map(|n| menu.item(n)).map(|item| wrap_text(&item.hint, inside).len()).max().unwrap_or(0);
    // Three rows of bars, the names, the sentence and a blank row above the keys.
    let least = 7 + lines.max(1);
    if room < least {
        return None;
    }
    let full = 10 + lines;
    Some(DialPlan { col, lines, height: room.min(full) })
}

/// A list. Under a word being typed it is only its rows, in line with that word; a picker
/// also says what it is choosing and which keys do it.
fn menu_rows(buf: &mut Buffer, at: Rect, menu: &Menu, extra: usize, names_only: bool, going: Duration, hits: &mut Vec<(Rect, Hit)>) {
    if at.height == 0 {
        return;
    }
    Clear.render(at, buf);
    buf.set_style(at, Style::new().bg(theme::page()));
    hits.push((at, Hit::List));
    if let Some(plan) = dial_plan(menu, at.width, at.height as usize) {
        dial_rows(buf, at, menu, &plan, going, hits);
        return;
    }
    let picker = menu.anchor.is_none();
    let edge = at.x + PAD;
    let room = at.width.saturating_sub(2 * PAD) as usize;
    let mut rows = at;
    if picker {
        if extra > 2 {
            let across = "─".repeat(at.width as usize);
            put(buf, at.x, at.y, &across, theme::line());
            rows.y += 3;
            let choose = match menu.kind {
                Kind::Apps if menu.len() == 0 => String::new(),
                Kind::Apps if menu.chosen().is_some_and(|i| [crate::menu::ALLOW, crate::menu::BLOCK].contains(&i.value.as_str())) => "enter to choose, ".into(),
                Kind::Apps if menu.chosen().is_some_and(|i| i.blocked()) => "enter to unblock, ".into(),
                Kind::Apps if menu.chosen().is_none_or(|i| i.value != crate::menu::BYPASS) => "enter to take it back, ".into(),
                Kind::Allow => "enter to allow it always, ".into(),
                Kind::Block => "enter to block it, ".into(),
                Kind::Apps | Kind::Notify | Kind::Computer | Kind::Voice | Kind::Agents | Kind::Listed => "enter to change, ".into(),
                Kind::Work if menu.chosen().is_some_and(|i| ![crate::menu::BOX, crate::menu::SAVE].contains(&i.value.as_str())) => "enter to put it in the box, ".into(),
                Kind::Work => "type to write, enter to save, ".into(),
                _ if menu.sets() => format!("{KEYS}, "),
                _ => "enter to choose, ".into(),
            };
            let search = match menu.part {
                Some(part) => format!(", or type a size like {}", part.like),
                None if menu.len() > menu.rows => ", type to search".into(),
                None => String::new(),
            };
            put(buf, edge, at.bottom() - 1, &dots(&format!("{choose}esc to close{search}"), room), theme::gray());
            if menu.tuned {
                effort_row(buf, edge, at.bottom() - 3, room, menu);
            }
        } else {
            rows.y += 2.min(at.height);
        }
        rows.height = at.height.saturating_sub(extra as u16);
        let title = if extra > 2 { at.y + 1 } else { at.y };
        let icon = menu.kind.icon().and_then(icons::named);
        icon.into_iter().for_each(|icon| icons::put(buf, edge, title, icon, icons::SMALL));
        let start = edge + if icon.is_some() { 3 } else { 0 };
        let end = buf.set_stringn(start, title, menu.title(), room, bold(theme::bright())).0;
        if !menu.typed.is_empty() && menu.kind != Kind::Work {
            put(buf, end + 2, title, &format!("{}▏", menu.typed), theme::text());
        }
        // How far down a list that goes on this is.
        if menu.slots().len() > menu.rows {
            let said = format!("{} of {}", menu.at + 1, menu.shown.len());
            put(buf, at.right() - PAD - columns(&said) as u16, title, &said, theme::gray());
        }
    }
    if menu.shown.is_empty() {
        let said = match (menu.ready, menu.error.as_str()) {
            (_, why) if !why.is_empty() => why,
            (true, _) if menu.kind == Kind::Apps && menu.len() == 0 => "No app is allowed for longer than one chat.",
            (true, _) if menu.kind == Kind::Size => "Not a size. Type one like 50k.",
            (true, _) => "No matches",
            (false, _) => "Loading...",
        };
        put(buf, edge, rows.y, &dots(said, room), theme::gray());
        return;
    }
    // A picker points at its row. A provider has its mark in front of its name.
    let text = edge + if picker { 2 } else { 0 };
    let mark = if menu.kind == Kind::Providers { 3 } else { 0 };
    let all = || (0..menu.shown.len()).filter_map(|n| menu.item(n));
    // The other name of a command only matters once something is typed that could be it.
    let named = |i: &Item| if menu.typed.is_empty() { i.label.clone() } else { i.shown() };
    // One width for the first column however far the list is scrolled.
    let widest = all().filter(|i| !i.small).map(|i| columns(&named(i)) + if i.now { 2 } else { 0 }).max().unwrap_or(0);
    // How long an app is still allowed is short, and is what that list is for. So is how
    // each kind of notification is set.
    let hints = (!names_only || matches!(menu.kind, Kind::Apps | Kind::Notify | Kind::Computer | Kind::Voice | Kind::Compaction | Kind::Agents | Kind::Listed | Kind::Sure)) && all().any(|i| !i.hint.is_empty());
    let most = room.saturating_sub((text - edge) as usize + mark);
    let first = if hints { widest.min(most * 3 / 5) } else { most };
    let hint = text + (mark + first) as u16 + 3;
    for (slot, y) in menu.slots().into_iter().skip(menu.top).zip(rows.y..rows.bottom()) {
        let n = match slot {
            Slot::Row(n) => n,
            Slot::Head(name) => {
                put(buf, edge, y, &dots(name, room), theme::gray());
                continue;
            }
            Slot::Gap => continue,
        };
        let Some(item) = menu.item(n) else { continue };
        let on = n == menu.at;
        if on && picker {
            put(buf, edge, y, ">", theme::bright());
        }
        if item.small {
            put(buf, text, y, &dots(&item.label, most), if on { theme::text() } else { theme::gray() });
            hits.push((Rect { y, height: 1, ..at }, Hit::Row(n)));
            continue;
        }
        if menu.kind == Kind::Work && item.value == crate::menu::BOX {
            buf.set_style(Rect { x: text, y, width: most as u16, height: 1 }, Style::new().bg(theme::band()));
            // The end of it is where it is being written.
            let mut from = item.label.len();
            for (at, _) in item.label.char_indices().rev() {
                if columns(&item.label[at..]) + 2 > most {
                    break;
                }
                from = at;
            }
            let end = buf.set_stringn(text, y, &item.label[from..], most, Style::new().fg(theme::bright())).0;
            put(buf, end, y, "▏", theme::bright());
            if item.label.is_empty() {
                put(buf, end + 1, y, &dots("What is this model good at?", most.saturating_sub(1)), theme::gray());
            }
            hits.push((Rect { y, height: 1, ..at }, Hit::Row(n)));
            continue;
        }
        if mark > 0 {
            icons::provider(buf, text, y, &item.value);
        }
        // The letters that were typed stand out, wherever in the name they are.
        let marks = &menu.shown[n].1;
        let mut x = text + mark as u16;
        for (k, c) in dots(&named(item), first - if item.now { 2 } else { 0 }).chars().enumerate() {
            let style = if on { bold(theme::bright()) } else { Style::new().fg(if marks.contains(&k) { theme::bright() } else { theme::soft() }) };
            x = buf.set_stringn(x, y, c.to_string(), 2, style).0;
        }
        if item.now {
            put(buf, x + 1, y, "✔", theme::green());
        }
        if hints {
            let shown = dots(&item.hint, (at.right() - PAD).saturating_sub(hint) as usize);
            let tone = if on { theme::text() } else { theme::gray() };
            put(buf, hint, y, &shown, tone);
            if let Some(can) = item.can.as_ref().filter(|can| can.is_some() || !menu.models.looking) {
                let from = hint + columns(&item.hint) as u16 + if item.hint.is_empty() { 0 } else { 3 };
                let default = menu.models.all.iter().any(|m| m.default && m.id == item.value);
                abilities(buf, from, y, at.right() - PAD, can.as_deref(), default, tone);
            }
            // All of it or none.
            let from = hint + columns(&shown) as u16 + 3;
            if !item.note.is_empty() && from as usize + columns(item.note) <= (at.right() - PAD) as usize {
                put(buf, from, y, item.note, theme::faint());
            }
            if item.value == crate::menu::COLOR {
                put(buf, hint + columns(&shown) as u16 + 1, y, "\u{25cf}", theme::cursor(&item.hint));
            }
            if menu.kind == Kind::Setup && item.value == "effort" {
                meter(buf, hint + columns(&shown) as u16 + 1, y, item.hint.split(',').next().unwrap_or(""));
            }
        }
        hits.push((Rect { y, height: 1, ..at }, Hit::Row(n)));
    }
}

/// The effort picker as a dial. Every section, its bars and its name together, is one
/// row as far as the pointer is concerned.
fn dial_rows(buf: &mut Buffer, at: Rect, menu: &Menu, plan: &DialPlan, going: Duration, hits: &mut Vec<(Rect, Hit)>) {
    let edge = at.x + PAD;
    let room = at.width.saturating_sub(2 * PAD) as usize;
    let hint = menu.chosen().map_or("", |item| item.hint.as_str());
    let said = if hint.is_empty() { Vec::new() } else { wrap_text(hint, room) };
    let full = at.height as usize >= 10 + plan.lines;
    buf.set_stringn(edge, if full { at.y + 1 } else { at.y }, "How hard should it think?", room, bold(theme::bright()));
    if full {
        put(buf, at.x, at.y, &"\u{2500}".repeat(at.width as usize), theme::line());
    }
    let (col, n) = (plan.col, menu.shown.len());
    let x0 = edge;
    let bars = if full { at.y + 3 } else { at.y + 1 };
    const EIGHTHS: [char; 8] = ['\u{2581}', '\u{2582}', '\u{2583}', '\u{2584}', '\u{2585}', '\u{2586}', '\u{2587}', '\u{2588}'];
    let total = n * col;
    for cell in 0..total {
        let (section, within) = (cell / col, cell % col);
        let x = x0 + (section * (col + 1) + within) as u16;
        // From 1 eighth at the low end to 24, three rows of 8, at the high end.
        let high = (1.0 + 23.0 * cell as f32 / (total - 1) as f32).round() as usize;
        let colour = if section <= menu.at { theme::slope(cell as f32 / (total - 1) as f32) } else { theme::band() };
        for (r, level) in [high.checked_sub(16), high.checked_sub(8), Some(high)].into_iter().enumerate() {
            let Some(level) = level.map(|eighth| eighth.min(8)).filter(|&eighth| eighth > 0) else { continue };
            put(buf, x, bars + r as u16, &EIGHTHS[level - 1].to_string(), colour);
        }
    }
    // The light goes over what is lit, faster the harder it thinks.
    let lit = ((menu.at + 1) * (col + 1) - 1) as u16;
    for y in bars..bars + 3 {
        let hurry = 0.5 + 0.3 * menu.at as f32;
        shimmer(buf, Rect { x: x0, y, width: lit, height: 1 }, theme::bright(), going.mul_f32(hurry));
    }
    let names = bars + 3;
    for k in 0..n {
        let Some(item) = menu.item(k) else { continue };
        let sx = x0 + (k * (col + 1)) as u16;
        let name = dots(&item.label, col.saturating_sub(if item.now { 2 } else { 0 }));
        let pad = col.saturating_sub(columns(&name)) / 2;
        let style = if k == menu.at { bold(theme::bright()) } else { Style::new().fg(theme::gray()) };
        let x = buf.set_stringn(sx + pad as u16, names, &name, col, style).0;
        if item.now {
            put(buf, x + 1, names, "\u{2714}", theme::green());
        }
        hits.push((Rect { x: sx, y: bars, width: col as u16, height: 4 }, Hit::Row(k)));
    }
    let first = at.bottom() - 2 - plan.lines as u16;
    for (line, y) in said.iter().zip(first..) {
        put(buf, edge, y, line, theme::text());
    }
    let keys = format!("\u{2190} \u{2192} to change, {KEYS}, esc to close");
    put(buf, edge, at.bottom() - 1, &dots(&keys, room), theme::gray());
}

/// What a model can do, as far as the column `end`: with words, or only the pictures, or
/// nothing where neither fits.
fn abilities(buf: &mut Buffer, x: u16, y: u16, end: u16, can: Option<&[Can]>, default: bool, tone: Color) {
    let room = end.saturating_sub(x) as usize;
    let tail = if default { "your default" } else { "" };
    let said = match can {
        None => UNKNOWN,
        Some([]) => "Text only",
        Some(can) => {
            // The icon and the space after it, on a terminal that draws them.
            let icon = if icons::on() { 3 } else { 0 };
            let gaps = 3 * (can.len() - 1);
            let words = can.iter().map(|c| icon + columns(c.word())).sum::<usize>() + gaps;
            let word = words <= room;
            if !word && (icon == 0 || can.len() * 2 + gaps > room) {
                return;
            }
            let mut x = x;
            for (n, &c) in can.iter().enumerate() {
                if n > 0 {
                    put(buf, x, y, " · ", theme::faint());
                    x += 3;
                }
                x = icons::can(buf, x, y, c, word, tone);
            }
            if default && x as usize + 3 + tail.len() <= end as usize {
                put(buf, x + 3, y, tail, theme::soft());
            }
            return;
        }
    };
    let said = if default { format!("{said}   {tail}") } else { said.to_string() };
    put(buf, x, y, &dots(&said, room), tone);
}

/// The effort under a list of models, or that it does nothing on the one pointed at.
fn effort_row(buf: &mut Buffer, x: u16, y: u16, room: usize, menu: &Menu) {
    if menu.chosen().is_some_and(|item| menu.models.level_is_lost(&item.value)) {
        put(buf, x, y, &dots("Effort does nothing on this model", room), theme::gray());
        return;
    }
    let level = menu.models.level();
    let end = buf.set_stringn(x, y, "Effort  ", room, Style::new().fg(theme::gray())).0;
    put(buf, end, y, level, theme::bright());
    meter(buf, end + columns(level) as u16 + 1, y, level);
    // Where the longest level leaves room for it, so that it stays put.
    let keys = "\u{2190} \u{2192} to change";
    if room >= 40 {
        put(buf, end + 17, y, keys, theme::gray());
    }
}

/// A small effort meter after the word in the settings: one bar for each level above
/// off, lit up to the level in use. An unknown level has none.
fn meter(buf: &mut Buffer, x: u16, y: u16, level: &str) {
    let Some(lit) = EFFORTS.iter().position(|(name, _)| name.eq_ignore_ascii_case(level)) else { return };
    const BARS: [&str; 4] = ["\u{2582}", "\u{2584}", "\u{2586}", "\u{2588}"];
    for (k, bar) in BARS.iter().enumerate() {
        // Each bar is coloured by where its level sits on the dial's slope.
        let colour = if k < lit { theme::slope((k as f32 + 1.5) / 5.0) } else { theme::band() };
        put(buf, x + k as u16, y, bar, colour);
    }
}

// ---- the pill

/// Returns where its words are.
fn pill_row(buf: &mut Buffer, at: Rect, fit: &Fit, app: &App) -> Option<Rect> {
    let state = app.pill()?;
    let cost = match (&app.after, app.running()) {
        (Some(after), false) => after.cost.clone(),
        _ => pill::running_cost(&app.log, &app.speed),
    };
    let doing = pill::doing(&app.log, Some(app.snap()), app.retry.as_deref());
    let tick = (app.born.elapsed().as_millis() / SPIN_EVERY.as_millis()) as usize;
    // In the message's edge the words start where the message's do, with the mark before them,
    // and the figures end over its button.
    let edge = if state.marked() { PAD + 1 } else { PAD + 3 };
    let around = if fit.edge { edge + PAD + 1 } else { 2 * PAD };
    let room = (at.width as usize).saturating_sub(around as usize);
    let (face, figures) = if fit.edge { pill::split(&state, &doing, tick, cost, room) } else { (pill::face(&state, &doing, tick, cost, room), String::new()) };
    if face.text.is_empty() && figures.is_empty() {
        return None;
    }
    let mut runs = face.runs();
    if fit.edge && state == Pill::Working {
        // Under the brightness of what is typed below it. The light says that it is alive.
        runs[0].1 = runs[0].1.fg(theme::soft());
    }
    // What is going on has the colour of that work, and a light over it for as long as it
    // goes on. An ending gets one, once.
    let since = app.after.as_ref().map(|a| a.since.elapsed()).filter(|_| state == Pill::Done);
    let light = match state {
        Pill::Working => Some(pill::colour(&app.log)),
        Pill::Needs(_) => Some(theme::bright()),
        Pill::Done if since.is_some_and(|s| s < crossing(at.width)) => Some(theme::green()),
        _ => None,
    };
    let time = since.unwrap_or(app.born.elapsed());
    let wide = columns(&face.text) as u16;
    let around = if fit.edge { at } else { Rect { width: wide + 2 * PAD, ..at } };
    if fit.edge {
        edged(buf, around, face.border);
    } else {
        boxed(buf, around, face.border);
    }
    if let Some(light) = light {
        orbit(buf, around, light, time);
    }
    let (x, y) = if fit.edge { (at.x + edge, at.y) } else { (at.x + PAD, at.y + 1) };
    let end = at.right().saturating_sub(PAD + 1 + columns(&figures) as u16);
    if fit.edge {
        for (from, wide) in [(x, wide), (end, columns(&figures) as u16)] {
            if wide > 0 {
                buf.set_string(from - 1, y, " ".repeat(wide as usize + 2), Style::new());
            }
        }
        put_runs(buf, end, y, &crate::chat::dotted(&figures, theme::gray()));
    }
    put_runs(buf, x, y, &runs);
    if let Some(light) = light {
        let said = if state == Pill::Done { wide } else { columns(&face.text[..face.said]) as u16 };
        let words = if state == Pill::Done && fit.edge { Rect { x: end, y, width: columns(&figures) as u16, height: 1 } } else { Rect { x, y, width: said, height: 1 } };
        if state == Pill::Working {
            // The spinner is all in the colour, the words are lit by it.
            buf.set_style(Rect { width: 1.min(said), ..words }, Style::new().fg(light));
            shimmer(buf, Rect { x: x + 2, width: said.saturating_sub(2), ..words }, light, time);
        } else {
            shimmer(buf, words, light, time);
        }
    }
    Some(Rect { x, y, width: columns(&face.text[..face.said]) as u16, height: 1 })
}

// ---- the message

const STOP: &str = "esc to stop";
const BACK: &str = "esc to go back";
const STOP_OR_BACK: &str = "ctrl+x to stop, esc to go back";
/// The least room for what is heard beside what is typed.
const HEARD: usize = 24;

fn composer(buf: &mut Buffer, at: Rect, fit: &Fit, app: &mut App, rows: &[(usize, usize)], shown: usize, chipped: bool) -> Option<Position> {
    if at.height < 4 {
        return None;
    }
    let asking = app.prompt.is_some();
    boxed(buf, at, theme::line());
    let (left, right) = (at.x + PAD, at.right() - 2);
    // The two icons are two cells, and a space.
    let text = left + 3;
    let (row, col) = app.draft.at(rows);
    let named = app.naming();
    // The rows around the caret, once there are more than fit.
    let first = (row + 1).saturating_sub(shown).min(rows.len() - shown);
    for (&stretch, y) in rows[first..first + shown].iter().zip(at.y + 1..) {
        let mut x = text;
        for (said, style) in app.draft.runs(stretch, |name| app.is_skill(name)) {
            let said = said.trim_end_matches('\n');
            buf.set_stringn(x, y, said, app.draft_width.saturating_sub((x - text) as usize), if asking && !icons::is_picture(said) { Style::new().fg(theme::gray()) } else { style });
            x += columns(said) as u16;
        }
        app.hits.push((Rect { x: text, y, width: app.draft_width as u16, height: 1 }, Hit::Text(stretch.0, stretch.1)));
    }
    if named.is_some() {
        glow(buf, Rect { x: text, y: at.y + 1, width: app.draft_width as u16, height: shown as u16 }, Some(app.born.elapsed()), named);
    }
    let under = at.height as usize > shown + 3 + usize::from(chipped);
    // What the keys do here, the fullest first. The way back outlasts how to stop, which the
    // button does too.
    let keys: &[&str] = match (&app.view, app.running()) {
        _ if asking => &[],
        (View::Kid(_), true) => &[STOP_OR_BACK, BACK],
        (View::Kid(_), false) => &[BACK],
        (View::Chat, true) => &[STOP],
        _ => &[],
    };
    let last = at.y + shown as u16 + u16::from(under);
    let mut used = if under { 0 } else { columns_of(app, rows[first + shown - 1]) };
    if let Some(heard) = app.hearing().filter(|_| used == 0 || used + HEARD <= app.draft_width) {
        // Quiet, because none of it is in the message yet.
        let from = if used > 0 { used + 1 } else { 0 };
        let heard = last_words(heard, app.draft_width.saturating_sub(from + 2));
        put_runs(buf, text + from as u16, last, &[("● ".into(), Style::new().fg(theme::blue())), (heard.clone(), Style::new().fg(theme::gray()))]);
        used = from + 2 + columns(&heard);
    } else if app.draft.is_empty() {
        let (said, short) = match &app.view {
            View::Chat => ("Ask anything. @ files, $ skills, / commands".to_string(), "Ask anything"),
            View::Board => ("Describe a task to start a subagent of your own, or choose one with ↑ ↓".into(), "Describe a task"),
            View::Kid(id) => (app.kids.get(id).map_or("Send a message".into(), |kid| format!("Message {}", dots(&kid.title, 32))), "Send a message"),
        };
        // What the keys do comes before what else can be typed.
        let beside = keys.first().map_or(2, |keys| columns(keys) + 3);
        let said = if columns(&said) + beside > app.draft_width { short } else { &said };
        // What can be typed first is a shade nearer than what it does.
        let runs: Vec<Run> = said.chars().map(|c| (c.to_string(), Style::new().fg(if "@$/".contains(c) { theme::soft() } else { theme::gray() }))).collect();
        put_runs(buf, text, last, &runs);
        used = columns(said);
    }
    icons::file(buf, left, last);
    app.hits.push((Rect { x: left, y: last, width: 2, height: 1 }, Hit::Files));

    // White once there is something to send. With nothing to send and something running,
    // it is what stops that.
    let y = at.bottom() - 2;
    let square = app.draft.is_empty() && app.running();
    let ready = !app.draft.is_empty() && !asking;
    let button = if square { "stop" } else if ready { "send" } else { "send-off" };
    let (wide, high) = icons::BUTTON;
    if let Some(icon) = icons::named(button) {
        icons::put(buf, right - wide, y - 1, icon, icons::BUTTON);
    } else {
        let (ground, ink) = if ready { (theme::bright(), theme::page()) } else { (theme::band(), if square { theme::bright() } else { theme::gray() }) };
        let sign = if square { "■" } else { "↑" };
        buf.set_string(right - 3, y, format!(" {sign} "), Style::new().fg(ink).bg(ground).add_modifier(Modifier::BOLD));
    }
    app.hits.push((Rect { x: right - wide, y: y - 1, width: wide, height: high }, Hit::Send));
    let end = right - wide - 2;
    if let Some(keys) = keys.iter().find(|keys| used + columns(keys) + 3 <= app.draft_width) {
        put(buf, end - columns(keys) as u16, last, keys, theme::gray());
    }

    // The line under it: who answers, how hard, and how full the window is.
    let snap = app.snap();
    let (used, most) = (snap.context_used, snap.context_max);
    let about = if snap.context_guess { "~" } else { "" };
    let context = match (snap.context(), most > 0, fit.narrow) {
        (None, true, false) => format!("/{}", whole(most)),
        (None, ..) => String::new(),
        // How much the model can hold is not always known. How much it was sent is.
        (_, false, _) => if used > 0 { format!("{about}{}", whole(used)) } else { String::new() },
        (_, _, true) => format!("{about}{}%", used * 100 / most),
        _ => format!("{about}{}/{}", whole(used), whole(most)),
    };
    let end = end - columns(&context) as u16;
    put(buf, end, y, &context, if most > 0 && used * 100 > most * 85 { theme::amber() } else { theme::gray() });
    let mut hits = Vec::new();
    let mut free = text;
    if !snap.model.is_empty() {
        icons::provider(buf, left, y, &snap.provider);
        // How many subagents there are goes before the effort and the end of a long name.
        let kept = if app.view == View::Chat && !app.kids.list.is_empty() { app.kids.summary().1 as u16 + 6 } else { 0 };
        // That nothing is asked is said however small the window is, before all of those.
        let yolo = if snap.mode == "off" { format!(" {} ", mode_name(&snap.mode)) } else { String::new() };
        let kept = kept + if yolo.is_empty() { 0 } else { columns(&yolo) as u16 + 1 };
        let model = dots(&readable(&snap.model), end.saturating_sub(text + 1 + kept) as usize);
        buf.set_string(text, y, &model, bold(theme::bright()));
        let wide = columns(&model) as u16;
        hits.push((Rect { x: left, y, width: wide + 3, height: 1 }, Hit::Model));
        free = text + wide + 2;
        let effort = snap.effort.to_lowercase();
        let (x, wide) = (text + wide + 1, columns(&effort) as u16);
        if !fit.narrow && x + wide + 1 + kept < end {
            put(buf, x, y, &effort, theme::gray());
            hits.push((Rect { x, y, width: wide, height: 1 }, Hit::Effort));
            free = x + wide + 2;
        }
        let wide = columns(&yolo) as u16;
        if wide > 0 && free - 1 + wide < end {
            let on = Rect { x: free - 1, y, width: wide, height: 1 };
            buf.set_string(on.x, y, &yolo, bold(theme::red()).bg(theme::mix(theme::page(), theme::red(), 0.2)));
            hits.push((on, Hit::Yolo));
            free += wide + 1;
        }
    }
    app.hits.extend(hits);
    chip(buf, Rect { x: free, y, width: end.saturating_sub(free + 1), height: 1 }, chipped, app);
    let col = (col as u16).min(app.draft_width as u16);
    (!asking && app.opened.is_none()).then(|| Position::new(text + col, at.y + 1 + (row - first) as u16))
}

fn columns_of(app: &App, stretch: (usize, usize)) -> usize {
    app.draft.runs(stretch, |_| false).iter().map(|(text, _)| columns(text)).sum()
}

/// A window's size: `123k`, `1m`. A tenth of a thousand is noise here.
fn whole(n: i64) -> String {
    if (1_000..999_500).contains(&n) { format!("{}k", (n + 500) / 1_000) } else { steps::amount(n) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use cuacode::wire;
    use cuacode_term::text::without_link;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use serde_json::{Value, json};

    /// The screen as rows of text. With `SHOTS` set to a folder, every one of them is
    /// also left there with its colours, for something to make a picture of.
    fn seen(app: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        let rows = term.backend().buffer().content.chunks(w as usize);
        if let Some(folder) = std::env::var_os("SHOTS") {
            let hex = |c: Color| if let Color::Rgb(r, g, b) = c { format!("#{r:02x}{g:02x}{b:02x}") } else { String::new() };
            let cell = |c: &ratatui::buffer::Cell| {
                let m = [Modifier::BOLD, Modifier::ITALIC, Modifier::UNDERLINED];
                let bits: u8 = (0..3).filter(|&i| c.modifier.contains(m[i])).map(|i| 1 << i).sum();
                json!([without_link(c.symbol()), hex(c.fg), hex(c.bg), bits])
            };
            let grid: Vec<Vec<Value>> = rows.clone().map(|row| row.iter().map(cell).collect()).collect();
            let test = std::thread::current().name().unwrap_or("").rsplit("::").next().unwrap_or("").to_string();
            static SHOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = SHOT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("{}-{n:03}-{w}x{h}.json", test.chars().take(24).collect::<String>());
            std::fs::write(std::path::Path::new(&folder).join(name), json!(grid).to_string()).unwrap();
        }
        rows.map(|row| row.iter().map(|c| c.symbol()).collect::<String>().trim_end().to_string()).collect()
    }

    fn feed(app: &mut App, kind: &str, data: Value) {
        let line = json!({ "type": kind, "id": "msg-1", "data": data }).to_string();
        app.feed(wire::parse(&line).unwrap());
    }

    fn token(app: &mut App, state: &str, token: Value) {
        feed(app, "token", json!({ "state": state, "status": "running", "token": token }));
    }

    fn call(app: &mut App, args: Value, result: Option<Value>) {
        let name = if args.get("command").is_some() { "shell" } else { "file" };
        token(app, "tool_calls", json!([{ "name": name, "args": args }]));
        if let Some(result) = result {
            feed(app, "token", json!({ "state": "tool_output", "status": "tooling", "token": name, "result": { "result": result } }));
        }
    }

    /// A turn halfway through, on a screen that knows its model.
    fn working() -> App {
        let mut app = App::new(None);
        app.still.model = "claude-opus-5-6".into();
        app.still.provider = "anthropic".into();
        app.still.effort = "high".into();
        (app.still.context_used, app.still.context_max) = (123_000, 1_000_000);
        app.log.say("Can you look at the codebase and tell me if the script is the most efficient, report all findings in a table.", Vec::new());
        token(&mut app, "content", json!("Sure, let me take a look."));
        call(&mut app, json!({ "action": "glob", "pattern": "*.sh" }), Some(json!({ "matches": ["a.sh", "b.sh"] })));
        token(&mut app, "thinking", json!("I should read them."));
        call(&mut app, json!({ "action": "read", "path": "hello.sh" }), Some(json!({ "content": "x" })));
        call(&mut app, json!({ "command": "npm test" }), Some(json!({ "exit_code": 1, "output": "no" })));
        app
    }

    #[test]
    fn a_running_turn_says_what_it_is_doing_in_the_pill_and_not_in_the_chat() {
        let mut app = working();
        app.boxed = true;
        seen(&mut app, 100, 30);
        token(&mut app, "thinking", json!("Okay, let me now run the next tools"));
        app.pump();
        let rows = seen(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("⠋ Thinking · 1s · 3 tools")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("▸ Okay, let me now run the next tools")));
        assert!(rows.iter().any(|r| r.contains("esc to stop")));
        call(&mut app, json!({ "action": "read", "path": "src/main.rs" }), None);
        app.pump();
        let rows = seen(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("Reading main.rs · ")), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("Okay, let me now")), "a thought that ended is a step");
        for (w, h) in [(160, 50), (80, 24), (50, 20), (30, 10), (20, 6), (5, 2)] {
            seen(&mut app, w, h);
        }
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        let rows = seen(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("│ 1s · 3 tools")), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("Done in")), "the pill has it for now");
        app.after = None;
        let ended = |rows: Vec<String>| rows.iter().find(|r| r.contains("Done in 1s")).unwrap().trim().to_string();
        let (time, line) = (crate::when::said(app.log.spans()[0].end.unwrap().at.unwrap(), crate::when::now(), app.recent.style()).unwrap().0, ended(seen(&mut app, 100, 30)));
        assert_eq!(line, format!("Done in 1s · 3 tools · {time}"));
        // The time stays where the figures have no room.
        assert_eq!(ended(seen(&mut app, 24, 30)), format!("Done in 1s · {time}"));
    }

    /// A screen with voice on, whose helper does this.
    #[cfg(unix)]
    fn talking(name: &str, mut app: App, does: &str) -> (App, std::path::PathBuf) {
        let (dir, build) = crate::voice::tests::stand_in(name, does);
        app.voice = Some(crate::voice::Voice::start(build, dir.clone(), false));
        (app, dir)
    }

    #[cfg(unix)]
    #[test]
    fn what_is_heard_is_shown_beside_what_is_typed_and_does_not_change_it() {
        use crate::voice::tests::until;
        // The next line of it for every line it is told, and it is told one for each folder.
        let does = r#"echo '{"event":"ready"}'
read -r x; echo '{"event":"listening"}'
read -r x; echo '{"event":"words","text":"and then run all of the tests"}'
read -r x; echo '{"event":"dropped"}'; cat > /dev/null"#;
        let (mut app, dir) = talking("shown", working(), does);
        let next = |app: &mut App| {
            let was = app.hearing().map(str::to_string);
            app.voice.as_mut().unwrap().names_in(format!("/nowhere/{was:?}"));
            until("the next line", || {
                app.voice.as_mut().unwrap().hear();
                app.hearing() != was.as_deref()
            });
        };
        until("it is ready", || {
            app.voice.as_mut().unwrap().hear();
            app.voice.as_ref().unwrap().ready
        });
        let row = |rows: &[String], what: &str| rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{what} {rows:#?}"));
        next(&mut app);
        let rows = seen(&mut app, 100, 30);
        let still = row(&rows, "● Listening");
        assert!(!rows.iter().any(|r| r.contains("Ask anything")));
        next(&mut app);
        assert_eq!(row(&seen(&mut app, 100, 30), "● and then run all of the tests"), still);
        app.draft.set("fix it");
        assert_eq!(row(&seen(&mut app, 100, 30), "fix it ● and then run all of the tests"), still);
        // The end of it where there is no room for all.
        assert!(seen(&mut app, 45, 20).iter().any(|r| r.contains("fix it ● ...") && r.contains("the tests")));
        // And under it where there is hardly any.
        app.draft.set(&"word ".repeat(16));
        let rows = seen(&mut app, 100, 30);
        assert_eq!(row(&rows, "● and then run"), row(&rows, "word word") + 1, "{rows:#?}");
        for (w, h) in [(160, 50), (50, 20), (30, 10), (20, 6), (12, 4), (5, 2)] {
            seen(&mut app, w, h);
        }
        assert_eq!(app.draft.plain().unwrap(), "word ".repeat(16));
        next(&mut app);
        assert!(!seen(&mut app, 100, 30).iter().any(|r| r.contains("● and")));
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What becomes of the screen once this has been said to it.
    #[cfg(unix)]
    fn told(name: &str, app: App, text: &str, send: bool) -> App {
        let said = json!({ "event": "said", "text": text, "send": send });
        // Once somebody talks again, what was said before has been dealt with.
        let (mut app, dir) = talking(name, app, &format!("cat <<'END'\n{{\"event\":\"ready\"}}\n{{\"event\":\"listening\"}}\n{said}\n{{\"event\":\"words\",\"text\":\"over\"}}\nEND\ncat > /dev/null"));
        crate::voice::tests::until("it is said", || {
            app.pump();
            app.hearing() == Some("over")
        });
        app.voice = None;
        std::fs::remove_dir_all(dir).unwrap();
        app
    }

    #[cfg(unix)]
    #[test]
    fn what_is_said_is_done_where_it_belongs() {
        let last = |app: &App| match app.log.rows.last() {
            Some(Row::Notice { head, .. }) => head.clone(),
            _ => String::new(),
        };
        let asked = |data: Value| {
            let mut app = working();
            app.prompt = Some(crate::voice::tests::asking(data));
            app
        };
        let question = || asked(json!({ "kind": "question", "name": "ask_user", "question": "Delete it?", "options": ["Yes, all of it", "No"] }));
        let app = told("picks", question(), "Yes.", true);
        assert!(app.prompt.is_none());
        assert_eq!(last(&app), "Delete it? Yes, all of it");
        assert_eq!(last(&told("answers", question(), "only the old ones", true)), "Delete it? only the old ones");
        let mut typing = question();
        typing.prompt.as_mut().unwrap().key(KeyCode::Char('m').into());
        let app = told("typing", typing, "yes", true);
        assert_eq!((app.prompt.unwrap().typed.as_str(), app.draft.plain().unwrap().as_str()), ("m", "yes"));

        let tool = || asked(json!({ "name": "shell", "args": { "command": "rm -rf build" } }));
        assert!(told("refuses", tool(), "No", true).prompt.is_none());
        let app = told("not-yes", tool(), "yes", true);
        assert!(app.prompt.is_some() && app.draft.is_empty() && last(&app).starts_with("Approve this one in the chat"));
        let app = told("not-more", tool(), "allow it", true);
        assert!(app.prompt.is_some() && app.draft.plain().unwrap() == "allow it");
        // One that is not on the screen yet has not been read.
        let mut held = working();
        held.pending = tool().prompt;
        held.key(KeyCode::Left.into());
        let app = told("not-seen", held, "no", true);
        assert!(app.pending.is_some() && app.draft.plain().unwrap() == "no");

        assert_eq!(told("stops", working(), "Stop it.", true).pill(), Some(Pill::Stopping));

        // There is no worker behind these, and sending says so. The words stay.
        let sent = |app: &App| last(app).starts_with("No chat is open here");
        let app = told("sends", working(), "check the footer", true);
        assert!(sent(&app) && app.draft.plain().unwrap() == "check the footer");
        let app = told("no-command", working(), "/help me with $ship", true);
        assert!(sent(&app) && app.opened.is_none());
        assert_eq!(app.draft.plain().unwrap(), "\"/help\" me with \"$ship\"");
        let app = told("not-sent", working(), "@main.rs", false);
        assert!(!sent(&app) && app.menu.is_none());
        assert_eq!(app.draft.plain().unwrap(), "\"@main.rs\"");
        let mut listed = working();
        listed.menu = Some(Menu::new(Kind::Sessions, None));
        let app = told("list", listed, "check it", true);
        assert!(!sent(&app) && app.menu.is_some() && app.draft.plain().unwrap() == "check it");
        // Where the caret is, with a space on either side.
        let mut typed = working();
        typed.draft.set("fix thisnow");
        (0..3).for_each(|_| typed.draft.left());
        let app = told("adds", typed, "and that", true);
        assert_eq!(app.draft.plain().unwrap(), "fix this and that now");
        assert!(!sent(&app) && app.flash.is_some());
    }

    #[test]
    fn a_question_with_only_its_own_answers_has_no_row_to_type_in_and_follows_at_once() {
        let ask = |id: &str, options: &[&str], typed: bool| wire::parse(&json!({ "type": "permission", "id": id, "data": { "kind": "question", "name": "ask_user", "question": "How long?", "options": options, "typed": typed } }).to_string()).unwrap();
        let mut app = working();
        // The first one waits for the hands to rest.
        app.key(KeyCode::Left.into());
        app.feed(ask("a", &["Yes", "For longer"], true));
        app.pump();
        assert!(app.prompt.is_none());
        app.prompt = app.pending.take();
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("Type an answer")));
        app.key(KeyCode::Down.into());
        app.key(KeyCode::Enter.into());
        // The one that goes on from it does not.
        app.feed(ask("b", &["6 hours", "Always"], false));
        app.pump();
        assert!(app.prompt.is_some(), "it is there at once");
        assert!(!seen(&mut app, 100, 40).iter().any(|r| r.contains("Type an answer")));
        // The same enter again is not an answer to it, and neither is a letter.
        for key in [KeyCode::Enter, KeyCode::Char('x'), KeyCode::Backspace] {
            app.key(key.into());
        }
        assert!(app.prompt.as_ref().is_some_and(|ask| ask.typed.is_empty() && ask.picked == 0));
        (0..5).for_each(|_| app.key(KeyCode::Down.into()));
        assert_eq!(app.prompt.as_ref().unwrap().picked, 1, "the last one is the end of the list");
        std::thread::sleep(Duration::from_millis(420));
        app.key(KeyCode::Enter.into());
        assert!(app.prompt.is_none());
        // A permission never comes up under the enter that answered a question.
        app.feed(wire::parse(&json!({ "type": "permission", "id": "c", "data": { "kind": "permission", "name": "shell", "args": { "command": "ls" } } }).to_string()).unwrap());
        app.pump();
        assert!(app.prompt.is_none() && app.pending.is_some());
    }

    #[test]
    fn a_question_is_written_down_with_its_answer_under_it() {
        let mut app = working();
        let ask = |app: &mut App, question: &str, options: &[&str], keys: &[KeyCode]| {
            app.feed(wire::parse(&json!({ "type": "permission", "id": question, "data": { "kind": "question", "name": "ask_user", "question": question, "options": options } }).to_string()).unwrap());
            app.prompt = app.prompt.take().or(app.pending.take());
            app.pending = None;
            seen(app, 100, 40);
            // Not the enter that answered the one before it.
            app.answered = None;
            keys.iter().for_each(|&key| app.key(key.into()));
            assert!(app.prompt.is_none());
        };
        ask(&mut app, "Can I use your open Calculator window?", &["Yes", "Yes, for longer", "No"], &[KeyCode::Down, KeyCode::Enter]);
        ask(&mut app, "For how long can I use your Calculator windows?", &["6 hours", "Always"], &[KeyCode::Down, KeyCode::Enter]);
        ask(&mut app, "Can I use your open Notes window?", &["Yes", "No"], &[KeyCode::Esc]);
        ask(&mut app, "What is it called?", &[], &[KeyCode::Char('a'), KeyCode::Char('b'), KeyCode::Enter]);
        let rows = seen(&mut app, 100, 40);
        let from = rows.iter().position(|r| r.contains("Calculator window?")).unwrap();
        let has = |n: usize, words: &str| assert!(rows[from + n].contains(words), "{words}: {rows:#?}");
        has(0, "? Asked you  Can I use");
        has(1, "└ You answered  Yes, for longer");
        has(2, "For how long");
        has(3, "Always");
        // What the keys were on is no answer when it was turned down.
        has(5, "└ You did not answer");
        has(7, "└ You answered  ab");
    }

    #[test]
    fn a_spoken_message_is_marked_now_and_when_the_chat_is_opened_again() {
        let marks = |app: &mut App| seen(app, 80, 30).iter().filter(|r| r.contains("● ") && r.contains("  voice")).count();
        let mut app = App::new(None);
        app.log.send_as("look up the weather", Vec::new(), true);
        assert_eq!(marks(&mut app), 1);
        let mut again = App::new(None);
        feed(&mut again, "token", json!({ "state": "user", "token": "look up the weather", "voice": true }));
        feed(&mut again, "token", json!({ "state": "user", "token": "no, next friday", "mid": true, "voice": true }));
        feed(&mut again, "token", json!({ "state": "user", "token": "typed" }));
        assert_eq!(marks(&mut again), 2);
        // The dot is there where the word has no room, and no word is drawn over.
        let long = "one two three four five six seven eight nine ten eleven twelve";
        let mut again = App::new(None);
        feed(&mut again, "token", json!({ "state": "user", "token": long, "voice": true }));
        for w in 12..90 {
            let rows = seen(&mut again, w, 24);
            assert!(rows.iter().any(|r| r.contains("● one")), "{w} {rows:#?}");
            let all = rows.join(" ").replace(" voice", " ").split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(w < 30 || all.contains(long), "{w} {all}");
        }
    }

    #[test]
    fn a_spoken_message_shows_what_the_model_got_with_it() {
        let context = json!({ "where": "in Firefox", "app": "Firefox", "how": "circled", "words": ["Invoice from the bank", "Lunch on Friday"], "picture": { "name": "circled in Firefox.jpg", "b64": "aGk=" } });
        let has = |rows: &[String], what: &str| rows.iter().any(|r| r.contains(what));
        let mut app = App::new(None);
        app.log.send_as("move these to a new folder", Vec::new(), true);
        assert!(!has(&seen(&mut app, 90, 30), "Firefox"), "nothing before the worker has said it");
        feed(&mut app, "status", json!({ "type": "chat_read", "context": context }));
        let live = seen(&mut app, 90, 30);
        for what in ["voice, in Firefox", "Circled in Firefox: \"Invoice from the bank\", \"Lunch on Friday\"", "[circled in Firefox.jpg]"] {
            assert!(has(&live, what), "{what} {live:#?}");
        }
        // The same once the chat is opened again.
        let mut again = App::new(None);
        let kept = json!({ "where": "in Firefox", "app": "Firefox", "how": "circled", "words": ["Invoice from the bank", "Lunch on Friday"], "picture": true });
        feed(&mut again, "token", json!({ "state": "user", "token": "move these to a new folder", "voice": true, "context": kept, "images": [{ "name": "circled in Firefox.jpg" }] }));
        let words = |rows: &[String]| rows.iter().filter(|r| r.contains("Firefox")).cloned().collect::<Vec<_>>();
        assert_eq!(words(&seen(&mut again, 90, 30)), words(&live));
        // A lot of it is folded, and all of it is there to be opened.
        let many: Vec<String> = (0..30).map(|n| format!("row number {n}")).collect();
        let mut app = App::new(None);
        feed(&mut app, "token", json!({ "state": "user", "token": "sum these up", "voice": true, "context": { "app": "Numbers", "how": "circled", "words": many } }));
        let rows = seen(&mut app, 80, 40);
        let y = rows.iter().position(|r| r.contains("show all")).unwrap_or_else(|| panic!("{rows:#?}"));
        assert!(has(&rows, "row number 0") && !has(&rows, "row number 29"));
        click(&mut app, 10, y as u16);
        assert!(has(&seen(&mut app, 80, 40), "row number 29"));
        // Typed words are never said to have more with them.
        let mut app = App::new(None);
        app.log.send_as("typed", Vec::new(), false);
        feed(&mut app, "status", json!({ "type": "chat_read", "context": { "where": "in Firefox" } }));
        assert!(!has(&seen(&mut app, 80, 30), "Firefox"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn dictation_has_a_list_and_pointing_is_with_computer_use() {
        let mut app = with_apps(apps(&[]));
        let row = |app: &mut App, name: &str| {
            let rows = seen(app, 100, 40);
            rows.iter().find(|r| r.contains(name)).unwrap_or_else(|| panic!("{name} {rows:#?}")).clone()
        };
        assert!(row(&mut app, "Dictation").contains("off"));
        app.menu.as_mut().unwrap().select("dictation");
        app.key(KeyCode::Enter.into());
        for (key, name, was, is) in [
            (crate::voice::KEY, "Key", "right option", "right command"),
            (crate::voice::HOW, "How it works", "hold to talk", "press to start, press to stop"),
            (crate::voice::SEND, "After talking", "send", "put in the message box"),
            (crate::voice::BACKGROUND, "Background audio", "keep playing", "mute while I talk"),
            // Nothing knows them while it is off, so it stays as it is.
            (crate::voice::MIC, "Microphone", "system default", "system default"),
        ] {
            assert!(row(&mut app, name).contains(was));
            app.menu.as_mut().unwrap().select(key);
            app.key(KeyCode::Enter.into());
            assert!(row(&mut app, &format!("> {name}")).contains(is));
        }
        app.key(KeyCode::Esc.into());
        row(&mut app, "> Dictation");
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        app.menu.as_mut().unwrap().select(crate::voice::POINT);
        assert!(row(&mut app, "> Show screen context").contains(" on "));
        app.key(KeyCode::Enter.into());
        assert!(!app.recent.dictation.point && row(&mut app, "> Show screen context").contains("off"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_microphone_is_chosen_from_the_ones_there_are() {
        let does = r#"echo '{"event":"mics","all":[{"id":"a","name":"Desk"},{"id":"b","name":"Headphones"}],"system":"Desk"}'
echo '{"event":"ready"}'
while read -r line; do echo "$line" >> told; case "$line" in *'"mic":"b"'*) echo '{"event":"mics","all":[{"id":"a","name":"Desk"}],"system":"Desk"}';; esac; done"#;
        let (mut app, dir) = talking("mics", with_apps(apps(&[])), does);
        let row = |app: &mut App| seen(app, 100, 40).into_iter().find(|r| r.contains("Microphone")).unwrap_or_default();
        crate::voice::tests::until("it is ready", || {
            app.pump();
            app.voice.as_ref().unwrap().ready
        });
        app.menu.as_mut().unwrap().select("dictation");
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app).contains("system default, Desk"), "{}", row(&mut app));
        app.menu.as_mut().unwrap().select(crate::voice::MIC);
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app).trim_end().ends_with(" Desk") && !row(&mut app).contains("default"));
        app.key(KeyCode::Enter.into());
        // The helper is told which, and says here that it has gone.
        crate::voice::tests::until("it is gone", || {
            app.pump();
            row(&mut app).contains("Headphones, not connected, using Desk")
        });
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_fails_is_said_once_and_not_started_again() {
        let (mut app, dir) = talking("fails", working(), r#"echo x >> starts; echo '{"event":"listening"}'; echo '{"event":"error","say":"No microphone here."}'"#);
        crate::voice::tests::until("it has ended", || {
            app.pump();
            app.voice.is_none()
        });
        app.pump();
        assert_eq!(app.hearing(), None);
        assert_eq!(app.log.rows.iter().filter(|r| matches!(r, Row::Notice { head, .. } if head == "No microphone here.")).count(), 1);
        assert_eq!(std::fs::read_to_string(dir.join("starts")).unwrap(), "x\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn voice_is_kept_once_it_works_and_not_when_turning_it_on_fails() {
        let turned_on = |name: &str, does: &str, was: bool| {
            let mut app = working();
            let (dir, build) = crate::voice::tests::stand_in(name, does);
            app.recent = crate::menu::Recent::load(&dir.join("clovi.json"));
            app.recent.talk(was).unwrap();
            app.voice = Some(crate::voice::Voice::start(build, dir.clone(), true));
            assert_eq!(app.hearing(), Some("Starting voice"));
            crate::voice::tests::until("it works or does not", || {
                app.pump();
                app.hearing().is_none()
            });
            let on = crate::menu::Recent::load(&dir.join("clovi.json")).voice;
            app.voice = None;
            std::fs::remove_dir_all(dir).unwrap();
            let Some(Row::Notice { head, .. }) = app.log.rows.last() else { panic!("nothing is said") };
            (on, head.clone())
        };
        let how = "Dictation is on. Hold the right option key, talk, and let go.";
        assert_eq!(turned_on("works", r#"echo '{"event":"ready"}'; cat"#, false), (true, how.into()));
        // Left on from before, it would say this at every start and could not be turned off.
        let fails = r#"echo '{"event":"error","say":"No microphone here."}'"#;
        assert_eq!(turned_on("never", fails, true), (false, "No microphone here.".into()));
    }

    #[test]
    fn voice_is_only_for_a_chat_on_this_computer() {
        let mut app = working();
        "/voice".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        assert!(app.voice.is_none() && app.draft.is_empty());
        assert!(matches!(app.log.rows.last(), Some(Row::Notice { head, .. }) if head.starts_with("Voice works only")));
    }

    /// Nothing to assert: a reply with one of everything in it, to be looked at.
    #[test]
    fn a_small_window_has_the_pill_in_the_edge_of_the_message_and_nothing_moves_for_it() {
        for (w, h) in [(100, 22), (59, 34), (45, 16), (29, 20), (20, 6)] {
            let mut app = working();
            let row = |rows: &[String], what: &str| rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{w}x{h} {what} {rows:#?}"));
            let rows = seen(&mut app, w, h);
            let edge = row(&rows, "╭─ ⠋ Thinking ");
            assert!(rows[edge].ends_with("─╮"), "{rows:#?}");
            assert!(h < 14 || rows[edge - 1].trim_matches(['━', ' ']).is_empty(), "{rows:#?}");
            feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
            assert_eq!(row(&seen(&mut app, w, h), " 1s ─╮"), edge);
            app.after.as_mut().unwrap().pill = Pill::Failed("The provider did not answer in time".into());
            assert_eq!(row(&seen(&mut app, w, h), "╭─── The"), edge);
            app.after = None;
            assert_eq!(row(&seen(&mut app, w, h), "╭──────"), edge);
        }
    }

    #[test]
    fn a_reply_with_one_of_everything() {
        let mut app = working();
        theme::install(false);
        call(&mut app, json!({ "action": "edit", "path": "hello.sh" }), Some(json!({ "path": "hello.sh", "edits": 1, "added": 4, "removed": 2 })));
        token(&mut app, "content", json!("## What I found\n\nThe script is **fine**. The two loops in `install.sh` can be one, and the [docs](https://example.com) agree.\n\n- `hello.sh` reads every file twice\n- the check for `$HOME` runs too late, after the first `cd`, so a missing folder is only noticed when the copy fails\n\n1. merge the loops\n2. move the check up\n\n```sh\nfor f in *.sh; do\n  bash -n \"$f\" || exit 1   # stop at the first bad one\ndone\n```\n\n| File | Problem | Fix |\n| --- | --- | --- |\n| hello.sh | reads every file twice, once to count the lines and once to copy them, which is most of the time it takes | one loop |\n| install.sh | late check | move it up |\n\n> Nothing here is urgent."));
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        app.after = None;
        for (w, h) in [(100, 50), (180, 50)] {
            seen(&mut app, w, h);
        }
        app.log.say("Great, do both.", Vec::new());
        token(&mut app, "thinking", json!("I should start with the loops since they are the bigger change"));
        app.pump();
        seen(&mut app, 100, 50);
        let mut idle = App::new(None);
        idle.still = app.still.clone();
        idle.still.context_used = 0;
        for (label, hint) in [("Speed up the install script", "2h ago  tools"), ("Why does the build fail on Windows", "yesterday  cuacode-rs")] {
            idle.recents.push(crate::menu::Item::new(label, hint, "id"));
        }
        for (w, h) in [(100, 34), (180, 50), (80, 24), (50, 20)] {
            seen(&mut idle, w, h);
        }
    }

    #[test]
    fn an_approval_shows_the_command_and_both_answers_however_short_the_window() {
        let mut app = working();
        call(&mut app, json!({ "command": "rm -rf build/ && npm run build" }), None);
        app.draft.set("and then check the");
        let ask = json!({ "name": "shell", "args": { "command": "rm -rf build/ && npm run build" }, "note": "It deletes files outside git." });
        feed(&mut app, "permission", ask);
        assert!(app.prompt.is_none(), "not while someone may be typing");
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("◆ Needs your OK")));
        app.prompt = app.pending.take();
        for (w, h) in [(100, 40), (80, 24), (50, 20), (40, 12)] {
            let rows = seen(&mut app, w, h).join("\n");
            assert!(rows.contains("> allow"), "{w}x{h}\n{rows}");
            assert!(rows.contains("  refuse"), "{w}x{h}\n{rows}");
            assert!(rows.contains("$ rm -rf build/"), "{w}x{h}\n{rows}");
        }
    }

    #[test]
    fn a_slash_lists_commands_and_enter_runs_the_one_it_is_on() {
        let mut app = working();
        let all = json!({ "commands": [
            { "name": "compact", "aliases": ["compress"], "description": "Summarize the chat to free up context, or set when that happens" },
            { "name": "context", "description": "Show what is filling the context window" },
        ]});
        feed(&mut app, "commands", all);
        let press = |app: &mut App, code: KeyCode| app.key(code.into());
        "/co".chars().for_each(|c| press(&mut app, KeyCode::Char(c)));
        let rows = seen(&mut app, 100, 30);
        for name in ["/compact (compress)", "/context", "/config"] {
            assert!(rows.iter().any(|r| r.contains(name)), "{name} {rows:#?}");
        }
        seen(&mut app, 60, 24);
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Char('f'));
        press(&mut app, KeyCode::Enter);
        assert!(app.draft.is_empty());
        let rows = seen(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("enter to choose")), "{rows:#?}");
        press(&mut app, KeyCode::Esc);
        assert!(app.menu.is_none());
        // Closed by hand it stays closed, until it is a different word.
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('c'));
        assert!(app.menu.is_none());
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Char('/'));
        assert!(app.menu.is_some());
    }

    #[test]
    fn a_list_is_the_mouses_as_much_as_the_keys() {
        let mut app = working();
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        let named = json!({ "role": "steps", "provider": "ollama", "model": "gemma4" });
        feed(&mut app, "helpers", json!({ "helpers": [named] }));
        app.pump();
        let rows = seen(&mut app, 100, 40);
        let at = |rows: &[String], what: &str| rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{what} {rows:#?}")) as u16;
        // The model and what goes with it are one row, which opens a list of its own.
        click(&mut app, 20, at(&rows, "Model & permissions"));
        let rows = seen(&mut app, 100, 40);
        // Pointing at a row chooses it, the wheel moves on from there, and a press on what is
        // not a row leaves the list as it is.
        mouse(&mut app, MouseEventKind::Moved, 20, at(&rows, "Permissions"));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Permissions")));
        mouse(&mut app, MouseEventKind::ScrollUp, 20, at(&rows, "enter to choose"));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Effort")));
        click(&mut app, 20, at(&rows, "Model & permissions"));
        assert!(app.menu.is_some());
        click(&mut app, 20, at(&rows, "Permissions"));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("Asks before it changes anything")));
        // Opened from the settings, so that is where leaving it goes, and a press outside
        // closes the lot.
        app.key(KeyCode::Esc.into());
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("> Permissions")));
        app.key(KeyCode::Esc.into());
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("> Model & permissions") && r.contains("high effort")), "{rows:#?}");
        // One row in there for the side jobs, which is a page of its own, and back the same way.
        assert!(!rows.iter().any(|r| r.contains("Helper models")));
        app.key(KeyCode::Enter.into());
        let rows = seen(&mut app, 100, 40);
        click(&mut app, 20, at(&rows, "automatic, gemma4"));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("gemma4 (ollama)")));
        click(&mut app, 20, at(&rows, "Step names"));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("Step names")));
        app.key(KeyCode::Esc.into());
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Step names")));
        app.key(KeyCode::Esc.into());
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Helper models")));
        app.key(KeyCode::Esc.into());
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Model & permissions")));
        click(&mut app, 0, 0);
        assert!(app.menu.is_none());
        // The page over the chat has a corner to press.
        app.key(KeyCode::Char('/').into());
        "help".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        let rows = seen(&mut app, 100, 40);
        let y = at(&rows, "esc to close");
        let x = rows[y as usize].find("esc to close").unwrap() as u16;
        click(&mut app, x + 2, y);
        assert!(app.opened.is_none());
    }

    #[test]
    fn d_or_a_press_adds_the_rest_under_a_page_of_figures() {
        let mut app = working();
        let answer = json!({ "page": [{ "say": "Filling up", "tone": "strong" }], "more": [{ "head": "Biggest in this chat", "value": "" }] });
        let shows = |app: &mut App, words: &str| seen(app, 100, 40).iter().position(|r| r.contains(words));
        app.opened = Some(Opened { title: "Context".into(), lines: Vec::new(), scroll: 0 });
        assert!(shows(&mut app, "d for more").is_none(), "nothing has been answered yet");
        feed(&mut app, "context", answer.clone());
        let top = shows(&mut app, "Filling up");
        assert!(top.is_some() && shows(&mut app, "d for more") > top && shows(&mut app, "Biggest").is_none());
        app.key(KeyCode::Char('d').into());
        assert!(shows(&mut app, "Filling up") == top && shows(&mut app, "Biggest") > top);
        // The page is asked for again while it is open, and the rest stays.
        feed(&mut app, "context", answer);
        assert!(shows(&mut app, "Biggest").is_some());
        let y = shows(&mut app, "d for less").unwrap();
        let x = seen(&mut app, 100, 40)[y].find("d for less").unwrap();
        click(&mut app, x as u16 + 1, y as u16);
        assert!(shows(&mut app, "Biggest").is_none() && shows(&mut app, "Filling up") == top);
        // A worker from before there was more has none to offer, and neither does an empty one.
        for old in [json!({ "page": [{ "say": "Filling up" }] }), json!({ "page": [{ "say": "Filling up" }], "more": [] })] {
            feed(&mut app, "context", old);
            assert!(shows(&mut app, "d for more").is_none());
            app.key(KeyCode::Char('d').into());
            assert!(shows(&mut app, "Filling up") == top);
        }
    }

    /// The settings, with what the worker says about the apps it can use.
    fn with_apps(said: Value) -> App {
        let mut app = working();
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", said);
        app.relist();
        app
    }

    fn apps(left: &[(&str, &str, &str)]) -> Value {
        let row = |(id, name, left): &(&str, &str, &str)| json!({ "id": id, "name": name, "left": left });
        json!({ "state": "apps", "apps": left.iter().map(row).collect::<Vec<_>>() })
    }

    #[test]
    fn what_bypass_does_about_apps_is_over_the_ones_that_are_allowed() {
        let said = |bypass: &str| {
            let mut out = apps(&[("org.mozilla.firefox", "Firefox", "always")]);
            out["bypass"] = json!(bypass);
            out
        };
        let mut app = with_apps(said("all"));
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Enter.into());
        let has = |app: &mut App, a: &str, b: &str| seen(app, 80, 30).iter().any(|r| r.contains(a) && r.contains(b));
        assert!(has(&mut app, "> In bypass mode", "use all apps") && has(&mut app, "enter to change", "") && has(&mut app, "Firefox", "always"));
        // It is what the worker says, once it has done it.
        app.key(KeyCode::Enter.into());
        assert!(has(&mut app, "> In bypass mode", "use all apps"));
        feed(&mut app, "status", said("ask"));
        app.relist();
        assert!(has(&mut app, "> In bypass mode", "ask about each app"));
        app.key(KeyCode::Down.into());
        assert!(has(&mut app, "> Firefox", "always") && has(&mut app, "enter to take it back", ""));
    }

    #[test]
    fn an_app_is_allowed_or_blocked_from_the_ones_there_are() {
        let said = |allowed: &[(&str, &str, &str)], blocked: Value| {
            let mut out = apps(allowed);
            (out["bypass"], out["blocked"]) = (json!("all"), blocked);
            out
        };
        let firefox = ("org.mozilla.firefox", "Firefox", "always");
        let mail = json!([{ "id": "com.apple.mail", "name": "Mail" }]);
        let mut app = with_apps(said(&[firefox], mail.clone()));
        let has = |app: &mut App, words: &str| seen(app, 100, 40).iter().any(|r| r.contains(words));
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        assert!(has(&mut app, "1, 1 blocked"));
        app.menu.as_mut().unwrap().select("apps");
        app.key(KeyCode::Enter.into());
        assert!(has(&mut app, "Block an app") && has(&mut app, "never used"));

        // Held down, enter opens no list and blocks nothing in it.
        app.menu.as_mut().unwrap().select(crate::menu::BLOCK);
        app.key(KeyCode::Enter.into());
        assert!(has(&mut app, "Apps it can use"));
        let all = |app: &App| app.menu.as_ref().unwrap().items.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        let there = json!({ "state": "installed", "apps": [
            { "id": "org.mozilla.firefox", "name": "Firefox", "longer": true },
            { "id": "com.apple.mail", "name": "Mail", "longer": true },
            { "id": "com.apple.Notes", "name": "Notes", "longer": true },
            { "id": "com.apple.Passwords", "name": "Passwords", "longer": false },
        ] });
        for (row, title, offered) in [(crate::menu::BLOCK, "Choose an app to block", vec!["Firefox", "Notes", "Passwords"]), (crate::menu::ALLOW, "Choose an app to allow", vec!["Notes"])] {
            app.took = None;
            app.menu.as_mut().unwrap().select(row);
            app.key(KeyCode::Enter.into());
            assert!(has(&mut app, title));
            feed(&mut app, "status", there.clone());
            assert_eq!(all(&app), offered);
            // The same press does not choose one too, and the next one goes back to the list.
            app.key(KeyCode::Enter.into());
            assert!(has(&mut app, title));
            app.took = None;
            app.key(KeyCode::Enter.into());
            assert!(has(&mut app, "Apps it can use") && chosen(&app) == row);
        }

        // A blocked one is unblocked where it is.
        app.took = None;
        app.menu.as_mut().unwrap().select("com.apple.mail");
        assert!(has(&mut app, "enter to unblock"));
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", said(&[firefox], json!([])));
        app.relist();
        assert!(has(&mut app, "Mail is not blocked any more") && !has(&mut app, "never used"));
        app.key(KeyCode::Esc.into());
        assert!(has(&mut app, "> Apps it can use"));
        // A worker that knows of no blocking has no rows for it.
        feed(&mut app, "status", apps(&[firefox]));
        app.took = None;
        app.key(KeyCode::Enter.into());
        assert_eq!(all(&app), ["Firefox"]);
    }

    #[test]
    fn an_app_that_was_allowed_for_longer_can_be_taken_back() {
        let (firefox, notes) = (("org.mozilla.firefox", "Firefox", "always"), ("com.apple.Notes", "Notes", "5 hours left"));
        let mut app = with_apps(apps(&[firefox, notes]));
        let rows = seen(&mut app, 100, 40);
        let at = rows.iter().position(|r| r.contains("Computer use") && r.contains("2 apps")).unwrap_or_else(|| panic!("{rows:#?}"));
        assert!(rows.iter().any(|r| r.contains("Version")), "all of the settings are seen {rows:#?}");
        click(&mut app, 20, at as u16);
        let rows = seen(&mut app, 100, 40);
        let at = rows.iter().position(|r| r.contains("Apps it can use") && r.contains('2')).unwrap_or_else(|| panic!("{rows:#?}"));
        click(&mut app, 20, at as u16);
        let rows = seen(&mut app, 100, 40);
        for (_, name, left) in [firefox, notes] {
            assert!(rows.iter().any(|r| r.contains(name) && r.contains(left)), "{rows:#?}");
        }
        assert!(rows.iter().any(|r| r.contains("enter to take it back, esc to close")), "{rows:#?}");

        // In a narrow window too.
        let rows = seen(&mut app, 34, 20);
        assert!(rows.iter().any(|r| r.contains("Notes") && r.contains("5 hours left")), "{rows:#?}");

        // The second half of a double click on the row in the settings takes nothing back.
        app.took = Some(Instant::now());
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", apps(&[notes]));
        assert!(app.flash.is_none());
        feed(&mut app, "status", apps(&[firefox, notes]));
        app.relist();
        app.menu.as_mut().unwrap().select(firefox.0);

        // It is there until the worker says that it is gone, also when an older answer comes first.
        app.took = None;
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", apps(&[firefox, notes]));
        app.relist();
        assert!(app.flash.is_none() && chosen(&app) == firefox.0);
        feed(&mut app, "status", apps(&[notes]));
        app.relist();
        assert_eq!(chosen(&app), notes.0);
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("Firefox has to ask again")));

        // Held down, enter does not go on to the app that is there now.
        app.flash = None;
        app.took = Some(Instant::now());
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", apps(&[]));
        assert!(app.flash.is_none());
        feed(&mut app, "status", apps(&[notes]));
        app.relist();
        app.took = None;
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", apps(&[]));
        app.relist();
        let rows = seen(&mut app, 100, 40);
        assert!(!rows.iter().any(|r| r.contains("take it back") || r.contains("No matches")), "{rows:#?}");
        // Nothing to take back, so enter does nothing.
        app.key(KeyCode::Enter.into());
        assert!(app.menu.is_some());
        app.key(KeyCode::Esc.into());
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Apps it can use") && r.contains("none")));
    }

    #[test]
    fn computer_use_has_a_list_of_its_own_that_stays_while_it_is_changed() {
        let said = |size: &str, color: &str| {
            let looks = json!({ "cursor_size": size, "cursor_color": color, "announce": "on" });
            json!({ "state": "apps", "apps": [], "looks": looks })
        };
        let mut app = with_apps(said("medium", "blue"));
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        let row = |app: &mut App, name: &str| {
            let rows = seen(app, 100, 40);
            rows.iter().find(|r| r.contains(name)).unwrap_or_else(|| panic!("{name} {rows:#?}")).clone()
        };
        for head in ["On the screen", "In the chat"] {
            assert!(seen(&mut app, 100, 40).iter().any(|r| r.trim() == head), "{head}");
        }
        assert!(row(&mut app, "Cursor size").contains("medium") && row(&mut app, "Cursor color").contains("blue \u{25cf}"));
        // It is what the worker says it is, and the row they are on stays theirs.
        app.menu.as_mut().unwrap().select("cursor_size");
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app, "Cursor size").contains("medium"));
        feed(&mut app, "status", said("large", "blue"));
        app.relist();
        assert!(row(&mut app, "> Cursor size").contains("large"));
        // The preview is this screen's own, and changes at once.
        app.menu.as_mut().unwrap().select(crate::menu::PREVIEW);
        for (size, name) in [(Size::Large, "large"), (Size::Hidden, "off"), (Size::Modest, "small")] {
            app.key(KeyCode::Enter.into());
            assert_eq!(app.size, size);
            assert!(row(&mut app, "> In chat preview").contains(name));
        }
        // Back the way they came, one list at a time.
        app.menu.as_mut().unwrap().select("apps");
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app, "No app is allowed").contains("one chat"));
        app.key(KeyCode::Esc.into());
        assert!(row(&mut app, "> Apps it can use").contains("none"));
        app.key(KeyCode::Esc.into());
        row(&mut app, "> Computer use");
        // A worker that keeps no such settings has no rows for them.
        let mut app = with_apps(apps(&[]));
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("In chat preview")) && !rows.iter().any(|r| r.contains("Cursor")), "{rows:#?}");
    }

    #[test]
    fn computer_use_says_that_it_is_off_and_what_macos_has_to_allow() {
        let said = |on: bool, missing: &[&str]| json!({ "state": "apps", "apps": [], "use": { "on": on, "missing": missing, "who": "iTerm" } });
        let mut app = with_apps(said(false, &["Accessibility", "Screen Recording"]));
        let row = |app: &mut App| {
            let rows = seen(app, 100, 40);
            rows.iter().find(|r| r.contains("> Computer use")).unwrap_or_else(|| panic!("{rows:#?}")).trim_end().to_string()
        };
        app.menu.as_mut().unwrap().select("computer");
        assert!(row(&mut app).ends_with("off"));
        app.key(KeyCode::Enter.into());
        app.menu.as_mut().unwrap().select(crate::menu::USE);
        let first = row(&mut app);
        assert!(first.contains("iTerm") && first.contains("Accessibility") && !first.contains("Screen"), "{first}");
        // Enter asks for it, and does not say that it is on.
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app).contains("Accessibility"));
        for (on, end) in [(true, " on"), (false, " off")] {
            feed(&mut app, "status", said(on, &[]));
            app.relist();
            assert!(row(&mut app).ends_with(end));
        }
    }

    #[test]
    fn when_a_chat_is_compacted_is_chosen_from_a_list_or_typed() {
        let said = |again: &str, at: i64| {
            let choices = ["auto", "300k", "400k", "off"];
            json!({ "window": 1_000_000, "rows": [
                { "key": "first", "value": "auto", "at": 400_000, "choices": choices },
                { "key": "again", "value": again, "at": at, "choices": ["same", "300k", "400k", "off"] },
                { "key": "keep", "value": "auto", "at": 96_000, "choices": ["auto", "50k", "100k"] },
            ] })
        };
        let mut app = with_apps(apps(&[]));
        let has = |app: &mut App, a: &str, b: &str| seen(app, 100, 40).iter().any(|r| r.contains(a) && r.contains(b));
        assert!(!has(&mut app, "Compaction", ""), "a worker that says nothing of it has no row");
        feed(&mut app, "compaction", said("same", 400_000));
        app.relist();
        assert!(has(&mut app, "Compaction", "at 400k tokens"));
        assert!(has(&mut app, "Version", ""), "all of the settings are seen");
        app.menu.as_mut().unwrap().select("compaction");
        app.key(KeyCode::Enter.into());
        assert!(has(&mut app, "First compaction", "400k") && has(&mut app, "Recent messages to keep", "~96k"));
        app.menu.as_mut().unwrap().select("again");
        app.key(KeyCode::Enter.into());
        assert_eq!(chosen(&app), "same", "it opens on what is set");

        // A size that is not in the list is typed. A number alone can be two things, and one
        // that is in the list already is there once.
        let typed = |app: &mut App, text: &str| {
            text.chars().for_each(|c| app.key(KeyCode::Char(c).into()));
            let menu = app.menu.as_ref().unwrap();
            let out: Vec<_> = (0..menu.shown.len()).map(|n| menu.item(n).unwrap().value.clone()).collect();
            text.chars().for_each(|_| app.key(KeyCode::Backspace.into()));
            out
        };
        assert_eq!(typed(&mut app, "475"), ["475k"]);
        assert_eq!(typed(&mut app, "475K"), ["475k"]);
        assert_eq!(typed(&mut app, "475000"), ["475000"]);
        assert_eq!(typed(&mut app, "45"), ["45k", "45%"]);
        assert_eq!(typed(&mut app, "45%"), ["45%"]);
        assert_eq!(typed(&mut app, "400"), ["400k"]);
        assert!(typed(&mut app, "4x5").is_empty());
        "475".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        assert!(has(&mut app, "> 475k tokens", ""));

        // Back in the list, which says what the worker says.
        app.key(KeyCode::Enter.into());
        assert!(chosen(&app) == "again" && has(&mut app, "> Later compactions", "same as the first"));
        feed(&mut app, "compaction", said("475k", 475_000));
        app.relist();
        assert!(has(&mut app, "> Later compactions", "475k tokens"));
        app.key(KeyCode::Esc.into());
        assert!(has(&mut app, "> Compaction", "at 400k tokens, then at 475k"));

        // A share of the context is no answer to how many messages stay.
        app.key(KeyCode::Enter.into());
        app.menu.as_mut().unwrap().select("keep");
        app.key(KeyCode::Enter.into());
        assert_eq!(typed(&mut app, "45"), ["45k"]);

        // An older worker has never heard of it, which is no error to show.
        feed(&mut app, "status", json!({ "state": "error", "error": "unknown action: 'compact.list'" }));
        assert!(!app.log.rows.iter().any(|r| matches!(r, Row::Error(_))));
    }

    #[test]
    fn old_chats_can_be_kept_whole_or_cleaned_after_30_days_or_3_months() {
        let mut app = with_apps(apps(&[]));
        let row = |app: &mut App| seen(app, 120, 40).into_iter().find(|r| r.contains("Old chats")).unwrap_or_else(|| panic!("the setting has no row: {:#?}", seen(app, 120, 40)));
        let has = |app: &mut App, words: &str| seen(app, 120, 40).iter().any(|r| r.contains("Old chats") && r.contains(words));
        let said = |days: i64| json!({ "days": days, "choices": [0, 30, 90] });
        // A worker that does not know the setting has no row for it.
        assert!(!seen(&mut app, 120, 40).iter().any(|r| r.contains("Old chats")));
        feed(&mut app, "retention", said(0));
        app.relist();
        assert!(has(&mut app, "keep everything"), "{:#?}", row(&mut app));
        feed(&mut app, "retention", said(30));
        app.relist();
        assert!(has(&mut app, "clean after 30 days, keep prompts and final answers"), "{:#?}", row(&mut app));
        feed(&mut app, "retention", said(90));
        app.relist();
        assert!(has(&mut app, "clean after 3 months, keep prompts and final answers"), "{:#?}", row(&mut app));
        // It has a list of its own. One step there never deletes more: that is asked about first,
        // and the question opens on no.
        let on = |app: &App| app.menu.as_ref().map(|m| (m.kind, m.chosen().map(|i| i.value.clone()).unwrap_or_default()));
        let open = |app: &mut App| {
            app.menu.as_mut().unwrap().select(crate::menu::RETENTION);
            app.key(KeyCode::Enter.into());
        };
        let back = Some((Kind::Config, crate::menu::RETENTION.to_string()));
        open(&mut app);
        assert_eq!(on(&app), Some((Kind::Retention, "90".into())), "it opens on what is set");
        app.menu.as_mut().unwrap().select("30");
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Sure, "".into())));
        for (w, h) in [(100, 40), (50, 20)] {
            let rows = seen(&mut app, w, h);
            for said in ["Delete the work in old chats for good?", "> No, change nothing", "Yes, clean after 30 days"] {
                assert!(rows.iter().any(|r| r.contains(said)), "{said} {rows:#?}");
            }
        }
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Retention, "90".into())), "no goes back and changes nothing");
        app.menu.as_mut().unwrap().select("30");
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Down.into());
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), back);
        // What keeps more is not asked about.
        open(&mut app);
        app.menu.as_mut().unwrap().select("0");
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), back);
        // An older worker answers with unknown action, which is no error to show.
        feed(&mut app, "status", json!({ "state": "error", "error": "unknown action: 'retention.list'" }));
        assert!(!app.log.rows.iter().any(|r| matches!(r, Row::Error(_))));
        app.relist();
        assert!(!seen(&mut app, 120, 40).iter().any(|r| r.contains("Old chats")));
    }

    #[test]
    fn a_list_that_changes_keeps_the_row_somebody_is_on() {
        let (a, b, c) = (("a", "Firefox", "always"), ("b", "Notes", "always"), ("c", "Safari", "always"));
        // The settings, when the answer puts a row in above the one they are on.
        let mut app = with_apps(json!({ "state": "error", "action": "app.list", "error": "no" }));
        app.menu.as_mut().unwrap().select("clock");
        feed(&mut app, "status", apps(&[a, b, c]));
        app.relist();
        assert_eq!(chosen(&app), "clock");
        // The apps, when they have gone on to the next one before the first is gone.
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Enter.into());
        app.took = None;
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Down.into());
        feed(&mut app, "status", apps(&[b, c]));
        app.relist();
        assert_eq!(chosen(&app), b.0);
    }

    #[test]
    fn a_worker_without_a_list_of_apps_has_no_row_for_them_and_no_error() {
        let errors = |app: &App| app.log.rows.iter().filter(|r| matches!(r, Row::Error(_))).count();
        let shown = |app: &mut App| seen(app, 100, 40).iter().any(|r| r.contains("Computer use"));
        for said in [
            json!({ "state": "error", "error": "unknown action: 'app.list'" }),
            json!({ "state": "error", "error": "unknown action: 'app.forget'" }),
            json!({ "state": "error", "action": "app.list", "error": "That did not work. Not on a Mac." }),
        ] {
            let mut app = with_apps(said);
            assert!(!shown(&mut app) && errors(&app) == 0);
        }
        assert!(shown(&mut with_apps(apps(&[]))));
        // One that could not be taken back is still allowed, and that is said.
        let mut app = with_apps(apps(&[("a", "A", "always")]));
        app.menu.as_mut().unwrap().select("computer");
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Enter.into());
        app.took = None;
        app.key(KeyCode::Enter.into());
        feed(&mut app, "status", json!({ "state": "error", "action": "app.forget", "error": "That did not work. The disk is full." }));
        assert_eq!(chosen(&app), "a");
        assert_eq!(errors(&app), 1);
        // When its time is up later, nobody has taken it back.
        app.flash = None;
        feed(&mut app, "status", apps(&[]));
        assert!(app.flash.is_none());
    }

    fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
        app.mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    }

    fn click(app: &mut App, column: u16, row: u16) {
        mouse(app, MouseEventKind::Down(MouseButton::Left), column, row);
        mouse(app, MouseEventKind::Up(MouseButton::Left), column, row);
    }

    /// A screen with the worker's effort ladder, with the picker open from `/effort`.
    fn effort_picker() -> App {
        let mut app = working();
        let all = json!({ "commands": [{ "name": "effort", "description": "How hard it thinks", "choices": ["off", "low", "medium", "high", "max"] }] });
        feed(&mut app, "commands", all);
        "/effort".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        app
    }

    fn chosen(app: &App) -> String {
        app.menu.as_ref().unwrap().chosen().unwrap().value.clone()
    }

    /// The screen with every cell's symbol, colour and whether it is bold, for the tests
    /// that check the paint.
    fn painted(app: &mut App, w: u16, h: u16) -> Vec<Vec<(String, Color, bool)>> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer().content.chunks(w as usize).map(|row| row.iter().map(|c| (c.symbol().to_string(), c.fg, c.modifier.contains(Modifier::BOLD))).collect()).collect()
    }

    #[test]
    fn the_effort_picker_is_a_dial_and_right_then_enter_sets_the_next_level() {
        let mut app = effort_picker();
        let screen = painted(&mut app, 100, 40);
        // The slope is lit from its low end as far as the level in use, and not past it.
        let sections: Vec<Rect> = app.hits.iter().filter(|(_, h)| matches!(h, Hit::Row(_))).map(|(r, _)| *r).collect();
        let foot = |n: usize| screen[sections[n].y as usize + 2][sections[n].x as usize].1;
        assert_eq!((sections.len(), foot(4)), (5, theme::band()));
        assert_ne!(foot(0), theme::band());
        assert_ne!(foot(3), theme::band());
        let before = seen(&mut app, 100, 40);
        app.key(KeyCode::Right.into());
        assert_eq!(chosen(&app), "max");
        let screen = painted(&mut app, 100, 40);
        assert_ne!(screen[sections[4].y as usize + 2][sections[4].x as usize].1, theme::band());
        // Sliding moves nothing else, also where the sentence takes two rows for some.
        assert_eq!(seen(&mut app, 100, 40).len(), before.len());
        for width in [56, 66, 100] {
            let tops: std::collections::HashSet<u16> = (0..5).map(|_| {
                app.key(KeyCode::Left.into());
                seen(&mut app, width, 40);
                app.hits.iter().find(|(_, h)| *h == Hit::Row(0)).unwrap().0.y
            }).collect();
            assert_eq!(tops.len(), 1, "{width}");
            (0..5).for_each(|_| app.key(KeyCode::Right.into()));
        }
        app.key(KeyCode::Enter.into());
        assert!(app.menu.is_none());
    }

    #[test]
    fn the_effort_dial_stops_at_both_ends_and_a_letter_jumps_to_its_level() {
        let mut app = effort_picker();
        let rows = seen(&mut app, 100, 40);
        let top = rows.iter().position(|r| r.contains("▁")).unwrap() as u16;
        // It opens on high. Right reaches max and stays there.
        assert_eq!(chosen(&app), "high");
        app.key(KeyCode::Right.into());
        assert_eq!(chosen(&app), "max");
        app.key(KeyCode::Right.into());
        assert_eq!(chosen(&app), "max");
        // Up is more on the dial and stops at max too; down is less.
        app.key(KeyCode::Up.into());
        assert_eq!(chosen(&app), "max");
        app.key(KeyCode::Down.into());
        assert_eq!(chosen(&app), "high");
        // Left walks down to off and stays there; down stops there as well.
        for _ in 0..6 {
            app.key(KeyCode::Left.into());
        }
        assert_eq!(chosen(&app), "off");
        app.key(KeyCode::Down.into());
        assert_eq!(chosen(&app), "off");
        // A letter jumps to the first level starting with it, and nothing is filtered out.
        app.key(KeyCode::Char('m').into());
        assert_eq!(chosen(&app), "medium");
        assert_eq!(app.menu.as_ref().unwrap().shown.len(), 5);
        app.key(KeyCode::Char('O').into());
        assert_eq!(chosen(&app), "off");
        // The wheel climbs too: up is more, down is less, and both stop at the ends.
        mouse(&mut app, MouseEventKind::ScrollDown, 25, top);
        assert_eq!(chosen(&app), "off");
        mouse(&mut app, MouseEventKind::ScrollUp, 25, top);
        assert_eq!(chosen(&app), "low");
        mouse(&mut app, MouseEventKind::ScrollUp, 25, top);
        assert_eq!(chosen(&app), "medium");
    }

    #[test]
    fn a_narrow_or_short_window_gets_the_plain_effort_list() {
        let mut app = effort_picker();
        let rows = seen(&mut app, 50, 40);
        assert!(rows.iter().any(|r| r.contains("Choose an effort")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("> high")), "{rows:#?}");
        assert!(rows.iter().all(|r| !r.contains("How hard should it think?") && !r.contains('█') && !r.contains('▁')), "{rows:#?}");
        // The plain list reads top down and stops at max.
        app.key(KeyCode::Down.into());
        assert_eq!(chosen(&app), "max");
        app.key(KeyCode::Down.into());
        assert_eq!(chosen(&app), "max");
        // Too short for the bars beside the title and keys, the same list.
        let mut short = effort_picker();
        let rows = seen(&mut short, 100, 11);
        assert!(rows.iter().any(|r| r.contains("Choose an effort")), "{rows:#?}");
        assert!(rows.iter().all(|r| !r.contains("How hard should it think?") && !r.contains('█') && !r.contains('▁')), "{rows:#?}");
        // 53 columns is the narrowest that fits five 9-column sections and their gaps.
        let mut edge = effort_picker();
        let rows = seen(&mut edge, 53, 40);
        assert!(rows.iter().any(|r| r.contains("How hard should it think?")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("Thinks hard before it")), "{rows:#?}");
        let mut under = effort_picker();
        let rows = seen(&mut under, 52, 40);
        assert!(rows.iter().any(|r| r.contains("Choose an effort")), "{rows:#?}");
    }

    #[test]
    fn a_point_or_click_on_an_effort_section_chooses_it() {
        let mut app = effort_picker();
        let rows = seen(&mut app, 100, 40);
        let top = rows.iter().position(|r| r.contains("▁")).unwrap() as u16;
        // Each section is one row from the top of its bars to its name.
        let sections: Vec<Rect> = app.hits.iter().filter(|(_, h)| matches!(h, Hit::Row(_))).map(|(r, _)| *r).collect();
        assert_eq!(sections.len(), 5);
        for (k, r) in sections.iter().enumerate() {
            assert_eq!((r.y, r.height), (top, 4), "section {k}");
        }
        // Pointing at a section chooses it: the sentence under the dial says so.
        let low = sections[1];
        mouse(&mut app, MouseEventKind::Moved, low.x + 2, low.y + 3);
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("Thinks briefly. Good for quick questions and small edits.")), "{rows:#?}");
        assert_eq!(chosen(&app), "low");
        // A click on the name sets it, as does one on the bars.
        click(&mut app, low.x + 2, low.y + 3);
        assert!(app.menu.is_none());
        assert!(matches!(app.log.rows.last(), Some(Row::Notice { .. })), "it tried to set low: {:#?}", app.log.rows.last());
        let mut app = effort_picker();
        let rows = seen(&mut app, 100, 40);
        let top = rows.iter().position(|r| r.contains("▁")).unwrap() as u16;
        let max = app.hits.iter().find(|(_, h)| *h == Hit::Row(4)).unwrap().0;
        click(&mut app, max.x + 5, top + 3);
        assert!(app.menu.is_none());
    }

    #[test]
    fn the_settings_meter_shows_the_effort_in_the_slopes_colours() {
        let mut app = working();
        setting(&mut app, "effort");
        let rows = seen(&mut app, 100, 40);
        let y = rows.iter().position(|r| r.contains("Effort")).unwrap_or_else(|| panic!("{rows:#?}"));
        let x = rows[y].find("high ▂▄▆█").unwrap_or_else(|| panic!("{rows:#?}"));
        let painted = painted(&mut app, 100, 40);
        // The three bars up to high are lit from dim gold through amber; max is dark.
        assert_eq!(painted[y][x + 5].1, theme::slope(1.5 / 5.0), "low");
        assert_eq!(painted[y][x + 6].1, Color::Rgb(0xf2, 0xb1, 0x4a), "medium is amber");
        assert_eq!(painted[y][x + 7].1, theme::slope(3.5 / 5.0), "high");
        assert_eq!(painted[y][x + 8].1, theme::band(), "max is not reached");
        // Nothing is shown for a level the ladder does not know.
        let mut unknown = working();
        unknown.still.effort = "turbo".into();
        setting(&mut unknown, "provider");
        let rows = seen(&mut unknown, 100, 40);
        let row = rows.iter().find(|r| r.contains("Effort")).unwrap();
        assert!(row.contains("turbo") && !row.contains('▂') && !row.contains('█'), "{rows:#?}");
    }

    /// All the models in their groups, what each can do, and the effort that goes with one.
    #[test]
    fn the_model_list_says_what_each_can_do_and_sets_the_effort_too() {
        let names: Vec<String> = (0..20).map(|n| format!("model-{n}")).collect();
        let reply = json!({ "provider": "ollama", "models": names, "active": "model-7", "recent": ["model-7", "model-3"],
                            "efforts": ["off", "low", "medium", "high", "max"],
                            "info": { "model-7": { "window": 1_048_576, "sees": true, "tools": true, "thinks": true }, "model-3": { "window": 65_536, "sees": false, "tools": false, "thinks": false } } });
        let mut app = working();
        app.menu = Some(Menu::new(Kind::Models, None));
        feed(&mut app, "models", reply.clone());
        let has = |app: &mut App, said: &str| seen(app, 100, 40).iter().any(|r| r.contains(said));
        assert!(has(&mut app, "> model 7 ✔") && has(&mut app, "1m context   Reasoning · Tools · Vision"));
        assert!(has(&mut app, "66k context   Text only") && has(&mut app, "No data found"));
        // The first comes with its heading, also after going round.
        assert!(has(&mut app, "Recent") && has(&mut app, "Other models") && has(&mut app, "Effort  high ▂▄▆█"));
        app.key(KeyCode::Up.into());
        assert!(chosen(&app) == "model-19" && has(&mut app, "> model 19") && !has(&mut app, "Recent"));
        app.key(KeyCode::Down.into());
        assert!(has(&mut app, "Recent"));
        app.key(KeyCode::Right.into());
        assert!(has(&mut app, "Effort  max"));
        app.key(KeyCode::Down.into());
        assert!(has(&mut app, "Effort does nothing on this model"));
        // Nobody is told there is no data while it is still being asked for.
        let mut early = reply.clone();
        early["more"] = json!(true);
        feed(&mut app, "models", early);
        assert!(has(&mut app, "Text only") && !has(&mut app, "No data found"));
        // The same list again, which it is when the worker has more to say, moves nothing.
        feed(&mut app, "models", reply);
        assert_eq!(chosen(&app), "model-3");
        app.key(KeyCode::Down.into());
        app.key(KeyCode::Enter.into());
        assert!(app.menu.is_none(), "every row is a model");
        // With pictures the words go first where it is narrow, and then the pictures.
        icons::load(&mut Vec::new()).unwrap();
        app.menu = Some(Menu::new(Kind::Models, None));
        feed(&mut app, "models", json!({ "models": ["m"], "info": { "m": { "window": 9_000, "sees": true, "tools": true, "thinks": true } } }));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("Reasoning ·") && r.contains(" Vision")));
        let narrow = seen(&mut app, 60, 40);
        let row = narrow.iter().find(|r| r.contains("9k context")).unwrap();
        assert!(row.contains(" · ") != row.contains("Reasoning"), "{row}");
    }

    /// A word like `Copied` has a row of its own, and covers none of the chat.
    #[test]
    fn nothing_is_drawn_over_the_last_line_of_the_chat() {
        for (w, h) in [(100, 40), (100, 26), (80, 22), (50, 20), (40, 12)] {
            let mut app = working();
            token(&mut app, "content", json!("some words ".repeat(400)));
            for up in [0, 5] {
                app.flash = None;
                seen(&mut app, w, h);
                app.scroll(-up);
                let before = seen(&mut app, w, h);
                app.flash = Some(("Copied".into(), Instant::now()));
                let after = seen(&mut app, w, h);
                let changed: Vec<_> = before.iter().zip(&after).filter(|(b, a)| b != a && a.contains("Copied")).collect();
                assert_eq!(changed.len(), 1, "{w}x{h}");
                assert!(!changed[0].0.contains("words"), "{w}x{h}: {changed:?}");
            }
        }
    }

    /// The chat has the whole of an error, and the pill a word or two.
    #[test]
    fn a_failed_reply_is_said_whole_once() {
        let mut app = App::new(None);
        app.log.say("hi", Vec::new());
        let whole = "There is no API key for https://host/v1. Set HOST_KEY\nSend another message to continue.";
        feed(&mut app, "token", json!({ "state": "error", "status": "error", "token": whole, "short": "No API key" }));
        let rows = seen(&mut app, 100, 40);
        assert_eq!(rows.iter().filter(|r| r.contains("HOST_KEY")).count(), 1, "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("╭") && r.contains(" No API key ")), "{rows:#?}");
    }

    /// After a compaction the size is an estimate and says so, and one that nobody knows is not 0.
    #[test]
    fn the_context_after_a_compaction_is_not_empty() {
        let mut app = App::new(None);
        app.still.model = "m".into();
        app.still.context_max = 1_000_000;
        let has = |app: &mut App, w: u16, said: &str| seen(app, w, 30).iter().any(|r| r.contains(said));
        assert!(has(&mut app, 100, " 0/1m"), "a new chat");
        (app.still.msgs, app.still.context_used, app.still.context_guess) = (12, 85_000, true);
        assert!(has(&mut app, 100, " ~85k/1m") && has(&mut app, 36, " ~8%"));
        app.still.context_guess = false;
        assert!(has(&mut app, 100, " 85k/1m"));
        app.still.context_used = 0;
        assert!(has(&mut app, 100, " /1m") && !has(&mut app, 100, "0/1m") && !has(&mut app, 36, "0%"));
    }

    /// A long chat says when the provider has probably let go of it, and nothing says so
    /// while a reply is running. A press writes the command and keeps what was there.
    #[test]
    fn a_long_chat_warns_of_a_cache_miss_and_writes_the_command() {
        let mut app = working();
        app.still.cache_ends = crate::when::now() - 5;
        let has = |app: &mut App, w: u16, said: &str| seen(app, w, 40).iter().any(|r| r.contains(said));
        assert!(!has(&mut app, 120, "cache"), "it is being used right now");
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        app.after = None;
        app.pump();
        assert!(has(&mut app, 120, " 123k context · Probable cache miss") && has(&mut app, 36, " 123k · Probable cache miss"));
        assert!(app.warning().is_some() && app.moving());
        // The light goes over it once, and from then on nothing is drawn for it.
        std::thread::sleep(crossing(WARNING));
        assert!(app.warning().is_none() && !app.moving());
        app.draft.set("and then the tests");
        let y = seen(&mut app, 120, 40).iter().position(|r| r.contains("Probable")).unwrap() as u16;
        mouse(&mut app, MouseEventKind::Moved, 14, y);
        seen(&mut app, 120, 40);
        assert!(has(&mut app, 120, "Your next message will reprocess all 123k tokens.") && has(&mut app, 120, "This is expensive, click to /compact first."));
        click(&mut app, 14, y);
        assert_eq!(app.draft.plain().as_deref(), Some("/compact"));
        // One that is opened again days later, also with a provider nobody knows about.
        (app.still.cache_ends, app.still.replied) = (0, crate::when::now() - 75 * 3600);
        assert!(has(&mut app, 120, " 123k context · Stale session"));
        mouse(&mut app, MouseEventKind::Moved, 14, y);
        seen(&mut app, 120, 40);
        assert!(has(&mut app, 120, "large session, last used 3 days ago.") && has(&mut app, 120, "reprocess all 123k tokens."));
        app.still.replied = 0;
        // Deleted or sent, what was being written is back.
        app.draft.set("");
        app.pump();
        assert_eq!(app.draft.plain().as_deref(), Some("and then the tests"));
        app.still.cache_ends = crate::when::now() + 90;
        assert!(has(&mut app, 120, "Cache likely ends in 2m"));
        assert!(app.due().is_some_and(|at| at <= Instant::now() + Duration::from_secs(60)), "it looks again by itself");
        for ends in [crate::when::now() + 600, 0] {
            app.still.cache_ends = ends;
            assert!(!has(&mut app, 120, "ache "));
        }
    }

    /// Open one of the settings by typing for it.
    fn setting(app: &mut App, typed: &str) {
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        typed.chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
    }

    /// The settings say how times are written, and a choice shows at once: in the list, which
    /// stays, on the row it was opened from and in the chat.
    #[test]
    fn the_time_and_the_date_are_written_the_way_the_settings_say() {
        let mut app = working();
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        app.after = None;
        for typed in ["time", "date", "t", "d"] {
            setting(&mut app, typed);
            assert_eq!(app.menu.as_ref().unwrap().kind, Kind::Clock, "{typed}");
            app.key(KeyCode::Esc.into());
            assert_eq!(chosen(&app), "clock", "back on the row");
            app.key(KeyCode::Esc.into());
        }
        setting(&mut app, "time");
        let mut choose = |value: &str| {
            app.menu.as_mut().unwrap().select(value);
            app.key(KeyCode::Enter.into());
            assert_eq!((app.menu.as_ref().unwrap().kind, chosen(&app).as_str()), (Kind::Clock, value), "the list stays");
            seen(&mut app, 100, 50)
        };
        let marked = |rows: &[String]| rows.iter().filter(|r| r.contains('✔')).map(|r| r.trim_matches([' ', '>']).split('✔').next().unwrap().trim().to_string()).collect::<Vec<_>>();
        let ended = |rows: &[String]| rows.iter().find(|r| r.contains("Done in")).unwrap().trim_end().to_string();
        let rows = choose("time 12h");
        assert!(ended(&rows).ends_with('M'), "{rows:#?}");
        for head in ["Time", "Date"] {
            assert!(rows.iter().any(|r| r.trim() == head), "{rows:#?}");
        }
        assert_eq!(rows.iter().filter(|r| r.contains("from your system")).count(), 2, "all of it is seen");
        assert!(!ended(&choose("time 24h")).ends_with('M'));
        assert_eq!(marked(&choose("date year-month-day")), ["24h", "year-month-day"], "one of each");
        app.key(KeyCode::Esc.into());
        let (time, date) = app.recent.style().sample();
        let row = app.menu.as_ref().unwrap().chosen().unwrap();
        assert_eq!((row.value.as_str(), row.hint.clone()), ("clock", format!("{date}, {time}")));
        assert!(date.len() == 10 && !time.ends_with('M'));
    }

    /// Let the second go by that there is to come back in, and say how many came out.
    fn notified(app: &mut App) -> usize {
        app.pump();
        let early = app.notices.out.len();
        std::thread::sleep(Duration::from_millis(1100));
        app.pump();
        assert_eq!(early, 0, "not at once");
        std::mem::take(&mut app.notices.out).len()
    }

    fn away() -> App {
        let mut app = working();
        app.focus(false);
        app
    }

    fn done(app: &mut App) {
        feed(app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
    }

    #[test]
    fn somebody_who_is_away_is_told_that_it_is_done() {
        let mut app = away();
        token(&mut app, "content", json!("## All of them pass\nMore."));
        done(&mut app);
        assert!(app.due().is_some_and(|at| at <= Instant::now() + Duration::from_secs(1)), "it wakes up for that");
        assert_eq!(notified(&mut app), 1);
        // Here, or back in time.
        for back in [false, true] {
            let mut app = if back { away() } else { working() };
            done(&mut app);
            if back {
                app.focus(true);
            }
            assert_eq!(notified(&mut app), 0);
        }
        // Stopped, by a key and by the worker's word for it.
        let mut app = away();
        app.key(KeyCode::Esc.into());
        done(&mut app);
        assert_eq!(notified(&mut app), 0);
        let mut app = away();
        feed(&mut app, "token", json!({ "state": "cancelled", "token": "cancelled", "status": "cancelled" }));
        assert_eq!(notified(&mut app), 0);
        let mut app = away();
        feed(&mut app, "token", json!({ "state": "error", "status": "error", "token": "429", "short": "Rate limited" }));
        assert_eq!(notified(&mut app), 1);
    }

    #[test]
    fn a_command_and_an_old_chat_are_no_news() {
        let mut app = App::new(None);
        app.focus(false);
        app.log.send("/usage", Vec::new());
        feed(&mut app, "token", json!({ "state": "notice", "token": "nothing yet" }));
        feed(&mut app, "status", json!({ "status": "idle" }));
        assert_eq!(notified(&mut app), 0);
        // Every ending there is in it is read back and not seen.
        for line in include_str!("../../fixtures/replay.jsonl").lines() {
            app.feed(wire::parse(line).unwrap());
        }
        assert!(!app.log.rows.is_empty());
        assert_eq!(notified(&mut app), 0);
    }

    #[test]
    fn it_is_not_done_while_something_that_was_sent_waits() {
        let mut app = away();
        app.log.send("/compact", Vec::new());
        app.log.sent_as("msg-1");
        // Its id is on what the turn says too, so it is told apart by what is said about it.
        let other = |app: &mut App, data: Value| app.feed(wire::parse(&json!({ "type": "token", "id": "msg-0", "data": data }).to_string()).unwrap());
        other(&mut app, json!({ "state": "done", "token": "done", "status": "done" }));
        assert_eq!(notified(&mut app), 0);
        feed(&mut app, "status", json!({ "type": "chat_read" }));
        assert!(app.running());
        assert_eq!(notified(&mut app), 0);
        // The command is no news, but now the turn before it is over for good.
        feed(&mut app, "status", json!({ "status": "idle" }));
        app.pump();
        assert_eq!(std::mem::take(&mut app.notices.out).len(), 1);
        assert_eq!(notified(&mut app), 0);
    }

    #[test]
    fn somebody_who_is_away_is_told_that_it_needs_them() {
        let ask = |app: &mut App, id: &str| {
            let line = json!({ "type": "permission", "id": id, "data": { "name": "shell", "kind": "permission", "args": { "command": "rm -rf build" } } });
            app.feed(wire::parse(&line.to_string()).unwrap());
        };
        let mut app = away();
        app.still.title = "Fix the build".into();
        ask(&mut app, "p1");
        std::thread::sleep(Duration::from_millis(1100));
        app.pump();
        let told = format!("{:?}", std::mem::take(&mut app.notices.out));
        assert!(told.contains("Fix the build") && told.contains("shell") && !told.contains("rm"), "only the tool: {told}");
        assert_eq!(notified(&mut app), 0, "once");
        assert!(!format!("{:?}", app.mark).contains("cua-code"), "the marks of old are gone");
        app.prompt = app.pending.take().or(app.prompt.take());
        app.key(KeyCode::Char('y').into());
        ask(&mut app, "p2");
        app.prompt = app.pending.take();
        app.key(KeyCode::Char('n').into());
        assert!(app.prompt.is_none() && app.mark.is_empty());
        assert_eq!(notified(&mut app), 0, "answered in time");
    }

    #[test]
    fn notifications_are_set_in_a_list_that_stays() {
        let mut app = working();
        setting(&mut app, "notif");
        let row = |app: &mut App, w: u16, name: &str| seen(app, w, 40).into_iter().find(|r| r.contains(name)).unwrap();
        for w in [100, 50] {
            assert!(row(&mut app, w, "When it is done").contains("when I'm away"));
        }
        for said in ["always", "off", "when I'm away", "always"] {
            app.key(KeyCode::Enter.into());
            assert!(row(&mut app, 100, "> When it is done").ends_with(said));
        }
        app.menu.as_mut().unwrap().select(crate::notify::WORDS);
        app.key(KeyCode::Enter.into());
        assert!(row(&mut app, 100, "> Show what it says").ends_with("off"));
        app.menu.as_mut().unwrap().select(crate::menu::TEST);
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Enter.into());
        // There is time to go to another app first.
        assert!(row(&mut app, 100, "> Send a test").ends_with("in 3, go to another app"));
        app.pump();
        assert!(app.notices.out.is_empty() && app.due().is_some_and(|at| at <= Instant::now() + Duration::from_secs(1)));
        app.testing = Some(Instant::now());
        app.pump();
        app.pump();
        assert_eq!(std::mem::take(&mut app.notices.out).len(), 1, "held down it is one");
        assert!(app.flash.is_some() && app.menu.is_some() && row(&mut app, 100, "> Send a test").ends_with("3 seconds after enter"));
        app.key(KeyCode::Esc.into());
        assert_eq!(chosen(&app), "notify");
        assert!(row(&mut app, 100, "> Notifications").contains("always when it is done"));
        for (w, h) in [(160, 50), (50, 20), (30, 10), (20, 6), (12, 4), (5, 2)] {
            seen(&mut app, w, h);
        }
    }

    /// A command goes by the name of its step, and the figures are at the far end, where they
    /// stay when the turn is over.
    #[test]
    fn the_edge_has_the_step_on_the_left_and_the_figures_on_the_right() {
        let mut app = working();
        token(&mut app, "thinking", json!("I should make the folder first."));
        call(&mut app, json!({ "command": "mkdir -p /a/very/long/path/to/a/session/folder" }), None);
        let edge = |app: &mut App| seen(app, 100, 40).into_iter().find(|r| r.contains("╭")).unwrap();
        assert!(edge(&mut app).contains("Running mkdir -p"), "{}", edge(&mut app));
        feed(&mut app, "token", json!({ "state": "step_name", "token": "Creating the session folder", "of": "I should make the folder first." }));
        let working = edge(&mut app);
        assert!(working.contains(" Creating the session folder ──") && working.ends_with(" 3 tools · 1s ─╮"), "{working}");
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        let done = edge(&mut app);
        assert!(done.contains("╭──") && done.ends_with(" tools · 1s ─╮"), "{done}");
    }

    /// In the message's edge it takes no room from the chat, and in a box it takes its three rows.
    #[test]
    fn the_pill_is_in_the_edge_of_the_message_or_in_a_box() {
        for (boxed, w, h, rows) in [(false, 100, 40, 0), (true, 100, 40, 3), (true, 100, 22, 0), (true, 50, 40, 0)] {
            let mut app = working();
            app.boxed = boxed;
            let with = seen(&mut app, w, h);
            let chat = app.area.height;
            assert_eq!(with.iter().filter(|r| r.contains("3 tools")).count(), 1, "{with:#?}");
            assert_eq!(with.iter().any(|r| r.contains("╭") && r.contains("3 tools")), rows == 0, "{with:#?}");
            // The same window with no pill in it.
            let mut idle = App::new(None);
            seen(&mut idle, w, h);
            assert_eq!(idle.area.height - chat, rows, "{w}x{h} {boxed}");
        }
    }

    /// Lists of settings show both keys, and the settings page marks what is for this chat only.
    #[test]
    fn a_setting_is_for_all_chats_or_for_this_one() {
        let open = |app: &mut App, typed: &str| {
            typed.chars().for_each(|c| app.key(KeyCode::Char(c).into()));
            app.key(KeyCode::Enter.into());
        };
        let mut app = effort_picker();
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains(KEYS)), "the dial");
        app.key(KeyCode::Esc.into());
        open(&mut app, "/permissions");
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains(KEYS)), "a list");
        app.key(KeyCode::Esc.into());
        app.still.own = vec!["model".into(), "effort".into()];
        open(&mut app, "/settings");
        open(&mut app, "model");
        let rows = seen(&mut app, 100, 40);
        let row = |name: &str| rows.iter().find(|r| r.trim_start_matches([' ', '>']).starts_with(name)).unwrap_or_else(|| panic!("{rows:#?}"));
        assert!(row("Model  ").contains("this chat only") && !row("Provider").contains("this chat only"));
        // The meter is after the words and still knows the level.
        assert!(row("Effort").contains("high, this chat only ▂▄▆█"));
        // This list only opens others.
        assert!(!rows.iter().any(|r| r.contains(KEYS)));
    }

    /// The rows of the chat alone: the pill under it and the rail beside it go on moving.
    fn page(app: &mut App, h: u16) -> Vec<String> {
        let mut rows = seen(app, 100, h);
        rows.truncate(app.area.bottom() as usize);
        rows.iter().map(|r| r.chars().take(app.area.right() as usize).collect::<String>().trim_end().to_string()).collect()
    }

    /// A gray picture, 400 by 160.
    const SHOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAZAAAACgCAAAAAAH2WUJAAAA8UlEQVR42u3RMQEAAAzCMKQjHQl7d6QSmlSvigVABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRABASIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgADR1QABaQdUNdW0kgAAAABJRU5ErkJggg==";

    /// Over the message while it is written, under it once it is sent, and large when it is
    /// pressed. What it is made of is no part of what is copied.
    #[test]
    fn a_picture_is_shown_before_and_after_it_is_sent() {
        let mut app = App::new(None);
        app.pictures.start_with((10, 20));
        let holds = |rows: &[String]| rows.iter().filter(|r| r.contains('\u{10eeee}')).count();
        app.draft.paste("what is this ");
        app.draft.chip(crate::composer::Chip::Image(cuacode::attach::Image { name: "shot.png".into(), b64: SHOT.into() }, None));
        let rows = seen(&mut app, 100, 40);
        assert_eq!(holds(&rows), 8, "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("shot.png") && r.contains('\u{2715}')));
        let sent = app.draft.take();
        app.log.send(&sent.text, sent.images.iter().map(cuacode::attach::Shown::from).collect());
        let rows = seen(&mut app, 100, 40);
        assert_eq!(holds(&rows), 8, "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains('\u{2715}')));
        let all = crate::copy::Select { from: (0, 0), to: (app.chat.lines.len(), 0) }.text(&app.chat.lines);
        assert_eq!(all.trim(), "> what is this [image 1]".trim_start_matches("> "));
        let line = rows.iter().position(|r| r.contains('\u{10eeee}')).unwrap() as u16;
        click(&mut app, 12, line + 2);
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("400 \u{d7} 160") && r.contains("esc to close")), "{rows:#?}");
        app.key(crossterm::event::KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(holds(&seen(&mut app, 100, 40)), 8);
    }

    /// Wait for a picture of the watched window to have been read and taken in.
    fn arrive(app: &mut App) {
        let since = Instant::now();
        while app.mark.is_empty() && since.elapsed() < Duration::from_secs(20) {
            app.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.mark.drain(..).filter(|m| m.contains("U=1")).count(), 1);
    }

    /// The window the agent works in is over the message once there is a picture of it, at the
    /// size that was asked for, and moves the chat when it comes and when it goes.
    #[test]
    fn the_window_being_worked_in_can_be_watched() {
        let file = std::env::temp_dir().join(format!("clovi-watch-{}.png", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let on = |app: &str| json!({ "state": "screen", "on": true, "app": app, "window": "Start", "file": file, "w": 400, "h": 160 });
        let holds = |rows: &[String]| rows.iter().filter(|r| r.contains('\u{10eeee}')).count();
        let mut app = working();
        app.pictures.start_with((10, 20));
        seen(&mut app, 100, 40);
        let chat = app.area;
        // No picture yet, so only the pill says it.
        feed(&mut app, "status", on("Safari"));
        let rows = seen(&mut app, 100, 40);
        assert!(app.area == chat && rows.iter().any(|r| r.starts_with("  ╭─ ") && r.contains(" Using Safari ")), "{rows:#?}");
        let shot = cuacode::attach::Image { name: String::new(), b64: SHOT.into() };
        std::fs::write(&file, cuacode::attach::Shown::from(&shot).bytes().unwrap()).unwrap();
        arrive(&mut app);
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("─ Safari  Start ─")), "{rows:#?}");
        assert_eq!((holds(&rows), chat.height - app.area.height), (10, 12));
        assert!(app.moving());
        // Another app is another name and moves nothing.
        feed(&mut app, "status", on("Notes"));
        let with = app.area;
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("─ Notes  Start ─")) && app.area == with);
        assert_eq!(holds(&seen(&mut app, 100, 20)), 0, "too high for this window, until there is a smaller one");
        assert_eq!(holds(&seen(&mut app, 100, 40)), 10);
        app.mark.clear();
        // A press makes it large, and the next one hides it. The pill is what is left to press.
        let press = |app: &mut App, what: &str| {
            let rows = seen(app, 100, 40);
            let y = rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{what} {rows:#?}"));
            let x = rows[y].chars().take_while(|&c| c != what.chars().next().unwrap()).count();
            click(app, x as u16, y as u16);
        };
        press(&mut app, "Notes  Start");
        assert_eq!((app.size, holds(&seen(&mut app, 100, 40))), (Size::Large, 10), "until there is a large one");
        arrive(&mut app);
        assert_eq!(holds(&seen(&mut app, 100, 40)), 20);
        // What opens comes first where there is no room for both. Closed, the picture is back
        // at once.
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        assert_eq!(holds(&seen(&mut app, 100, 40)), 0);
        app.key(KeyCode::Esc.into());
        assert_eq!(holds(&seen(&mut app, 100, 40)), 20);
        press(&mut app, "Notes  Start");
        assert_eq!((app.size, holds(&seen(&mut app, 100, 40)), app.area), (Size::Hidden, 0, chat));
        let (word, until) = app.flash.clone().unwrap();
        assert!(word.contains("Live preview hidden, ctrl+o") && until > Instant::now() + Duration::from_secs(7), "{word}");
        press(&mut app, "Using Notes");
        seen(&mut app, 100, 40);
        arrive(&mut app);
        assert_eq!((app.size, holds(&seen(&mut app, 100, 40))), (Size::Modest, 10));
        app.strips.out.clear();
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        assert_eq!((holds(&seen(&mut app, 100, 40)), app.area), (0, chat));
        let after = String::from_utf8(std::mem::take(&mut app.strips.out)).unwrap();
        assert_eq!(after.matches("a=d,d=I").count(), 2, "both of its numbers are taken back");
        assert!(app.live.size().is_none());
        app.key(crossterm::event::KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert_eq!(app.size, Size::Modest, "there is nothing to change");
        let _ = std::fs::remove_file(&file);
    }

    /// Whole or not at all in a window of any size, over a message that stays as it is, and what
    /// is being read further up stays where it is.
    #[test]
    fn a_watched_window_is_never_in_the_way() {
        let file = std::env::temp_dir().join(format!("clovi-way-{}.png", std::process::id()));
        let shot = cuacode::attach::Image { name: String::new(), b64: SHOT.into() };
        std::fs::write(&file, cuacode::attach::Shown::from(&shot).bytes().unwrap()).unwrap();
        let mut app = working();
        app.boxed = false;
        app.pictures.start_with((10, 20));
        for n in 0..60 {
            app.log.note(format!("line {n}"), cuacode::transcript::Mood::Info);
        }
        "typed".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        seen(&mut app, 100, 40);
        app.scroll(-30);
        let before = seen(&mut app, 100, 40);
        feed(&mut app, "status", json!({ "state": "screen", "on": true, "app": "Safari", "window": "a title\nof two lines", "file": file }));
        seen(&mut app, 100, 40);
        arrive(&mut app);
        let after = seen(&mut app, 100, 40);
        // The mark of the message beside it is lower or higher as there is less of the chat.
        let chat = |rows: &[String]| rows.iter().skip(app.area.y.into()).take(app.area.height.into()).map(|r| r.chars().take(80).collect::<String>().trim_end().to_string()).collect::<Vec<_>>();
        assert_eq!(chat(&before), chat(&after));
        let frame = |rows: &[String]| rows.iter().filter(|r| r.contains('\u{10eeee}')).map(|r| (r.chars().filter(|&c| c == '\u{10eeee}').count(), r.matches('│').count())).collect::<Vec<_>>();
        let ends = |what: char| after.iter().filter_map(|r| r.split_once(what)).map(|(before, _)| columns(before)).collect::<Vec<_>>();
        assert_eq!(ends('╮')[0], ends('╯')[0], "{after:#?}");
        assert!(frame(&after).iter().all(|&row| row == frame(&after)[0]), "{after:#?}");
        for size in [Size::Modest, Size::Large] {
            app.size = size;
            for (w, h) in (1..130).step_by(7).flat_map(|w| (1..60).step_by(3).map(move |h| (w, h))) {
                let rows = seen(&mut app, w, h);
                let high = frame(&rows).len();
                assert!(high == 0 || app.live.size().is_some_and(|(_, all)| usize::from(all) == high + 2), "{high} rows at {w}x{h}");
                assert!(w < 20 || h < 5 || rows.iter().any(|r| r.contains("typed")), "{w}x{h} {rows:#?}");
                app.pump();
                app.mark.clear();
                app.live.watch(None);
            }
        }
        let _ = std::fs::remove_file(&file);
        // A thought with a name is said by that, watched or not.
        token(&mut app, "thinking", json!("It is sorted by time."));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains(" Using Safari ─")));
        feed(&mut app, "token", json!({ "state": "step_name", "token": "Sorting by price", "of": "It is sorted by time." }));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains(" Sorting by price ─")));
    }

    #[test]
    fn what_is_waiting_is_listed_over_the_message_and_not_in_the_chat() {
        let mut app = working();
        for n in 0..5 {
            app.log.send(&format!("message {n}"), Vec::new());
            app.log.sent_as(&format!("m{n}"));
        }
        for (w, h, shown) in [(100, 40, 3), (100, 20, 1), (50, 30, 1)] {
            let rows = seen(&mut app, w, h);
            let on: Vec<usize> = (0..rows.len()).filter(|&y| rows[y].contains("> message")).collect();
            assert_eq!(on.len(), shown, "{rows:#?}");
            assert!(rows[on[shown - 1]].contains("message 4"), "the newest is the last: {rows:#?}");
            assert!(on[0] >= app.area.bottom() as usize, "{rows:#?}");
            assert!(app.hits.iter().any(|(at, hit)| *hit == Hit::Recall && at.y as usize == on[shown - 1]));
        }
    }

    #[test]
    fn a_goal_is_on_the_screen_for_as_long_as_it_is_set() {
        let mut app = working();
        let set = |app: &mut App, goal: Value| app.still.goal = serde_json::from_value(goal).unwrap();
        let on = |app: &App| app.hits.iter().find(|(_, hit)| *hit == Hit::Goal).map(|(at, _)| *at);
        // The command is asked for its words before it is sent.
        "/goal".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        feed(&mut app, "commands", json!({ "commands": [{ "name": "goal", "description": "Keep working until something is true" }] }));
        app.key(KeyCode::Enter.into());
        "it runs".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        assert_eq!(app.draft.take().text, "/goal it runs");
        app.log.send("/goal all tests pass", Vec::new());
        set(&mut app, json!({ "text": "all tests\npass", "since": 1, "checks": 0, "checking": false }));
        // It is in the empty row under the name, over nothing and not in the message.
        let rows = seen(&mut app, 100, 30);
        assert!(rows[2].trim_end().ends_with("Goal  all tests pass") && !rows.last().unwrap().contains("Goal"), "{rows:#?}");
        set(&mut app, json!({ "text": "every one of the tests passes ".repeat(9), "checks": 1, "checking": true }));
        for (w, h) in [(100, 30), (44, 30), (30, 12), (14, 6)] {
            let rows = seen(&mut app, w, h);
            assert!(on(&app).is_none_or(|at| at.right() <= w && at.width <= GOAL), "{rows:#?}");
        }
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains(" Checking the goal ─")));
        // What a check found is a line of its own, all of it, and the rest is the model's.
        let why = format!("Goal not met yet: {}end of it", "the last run shows two tests that fail ".repeat(3));
        token(&mut app, "notice", json!(format!("{why}\n\n<goal>\nfor the model\n</goal>")));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("└ Goal not met yet: the last")) && rows.iter().any(|r| r.contains("end of it")), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("for the model") || r.contains("Also sent")), "{rows:#?}");
        set(&mut app, json!({}));
        seen(&mut app, 100, 40);
        assert_eq!(on(&app), None);
    }

    #[test]
    fn what_can_follow_goal_is_offered() {
        let rows = |app: &App| app.menu.as_ref().filter(|m| m.kind == Kind::Goal).map(|m| m.shown.len()).unwrap_or(0);
        let write = |app: &mut App, text: &str| text.chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        let sent = |app: &App| steps::waiting(&app.log).iter().map(|(said, _)| said.clone()).collect::<Vec<_>>();
        let mut app = working();
        // With none there are examples, and one that is chosen is written and not sent.
        write(&mut app, "/goal ");
        assert_eq!(rows(&app), 3);
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("all tests pass") && r.contains("type your own")));
        app.key(KeyCode::Enter.into());
        assert_eq!((app.draft.take().text.as_str(), sent(&app).len()), ("/goal all tests pass", 0));
        app.menu = None;
        // With one it is what can be done with it now, by the first letters and nothing looser.
        app.still.goal.text = "all tests pass".into();
        write(&mut app, "/goal ");
        let list = seen(&mut app, 100, 30).join("\n");
        assert!(["pause", "status", "clear"].iter().all(|w| list.contains(w)) && !list.contains("resume"), "{list}");
        write(&mut app, "cl");
        assert_eq!(rows(&app), 1);
        write(&mut app, "ean the code");
        assert_eq!(rows(&app), 0, "that is a goal of its own");
        app.draft.set("");
        app.menu = None;
        write(&mut app, "/goal p");
        app.key(KeyCode::Enter.into());
        assert_eq!((sent(&app), app.draft.is_empty(), app.menu.is_none()), (vec!["/goal pause".to_string()], true, true));
        let mut idle = App::new(None);
        idle.still.goal.text = "all tests pass".into();
        write(&mut idle, "/goal ");
        assert!(idle.menu.as_ref().and_then(Menu::chosen).is_some_and(|item| item.value == "resume"), "first, when nothing works on it");
        // Closed by hand it stays closed for that word.
        idle.key(KeyCode::Esc.into());
        write(&mut idle, "r");
        assert_eq!(rows(&idle), 0);
    }

    #[test]
    fn a_goal_goes_where_it_is_dragged_and_a_press_pauses_it() {
        let mut app = working();
        app.still.goal = serde_json::from_value(json!({ "text": "all tests pass", "since": 1, "checks": 2, "last": "two of them fail" })).unwrap();
        let on = |app: &App| app.hits.iter().find(|(_, hit)| *hit == Hit::Goal).map(|(at, _)| *at).unwrap();
        seen(&mut app, 100, 30);
        let first = on(&app);
        // Held by its third column it stays under the pointer, and nothing is marked.
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), first.x + 2, first.y);
        for (x, y) in [(60, 9), (33, 12)] {
            mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), x, y);
            seen(&mut app, 100, 30);
            assert_eq!((on(&app).x, on(&app).y), (x - 2, y));
        }
        // Past the edge it stops at it, and never gets over the message.
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 0, 29);
        let rows = seen(&mut app, 100, 30);
        assert!(on(&app).x < 6 && rows[on(&app).y as usize + 1..].iter().any(|r| r.contains('╭')), "{rows:#?}");
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 33, 5);
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 33, 5);
        assert!(app.select.is_none() && steps::waiting(&app.log).is_empty(), "it was moved and not pressed");
        // The pointer on it shows the rest, from the frame after the one that puts it there.
        seen(&mut app, 100, 30);
        let rows = seen(&mut app, 100, 30);
        for said in ["Checked 2 times in", "Still missing: two of them fail", "Click to pause it"] {
            assert!(rows.iter().any(|r| r.contains(said)), "{said}: {rows:#?}");
        }
        // A press pauses it, and a second one before that is read does nothing more.
        click(&mut app, 33, 5);
        seen(&mut app, 100, 30);
        click(&mut app, 33, 5);
        assert_eq!(steps::waiting(&app.log).iter().map(|(said, _)| said.as_str()).collect::<Vec<_>>(), ["/goal pause"]);
        app.still.goal.paused = 9;
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("Goal paused  all tests pass  click to resume")));
        // In a chat that was opened again nobody works on it, and it does not look as if.
        let mut app = App::new(None);
        app.still.goal.text = "all tests pass".into();
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("Goal waiting  all tests pass  click to resume")));
        assert!(seen(&mut app, 50, 30).iter().any(|r| r.contains("Goal waiting  all tests pass")));
    }

    #[test]
    fn what_is_waiting_is_lit_as_it_was_while_it_was_written() {
        for pictures in [false, true] {
            if pictures {
                icons::load(&mut Vec::new()).unwrap();
            }
            let mut app = working();
            app.log.send(&format!("use my computer for this {}", "and that ".repeat(20)), Vec::new());
            app.log.sent_as("m0");
            let lit = |app: &mut App| {
                let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
                term.draw(|f| draw(f, app)).unwrap();
                let buf = term.backend().buffer();
                let y = (0..30).find(|&y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>().contains("computer for this")).unwrap();
                let row: String = (0..100).map(|x| buf[(x, y)].symbol()).collect();
                assert!(row.contains("...") && row.trim_end().ends_with("to edit"), "{row}");
                (0..100).filter(|&x| ![Color::Reset, theme::page()].contains(&buf[(x, y)].bg)).map(|x| buf[(x, y)].fg).collect::<Vec<_>>()
            };
            let now = lit(&mut app);
            assert_eq!(now.len(), 15 + if pictures { 2 } else { 0 });
            app.born -= Duration::from_millis(700);
            assert_ne!(lit(&mut app), now, "it moves");
        }
    }

    #[test]
    fn every_step_opens_and_closes_wherever_the_chat_is_scrolled() {
        let steps = |app: &mut App| app.key(ratatui::crossterm::event::KeyEvent::new(KeyCode::Char('t'), ratatui::crossterm::event::KeyModifiers::CONTROL));
        let mut app = working();
        for line in include_str!("../../fixtures/replay.jsonl").lines() {
            app.log.apply(&cuacode::wire::parse(line).unwrap());
        }
        app.all = true;
        page(&mut app, 30);
        for top in (0..app.top).step_by(37) {
            app.scroll(top as isize - app.top as isize);
            let open = page(&mut app, 30);
            let row = app.chat.lines[app.top].row;
            steps(&mut app);
            assert_ne!(page(&mut app, 30), open, "{top}");
            // Closed, it is on the line of the run that was being read, not past it.
            assert!(app.top == app.chat.lines.len().saturating_sub(app.area.height as usize) || app.chat.lines[app.top].row <= row, "{top}");
            steps(&mut app);
            assert_eq!(page(&mut app, 30), open, "{top}");
        }
        // Two turns of the wheel between frames go twice as far as one.
        let from = app.top;
        app.scroll(-3);
        app.scroll(-3);
        page(&mut app, 30);
        assert_eq!(app.top, from - 6);
        // A button let go outside the window does not hold the chat still.
        let at = app.area;
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), at.x + 5, at.y + 3);
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), at.x + 9, at.y + 4);
        let held = page(&mut app, 30);
        steps(&mut app);
        assert_ne!(page(&mut app, 30), held);
    }

    #[test]
    fn a_short_chat_closed_and_opened_is_back_where_it_was_read() {
        let steps = |app: &mut App| app.key(ratatui::crossterm::event::KeyEvent::new(KeyCode::Char('t'), ratatui::crossterm::event::KeyModifiers::CONTROL));
        let mut app = working();
        steps(&mut app);
        page(&mut app, 16);
        assert!(app.top > 1);
        app.scroll(-(app.top as isize - 1));
        let open = page(&mut app, 16);
        steps(&mut app);
        page(&mut app, 16);
        steps(&mut app);
        assert_eq!(page(&mut app, 16), open);
    }

    #[test]
    fn named_work_is_said_by_its_name_and_a_thought_opens_by_itself() {
        let mut app = working();
        let named = |app: &mut App, thought: &str, name: &str, n: usize| {
            token(app, "thinking", json!(thought));
            for k in 0..n {
                call(app, json!({ "command": format!("N=/a/b; sed -n 1,140p $N/part-{k}.txt") }), Some(json!({ "exit_code": 0, "output": "x" })));
            }
            feed(app, "token", json!({ "state": "step_name", "token": name, "of": thought }));
        };
        token(&mut app, "content", json!("Now the articles."));
        named(&mut app, "The first one is about the talks.", "Reading the JPost article", 2);
        named(&mut app, "Then the other paper, for what was said.", "Checking the USA Today story", 3);
        app.born -= Duration::from_millis(500);
        let row = |rows: &[String], what: &str| rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{what} {rows:#?}"));
        let rows = seen(&mut app, 100, 40);
        let y = row(&rows, "Checking the USA Today story   5 commands");
        assert!(!rows.iter().any(|r| r.contains("JPost")), "{rows:#?}");
        // It is being worked on, so there is a light somewhere on it.
        let lit = |app: &mut App| painted(app, 100, 40)[y].iter().skip(6).take(28).any(|c| c.1 != theme::text());
        assert!(lit(&mut app));
        click(&mut app, 10, y as u16);
        let rows = seen(&mut app, 100, 40);
        let first = row(&rows, "▸ Reading the JPost article");
        assert!(rows[first + 1].contains("Ran sed -n 1,140p $N/part-0.txt"), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("about the talks")));
        click(&mut app, 12, first as u16);
        let rows = seen(&mut app, 100, 40);
        assert!(rows[first].contains("▾ Reading") && rows[first + 1].contains("│ The first one is about the talks."), "{rows:#?}");
        click(&mut app, 12, first as u16);
        app.log.name_thought("Called something else");
        assert!(seen(&mut app, 100, 40)[y].contains("Called something else"));
    }

    #[test]
    fn open_work_lists_the_live_thought_and_the_running_call() {
        let mut app = App::new(None);
        app.log.say("go", Vec::new());
        let at = |app: &mut App, what: &str| {
            app.pump();
            let rows = seen(app, 100, 30);
            rows.iter().position(|r| r.contains(what)).unwrap_or_else(|| panic!("{what} {rows:#?}"))
        };
        let gone = |app: &mut App, what: &str| {
            app.pump();
            assert!(!seen(app, 100, 30).iter().any(|r| r.contains(what)), "{what}");
        };
        // The first thought of a turn has no line of work above it.
        token(&mut app, "thinking", json!("First the readme.\nThen the rest"));
        let y = at(&mut app, "▸ Then the rest");
        gone(&mut app, "First the readme.");
        click(&mut app, 10, y as u16);
        assert!(at(&mut app, "▾ Thinking") < at(&mut app, "│ First the readme."));
        token(&mut app, "thinking", json!(" of it, streamed."));
        at(&mut app, "│ Then the rest of it, streamed.");
        // An open thought stays when there is no preview of it.
        app.thought.clear();
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("│ Then the rest of it, streamed.")));

        // It stays open after it ends, with the running call under it.
        call(&mut app, json!({ "action": "read", "path": "README.md" }), None);
        assert!(at(&mut app, "│ Then the rest of it, streamed.") < at(&mut app, "      Reading README.md"));
        feed(&mut app, "token", json!({ "state": "tool_output", "status": "tooling", "token": "file", "result": { "result": { "content": "x" } } }));
        gone(&mut app, "Reading README.md");
        at(&mut app, "Read README.md");
        token(&mut app, "thinking", json!("Second thought."));
        assert!(at(&mut app, "Read README.md") < at(&mut app, "  ▸ Second thought."));

        // Closed work does not name the running command. Open work does, in full.
        let y = at(&mut app, "▾ ") as u16;
        click(&mut app, 10, y);
        call(&mut app, json!({ "command": "npm test" }), None);
        let chat = |app: &mut App| { app.pump(); seen(app, 100, 30); app.chat.lines.iter().map(|l| l.line.to_string()).collect::<String>() };
        assert!(!chat(&mut app).contains("Running npm test"));
        click(&mut app, 10, y);
        assert!(chat(&mut app).contains("Running npm test"));
        // A call that waits for an OK is not running.
        feed(&mut app, "permission", json!({ "kind": "permission", "name": "shell", "args": { "command": "npm test" } }));
        assert!(!chat(&mut app).contains("Running npm test"));
    }

    #[test]
    fn the_view_follows_an_open_thought_as_it_streams() {
        let mut app = App::new(None);
        app.log.say("go", Vec::new());
        token(&mut app, "thinking", json!((0..60).map(|n| format!("line {n}\n")).collect::<String>()));
        app.pump();
        let y = seen(&mut app, 100, 24).iter().position(|r| r.contains("▸ line 59")).unwrap();
        click(&mut app, 10, y as u16);
        assert!(seen(&mut app, 100, 24).iter().any(|r| r.contains("│ line 59")));
        token(&mut app, "thinking", json!("line 60\nline 61"));
        app.pump();
        assert!(seen(&mut app, 100, 24).iter().any(|r| r.contains("│ line 61")));
    }

    /// Everything a model can write, once.
    const ALL: &str = r####"# Heading one

## Heading two with `code`

Plain **bold**, __bold too__, *italic*, ***both***, ~~struck~~, `code`, ``a ` tick``, snake_case_name, \*stars\*.
A [named link](https://e.com/named), <https://e.com/auto>, bare https://e.com/bare_x?q=1, www.e.com and [ref][1], or me <me@e.com>.
A [link **bold** in](https://e.com/bold), **a [link](https://e.com/in) in bold**, [`code`](https://e.com/code), [title](https://e.com/title "it") and [paren](https://e.com/A_(b)).
![a cat](https://e.com/cat.png) and a file [main.rs](src/main.rs:12). H<sub>2</sub>O, <kbd>esc</kbd> &amp; &lt;tag&gt;, a note[^1].

- dash
- [ ] to do
- [x] done
  - nested
    - deeper [link](https://e.com/deep)

1. one
2. two
   - inside
10. ten

> quote **bold** and [link](https://e.com/quote)
> > nested
> - list in quote

---

Left | Mid | Right
:--|:-:|--:
**b** | `code` | [cell](https://e.com/cell)
a \| b | long<br>one | 1

```diff
- old
+ new
```

    set in, so code

- item with code:
  ```sh
  echo hi
  ```
- after

[1]: https://e.com/ref
[^1]: The note."####;

    #[test]
    fn every_kind_of_markdown_is_drawn_and_every_link_goes_where_it_says() {
        theme::install(false);
        let mut app = App::new(None);
        app.log.say("x", Vec::new());
        token(&mut app, "content", json!(ALL));
        for (w, h) in [(110, 90), (60, 120), (30, 200)] {
            seen(&mut app, w, h);
        }
        let mut term = Terminal::new(TestBackend::new(110, 90)).unwrap();
        term.draw(|f| draw(f, &mut app)).unwrap();
        let rows: Vec<String> = term.backend().buffer().content.chunks(110).map(|row| row.iter().map(|c| without_link(c.symbol())).collect()).collect();
        let area = app.area;
        let links: Vec<(String, &str)> = app.chat.links.iter().map(|l| {
            let row = &rows[area.y as usize + l.line];
            (row.chars().skip(area.x as usize + l.col).take(l.width).collect(), l.url.as_str())
        }).collect();
        for (said, url) in [
            ("named link", "https://e.com/named"), ("https://e.com/auto", "https://e.com/auto"), ("https://e.com/bare_x?q=1", "https://e.com/bare_x?q=1"),
            ("www.e.com", "https://www.e.com"), ("ref", "https://e.com/ref"), ("me@e.com", "mailto:me@e.com"), ("link bold in", "https://e.com/bold"),
            ("link", "https://e.com/in"), ("code", "https://e.com/code"), ("title", "https://e.com/title"), ("paren", "https://e.com/A_(b)"),
            ("a cat", "https://e.com/cat.png"), ("link", "https://e.com/deep"), ("link", "https://e.com/quote"), ("cell", "https://e.com/cell"),
        ] {
            assert!(links.contains(&(said.to_string(), url)), "{said} {url} {links:#?}");
        }
        assert!(links.iter().any(|(said, url)| said == "main.rs" && url.ends_with("/src/main.rs")), "{links:#?}");
        assert_eq!(links.len(), 16, "{links:#?}");
        let all = rows.join("\n");
        for left in ["](", "**", "<kbd>", "&amp;", "[1]", "[^", "```", "e.com/named", "> -", ":-"] {
            assert!(!all.contains(left), "{left} {all}");
        }
        for there in ["H₂O", "& <tag>", "note¹", "¹ The note.", "• list in quote", "set in, so code", "─────", "☑ done"] {
            assert!(all.contains(there), "{there} {all}");
        }
        // The table and the three blocks of code each have a button, which says it did it.
        assert_eq!(app.chat.copies.iter().map(|c| c.text.lines().next().unwrap()).collect::<Vec<_>>(), ["Left | Mid | Right", "- old", "set in, so code", "echo hi"]);
        for n in 0..4 {
            let on = app.hits.iter().find(|(_, h)| *h == Hit::Copy(Some(n))).unwrap().0;
            let button = |app: &mut App| painted(app, 110, 90)[on.y as usize][on.x as usize..on.right() as usize].to_vec();
            app.copied = None;
            let before = button(&mut app);
            app.copied = Some((Some(n), Instant::now()));
            assert_ne!(button(&mut app), before);
        }
        // Pointing at a link says where it goes.
        let (x, y) = (area.x + app.chat.links[0].col as u16 + 1, area.y + app.chat.links[0].line as u16);
        mouse(&mut app, MouseEventKind::Moved, x, y);
        assert!(seen(&mut app, 110, 90).join("\n").contains(" https://e.com/named"));
    }

    #[test]
    fn recent_chats_are_not_listed_twice_while_resuming() {
        let mut app = App::new(None);
        app.recents.push(Item::new("an older chat", "2m ago", "id"));
        let listed = |app: &mut App| seen(app, 100, 40).iter().any(|r| r.contains("Recent chats"));
        assert!(listed(&mut app));
        app.menu = Some(Menu::new(Kind::Sessions, None));
        assert!(!listed(&mut app));
        app.menu = None;
        assert!(listed(&mut app));
    }

    #[test]
    fn the_rail_jumps_to_a_message_and_new_text_leaves_the_reader_alone() {
        for many in [3, 30, 300] {
            let mut app = App::new(None);
            for n in 0..many {
                feed(&mut app, "token", json!({ "state": "user", "token": format!("question {n}") }));
                token(&mut app, "content", json!(format!("answer {n}\n\nmore\n\nand more")));
                feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
            }
            app.after = None;
            seen(&mut app, 100, 30);
            let marks: Vec<Rect> = app.hits.iter().filter(|(_, h)| matches!(h, Hit::Rail(_))).map(|(r, _)| *r).collect();
            assert_eq!(marks.len(), many.min(app.area.height as usize));
            click(&mut app, marks[0].x, marks[0].y);
            app.rested -= REST;
            let rows = seen(&mut app, 100, 30);
            assert!(rows[4].starts_with("    > question 0"), "{many}");
            assert!(rows.iter().any(|r| r.contains("│ question 0")), "the preview {rows:#?}");
            mouse(&mut app, MouseEventKind::Moved, 0, 0);
            if app.place != Place::End {
                token(&mut app, "content", json!("something new"));
                let rows = seen(&mut app, 100, 30);
                assert!(rows[4].starts_with("    > question 0"));
                assert!(rows.iter().any(|r| r.contains("↓ new")));
            }
        }
    }

    #[test]
    fn the_rail_shows_what_is_on_the_screen_and_which_of_them_was_gone_to() {
        let mut app = App::new(None);
        for n in 0..12 {
            feed(&mut app, "token", json!({ "state": "user", "token": format!("question {n}") }));
            token(&mut app, "content", json!(format!("answer {n}")));
            feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        }
        app.after = None;
        // Long enough for every mark to have got where it is going.
        let wide = |app: &mut App| {
            seen(app, 100, 30);
            std::thread::sleep(Duration::from_millis(400));
            seen(app, 100, 30);
            assert!(!app.rail.moving);
            app.rail.marks.iter().map(|m| m.wide as u16).collect::<Vec<_>>()
        };
        let end = wide(&mut app);
        assert_eq!((end[0], end[8], end[11]), (3, 3, 5), "{end:?}");
        assert!(end[10] == 4 && end.windows(2).all(|w| w[0] <= w[1]), "{end:?}");
        // The last screen has several, and going to one of them moves nothing but the light.
        app.go_ask(10);
        assert_eq!((wide(&mut app)[10..].to_vec(), app.place), (vec![5, 4], Place::End));
        app.go_ask(3);
        let far = wide(&mut app);
        assert_eq!((far[2], far[3], far[4], far[11]), (3, 5, 4, 3), "{far:?}");
        app.scroll(1000);
        assert_eq!(wide(&mut app), end);
    }

    #[test]
    fn an_ending_gets_its_date_when_it_is_old_enough_even_in_the_part_that_is_kept() {
        let mut app = App::new(None);
        let now = crate::when::now();
        for n in 0..4 {
            feed(&mut app, "token", json!({ "state": "user", "token": "go" }));
            feed(&mut app, "token", json!({ "state": "content", "token": "Fine." }));
            feed(&mut app, "token", json!({ "state": "turn_end", "how": "done", "secs": 9.0, "at": now - 3 + n }));
        }
        let mut dates = |now: i64| {
            app.chat.update(&app.log, &Look { now, ..Look::default() }, 90);
            app.chat.lines.iter().map(|l| l.line.to_string()).filter(|l| l.contains("Done in") && l.contains(", ")).count()
        };
        // Around midnight some are of another day, and that is right.
        assert!(dates(now) < 4);
        assert_eq!(dates(now + 8 * 3600), 4);
    }

    #[test]
    fn a_press_opens_a_line_where_it_is_and_a_drag_copies() {
        let mut app = working();
        let rows = seen(&mut app, 100, 30);
        let y = rows.iter().position(|r| r.contains("Searched for")).unwrap() as u16;
        click(&mut app, 10, y);
        let open = seen(&mut app, 100, 30);
        assert_eq!(open[y as usize], rows[y as usize].replace('▸', "▾"));
        assert!(open[y as usize + 1].contains("*.sh"), "{open:#?}");
        click(&mut app, 10, y);
        assert_eq!(seen(&mut app, 100, 30), rows);
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 6, 4);
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 12, 4);
        assert_eq!(app.select.unwrap().text(&app.chat.lines), "Can you");
    }

    #[test]
    fn marked_words_have_a_button_that_answers_them() {
        let mut app = working();
        let find = |rows: &[String], what: &str| rows.iter().position(|r| r.contains(what)).map(|y| (columns(&rows[y][..rows[y].find(what).unwrap()]) as u16, y as u16));
        let mark = |app: &mut App, from: (u16, u16), to: (u16, u16)| {
            mouse(app, MouseEventKind::Down(MouseButton::Left), from.0, from.1);
            mouse(app, MouseEventKind::Drag(MouseButton::Left), to.0, to.1);
            assert!(find(&seen(app, 100, 30), " Reply").is_none(), "not before it is let go");
            mouse(app, MouseEventKind::Up(MouseButton::Left), to.0, to.1);
        };
        app.recent.copy = false;
        let (x, y) = find(&seen(&mut app, 100, 30), "Sure, let me").unwrap();
        mark(&mut app, (x, y), (x + 11, y));
        let rows = seen(&mut app, 100, 30);
        let (bx, by) = find(&rows, " Reply").unwrap();
        assert_eq!(by, y + 1, "{rows:#?}");
        // Pressed and dragged off it is neither an answer nor another selection.
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), bx + 2, by);
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 2, 2);
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 2, 2);
        assert!(app.draft.is_empty() && app.select.is_some());
        click(&mut app, bx + 2, by);
        assert!(app.select.is_none() && app.held.is_none());
        "which one?".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        let rows = seen(&mut app, 100, 30);
        assert!(find(&rows, "[reply to \"Sure, let me\"] which one?").is_some() && find(&rows, " Reply").is_none(), "{rows:#?}");
        // Dragged upwards it is over them, and esc only lets go of them.
        let running = app.running();
        mark(&mut app, (x + 11, y), (x, y));
        let rows = seen(&mut app, 100, 30);
        assert_eq!(find(&rows, " Reply").unwrap().1, y - 1, "{rows:#?}");
        app.key(KeyCode::Esc.into());
        assert!(find(&seen(&mut app, 100, 30), " Reply").is_none() && app.running() == running && !app.draft.is_empty());
        // From the empty line over them it is the same words.
        app.draft.clear();
        mark(&mut app, (x, y - 1), (x + 11, y));
        let (bx, by) = find(&seen(&mut app, 100, 30), " Reply").unwrap();
        click(&mut app, bx + 2, by);
        "which one?".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        // Sent, the quote is told from the words about it.
        let text = app.draft.take().text;
        assert_eq!(text, "> Sure, let me\n\nwhich one?");
        feed(&mut app, "token", json!({ "state": "user", "token": text }));
        let rows = seen(&mut app, 100, 40);
        assert!(find(&rows, "> │ Sure, let me").is_some() && find(&rows, "  which one?").is_some(), "{rows:#?}");
    }

    #[test]
    fn computer_use_lights_up_as_it_is_written_and_has_its_icon() {
        for pictures in [false, true] {
            if pictures {
                icons::load(&mut Vec::new()).unwrap();
            }
            let icon = if pictures { 2 } else { 0 };
            let mut app = working();
            // Every cell with something behind it that is not there otherwise, in its colours.
            let lit = |app: &mut App| {
                let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
                term.draw(|f| draw(f, app)).unwrap();
                let plain = [Color::Reset, theme::page(), theme::raised(), theme::band(), theme::bright()];
                term.backend().buffer().content.iter().filter(|c| !plain.contains(&c.bg)).map(|c| (c.fg, c.bg)).collect::<Vec<_>>()
            };
            let later = |app: &mut App| app.born -= Duration::from_millis(700);
            "try computer us".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
            assert_eq!((lit(&mut app).len(), app.naming()), (0, None));
            app.key(KeyCode::Char('e').into());
            assert!(app.naming().is_some() && app.moving());
            app.named = Some(Instant::now() - Duration::from_secs(5));
            let (now, _) = (lit(&mut app), later(&mut app));
            let many = now.iter().map(|(fg, _)| format!("{fg:?}")).collect::<std::collections::HashSet<_>>().len();
            assert!(now.len() == 12 + icon && many > 6, "each letter has its own colour: {now:?}");
            assert_ne!(lit(&mut app), now, "and they move");
            seen(&mut app, 100, 30);
            // The caret goes by the icon with the first letter.
            let rows = app.draft.rows(80);
            assert_eq!(app.draft.at(&rows), (0, 16 + icon));
            // A longer word is another word.
            app.key(KeyCode::Char('r').into());
            assert_eq!(lit(&mut app).len(), 0);
            app.key(KeyCode::Backspace.into());
            // Said again it is lit too, with no second icon, there and in the chat.
            app.draft.paste(" to use my computer");
            assert_eq!(lit(&mut app).len(), 12 + icon + 15);
            let twice = app.draft.take().text;
            let mut other = working();
            feed(&mut other, "token", json!({ "state": "user", "token": twice }));
            assert_eq!(lit(&mut other).len(), 12 + icon + 15);
            app.draft.paste("try computer use");
            // Sent, it looks the same, and a copy of it is only the words.
            let text = app.draft.take().text;
            feed(&mut app, "token", json!({ "state": "user", "token": text }));
            feed(&mut app, "token", json!({ "state": "notice", "token": "Computer use mentioned\n\n<computer_use>\nx\n</computer_use>" }));
            let rows = seen(&mut app, 100, 30);
            let now = lit(&mut app);
            assert_eq!(now.len(), 2 * (12 + icon), "{rows:#?}");
            later(&mut app);
            assert!(!app.running() && lit(&mut app) == now, "what is over is still");
            let line = app.chat.lines.iter().position(|l| l.line.to_string().contains("try ")).unwrap();
            assert_eq!(crate::copy::Select { from: (line, 0), to: (line, 99) }.text(&app.chat.lines), "try computer use");
        }
    }

    #[test]
    fn a_skill_and_a_file_have_a_box_of_their_own_colour() {
        let mut app = working();
        let boxed = |app: &mut App, style: Style| {
            let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let cells = &term.backend().buffer().content;
            cells.iter().filter(|c| Some(c.fg) == style.fg && Some(c.bg) == style.bg).map(|c| c.symbol()).collect::<String>()
        };
        app.draft.paste("$how and $nope for $5 in ");
        app.draft.chip(crate::composer::Chip::File("src/main.rs".into()));
        assert_eq!(boxed(&mut app, theme::skill(theme::page())), "", "none is known yet");
        let mut how = crate::menu::Item::default();
        how.value = "how".into();
        app.skills = Some(vec![how]);
        seen(&mut app, 100, 30);
        assert_eq!(boxed(&mut app, theme::skill(theme::page())), "$how");
        assert_eq!(boxed(&mut app, theme::file(theme::page())), "@main.rs");
        // Sent, the file is the path that the model reads.
        let sent = app.draft.take();
        app.chips.extend(sent.chips);
        feed(&mut app, "token", json!({ "state": "user", "token": sent.text }));
        feed(&mut app, "token", json!({ "state": "notice", "token": "Loaded the skill how\n\n<skill name=\"how\" dir=\"/s\">\nx\n</skill>" }));
        seen(&mut app, 100, 30);
        assert_eq!(boxed(&mut app, theme::skill(theme::raised())), "$how");
        assert_eq!(boxed(&mut app, theme::file(theme::raised())), "src/main.rs");
        assert_eq!(boxed(&mut app, theme::skill(theme::page())), "how", "and the line under it");
    }

    #[test]
    fn the_goal_command_is_lit_and_no_other() {
        let lit = |app: &mut App, ground: Color| {
            let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let style = theme::goal(ground);
            term.backend().buffer().content.iter().filter(|c| Some(c.fg) == style.fg && Some(c.bg) == style.bg).map(|c| c.symbol()).collect::<String>()
        };
        // The worker's test reads the same file.
        let said: Value = serde_json::from_str(include_str!("../../fixtures/goal.json")).unwrap();
        for case in said["sets"].as_array().unwrap().iter().chain(said["asks"].as_array().unwrap()) {
            let (text, word) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            let mut app = working();
            app.draft.set(text);
            assert_eq!(lit(&mut app, theme::page()), word, "while it is written: {text}");
            app.draft.take();
            app.log.send(text, Vec::new());
            app.log.sent_as("m0");
            assert_eq!(lit(&mut app, theme::page()), word, "while it waits: {text}");
            feed(&mut app, "token", json!({ "state": "user", "token": text }));
            assert_eq!(lit(&mut app, theme::raised()), word, "in the chat: {text}");
        }
        for text in said["is_not"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).chain(["/model x", "/clear"]) {
            let mut app = working();
            app.draft.set(text);
            assert_eq!(lit(&mut app, theme::page()), "", "{text}");
        }
    }

    #[test]
    fn a_selection_that_does_not_copy_stays_until_a_key() {
        let mut app = working();
        setting(&mut app, "copy what");
        assert!(!app.recent.copy && app.menu.is_some(), "the settings stay open");
        app.key(KeyCode::Esc.into());
        seen(&mut app, 100, 30);
        let marked = |app: &mut App| {
            mouse(app, MouseEventKind::Down(MouseButton::Left), 6, 4);
            mouse(app, MouseEventKind::Drag(MouseButton::Left), 12, 4);
            assert!(app.selecting());
            mouse(app, MouseEventKind::Up(MouseButton::Left), 12, 4);
            assert_eq!((app.held.as_deref(), app.selecting()), (Some("Can you"), false));
        };
        // It is still there when more is written under it, and what is typed is not lost.
        marked(&mut app);
        feed(&mut app, "token", json!({ "state": "content", "token": "More of it." }));
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("More of it.")));
        assert!(app.select.is_some());
        app.key(KeyCode::Char('c').into());
        assert_eq!((app.draft.plain().as_deref(), app.select, app.held.is_none()), (Some("c"), None, true));
        // A press somewhere lets go of it too, and so does the text going from under it.
        marked(&mut app);
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 1, 1);
        assert!(app.select.is_none() && app.held.is_none());
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 1, 1);
        marked(&mut app);
        app.held = Some("other words".into());
        seen(&mut app, 100, 30);
        assert_eq!((app.select, app.held.as_deref()), (None, Some("other words")), "the key still has them");
    }

    #[test]
    fn subagents_light_up_in_colours_of_their_own() {
        let mut app = working();
        let cells = |app: &mut App| {
            let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let row = term.backend().buffer().content.chunks(100).find(|row| row.iter().map(|c| c.symbol()).collect::<String>().contains("try")).unwrap().to_vec();
            row.iter().filter(|c| c.modifier.contains(Modifier::BOLD)).map(|c| (c.symbol().to_string(), c.fg)).collect::<Vec<_>>()
        };
        app.draft.paste("try subagents and computer use");
        app.named = Some(Instant::now() - Duration::from_secs(5));
        let lit = cells(&mut app);
        assert_eq!(lit.iter().map(|(c, _)| c.as_str()).collect::<String>().replace(' ', ""), "subagentscomputeruse");
        let green = |c: &Color| matches!(c, Color::Rgb(r, g, b) if g > b && g > r || g > b);
        assert!(lit[..9].iter().all(|(_, c)| green(c)), "{lit:?}");
        app.born -= Duration::from_millis(700);
        assert_ne!(cells(&mut app)[..9], lit[..9], "and they move");
        // What it did is under the message, with the same words in the same colour.
        feed(&mut app, "token", json!({ "state": "user", "token": "try subagents" }));
        feed(&mut app, "token", json!({ "state": "notice", "token": "Subagents mentioned\n\n<subagents>\nx\n</subagents>" }));
        assert!(seen(&mut app, 100, 30).iter().any(|r| r.contains("└") && r.contains("Subagents mentioned")));
    }

    #[test]
    fn subagents_have_a_list_in_the_settings_that_stays_while_it_is_changed() {
        let mut app = working();
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        assert!(!seen(&mut app, 100, 40).iter().any(|r| r.contains("Subagents")), "an older one has none");
        feed(&mut app, "status", json!({ "state": "subagents", "maximum": 4, "use": "balanced" }));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("Subagents") && r.contains("when it helps, maximum 4")), "{rows:#?}");
        // They are under headings, and the version is on a line of its own at the end.
        let order: Vec<usize> = ["Agent", "Model & permissions", "App", "Notifications", "This chat", "Folder", "Version"].iter().map(|w| row_of(&rows, w)).collect();
        assert!(order.is_sorted() && rows[order[6] - 1].is_empty(), "{rows:#?}");
        "subag".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Down.into());
        feed(&mut app, "status", json!({ "state": "subagents", "maximum": 6, "use": "often" }));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("> Recommended maximum   6")), "{rows:#?}");
        app.key(KeyCode::Esc.into());
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> Subagents") && r.contains("often, maximum 6")));
    }

    #[test]
    fn what_subagents_may_do_is_chosen_from_a_list_without_yolo() {
        let mut app = working();
        let says = |chosen: &str, default: &str| json!({ "state": "subagents", "maximum": 4, "use": "often", "models": [], "permission": chosen, "default": default });
        let on = |app: &App| app.menu.as_ref().map(|m| (m.kind, m.chosen().map(|i| i.value.clone()).unwrap_or_default()));
        feed(&mut app, "status", says("", "ask"));
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        app.menu.as_mut().unwrap().select("agents");
        app.key(KeyCode::Enter.into());
        let has = |app: &mut App, said: &str| seen(app, 100, 40).iter().any(|r| r.contains("Permissions") && r.contains(said));
        assert!(has(&mut app, "default (ask)"));
        app.menu.as_mut().unwrap().select("permission");
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Trust, "".into())), "it opens on what is set");
        let values: Vec<_> = app.menu.as_ref().unwrap().items.iter().map(|i| i.value.clone()).collect();
        assert_eq!(values, ["", "ask", "auto", "bypass"]);
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("> default (ask)")));
        app.menu.as_mut().unwrap().select("bypass");
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Agents, "permission".into())), "it goes back to the row it came from");
        feed(&mut app, "status", says("bypass", "ask"));
        assert!(has(&mut app, "bypass"));
        feed(&mut app, "status", says("", "bypass"));
        assert!(has(&mut app, "default (bypass)"));
        // A worker that does not know the setting has no row for it.
        feed(&mut app, "status", json!({ "state": "subagents", "maximum": 4, "use": "often" }));
        assert!(!has(&mut app, ""));
    }

    #[test]
    fn yolo_is_said_in_red_by_the_model_and_no_other_mode_is() {
        for mode in ["ask", "auto", "bypass"] {
            let mut app = working();
            app.still.mode = mode.into();
            assert!(!seen(&mut app, 100, 30).iter().any(|r| r.contains("yolo") || r.contains(&format!("high {mode}"))), "{mode}");
        }
        // The name of the model gets shorter before this goes.
        for (w, h) in [(160, 50), (100, 30), (59, 30), (40, 16), (29, 16)] {
            let mut app = working();
            app.still.mode = "off".into();
            let rows = painted(&mut app, w, h);
            let words: Vec<String> = rows.iter().map(|r| r.iter().map(|(s, ..)| s.as_str()).collect()).collect();
            let y = words.iter().position(|r| r.contains(" yolo ")).unwrap_or_else(|| panic!("{w}x{h} {words:#?}"));
            let x = rows[y].windows(4).position(|c| c.iter().map(|(s, ..)| s.as_str()).eq(["y", "o", "l", "o"])).unwrap();
            assert!(rows[y][x..x + 4].iter().all(|(_, colour, _)| *colour == theme::red()), "{w}x{h}");
            click(&mut app, x as u16, y as u16);
            assert_eq!(app.menu.as_ref().map(|m| m.kind), Some(Kind::Permissions));
        }
    }

    #[test]
    fn a_model_for_subagents_is_added_and_changed_in_the_settings() {
        let mut app = working();
        let says = |models: Value| json!({ "state": "subagents", "maximum": 4, "use": "often", "models": models });
        let deep = json!({ "provider": "ollama", "model": "deepseek", "effort": "high", "for": "search and reading" });
        feed(&mut app, "commands", json!({ "commands": [{ "name": "effort", "description": "", "choices": ["low", "high", "max"] }] }));
        feed(&mut app, "status", says(json!([deep])));
        "/settings".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        "subag".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        app.key(KeyCode::Enter.into());
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("deepseek") && r.contains("high effort, search and reading")), "{rows:#?}");
        // A new one: the provider, then its model, and then the rest of it once the worker has it.
        app.key(KeyCode::Up.into());
        app.key(KeyCode::Enter.into());
        feed(&mut app, "providers", json!({ "active": "ollama", "providers": [{ "name": "ollama" }, { "name": "openai" }] }));
        app.menu.as_mut().unwrap().select("ollama");
        assert!(!app.menu.as_ref().unwrap().sets(), "it is not the chat's own");
        app.key(KeyCode::Enter.into());
        let models = |who: &str| json!({ "provider": who, "models": ["deepseek", "kimi"], "active": "deepseek", "efforts": ["low", "high"] });
        feed(&mut app, "models", models("openai"));
        assert!(!app.menu.as_ref().unwrap().ready, "another provider's list");
        feed(&mut app, "models", models("ollama"));
        app.menu.as_mut().unwrap().select("kimi");
        app.key(KeyCode::Enter.into());
        assert_eq!(app.menu.as_ref().map(|m| (m.kind, m.line, m.ready)), Some((Kind::Listed, Some(1), false)));
        feed(&mut app, "status", says(json!([deep, { "provider": "ollama", "model": "kimi", "effort": "", "for": "" }])));
        let rows = seen(&mut app, 100, 40);
        for said in [["Model", "kimi (ollama)"], ["Effort", "same as the chat"], ["What it is for", "not said"]] {
            assert!(rows.iter().any(|r| said.iter().all(|s| r.contains(s))), "{said:?} in {rows:#?}");
        }
        assert_eq!(app.menu.as_ref().unwrap().chosen().map(|i| i.value.clone()), Some("effort".into()), "what is next for a new one");
        // What it is for can be typed, over what is there already.
        app.menu.as_mut().unwrap().select("for");
        app.key(KeyCode::Enter.into());
        let blank = seen(&mut app, 100, 40);
        assert!(blank.iter().any(|r| r.contains("Leave blank")) && row_of(&blank, "Recommended") < row_of(&blank, "In your own words"), "{blank:#?}");
        "hard sums ".chars().for_each(|c| app.key(KeyCode::Char(c).into()));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("> hard sums ▏")) && !rows.iter().any(|r| r.contains("Leave blank")), "{rows:#?}");
        assert!(rows.iter().any(|r| r.contains("images and charts")), "writing hides nothing");
        // One that is recommended goes in the box after that, and once.
        for _ in 0..2 {
            app.menu.as_mut().unwrap().select("hard coding");
            app.key(KeyCode::Enter.into());
            assert_eq!(app.menu.as_ref().map(|m| (m.kind, m.typed.as_str())), Some((Kind::Work, "hard sums, hard coding")));
        }
        // A long one shows its end.
        app.paste(&format!("{} the end", " word".repeat(40)));
        assert!(seen(&mut app, 100, 40).iter().any(|r| r.contains("the end▏")));
        app.menu.as_mut().unwrap().select("save");
        app.key(KeyCode::Enter.into());
        assert_eq!(app.menu.as_ref().map(|m| m.kind), Some(Kind::Listed));
        app.menu.as_mut().unwrap().select("for");
        app.key(KeyCode::Enter.into());
        // Esc leads back a list at a time, to the row it came from.
        let on = |app: &App| app.menu.as_ref().map(|m| (m.kind, m.chosen().map(|i| i.value.clone()).unwrap_or_default()));
        app.key(KeyCode::Esc.into());
        assert_eq!(on(&app), Some((Kind::Listed, "for".into())));
        app.menu.as_mut().unwrap().select("effort");
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Level, "".into())), "it opens on what is set");
        app.key(KeyCode::Esc.into());
        app.key(KeyCode::Esc.into());
        assert_eq!(on(&app), Some((Kind::Agents, "line.1".into())));
        app.menu.as_mut().unwrap().select("line.0");
        app.key(KeyCode::Enter.into());
        app.menu.as_mut().unwrap().select("for");
        app.key(KeyCode::Enter.into());
        assert_eq!(app.menu.as_ref().unwrap().typed, "search and reading");
        app.key(KeyCode::Esc.into());
        // One that is held down opens the line and does not also remove it.
        app.menu.as_mut().unwrap().select("remove");
        app.took = Some(Instant::now());
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app), Some((Kind::Listed, "remove".into())));
        app.took = None;
        app.key(KeyCode::Enter.into());
        assert_eq!(on(&app).map(|(kind, _)| kind), Some(Kind::Agents));
        // A worker that has no such list has no rows for it.
        feed(&mut app, "status", json!({ "state": "subagents", "maximum": 4, "use": "often" }));
        assert!(!seen(&mut app, 100, 40).iter().any(|r| r.contains("Add a model")));
    }

    /// A chat with a title and these workers.
    fn with_kids(app: &mut App, rows: Value) {
        app.still.title = "Fable".into();
        feed(app, "children", json!({ "children": rows }));
    }

    fn kid(id: &str, title: &str, state: &str) -> Value {
        json!({ "child_id": id, "title": title, "state": state, "secs": 12.0, "ended": 5, "said": "All 12 files are there",
                "doing": { "what": "call", "name": "shell", "args": { "command": "npm test" } } })
    }

    fn from_kid(app: &mut App, id: &str, event: Value) {
        feed(app, "child", json!({ "child_id": id, "event": event }));
    }

    fn press(app: &mut App, code: KeyCode, with: KeyModifiers) {
        app.key(crossterm::event::KeyEvent::new(code, with));
    }

    fn row_of(rows: &[String], what: &str) -> usize {
        rows.iter().position(|row| row.contains(what)).unwrap_or_else(|| panic!("no {what} in\n{}", rows.join("\n")))
    }

    #[test]
    fn how_many_workers_there_are_stands_in_a_box_on_the_edge_of_the_message() {
        let mut app = working();
        let before = seen(&mut app, 100, 30);
        assert!(!before.join("\n").contains("working"));
        with_kids(&mut app, json!([kid("a", "Left", "running"), kid("b", "Right", "waiting_user"), kid("c", "Old", "done")]));
        let rows = seen(&mut app, 100, 30);
        let y = row_of(&rows, "│ 1 needs you · 1 working │");
        let x = rows[y].chars().position(|c| c == '1').unwrap() - 2;
        let at = |y: usize, x: usize| rows[y].chars().nth(x);
        assert_eq!((at(y - 1, x), at(y + 1, x)), (Some('╭'), Some('┴')), "{}", rows.join("\n"));
        // Whatever light is on the box, the line it stands on is one colour from end to end.
        app.hover = Some(Position::new(x as u16 + 3, y as u16));
        for _ in 0..12 {
            app.born -= Duration::from_millis(90);
            let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
            term.draw(|f| draw(f, &mut app)).unwrap();
            let cells = term.backend().buffer();
            let foot: Vec<Color> = (x as u16 - 2..x as u16 + 28).map(|x| cells[(x, y as u16 + 1)].fg).collect();
            assert!(foot.iter().all(|c| *c == foot[0]), "{foot:?}");
        }
        app.hover = None;
        // The same press that opens the board closes it, by the key too.
        click(&mut app, x as u16 + 3, y as u16);
        assert_eq!(app.view, View::Board);
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        assert_eq!(app.view, View::Chat);
        // A window with no room for the box has the words, and one with no workers has neither.
        assert!(seen(&mut app, 56, 16).join("\n").contains("1 needs you"));
        assert!(seen(&mut app, 40, 16).join("\n").contains("1 needs you"));
        with_kids(&mut app, json!([]));
        assert_eq!(row_of(&seen(&mut app, 100, 30), "high"), row_of(&before, "high"));
    }

    #[test]
    fn the_board_says_what_each_is_doing_and_opens_them() {
        let mut app = working();
        let asks = json!({ "id": "q", "kind": "app", "app": "Safari" });
        let mut needs = kid("b", "Right", "waiting_user");
        needs["ask"] = asks;
        let mut mine = kid("m", "Mine", "running");
        mine["priority"] = true.into();
        with_kids(&mut app, json!([kid("a", "Left", "running"), needs, mine, kid("c", "Old", "done")]));
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        let rows = seen(&mut app, 110, 34);
        let order: Vec<usize> = ["Needs you", "Right", "Working", "▲ Fable", "▲ Mine", "Left", "Finished", "Old"].iter().map(|w| row_of(&rows[4..], w)).collect();
        assert!(order.is_sorted(), "{}", rows.join("\n"));
        assert!(rows.iter().any(|r| r.contains("Right") && r.contains("Asking to use Safari") && r.contains("12s")));
        assert!(rows.iter().any(|r| r.contains("Left") && r.contains("Running npm test")));
        assert!(rows.iter().any(|r| r.contains("Old") && r.contains("All 12 files are there") && r.contains(" ago")));
        // What needs somebody is chosen already.
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.view, View::Kid("b".into()));
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.view, View::Board);
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.view, View::Chat, "the first row is the chat itself");
    }

    #[test]
    fn the_finished_ones_open_and_close_again() {
        let mut app = working();
        let old: Vec<Value> = (0..20).map(|n| kid(&format!("k{n}"), &format!("Old {n}."), "done")).collect();
        with_kids(&mut app, json!(old));
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        let listed = |app: &mut App| seen(app, 100, 40).iter().filter(|r| r.contains("Old ")).count();
        let few = listed(&mut app);
        for _ in 0..2 {
            let y = row_of(&seen(&mut app, 100, 40), &format!("+{} finished", 20 - few));
            click(&mut app, 10, y as u16);
            assert_eq!(listed(&mut app), 20);
            let y = row_of(&seen(&mut app, 100, 40), "Show less");
            click(&mut app, 10, y as u16);
            assert_eq!(listed(&mut app), few);
        }
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(listed(&mut app), 20, "the line stays chosen, and Enter opens it too");
    }

    #[test]
    fn a_worker_is_a_chat_like_any_other_and_the_one_behind_it_goes_on() {
        let mut app = working();
        with_kids(&mut app, json!([kid("a", "Left", "running")]));
        app.draft.set("half a thought");
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        app.draft.set("for the board");
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        assert_eq!(app.draft.plain().as_deref(), Some("for the board"));
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        app.kids.at = Pick::Kid("a".into());
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app.loading = true;
        assert!(seen(&mut app, 100, 30).join("\n").contains("Opening..."));

        feed(&mut app, "child", json!({ "child_id": "a", "opened": true }));
        from_kid(&mut app, "a", json!({ "type": "status", "id": "l", "data": { "state": "session", "session_id": "a", "title": "Left", "model": "small" } }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "1", "data": { "state": "user", "token": "Count **them**", "sender": "agent", "running": 65.0, "tokens": 900 } }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "1", "data": { "state": "content", "token": "There are **two**" } }));
        feed(&mut app, "child", json!({ "child_id": "a", "ready": true }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "1", "data": { "state": "content", "status": "running", "token": " so far" } }));
        let rows = seen(&mut app, 100, 30);
        let screen = rows.join("\n");
        assert!(screen.contains("‹ Fable · working / Left · working"), "{screen}");
        assert!(screen.contains("» Count them") && screen.contains("There are two so far") && !screen.contains("**two"), "{screen}");
        assert!(screen.contains("1m 05s") && screen.contains("small") && screen.contains(STOP_OR_BACK), "{screen}");
        assert!(!screen.contains("half a thought") && !screen.contains("look at the codebase"), "{screen}");

        with_kids(&mut app, json!([kid("a", "A name that is much too long for a window as small as this one", "running")]));
        let small = seen(&mut app, 50, 20);
        assert!(small.iter().any(|row| row.ends_with("... · working")));
        // With room for one of the keys it is the way back, and it stays beside what is typed.
        app.draft.set("And the rest?");
        let small = [small, seen(&mut app, 50, 20)].map(|rows| rows.join("\n"));
        assert!(small.iter().all(|screen| screen.contains(BACK) && !screen.contains(STOP_OR_BACK)), "{small:#?}");
        app.draft.clear();
        with_kids(&mut app, json!([kid("a", "Left", "running")]));

        // The chat goes on behind it, and what it asks is not asked here.
        token(&mut app, "content", json!("Meanwhile."));
        feed(&mut app, "permission", json!({ "kind": "permission", "name": "shell", "args": { "command": "rm x" } }));
        std::thread::sleep(cuacode_term::ask::ASK_AFTER);
        app.pump();
        let screen = seen(&mut app, 100, 30).join("\n");
        assert!(app.prompt.is_none() && !screen.contains("rm x") && !screen.contains("Meanwhile") && screen.contains("Fable · needs you"), "{screen}");
        // Another worker is not this one.
        from_kid(&mut app, "z", json!({ "type": "token", "id": "1", "data": { "state": "content", "status": "running", "token": "Elsewhere" } }));
        assert!(!seen(&mut app, 100, 30).join("\n").contains("Elsewhere"));

        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(app.view, View::Board, "going back stops nothing");
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert_ne!(app.pill(), Some(Pill::Stopping), "one too many on the way back");
        assert_eq!((app.view.clone(), app.draft.plain().as_deref()), (View::Chat, Some("half a thought")));
        std::thread::sleep(cuacode_term::ask::ASK_AFTER);
        app.pump();
        let screen = seen(&mut app, 100, 30).join("\n");
        assert!(app.prompt.is_some() && screen.contains("rm x") && screen.contains("Meanwhile"), "{screen}");
    }

    /// The person can see what will be sent before they send it.
    #[test]
    fn what_the_next_message_also_tells_the_agent_is_over_the_message() {
        let mut app = working();
        let mine = |id: &str, title: &str, state: &str| {
            let mut kid = kid(id, title, state);
            (kid["priority"], kid["untold"]) = (true.into(), true.into());
            kid
        };
        let has = |app: &mut App, w: u16, said: &str| seen(app, w, 40).iter().any(|r| r.contains(said));
        with_kids(&mut app, json!([mine("a", "Check installer", "done")]));
        assert!(!has(&mut app, 120, "also tells"), "one that works hears it by itself");
        feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
        app.after = None;
        app.pump();
        assert!(has(&mut app, 120, "Your next message also tells the agent: Check installer finished"));
        assert!(has(&mut app, 60, "Also tells: Check installer finished") && !has(&mut app, 24, "tells"));
        // Beside the warning about the cache, and not over it.
        app.still.cache_ends = crate::when::now() - 5;
        assert!(has(&mut app, 120, "Probable cache miss   Your next message also tells the agent: Check"));
        with_kids(&mut app, json!([mine("a", "Check installer", "done"), mine("b", "Prices", "running"), kid("c", "Left", "running")]));
        assert!(has(&mut app, 140, "also tells the agent: updates from 2 subagents"));
        with_kids(&mut app, json!([kid("a", "Check installer", "done")]));
        assert!(!has(&mut app, 120, "also tells"));
        // Once told, it is a row in the chat like any other update.
        let told = "Prices started\n\n<child_update title=\"Prices\" state=\"running\" started_by=\"user\">\nIts task: look them up\nmore\n</child_update>";
        feed(&mut app, "token", json!({ "state": "notice", "token": told }));
        assert!(has(&mut app, 120, "Prices started  Its task: look them up"));
    }

    /// A finished subagent shows the same warning as the chat, and a click writes `/compact`.
    #[test]
    fn an_old_subagent_warns_of_a_cache_miss_too() {
        let mut app = working();
        with_kids(&mut app, json!([kid("a", "Left", "done")]));
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        app.kids.at = Pick::Kid("a".into());
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        feed(&mut app, "child", json!({ "child_id": "a", "opened": true }));
        let now = crate::when::now();
        from_kid(&mut app, "a", json!({ "type": "status", "id": "a", "data": { "state": "session", "session_id": "a", "title": "Left", "context_used": 250_000, "cache_ends": now - 60, "replied": now - 3600 } }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "a", "data": { "state": "user", "token": "Count them", "sender": "agent" } }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "a", "data": { "state": "content", "token": "There are two" } }));
        from_kid(&mut app, "a", json!({ "type": "token", "id": "a", "data": { "state": "turn_end", "how": "done" } }));
        feed(&mut app, "child", json!({ "child_id": "a", "ready": true }));
        let rows = seen(&mut app, 120, 40);
        let y = row_of(&rows, "250k context · Probable cache miss") as u16;
        click(&mut app, 14, y);
        assert_eq!(app.draft.plain().as_deref(), Some("/compact"));
    }

    #[test]
    fn a_worker_asks_in_its_own_chat_until_somebody_answers() {
        let mut app = working();
        with_kids(&mut app, json!([kid("a", "Left", "waiting_user")]));
        press(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        feed(&mut app, "child", json!({ "child_id": "a", "opened": true }));
        let ask = json!({ "type": "permission", "id": "q1", "data": { "kind": "permission", "name": "shell", "args": { "command": "npm publish" } } });
        from_kid(&mut app, "a", ask);
        feed(&mut app, "child", json!({ "child_id": "a", "ready": true }));
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.prompt.is_some(), "the enter that opened it does not answer it");
        assert!(seen(&mut app, 100, 30).join("\n").contains("npm publish"), "it was opened to be answered");
        from_kid(&mut app, "a", json!({ "type": "status", "id": "other", "data": { "type": "answered" } }));
        assert!(app.prompt.is_some(), "that was another request");
        from_kid(&mut app, "a", json!({ "type": "status", "id": "q1", "data": { "type": "answered" } }));
        assert!(app.prompt.is_none());
    }

    #[test]
    fn what_the_workers_came_back_with_is_a_line_each_that_opens() {
        let mut app = working();
        let told = "2 updates from workers: Left finished, Right failed\n\n<child_update task_id=\"t\" title=\"Left\" state=\"done\">\nAll there.\n\n- **one**\n</child_update>\n\n<child_update title=\"Right\" state=\"failed\">\nNo network\n</child_update>";
        token(&mut app, "notice", json!(told));
        let rows = seen(&mut app, 100, 40);
        assert!(rows.iter().any(|r| r.contains("✓ Left finished  All there.")) && rows.iter().any(|r| r.contains("✗ Right failed  No network")), "{}", rows.join("\n"));
        assert!(!rows.join("\n").contains("child_update"));
        let y = row_of(&rows, "Left finished");
        click(&mut app, 8, y as u16);
        let screen = seen(&mut app, 100, 40).join("\n");
        assert!(screen.contains("one") && !screen.contains("**one"), "{screen}");
    }

    /// The target is 8 ms a frame in a release build, which this is not.
    #[test]
    #[ignore = "a measurement: cargo test --release -p cuacode-clovi -- --ignored --nocapture"]
    fn a_frame_is_drawn_in_time() {
        const SAID: &str = "An answer with **bold** and `code`, long enough to be wrapped once or twice, and a [link](https://example.com/a) in it.\n\n- one thing\n- another `thing`\n\n```rs\nfn main() {}\n```\n\n";
        let mut term = Terminal::new(TestBackend::new(160, 50)).unwrap();
        let mut time = |about: String, app: &mut App, change: &dyn Fn(&mut App)| {
            let mut took = Duration::ZERO;
            for n in 0..21 {
                change(app);
                let from = Instant::now();
                term.draw(|f| draw(f, app)).unwrap();
                // The first lays out what is there, which happens once.
                took += if n > 0 { from.elapsed() } else { Duration::ZERO };
            }
            println!("{about}: {:?} a frame", took / 20);
        };
        let round = |app: &mut App, n: usize| {
            token(app, "thinking", json!(format!("I should look at file {n} first.")));
            call(app, json!({ "action": "read", "path": format!("src/file{n}.rs") }), Some(json!({ "content": "x" })));
            call(app, json!({ "command": format!("cargo test case_{n}") }), Some(json!({ "exit_code": 0, "output": "ok" })));
        };
        for turns in [200, 2000] {
            let mut app = App::new(None);
            for n in 0..turns {
                feed(&mut app, "token", json!({ "state": "user", "token": format!("question {n}") }));
                round(&mut app, n);
                token(&mut app, "content", json!(SAID));
                feed(&mut app, "token", json!({ "state": "done", "token": "done", "status": "done" }));
            }
            app.after = None;
            time(format!("{turns} turns, still"), &mut app, &|_| {});
            let row = app.log.rows.iter().position(|r| matches!(r, Row::Thinking { .. })).unwrap();
            time(format!("{turns} turns, the first step opened or closed"), &mut app, &|app| if !app.open.remove(&row) { app.open.insert(row); });
            time(format!("{turns} turns, all opened or closed"), &mut app, &|app| app.all = !app.all);
        }
        for rounds in [100, 1000] {
            let mut app = App::new(None);
            app.log.say("go", Vec::new());
            for n in 0..rounds {
                round(&mut app, n);
                token(&mut app, "content", json!("Now the next one."));
            }
            time(format!("a turn of {rounds} rounds, writing"), &mut app, &|app| token(app, "content", json!(" word")));
        }
        for kb in [20, 100, 400] {
            let mut app = App::new(None);
            app.log.say("go", Vec::new());
            token(&mut app, "content", json!(SAID.repeat(kb * 1024 / SAID.len())));
            time(format!("an answer of {kb} KB, writing"), &mut app, &|app| token(app, "content", json!(" word")));
        }
        for kb in [20, 100] {
            let mut app = App::new(None);
            app.log.say("go", Vec::new());
            token(&mut app, "thinking", json!(SAID.repeat(kb * 1024 / SAID.len())));
            app.pump();
            app.open.insert(crate::chat::thought_key(app.log.open_row().unwrap()));
            time(format!("an open thought of {kb} KB, writing"), &mut app, &|app| token(app, "thinking", json!(" word")));
        }
        let mut app = App::new(None);
        app.log.say("go", Vec::new());
        token(&mut app, "content", json!(format!("```rs\n{}", "    let one = two(3); // so\n".repeat(700))));
        time("a block of code of 20 KB, writing".into(), &mut app, &|app| token(app, "content", json!(" word")));

        icons::load(&mut Vec::new()).unwrap();
        let mut app = App::new(None);
        app.cell = Some((16, 34));
        let ask = |app: &mut App| feed(app, "token", json!({ "state": "user", "token": "a question" }));
        (0..40).for_each(|_| ask(&mut app));
        seen(&mut app, 160, 50);
        app.strips.out.clear();
        ask(&mut app);
        for _ in 0..12 {
            seen(&mut app, 160, 50);
            std::thread::sleep(crate::app::FRAME);
        }
        println!("the rail, one more message: {} bytes", app.strips.out.len());
    }
}
