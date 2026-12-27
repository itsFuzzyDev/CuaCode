//! The rail: a mark for every message you sent, at the right of the chat.
//!
//! Where the terminal shows pictures the marks are drawn in pixels, closer together than
//! its rows are, and elsewhere they are characters, one to a row. They move the same way.

use std::ops::Range;
use std::time::{Duration, Instant};

/// How far apart two marks are, in rows, where they are not held to rows.
const GAP: f32 = 0.72;
/// The columns of a mark at rest, of one whose message or answer is on the screen too, and
/// of the one that is being read.
const REST: f32 = 3.0;
const SEEN: f32 = 4.0;
pub const FULL: f32 = 5.0;
/// How long a mark takes to go most of the way to where it is going.
const EASE: f32 = 0.07;

/// One mark as it is now: the middle of it in rows from the top of the chat, and how many
/// columns of it there are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub at: f32,
    pub wide: f32,
}

impl Mark {
    /// How far it is from resting, 0, to being the one that is read, 1.
    pub fn lit(&self) -> f32 {
        ((self.wide - REST) / (FULL - REST)).clamp(0.0, 1.0)
    }
}

/// The marks, and what the pointer can be on: a row, with one mark on it or two.
#[derive(Default)]
pub struct Rail {
    pub marks: Vec<Mark>,
    /// The row of the chat each of these is at, and the messages it stands for.
    pub rows: Vec<(u16, (usize, usize))>,
    pub moving: bool,
    /// How far down everything still is from a mark having come in under it.
    slide: f32,
    asks: usize,
    seen: Option<Instant>,
}

impl Rail {
    /// Move everything on to `now`. `view` is the messages on the screen, and `over` the
    /// row the pointer is on.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, asks: usize, height: usize, fine: bool, current: Option<usize>, view: Range<usize>, over: Option<usize>, now: Instant) {
        let gap = if fine { GAP } else { 1.0 };
        let shared = marks(asks, (((height as f32 - 1.0) / gap) as usize + 1).min(asks * height));
        let (n, was) = (shared.len(), self.marks.len());
        // One more message is worth showing come in. A whole other chat is not.
        let grew = n == was + 1 && asks == self.asks + 1 && was > 0;
        let past = self.seen.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let along = 1.0 - (-past.as_secs_f32() / EASE).exp();
        self.slide = if grew { gap } else { self.slide * (1.0 - along) };
        if self.slide < 0.02 || !fine {
            self.slide = 0.0;
        }
        let home = |k: usize| height as f32 - 0.5 - (n - 1 - k) as f32 * gap;
        self.rows.clear();
        for (k, &(from, until)) in shared.iter().enumerate() {
            let row = home(k).max(0.0) as u16;
            match self.rows.last_mut() {
                Some((at, all)) if *at == row => all.1 = until,
                _ => self.rows.push((row, (from, until))),
            }
        }
        let under = over.and_then(|n| self.rows.get(n)).map(|&(_, messages)| messages);
        let snap = !grew && n != was;
        self.marks.resize(n, Mark { at: 0.0, wide: 0.0 });
        self.moving = self.slide > 0.0;
        for (k, mark) in self.marks.iter_mut().enumerate() {
            let (from, until) = shared[k];
            let here = current.is_some_and(|c| (from..until).contains(&c));
            // Those beside the pointer lean the same way, less the further off they are.
            let off = under.map(|(first, last)| if until <= first { first - until + 1 } else { from.saturating_sub(last - 1) });
            let swell = off.map_or(0.0, |off| [1.4, 0.8, 0.35].get(off * n / asks.max(1)).copied().unwrap_or(0.0));
            let seen = from < view.end && view.start < until;
            let to = if here { FULL } else if seen { SEEN + swell * 0.5 } else { REST + swell };
            mark.wide = if snap { to } else { mark.wide + (to - mark.wide) * along };
            if (to - mark.wide).abs() < 0.03 {
                mark.wide = to;
            }
            self.moving |= mark.wide != to;
            mark.at = home(k) + self.slide;
        }
        (self.asks, self.seen) = (asks, Some(now));
    }
}

/// Share `asks` messages out over `rows` marks, each mark a range of neighbours. One
/// each while there is room.
pub fn marks(asks: usize, rows: usize) -> Vec<(usize, usize)> {
    let n = asks.min(rows);
    (0..n).map(|i| (i * asks / n, (i + 1) * asks / n)).collect()
}

/// Which message the view is at: the last one starting in its top third or above. At the
/// bottom of the chat that is the newest, wherever it starts.
pub fn current(starts: &[usize], top: usize, height: usize, bottom: bool) -> Option<usize> {
    if bottom {
        return starts.len().checked_sub(1);
    }
    Some(starts.iter().rposition(|&at| at <= top + height / 3).unwrap_or(0)).filter(|_| !starts.is_empty())
}

