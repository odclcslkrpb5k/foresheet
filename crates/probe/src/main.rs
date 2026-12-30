//! Measures editors from outside, as a user meets them: from starting the program until its text is on the screen, and from a
//! key until something moves. It knows nothing of how they work, so all are measured alike.
//!
//! A program is started once to see how its window looks when it is done. In each run after that the clock stops when the screen
//! looks so again. The clock is read when a picture of the screen has arrived, so each time is late by up to
//! one picture, some milliseconds, for every program alike.

mod screen;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use screen::{Picture, Screen};

const USAGE: &str = "\
usage: foresheet-probe open RUNS TITLE -- NAME COMMAND [ARGUMENT...] [-- NAME COMMAND...]...
       foresheet-probe keys COUNT TITLE -- NAME COMMAND [ARGUMENT...] [-- NAME COMMAND...]...
  Each program has to open a window with TITLE in its title, a file's name say.
  open  first a window with nothing in it, which is what the window manager alone takes; then
        the time until the window looks as it does at rest, the programs taking turns; `window` is
        the median until there was one
  keys  the time from pressing x until the window changes. It types into what it opened";

/// Longer than an editor takes to come up, on a slow machine too.
const PATIENCE: Duration = Duration::from_secs(20);

/// When a window that has come up is taken to be at rest.
const REST: Duration = Duration::from_millis(2500);

/// After a program was ended: many pictures of a compositor.
const AFTERWARDS: Duration = Duration::from_millis(200);

/// Between two keys. No multiple of a caret's blinking or a screen's refresh, so that they meet at every point of both.
const BETWEEN_KEYS: Duration = Duration::from_millis(173);

type Failure = Box<dyn std::error::Error>;

/// A program that is measured.
struct Editor {
    name: String,
    command: Vec<OsString>,
    times: Vec<Duration>,
    /// Until there was a window, which is mostly the window manager's doing.
    windows: Vec<Duration>,
}

/// One that runs, and is ended with this.
struct Running<'s> {
    child: Child,
    screen: &'s Screen,
    window: Option<u32>,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        // An editor may have handed the file on to another process of its own, which the window tells.
        if let Some(window) = self.window {
            drop(self.screen.end_owner(window));
        }
        drop(self.child.kill());
        drop(self.child.wait());
        // Until its picture has left the screen, or the next one could be taken for done at once.
        sleep(AFTERWARDS);
    }
}

impl<'s> Running<'s> {
    fn start(editor: &Editor, screen: &'s Screen) -> Result<Self, Failure> {
        screen.forget_windows()?;
        let (program, words) = editor.command.split_first().ok_or(USAGE)?;
        let child = Command::new(program)
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|why| format!("{}: {why}", editor.name))?;
        Ok(Self { child, screen, window: None })
    }

    fn window(&mut self, title: &str) -> Result<u32, Failure> {
        let window = wait_for("a window of that title", || self.screen.window(title))?;
        self.window = Some(window);
        Ok(window)
    }
}

fn wait_for<T>(
    what: &str,
    mut ready: impl FnMut() -> Result<Option<T>, Failure>,
) -> Result<T, Failure> {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if let Some(value) = ready()? {
            return Ok(value);
        }
        // Short beside what is measured, and enough to leave the program a processor.
        sleep(Duration::from_micros(300));
    }
    Err(format!("waited {} s for {what}", PATIENCE.as_secs()).into())
}

/// How it looks once it is done.
fn at_rest(editor: &Editor, title: &str, screen: &Screen) -> Result<Picture, Failure> {
    let mut running = Running::start(editor, screen)?;
    let window = running.window(title)?;
    sleep(REST);
    screen.picture(window)?.ok_or_else(|| "its window is gone".into())
}

fn time_to_open(
    editor: &Editor,
    title: &str,
    screen: &Screen,
    rest: &Picture,
) -> Result<(Duration, Duration), Failure> {
    let start = Instant::now();
    let mut running = Running::start(editor, screen)?;
    let window = running.window(title)?;
    let window_there = start.elapsed();
    let done = wait_for("the window to look as before", || {
        let picture = screen.picture(window)?;
        Ok(picture.is_some_and(|picture| picture.is_like(rest)).then(|| start.elapsed()))
    })?;
    Ok((window_there, done))
}

