//! A picture that goes on changing: a window somebody is working in, which another program
//! keeps writing to one file.
//!
//! A thread looks at the file and does all of the reading, and there is one only while the
//! picture is on the screen. A new picture is given to the terminal whole under a number
//! nothing shows, and the next frame goes over to that number, so there is never a moment
//! with half of one or none.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, SystemTime};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;

use crate::ink;
use crate::picture::{MARKS, Pixels, fit, forget, framed, fresh, paint, shrink};
use crate::text::{Run, clip_runs};

/// How long there is at least between two looks at the file.
const EVERY: Duration = Duration::from_millis(200);
/// The least columns inside the frame, which is room for what it says.
const LEAST: u16 = 22;

/// What to look at, and at what size.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub file: PathBuf,
    /// The most columns it takes, and the rows. A window of another shape is as high, so
    /// that nothing moves when the agent goes to another one.
    pub room: (u16, u16),
    /// The pixels of a cell.
    pub cell: (u16, u16),
}

type Shot = ((u16, u16), Pixels);

#[derive(Default)]
pub struct Live {
    reader: Option<(Want, Sender<Want>, Receiver<Shot>)>,
    /// The two numbers it goes back and forth between.
    ids: Option<[u32; 2]>,
    /// The number the cells show now, and how many cells.
    shown: Option<(u32, (u16, u16))>,
}

impl Live {
    /// Look at this from now on, or at nothing for now. What was last seen is kept.
    pub fn watch(&mut self, want: Option<Want>) {
        let Some(want) = want else {
            // Its thread ends with the line to it.
            self.reader = None;
            return;
        };
        match &mut self.reader {
            Some((now, ..)) if *now == want => {}
            Some((now, tx, _)) => {
                let _ = tx.send(want.clone());
                *now = want;
            }
            None => {
                // One at a time: a terminal that is stuck would have them pile up here.
                let ((tx, wants), (shots, rx)) = (channel(), sync_channel(1));
                let first = want.clone();
                std::thread::spawn(move || follow(first, &wants, &shots));
                self.reader = Some((want, tx, rx));
            }
        }
    }

    /// There is nothing to watch any more. What the terminal is to be given after the frame
    /// that no longer has it.
    pub fn stop(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.reader = None;
        if let (Some(_), Some(ids)) = (self.shown.take(), self.ids) {
            ids.iter().for_each(|&id| forget(&mut out, id));
        }
        out
    }

    /// Take in the newest picture. What the terminal is to be given before the next frame.
    pub fn arrived(&mut self) -> Option<String> {
        let (want, _, shots) = self.reader.as_ref()?;
        // One that was read before another size was asked for is of no use now.
        let (cells, pixels) = shots.try_iter().filter(|((_, high), _)| *high == want.room.1).last()?;
        let [one, other] = *self.ids.get_or_insert_with(|| {
            let first = fresh(2);
            [first, first + 1]
        });
        let id = if self.shown.is_some_and(|(id, _)| id == one) { other } else { one };
        let mut out = Vec::new();
        // The one before the one that is on the screen, which can have had another size.
        forget(&mut out, id);
        pixels.send(&mut out, id, cells);
        self.shown = Some((id, cells));
        String::from_utf8(out).ok()
    }

    /// The columns and rows it takes with its frame, once there is a picture to show.
    pub fn size(&self) -> Option<(u16, u16)> {
        self.reader.as_ref()?;
        self.shown.map(|(_, (wide, high))| (wide.max(LEAST) + 2, high + 2))
    }

