//! What to say about a prompt the provider keeps for a while. The worker guesses until when,
//! from how long the earlier ones lasted, and only for a chat long enough to matter.

/// How long before the end it is worth a word.
const SOON: i64 = 120;
const HOUR: i64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cache {
    /// It probably ends in this many minutes.
    Ends(i64),
    /// It probably has. All of the chat is processed again next, compacted or not, which
    /// makes this the cheap moment to compact it.
    Gone,
    /// The last reply was this many hours ago, so it has whoever the provider is.
    Stale(i64),
}

impl Cache {
    pub fn is_missed(self) -> bool {
        !matches!(self, Cache::Ends(_))
    }
}

/// How it is at `now`, with the seconds until that changes. `ends` is 0 where nobody can say,
/// and `replied` where the chat is a short one. All are seconds since 1970.
pub fn at(ends: i64, replied: i64, now: i64) -> (Option<Cache>, Option<i64>) {
    let age = now - replied;
    // Overnight is enough where it is known to be gone long before. Nobody keeps one for a day
    // without being asked to.
    let old = if ends > 0 { 12 * HOUR } else { 24 * HOUR };
    if replied > 0 && age >= old && ends <= now {
        return (Some(Cache::Stale(age / HOUR)), Some(HOUR - age % HOUR));
    }
    let until_old = (replied > 0).then(|| (old - age).max(1));
    match ends - now {
        _ if ends <= 0 => (None, until_old),
        ..=0 => (Some(Cache::Gone), until_old),
        left if left > SOON => (None, Some(left - SOON)),
        left => (Some(Cache::Ends((left + 59) / 60)), Some((left - 1) % 60 + 1)),
    }
}

/// `14 hours ago`, `3 days ago`.
pub fn ago(hours: i64) -> String {
    if hours < 48 { format!("{hours} hours ago") } else { format!("{} days ago", hours / 24) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_silent_then_counts_down_and_then_is_gone() {
        let at = |ends, now| super::at(ends, 0, now);
        assert_eq!(at(0, 1000), (None, None));
        assert_eq!(at(1300, 1000), (None, Some(180)));
        assert_eq!(at(1120, 1000), (Some(Cache::Ends(2)), Some(60)));
        assert_eq!(at(1060, 1000), (Some(Cache::Ends(1)), Some(60)));
        assert_eq!(at(1001, 1000), (Some(Cache::Ends(1)), Some(1)));
        assert_eq!(at(1000, 1000), (Some(Cache::Gone), None));
        assert_eq!(at(1000, 90_000), (Some(Cache::Gone), None));
    }

    #[test]
    fn an_old_chat_is_stale_whoever_the_provider_is() {
        let start = 1_000_000;
        let known = |hours: i64| at(start + 300, start, start + hours * HOUR);
        assert_eq!(known(11), (Some(Cache::Gone), Some(HOUR)));
        assert_eq!(known(12), (Some(Cache::Stale(12)), Some(HOUR)));
        let unknown = |hours: i64| at(0, start, start + hours * HOUR).0;
        assert_eq!([unknown(1), unknown(23), unknown(24)], [None, None, Some(Cache::Stale(24))]);
        // One that is kept for longer than that is not stale before its time.
        assert_eq!(at(start + 30 * HOUR, start, start + 20 * HOUR).0, None);
        assert_eq!([ago(14), ago(47), ago(48), ago(80)], ["14 hours ago", "47 hours ago", "2 days ago", "3 days ago"]);
    }
}