fn open(
    editors: &mut [Editor],
    runs: usize,
    title: &str,
    screen: &Screen,
) -> Result<Vec<Duration>, Failure> {
    let rests: Result<Vec<_>, _> =
        editors.iter().map(|editor| at_rest(editor, title, screen)).collect();
    let rests = rests?;
    let mut bare = Vec::new();
    for run in 0..runs {
        bare.push(screen.bare_window()?);
        sleep(AFTERWARDS);
        let mut turns: Vec<_> = editors.iter_mut().zip(&rests).collect();
        // There and back, so that none is always after the same other.
        if run % 2 == 1 {
            turns.reverse();
        }
        for (editor, rest) in turns {
            let (window, time) = time_to_open(editor, title, screen, rest)
                .map_err(|why| format!("{}: {why}", editor.name))?;
            editor.windows.push(window);
            editor.times.push(time);
        }
    }
    Ok(bare)
}

fn keys(editor: &mut Editor, count: usize, title: &str, screen: &Screen) -> Result<(), Failure> {
    let mut running = Running::start(editor, screen)?;
    let window = running.window(title)?;
    sleep(REST);
    for _ in 0..count {
        // Or it would type into something of the user's.
        if !screen.has_keyboard(window)? {
            return Err("its window has lost the keyboard: nothing more is typed".into());
        }
        let before = screen.picture(window)?.ok_or("its window is gone")?;
        let start = Instant::now();
        screen.type_x()?;
        let time = wait_for("a change after a key", || {
            let now = screen.picture(window)?.ok_or("its window is gone")?;
            Ok((now != before).then(|| start.elapsed()))
        })?;
        editor.times.push(time);
        sleep(BETWEEN_KEYS);
    }
    Ok(())
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// The time that so many percent of all are not above.
fn percentile(sorted: &[Duration], percent: usize) -> Option<Duration> {
    let rank = sorted.len().saturating_mul(percent).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied()
}

fn report(editors: &mut [Editor]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let head = ["count", "window", "least", "median", "p95"];
    writeln!(out, "{:<16}{}", "ms", head.map(|name| format!("{name:>9}")).concat())?;
    for editor in editors {
        editor.times.sort_unstable();
        editor.windows.sort_unstable();
        // Keys open no window.
        let of = |times: &[Duration], percent| {
            let time = percentile(times, percent);
            time.map_or_else(|| "-".into(), |time| format!("{:.1}", milliseconds(time)))
        };
        let [least, median, high] = [0, 50, 95].map(|percent| of(&editor.times, percent));
        let row = [editor.times.len().to_string(), of(&editor.windows, 50), least, median, high];
        writeln!(out, "{:<16}{}", editor.name, row.map(|cell| format!("{cell:>9}")).concat())?;
    }
    Ok(())
}

fn measure(words: &[OsString]) -> Result<(), Failure> {
    let mut groups = words.split(|word| word == "--");
    let [what, count, title] = groups.next().unwrap_or_default() else {
        return Err(USAGE.into());
    };
    let count: usize = count.to_str().and_then(|count| count.parse().ok()).ok_or(USAGE)?;
    let title = title.to_str().ok_or(USAGE)?;
    let editors: Option<Vec<_>> = groups
        .map(|group| {
            let (name, command) = group.split_first()?;
            let (name, command) = (name.to_string_lossy().into_owned(), command.to_vec());
            (!command.is_empty()).then_some(Editor {
                name,
                command,
                times: Vec::new(),
                windows: Vec::new(),
            })
        })
        .collect();
    let mut editors = editors.filter(|editors| !editors.is_empty()).ok_or(USAGE)?;
    let screen = Screen::new()?;
    if what == "open" {
        let windows = open(&mut editors, count, title, &screen)?;
        let name = "(bare window)".to_owned();
        let bare = Editor { name, command: Vec::new(), times: windows.clone(), windows };
        editors.insert(0, bare);
    } else if what == "keys" {
        for editor in &mut editors {
            keys(editor, count, title, &screen).map_err(|why| format!("{}: {why}", editor.name))?;
        }
    } else {
        return Err(USAGE.into());
    }
    Ok(report(&mut editors)?)
}

fn main() -> ExitCode {
    match measure(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            // If that is closed too, the exit status still tells.
            drop(writeln!(io::stderr(), "{why}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentile_is_one_of_the_times() {
        let times: Vec<_> = (1..=20).map(Duration::from_millis).collect();
        for (percent, wanted) in [(0, 1), (50, 10), (95, 19), (100, 20)] {
            assert_eq!(percentile(&times, percent), Some(Duration::from_millis(wanted)));
        }
        assert_eq!(percentile(&times[..1], 95), Some(Duration::from_millis(1)));
        assert_eq!(percentile(&[], 50), None);
    }
}