/// The messages with any of themselves or of what was answered in view. The blank row
/// before the next one is neither, and nor is the edge a message starts with.
pub fn in_view(starts: &[usize], lines: usize, top: usize, height: usize) -> Range<usize> {
    let end = |n: usize| starts.get(n + 1).map_or(lines, |next| next - 1);
    let first = (0..starts.len()).find(|&n| end(n) > top).unwrap_or(starts.len());
    first..starts.partition_point(|&at| at + 1 < top + height).max(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_has_exactly_one_mark() {
        assert_eq!(marks(0, 10), []);
        assert_eq!(marks(3, 10), [(0, 1), (1, 2), (2, 3)]);
        for (asks, rows) in [(30, 7), (300, 41), (8, 7)] {
            let all = marks(asks, rows);
            assert_eq!(all.len(), rows);
            assert_eq!((all[0].0, all[rows - 1].1), (0, asks));
            assert!(all.windows(2).all(|w| w[0].1 == w[1].0 && w[0].0 < w[0].1));
        }
    }

    #[test]
    fn marks_come_in_grow_and_settle_and_every_message_can_be_pointed_at() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for fine in [false, true] {
            let mut rail = Rail::default();
            rail.step(4, 20, fine, Some(3), 3..4, None, at(0));
            assert_eq!(rail.marks.iter().map(|m| m.wide).collect::<Vec<_>>(), [REST, REST, REST, FULL], "a chat that is opened is not played in");
            assert!(!rail.moving);
            rail.step(5, 20, fine, Some(4), 4..5, None, at(40));
            assert!(rail.moving && rail.marks[4].wide < 1.0 + FULL / 2.0 && rail.marks[3].wide > 4.0);
            (2..60).for_each(|n| rail.step(5, 20, fine, Some(4), 4..5, None, at(n * 40)));
            assert_eq!((rail.moving, rail.marks[3].wide, rail.marks[4]), (false, REST, Mark { at: 19.5, wide: FULL }));
            let near = rail.marks[4].at - rail.marks[3].at;
            assert!((near - if fine { GAP } else { 1.0 }).abs() < 0.001);
            // The one pointed at, then its neighbours, then nothing.
            (60..90).for_each(|n| rail.step(5, 20, fine, Some(4), 4..5, Some(0), at(n * 40)));
            assert!(rail.marks[0].wide > REST + 1.0 && rail.marks[1].wide >= rail.marks[2].wide, "{:?}", rail.marks);
            // Those on the screen with the one being read are between it and the rest.
            (90..120).for_each(|n| rail.step(5, 20, fine, Some(1), 1..4, None, at(n * 40)));
            assert_eq!(rail.marks.iter().map(|m| m.wide).collect::<Vec<_>>(), [REST, FULL, SEEN, SEEN, REST]);
        }
        for (asks, height) in [(1, 1), (3, 30), (40, 30), (41, 30), (300, 7), (0, 5)] {
            for fine in [false, true] {
                let mut rail = Rail::default();
                rail.step(asks, height, fine, None, 0..0, None, start);
                let covered: Vec<usize> = rail.rows.iter().flat_map(|&(_, (from, until))| from..until).collect();
                assert_eq!(covered, (0..asks).collect::<Vec<_>>(), "{asks} {height}");
                assert!(rail.rows.windows(2).all(|w| w[0].0 < w[1].0) && rail.rows.iter().all(|r| (r.0 as usize) < height));
                assert!(rail.marks.iter().all(|m| m.at >= 0.0));
            }
        }
    }

    #[test]
    fn a_message_is_in_view_while_any_of_it_or_its_answer_is() {
        let starts = [0, 20, 40];
        assert_eq!(in_view(&starts, 60, 0, 60), 0..3);
        assert_eq!(in_view(&starts, 60, 0, 21), 0..1, "only the edge of the second");
        assert_eq!(in_view(&starts, 60, 18, 4), 0..2);
        assert_eq!(in_view(&starts, 60, 19, 4), 1..2, "only the blank row after the first");
        assert_eq!(in_view(&starts, 60, 25, 5), 1..2);
        assert_eq!(in_view(&[], 0, 0, 30), 0..0);
    }

    #[test]
    fn the_current_message_is_the_one_being_read() {
        let starts = [0, 20, 40];
        assert_eq!(current(&starts, 0, 30, false), Some(0));
        assert_eq!(current(&starts, 10, 30, false), Some(1));
        assert_eq!(current(&starts, 21, 30, false), Some(1));
        assert_eq!(current(&starts, 21, 30, true), Some(2), "the newest, at the bottom");
        assert_eq!(current(&[], 0, 30, true), None);
    }
}
