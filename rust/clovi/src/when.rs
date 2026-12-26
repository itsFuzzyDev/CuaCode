//! The time of day, on the clock of the machine this screen is on.

/// Seconds since 1970 as `4:32 PM`, or nothing when the system cannot say.
pub fn clock(at: i64) -> Option<String> {
    let at = at as libc::time_t;
    // SAFETY: `tm` is plain numbers and a pointer nothing here reads, so zeroed is one, and
    // both calls only fill in the one they are handed.
    let (tm, ok) = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        let ok = !libc::localtime_r(&at, &mut tm).is_null();
        #[cfg(windows)]
        let ok = libc::localtime_s(&mut tm, &at) == 0;
        (tm, ok)
    };
    ok.then(|| said(tm.tm_hour, tm.tm_min))
}

fn said(hour: i32, minute: i32) -> String {
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_and_midnight_are_twelve() {
        let all = [(0, 5), (9, 0), (11, 59), (12, 0), (16, 32), (23, 1)].map(|(h, m)| said(h, m));
        assert_eq!(all, ["12:05 AM", "9:00 AM", "11:59 AM", "12:00 PM", "4:32 PM", "11:01 PM"]);
    }
}
