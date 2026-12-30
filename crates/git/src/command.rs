//! Starts git, in the one way that is allowed.
//!
//! Tried on git 2.43 (docs/plan.md, section 6), with a repository whose configuration names programs: `cat-file --filters` ran a filter, `check-ignore` and
//! `ls-files` ran `core.fsmonitor`, and in one that says it is a partial clone with an object missing even `cat-file blob` ran whatever
//! was to fetch it. A pipe in the place of `.gitattributes` held git for ever.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, Signal, kill_process_group};

/// How long one question may take. It is some milliseconds; a repository on a slow disk may need more.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) enum Failed {
    /// It ended with an error: mostly its way to say no.
    Said(#[expect(dead_code, reason = "for whoever looks at it with Debug")] Option<i32>),
    /// It printed more than was wanted.
    TooMuch,
    TooLong,
    Io(io::Error),
}

impl From<io::Error> for Failed {
    fn from(why: io::Error) -> Self {
        Self::Io(why)
    }
}

/// A git that runs, and is ended with this, with all that it has started: a fetch goes on when only git is ended.
struct Running {
    child: Child,
    is_over: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Until it is waited for, nobody else can have its number.
        if !self.is_over {
            let id = i32::try_from(self.child.id()).ok().and_then(Pid::from_raw);
            if let Some(id) = id {
                match kill_process_group(id, Signal::KILL) {
                    Ok(()) | Err(_) => {}
                }
            }
            drop(self.child.wait());
        }
    }
}

/// What git prints, at most so many bytes, asked in this folder.
pub(crate) fn git<S: AsRef<OsStr>>(
    folder: &Path,
    words: impl IntoIterator<Item = S>,
    most: usize,
) -> Result<Vec<u8>, Failed> {
    let mut command = Command::new("git");
    // Nothing of ours, such as the `GIT_DIR` of whoever started us, and then what is needed.
    command.env_clear();
    for name in ["PATH", "HOME", "XDG_CONFIG_HOME"] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("LC_ALL", "C")
        // Either of these keeps it from fetching what is missing, by a program that the repository names. An old git may not know the first.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        // It would write the index to make itself quicker.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(["--no-pager", "-c", "core.fsmonitor=false", "-c", "core.bigFileThreshold=16m"])
        .args(words)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let until = Instant::now().checked_add(PATIENCE).ok_or(Failed::TooLong)?;
    let mut running = Running { child: command.spawn()?, is_over: false };
    let printed = running.child.stdout.take().map(OwnedFd::from).ok_or(Failed::TooLong)?;
    let printed = read(printed, most, until)?;
    // It has closed its end, so this is a matter of microseconds.
    loop {
        if let Some(status) = running.child.try_wait()? {
            running.is_over = true;
            return if status.success() { Ok(printed) } else { Err(Failed::Said(status.code())) };
        }
        if Instant::now() > until {
            return Err(Failed::TooLong);
        }
        thread::sleep(Duration::from_micros(200));
    }
}

fn read(from: OwnedFd, most: usize, until: Instant) -> Result<Vec<u8>, Failed> {
    let mut from = File::from(from);
    let mut all = Vec::new();
    let mut part = vec![0; 1 << 16];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let left = Timespec::try_from(left).map_err(|_too_far| Failed::TooLong)?;
        match poll(&mut [PollFd::new(&from, PollFlags::IN)], Some(&left)) {
            Ok(0) => return Err(Failed::TooLong),
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(why) => return Err(Failed::Io(why.into())),
        }
        let more = from.read(&mut part)?;
        if more == 0 {
            return Ok(all);
        }
        if all.len().saturating_add(more) > most {
            return Err(Failed::TooMuch);
        }
        all.extend(part.get(..more).unwrap_or_default());
    }
}
