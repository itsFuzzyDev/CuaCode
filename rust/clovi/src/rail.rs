//! The rail: a mark for every message you sent, at the right of the chat.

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
    fn the_current_message_is_the_one_being_read() {
        let starts = [0, 20, 40];
        assert_eq!(current(&starts, 0, 30, false), Some(0));
        assert_eq!(current(&starts, 10, 30, false), Some(1));
        assert_eq!(current(&starts, 21, 30, false), Some(1));
        assert_eq!(current(&starts, 21, 30, true), Some(2), "the newest, at the bottom");
        assert_eq!(current(&[], 0, 30, true), None);
    }
}
