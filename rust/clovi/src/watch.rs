//! The window the agent is working in, over the message, while it works in it. How a picture
//! that goes on changing gets into the cells is in `cuacode_term::live`.

use cuacode_term::live::Want;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::app::{App, Hit};

/// How large it is. The key and a press on it go from one to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Size {
    #[default]
    Modest,
    Large,
    Hidden,
}

/// The rows of the chat it always leaves.
const CHAT: u16 = 3;

impl Size {
    pub fn next(self) -> Size {
        match self {
            Size::Modest => Size::Large,
            Size::Large => Size::Hidden,
            Size::Hidden => Size::Modest,
        }
    }

    /// What it is called in the settings and in their file.
    pub fn name(self) -> &'static str {
        match self {
            Size::Modest => "small",
            Size::Large => "large",
            Size::Hidden => "off",
        }
    }

    pub fn of(name: &str) -> Size {
        [Size::Large, Size::Hidden].into_iter().find(|size| size.name() == name).unwrap_or_default()
    }

    /// The most columns and the rows of the picture, in a screen this wide in a window this
    /// high, or nothing where that is too small to see anything in. From the window alone,
    /// so that what is typed or opened does not change it.
    fn room(self, across: u16, height: u16) -> Option<(u16, u16)> {
        let room = match self {
            Size::Modest => ((across / 2).min(48), (height / 4).min(12)),
            Size::Large => (across.saturating_sub(2), height / 2),
            Size::Hidden => return None,
        };
        (room.0 >= 24 && room.1 >= 5).then_some(room)
    }
}

/// The rows it takes of the `free` ones between the header and what is under the chat, once
/// there is a picture. This is also what has the picture read, or not.
pub fn rows(app: &mut App, area: Rect, across: u16, free: u16) -> Option<u16> {
    let file = app.watched().and_then(|screen| screen.file.clone());
    let room = app.size.room(across, area.height).filter(|room| room.1 + 2 + 1 + CHAT <= free);
    let cell = app.cell.or(app.pictures.cell());
    let want = file.zip(room).zip(cell).map(|((file, room), cell)| Want { file, room, cell });
    app.live.watch(want);
    // One that was read for a larger window waits for the next.
    app.live.size().filter(|&(wide, high)| wide <= across && high + 1 + CHAT <= free).map(|(_, high)| high)
}

pub fn draw(buf: &mut Buffer, at: Rect, app: &mut App) {
    let Some(screen) = app.watched() else { return };
    let foot = if app.size == Size::Large { "click to hide" } else { "click to enlarge" };
    let window = screen.window.as_deref().unwrap_or("");
    if let Some(on) = app.live.draw(buf, at, &screen.app, window, foot, app.hover) {
        app.hits.push((on, Hit::Watch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_of_the_window_and_a_small_window_has_none() {
        assert_eq!([Size::Modest, Size::Large, Size::Hidden].map(|s| s.room(96, 40)), [Some((48, 10)), Some((94, 20)), None]);
        assert_eq!([Size::Modest, Size::Large].map(|s| s.room(76, 24)), [Some((38, 6)), Some((74, 12))]);
        assert_eq!(Size::Modest.room(124, 90), Some((48, 12)));
        for (across, height) in [(76, 18), (40, 40), (8, 4), (0, 0)] {
            assert_eq!(Size::Modest.room(across, height), None, "{across}x{height}");
        }
    }
}
