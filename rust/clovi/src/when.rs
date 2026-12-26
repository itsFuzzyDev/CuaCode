//! The time of day, on the clock of the machine this screen is on.

/// How long a time says enough without its date, on the same day.
const FRESH: i64 = 8 * 3600;
const DAY: i64 = 24 * 3600;

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// How a date is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Date {
    #[default]
    MonthDay,
    DayMonth,
    /// `26/12`, and the other way round.
    DaySlash,
    MonthSlash,
    Iso,
}

/// How times are written on this screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// `16:32` and not `4:32 PM`.
    pub full: bool,
    pub date: Date,
}

/// What the settings can be, by the names they are kept under. The first follows the system.
pub const HOURS: [&str; 3] = ["auto", "12h", "24h"];
pub const DATES: [&str; 6] = ["auto", "day month", "month day", "day/month", "month/day", "year-month-day"];

impl Style {
    /// The style for two settings. One that is not known is as good as none.
    pub fn of(hours: &str, date: &str, system: Style) -> Style {
        Style {
            full: match hours {
                "12h" => false,
                "24h" => true,
                _ => system.full,
            },
            date: match date {
                "day month" => Date::DayMonth,
                "month day" => Date::MonthDay,
                "day/month" => Date::DaySlash,
                "month/day" => Date::MonthSlash,
                "year-month-day" => Date::Iso,
                _ => system.date,
            },
        }
    }

    pub fn time(self, hour: i32, minute: i32) -> String {
        if self.full {
            return format!("{hour:02}:{minute:02}");
        }
        format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
    }

    /// A day, its month from 1, with its year where that has to be said.
    pub fn day(self, year: i64, month: usize, day: i64, dated: bool) -> String {
        let name = month_name(month);
        match (self.date, dated) {
            (Date::MonthDay, false) => format!("{name} {day}"),
            (Date::MonthDay, true) => format!("{name} {day} {year}"),
            (Date::DayMonth, false) => format!("{day} {name}"),
            (Date::DayMonth, true) => format!("{day} {name} {year}"),
            (Date::DaySlash, false) => format!("{day}/{month}"),
            (Date::DaySlash, true) => format!("{day}/{month}/{year}"),
            (Date::MonthSlash, false) => format!("{month}/{day}"),
            (Date::MonthSlash, true) => format!("{month}/{day}/{year}"),
            (Date::Iso, _) => format!("{year}-{month:02}-{day:02}"),
        }
    }

    /// The same for a day long ago, where the month is enough if it has a name.
    pub fn long_ago(self, year: i64, month: usize, day: i64) -> String {
        match self.date {
            Date::MonthDay | Date::DayMonth => format!("{} {year}", month_name(month)),
            _ => self.day(year, month, day, true),
        }
    }

    /// This moment in this style, its time and its date, for the lists they are chosen from.
    pub fn sample(self) -> (String, String) {
        let Some(tm) = local(now()) else { return Default::default() };
        (self.time(tm.tm_hour, tm.tm_min), self.day(i64::from(tm.tm_year) + 1900, tm.tm_mon as usize + 1, tm.tm_mday.into(), false))
    }
}

fn month_name(month: usize) -> &'static str {
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][month.clamp(1, 12) - 1]
}

/// What the system this screen is on is set to. Asked once.
pub fn system() -> Style {
    static SYSTEM: std::sync::OnceLock<Style> = std::sync::OnceLock::new();
    *SYSTEM.get_or_init(|| asked().unwrap_or_default())
}

