//! The time of day, on the clock of the machine this screen is on.

/// How long a time says enough without its date, on the same day.
const FRESH: i64 = 8 * 3600;
const DAY: i64 = 24 * 3600;

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// When something was, read at `now`: `4:32 PM`, and `Dec 19, 4:32 PM` once that was
/// another day or hours ago. With the first comes when it turns into the second. Nothing
/// when the system cannot say.
pub fn said(at: i64, now: i64) -> Option<(String, Option<i64>)> {
    Some(told(at, now, &local(at)?, &local(now)?))
}

fn told(at: i64, now: i64, then: &libc::tm, today: &libc::tm) -> (String, Option<i64>) {
    let half = if then.tm_hour < 12 { "AM" } else { "PM" };
    let time = format!("{}:{:02} {half}", (then.tm_hour + 11) % 12 + 1, then.tm_min);
    if (then.tm_year, then.tm_yday) == (today.tm_year, today.tm_yday) && now - at < FRESH {
        let midnight = at + DAY - i64::from((then.tm_hour * 60 + then.tm_min) * 60 + then.tm_sec);
        // Later than now even on the day the clocks change, when midnight is an hour off.
        return (time, Some(midnight.min(at + FRESH).max(now + 60)));
    }
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][then.tm_mon.clamp(0, 11) as usize];
    let year = if then.tm_year == today.tm_year { String::new() } else { format!(" {}", then.tm_year + 1900) };
    (format!("{month} {}{year}, {time}", then.tm_mday), None)
}

fn local(at: i64) -> Option<libc::tm> {
    let at = at as libc::time_t;
    // SAFETY: `tm` is plain numbers and a pointer nothing here reads, so zeroed is one, and
    // both calls only fill in the one they are handed.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        let ok = !libc::localtime_r(&at, &mut tm).is_null();
        #[cfg(windows)]
        let ok = libc::localtime_s(&mut tm, &at) == 0;
        ok.then_some(tm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A moment of 2025, by its day of the year from 0, on a clock that is never changed.
    fn moment(day: i32, hour: i32, minute: i32) -> (i64, libc::tm) {
        // SAFETY: as in `local`.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        (tm.tm_year, tm.tm_yday, tm.tm_hour, tm.tm_min) = (125 + day / 365, day % 365, hour, minute);
        // The last days of the year are all this asks for.
        (tm.tm_mon, tm.tm_mday) = if day < 365 { (11, day - 333) } else { (0, day - 364) };
        (i64::from((day * 24 + hour) * 60 + minute) * 60, tm)
    }

    #[test]
    fn a_time_gets_its_date_on_another_day_or_after_eight_hours() {
        let read = |a: (i32, i32, i32), b: (i32, i32, i32)| {
            let ((at, then), (now, today)) = (moment(a.0, a.1, a.2), moment(b.0, b.1, b.2));
            let (said, until) = told(at, now, &then, &today);
            (said, until.map(|t| (t - at) / 60))
        };
        assert_eq!(read((359, 9, 0), (359, 9, 1)), ("9:00 AM".into(), Some(480)));
        assert_eq!(read((359, 9, 0), (359, 16, 59)), ("9:00 AM".into(), Some(480)));
        assert_eq!(read((359, 9, 0), (359, 17, 0)), ("Dec 26, 9:00 AM".into(), None));
        assert_eq!(read((359, 23, 50), (359, 23, 55)), ("11:50 PM".into(), Some(10)));
        assert_eq!(read((359, 23, 50), (360, 0, 0)), ("Dec 26, 11:50 PM".into(), None));
        assert_eq!(read((364, 12, 0), (365, 0, 5)), ("Dec 31 2025, 12:00 PM".into(), None));
        assert_eq!(read((365, 0, 5), (365, 0, 6)), ("12:05 AM".into(), Some(480)));
    }
}