    /// Draw it at the left of `over`, which has the room. Returns where it can be pressed.
    pub fn draw(&self, buf: &mut Buffer, over: Rect, app: &str, window: &str, foot: &str, pointer: Option<Position>) -> Option<Rect> {
        let ((wide, high), (id, cells)) = (self.size()?, self.shown?);
        let at = Rect { width: wide, height: high, ..over };
        let on = pointer.is_some_and(|p| at.contains(p));
        let (edge, quiet) = if on { (ink::dim(), ink::dim()) } else { (ink::rule(), ink::quiet()) };
        let said = |text: String, colour| (text, Style::new().fg(colour)) as Run;
        let mut head = vec![said(app.to_string(), ink::text())];
        // A title can have more lines than one, and there is one row for it.
        let window = window.split_whitespace().collect::<Vec<_>>().join(" ");
        if !window.is_empty() && window != app {
            head.push(said(format!("  {window}"), ink::quiet()));
        }
        // The bar takes three columns from it.
        let head = clip_runs(&head, usize::from(wide - 2 - 4));
        paint(buf, at, framed(id, cells, wide - 2, head, Vec::new(), vec![said(foot.to_string(), quiet)], edge));
        Some(at)
    }
}

/// The thread: whenever the file is another one than was read last, read it.
fn follow(mut want: Want, wants: &Receiver<Want>, shots: &SyncSender<Shot>) {
    let mut seen = None;
    loop {
        let version = version(&want.file);
        if version.is_some() && version != seen {
            seen = version;
            // One that cannot be read is left out, and the last good one stays.
            let shot = std::panic::catch_unwind(|| shoot(&want)).ok().flatten();
            if shot.is_some_and(|shot| shots.send(shot).is_err()) {
                return;
            }
        }
        match wants.recv_timeout(EVERY) {
            // The last of them: a terminal being resized asks for many.
            Ok(next) => (want, seen) = (wants.try_iter().last().unwrap_or(next), None),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn version(file: &Path) -> Option<(SystemTime, u64)> {
    let about = fs::metadata(file).ok()?;
    Some((about.modified().ok()?, about.len()))
}

fn shoot(want: &Want) -> Option<Shot> {
    let bytes = fs::read(&want.file).ok()?;
    // The start of a JPEG can be read too, and is gray below. These two are only at its end.
    if bytes.starts_with(&[0xff, 0xd8]) && !bytes.windows(2).any(|pair| pair == [0xff, 0xd9]) {
        return None;
    }
    // More columns than there are marks for could not be told apart.
    let room = (want.room.0.min(MARKS), want.room.1);
    shrink(&bytes, |size| (fit(size, room, want.cell, f64::INFINITY).0, room.1), want.cell, false)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use image::{ImageFormat, RgbImage};

    use super::*;
    use crate::picture::{holder, number};

    /// Replace the file the way the helper does it, by a new one with its name.
    fn put(file: &Path, wide: u32, high: u32) {
        let next = file.with_extension("next");
        RgbImage::new(wide, high).save_with_format(&next, ImageFormat::Jpeg).unwrap();
        fs::rename(next, file).unwrap();
    }

    fn arrive(live: &mut Live) -> Option<String> {
        let since = Instant::now();
        loop {
            let got = live.arrived();
            if got.is_some() || since.elapsed() > Duration::from_secs(20) {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_new_picture_is_sent_under_the_number_that_is_not_on_the_screen() {
        let file = std::env::temp_dir().join(format!("cuacode-live-{}.jpg", std::process::id()));
        let _ = fs::remove_file(&file);
        let want = |rows| Some(Want { file: file.clone(), room: (48, rows), cell: (10, 20) });
        let over = Rect::new(0, 0, 80, 30);
        let mut live = Live::default();
        let shows = |live: &Live| {
            let mut buf = Buffer::empty(over);
            let at = live.draw(&mut buf, over, "Safari", "Start", "", None)?;
            let cell = buf.content.iter().find(|c| c.symbol() == holder(0, 0))?;
            Some((live.shown?.0, at.width, at.height)).filter(|&(id, ..)| cell.style().fg == number(id).fg)
        };
        live.watch(want(10));
        std::thread::sleep(Duration::from_millis(50));
        assert!(live.arrived().is_none() && shows(&live).is_none(), "there is no file yet");
        put(&file, 900, 600);
        let sent = arrive(&mut live).unwrap();
        let (first, wide, high) = shows(&live).unwrap();
        assert!(sent.contains(&format!("a=T,U=1,f=32,o=z,s=300,v=200,i={first},c=30,r=10,")));
        assert_eq!((wide, high), (32, 12));
        // A window of another shape is as high.
        put(&file, 300, 600);
        let sent = arrive(&mut live).unwrap();
        let (second, wide, high) = shows(&live).unwrap();
        assert!(second != first && sent.contains(&format!("i={second},")) && !sent.contains(&format!("i={first},")));
        assert_eq!((wide, high), (LEAST + 2, 12));
        // The same file for more room is read again, and one that did not change is not.
        live.watch(want(20));
        assert!(arrive(&mut live).unwrap().contains(",r=20,"));
        assert_eq!(shows(&live).unwrap().0, first);
        std::thread::sleep(2 * EVERY);
        assert!(live.arrived().is_none());
        // Out of sight it is kept and nobody reads, and it is there again at once.
        live.watch(None);
        assert!(shows(&live).is_none() && live.reader.is_none());
        live.watch(want(20));
        assert!(shows(&live).is_some());
        // One smaller than its cells is sent as it is, in a page of their shape.
        put(&file, 60, 40);
        let mut sent = arrive(&mut live).unwrap();
        if !sent.contains(",s=60,v=50,") {
            // The one that was there when it began to look again.
            sent = arrive(&mut live).unwrap();
        }
        assert!(sent.contains(",s=60,v=50,") && sent.contains(",c=48,r=20,"));
        // One that is broken leaves the last good one.
        fs::write(&file, "no picture").unwrap();
        std::thread::sleep(2 * EVERY);
        while live.arrived().is_some() {}
        assert!(shows(&live).is_some());
        let gone = String::from_utf8(live.stop()).unwrap();
        assert!(gone.contains(&format!("i={first}")) && gone.contains(&format!("i={second}")) && shows(&live).is_none());
        assert!(live.stop().is_empty());
        let _ = fs::remove_file(&file);
    }

    /// What a terminal has been given and not told to forget: the cells and the pixels of each number.
    #[derive(Default)]
    struct Given(std::collections::HashMap<u32, ((u16, u16), Vec<u8>)>);

    impl Given {
        fn take(&mut self, out: &str) {
            let mut open: Option<(u32, (u16, u16), usize, String)> = None;
            for part in out.split_terminator("\u{1b}\\") {
                let part = part.strip_prefix("\u{1b}_G").expect("nothing but pictures");
                let (keys, data) = part.split_once(';').unwrap_or((part, ""));
                let key = |name: &str| keys.split(',').find_map(|k| k.strip_prefix(name)?.strip_prefix('='));
                let count = |name: &str| key(name).unwrap().parse::<usize>().unwrap();
                match key("a") {
                    Some("d") => drop(self.0.remove(&(count("i") as u32))),
                    Some("T") => {
                        assert!(open.is_none(), "one inside another");
                        open = Some((count("i") as u32, (count("c") as u16, count("r") as u16), count("s") * count("v") * 4, String::new()));
                    }
                    _ => {}
                }
                if let Some((.., all)) = &mut open {
                    all.push_str(data);
                }
                if key("m") == Some("0") {
                    let (id, cells, size, all) = open.take().unwrap();
                    let packed = cuacode::attach::Shown::from(&cuacode::attach::Image { name: String::new(), b64: all.into() }).bytes().unwrap();
                    let pixels = miniz_oxide::inflate::decompress_to_vec_zlib(&packed).unwrap();
                    assert_eq!(pixels.len(), size);
                    self.0.insert(id, (cells, pixels));
                }
            }
            assert!(open.is_none(), "a picture without its end");
        }
    }

    /// The helper writes as fast as it can, now and then something broken or nothing at all,
    /// while the size changes. What the cells show is always whole and at the terminal, which
    /// never has more than two.
    #[test]
    fn a_file_that_changes_all_the_time_is_never_shown_half() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let file = std::env::temp_dir().join(format!("cuacode-busy-{}.jpg", std::process::id()));
        let over = Rect::new(0, 0, 80, 30);
        let done = AtomicBool::new(false);
        let (mut live, mut given, mut came, mut numbers) = (Live::default(), Given::default(), 0, std::collections::HashSet::new());
        let since = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut out = std::io::Cursor::new(Vec::new());
                RgbImage::from_pixel(700, 450, image::Rgb([200; 3])).write_to(&mut out, ImageFormat::Jpeg).unwrap();
                let whole = out.into_inner();
                let next = file.with_extension("next");
                for n in 0usize.. {
                    // By the time as well, or what fails below is never heard of.
                    if done.load(Ordering::Relaxed) || since.elapsed() > Duration::from_secs(8) {
                        break;
                    }
                    match n % 7 {
                        3 => drop(fs::remove_file(&file)),
                        5 => fs::write(&file, &whole[..n * 397 % whole.len()]).unwrap(),
                        _ => {
                            // Longer each time, as a picture of something else is.
                            fs::write(&next, [&whole[..], &vec![0; n % 50]].concat()).unwrap();
                            fs::rename(&next, &file).unwrap();
                        }
                    }
                    std::thread::sleep(Duration::from_millis(3));
                }
            });
            for n in 0.. {
                if since.elapsed() > Duration::from_secs(4) {
                    break;
                }
                let rows = [10, 20][n / 100 % 2];
                live.watch((n % 97 > 3).then(|| Want { file: file.clone(), room: (48, rows), cell: (10, 20) }));
                if let Some(out) = live.arrived() {
                    came += 1;
                    given.take(&out);
                }
                let mut buf = Buffer::empty(over);
                if live.draw(&mut buf, over, "Safari", "Start", "", None).is_some() {
                    let (id, cells) = live.shown.unwrap();
                    numbers.insert(id);
                    let (at, pixels) = &given.0[&id];
                    assert_eq!(*at, cells);
                    assert!(pixels.chunks(4).filter(|p| p[3] == 255).all(|p| p[0].abs_diff(200) < 4));
                    assert_eq!(buf.content.iter().filter(|c| c.symbol().starts_with('\u{10eeee}') && c.fg == number(id).fg.unwrap()).count(), usize::from(cells.0 * cells.1));
                }
                assert!(given.0.len() <= 2);
                std::thread::sleep(Duration::from_millis(5));
            }
            done.store(true, Ordering::Relaxed);
        });
        given.take(&String::from_utf8(live.stop()).unwrap());
        println!("{came} pictures under {} numbers", numbers.len());
        assert!(came >= 5 && numbers.len() == 2 && given.0.is_empty());
        let _ = fs::remove_file(&file);
        let _ = fs::remove_file(file.with_extension("next"));
    }

    /// Nobody takes them while the terminal is stuck. After that the newest is soon there.
    #[test]
    fn pictures_do_not_pile_up() {
        let file = std::env::temp_dir().join(format!("cuacode-stuck-{}.jpg", std::process::id()));
        let mut live = Live::default();
        live.watch(Some(Want { file: file.clone(), room: (48, 10), cell: (10, 20) }));
        for wide in 1..=8 {
            put(&file, 50 * wide, 200);
            std::thread::sleep(EVERY + EVERY / 4);
        }
        let mut came = 0;
        for _ in 0..80 {
            came += live.reader.as_ref().unwrap().2.try_iter().inspect(|(cells, _)| live.shown = Some((0, *cells))).count();
            std::thread::sleep(EVERY / 20);
        }
        assert_eq!((came, live.shown), (3, Some((0, (40, 10)))));
        let _ = fs::remove_file(&file);
    }
}