/// The region and the clock from the system settings.
#[cfg(target_os = "macos")]
fn asked() -> Option<Style> {
    use std::ffi::{CStr, c_char, c_void};
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyCurrent() -> *const c_void;
        fn CFStringCreateWithCString(with: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
        fn CFDateFormatterCreateDateFormatFromTemplate(with: *const c_void, template: *const c_void, options: usize, locale: *const c_void) -> *const c_void;
        fn CFStringGetCString(text: *const c_void, into: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(what: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    // The system's own pattern for what is asked for: `H` or `h a`, `d MMM` or `MMM d`.
    let pattern = |template: &CStr| {
        let mut into = [0 as c_char; 64];
        // SAFETY: what is made here is checked before it is used and given back once, and
        // the text is written into a buffer of the size that is handed over.
        unsafe {
            let (locale, asked) = (CFLocaleCopyCurrent(), CFStringCreateWithCString(std::ptr::null(), template.as_ptr(), UTF8));
            let made = if locale.is_null() || asked.is_null() { std::ptr::null() } else { CFDateFormatterCreateDateFormatFromTemplate(std::ptr::null(), asked, 0, locale) };
            let ok = !made.is_null() && CFStringGetCString(made, into.as_mut_ptr(), into.len() as isize, UTF8) != 0;
            [locale, asked, made].into_iter().filter(|p| !p.is_null()).for_each(|p| CFRelease(p));
            ok.then(|| CStr::from_ptr(into.as_ptr()).to_string_lossy().into_owned())
        }
    };
    let (time, date) = (pattern(c"j")?, pattern(c"dMMM")?);
    Some(Style { full: time.contains(['H', 'k']), date: if date.find('d') < date.find('M') { Date::DayMonth } else { Date::MonthDay } })
}

/// What `LC_TIME` says.
#[cfg(target_os = "linux")]
fn asked() -> Option<Style> {
    // SAFETY: the locale is checked before it is used, both texts are copied while it is
    // there, and it is given back once.
    let (time, date) = unsafe {
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        if locale.is_null() {
            return None;
        }
        let read = |item| std::ffi::CStr::from_ptr(libc::nl_langinfo_l(item, locale)).to_string_lossy().into_owned();
        let said = (read(libc::T_FMT), read(libc::D_FMT));
        libc::freelocale(locale);
        said
    };
    let day = date.find("%d").or(date.find("%e"));
    let first = day.is_some_and(|day| date.find("%m").or(date.find("%b")).is_none_or(|month| day < month));
    Some(Style { full: !["%I", "%l", "%r", "%p"].iter().any(|p| time.contains(p)), date: if first { Date::DayMonth } else { Date::MonthDay } })
}

/// The region from the settings.
#[cfg(windows)]
fn asked() -> Option<Style> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(name: *const u16, what: u32, into: *mut u16, size: i32) -> i32;
    }
    let read = |what: u32| {
        let mut into = [0u16; 8];
        // SAFETY: no name is the person's own region, and the size is the buffer's.
        let wrote = unsafe { GetLocaleInfoEx(std::ptr::null(), what, into.as_mut_ptr(), into.len() as i32) };
        (wrote > 0).then_some(into[0])
    };
    // LOCALE_ITIME is 1 for 24 hours, and LOCALE_IDATE is 1 for the day before the month.
    let (time, date) = (read(0x23)?, read(0x21)?);
    let one = u16::from(b'1');
    Some(Style { full: time == one, date: if date == one { Date::DayMonth } else { Date::MonthDay } })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn asked() -> Option<Style> {
    None
}

/// When something was, read at `now`: `4:32 PM`, and `Dec 19, 4:32 PM` once that was
/// another day or hours ago. With the first comes when it turns into the second. Nothing
/// when the system cannot say.
pub fn said(at: i64, now: i64, style: Style) -> Option<(String, Option<i64>)> {
    Some(told(at, now, &local(at)?, &local(now)?, style))
}

fn told(at: i64, now: i64, then: &libc::tm, today: &libc::tm, style: Style) -> (String, Option<i64>) {
    let time = style.time(then.tm_hour, then.tm_min);
    if (then.tm_year, then.tm_yday) == (today.tm_year, today.tm_yday) && now - at < FRESH {
        let midnight = at + DAY - i64::from((then.tm_hour * 60 + then.tm_min) * 60 + then.tm_sec);
        // Later than now even on the day the clocks change, when midnight is an hour off.
        return (time, Some(midnight.min(at + FRESH).max(now + 60)));
    }
    let day = style.day(i64::from(then.tm_year) + 1900, then.tm_mon as usize + 1, then.tm_mday.into(), then.tm_year != today.tm_year);
    (format!("{day}, {time}"), None)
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
            let (said, until) = told(at, now, &then, &today, Style::default());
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

    #[test]
    fn a_time_is_written_the_way_that_was_chosen() {
        let system = Style { full: true, date: Date::DayMonth };
        let ((at, then), (now, today)) = (moment(359, 16, 5), moment(365, 9, 0));
        let read = |hours: &str, date: &str| told(at, now, &then, &today, Style::of(hours, date, system)).0;
        assert_eq!(read("auto", "auto"), "26 Dec 2025, 16:05");
        assert_eq!(read("12h", "month day"), "Dec 26 2025, 4:05 PM");
        assert_eq!(read("24h", "day/month"), "26/12/2025, 16:05");
        assert_eq!(read("", "month/day"), "12/26/2025, 16:05");
        assert_eq!(read("what", "year-month-day"), "2025-12-26, 16:05");
        assert_eq!(Style::default().time(0, 5), "12:05 AM");
        assert_eq!(system.time(0, 5), "00:05");
        // Every name that can be chosen is one that is known.
        let known: std::collections::HashSet<String> = DATES[1..].iter().map(|d| Style::of("", d, system).day(2025, 12, 26, true)).collect();
        assert_eq!(known.len(), 5);
        assert!(asked().is_some(), "this system can say");
    }
}
