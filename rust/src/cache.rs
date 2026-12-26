//! What to say about a prompt the provider keeps for a while. The worker guesses until when,
//! from how long the earlier ones lasted, and only for a chat long enough to matter.

/// How long before the end it is worth a word.
const SOON: i64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cache {
    /// It probably ends in this many minutes.
    Ends(i64),
    /// It probably has. All of the chat is sent again next, compacted or not, which makes
    /// this the cheap moment to compact it.
    Gone,
}

/// How it is at `now`, both in seconds since 1970, with the seconds until that changes. `ends`
/// is 0 where nobody can say.
pub fn at(ends: i64, now: i64) -> (Option<Cache>, Option<i64>) {
    match ends - now {
        _ if ends <= 0 => (None, None),
        ..=0 => (Some(Cache::Gone), None),
        left if left > SOON => (None, Some(left - SOON)),
        left => (Some(Cache::Ends((left + 59) / 60)), Some((left - 1) % 60 + 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_silent_then_counts_down_and_then_is_gone() {
        assert_eq!(at(0, 1000), (None, None));
        assert_eq!(at(1300, 1000), (None, Some(180)));
        assert_eq!(at(1120, 1000), (Some(Cache::Ends(2)), Some(60)));
        assert_eq!(at(1060, 1000), (Some(Cache::Ends(1)), Some(60)));
        assert_eq!(at(1001, 1000), (Some(Cache::Ends(1)), Some(1)));
        assert_eq!(at(1000, 1000), (Some(Cache::Gone), None));
        assert_eq!(at(1000, 90_000), (Some(Cache::Gone), None));
    }
}
