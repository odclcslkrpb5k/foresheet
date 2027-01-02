//! The command: it asks the program that runs, or starts one and asks that.

use std::env;
use std::ffi::OsStr;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::{Path, absolute};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use foresheet_instance::{Ask, Home, NoAnswer, NoHome, Target, ask, hand};
use paranoid_ui::given_token;

use crate::steps::Steps;
use crate::{Failure, Line, Way, complain, program};

/// The word by which a command starts the program that has the windows. Not for people, so the usage does not have it.
pub(crate) const LISTEN: &str = "--listen";

/// How long the program that runs may take to say that it is there. Somebody waits for a file meanwhile, and a program that is only busy
/// answers in some milliseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// The same for one that was started just now: its fonts and its files may still be on a slow disk.
const TO_START: Duration = Duration::from_secs(15);

/// And for a host that waits.
const TO_START_IN_HOST: Duration = Duration::from_secs(8);

/// Between two looks whether it listens already.
const LOOK: Duration = Duration::from_micros(500);

/// Names below which a program finds its own open files. To the program that runs they are others.
const OWN_FILES: [&str; 4] = ["/dev/fd", "/dev/stdin", "/proc/self", "/proc/thread-self"];

pub(crate) fn run(line: &Line, steps: Steps) -> Result<(), Failure> {
    let targets: Result<Vec<_>, _> = line.files.iter().map(|word| target(word)).collect();
    let targets = targets?;
    if line.way == Way::UntilShown {
        return program::alone(targets, Some(steps));
    }
    if line.way == Way::Alone {
        return program::alone(targets, None);
    }
    let display = env::var_os("DISPLAY").unwrap_or_default();
    let home = match Home::new(env::var_os("XDG_RUNTIME_DIR").as_deref(), &display) {
        Ok(home) => home,
        Err(why) => {
            // The command then lasts as long as its window, which is not what one expects of it.
            if !matches!(why, NoHome::Root) {
                complain(&format!("foresheet: this is a program of its own: {why}"));
            }
            return program::alone(targets, None);
        }
    };
    let question = Ask {
        targets,
        new_window: line.new_window,
        waits: line.waits,
        token: given_token().unwrap_or_default().into_bytes(),
    };
    match reach(TO_START, |patience| ask(&home, &question, patience))? {
        Ok(asked) if line.waits => {
            asked.wait().map_err(|_lost| "Foresheet ended before the file was closed".into())
        }
        Ok(_) => Ok(()),
        Err(NoAnswer::Refused(why)) => Err(why.into()),
        Err(NoAnswer::Lost(_)) => Err("Foresheet ended while it opened this".into()),
        Err(NoAnswer::TooMuch) => Err("too many files at once".into()),
        Err(NoAnswer::Frozen) => {
            complain(&"foresheet: the one that runs does not answer, so this is another");
            program::alone(question.targets, None)
        }
        Err(NoAnswer::NoProgram) => program::alone(question.targets, None),
    }
}

/// Hands the line that a host gave to the program that has all windows, so that a file has one place. If that cannot be, this one serves it.
pub(crate) fn embedded(line: OwnedFd) -> Result<(), Failure> {
    let display = env::var_os("DISPLAY").unwrap_or_default();
    let Ok(home) = Home::new(env::var_os("XDG_RUNTIME_DIR").as_deref(), &display) else {
        return program::embedded(line);
    };
    // A host ends a program of which it hears nothing for 20 s.
    match reach(TO_START_IN_HOST, |patience| hand(&home, line.as_fd(), patience))? {
        Ok(()) => Ok(()),
        // It has had the line, and with its end the host has heard of it.
        Err(NoAnswer::Lost(_)) => Err("Foresheet ended while it opened this".into()),
        // An older one that runs refuses, as it knows nothing of lines.
        Err(NoAnswer::Refused(_) | NoAnswer::TooMuch | NoAnswer::Frozen | NoAnswer::NoProgram) => {
            program::embedded(line)
        }
    }
}

/// Asks the program that runs, or starts one and asks that, for so long. `NoProgram` if none came of it.
fn reach<T>(
    to_start: Duration,
    mut ask: impl FnMut(Duration) -> Result<T, NoAnswer>,
) -> Result<Result<T, NoAnswer>, Failure> {
    let mut started: Option<Child> = None;
    let until = Instant::now().checked_add(to_start);
    loop {
        let patience = if started.is_some() { to_start } else { PATIENCE };
        let answer = ask(patience);
        if !matches!(answer, Err(NoAnswer::NoProgram)) {
            return Ok(answer);
        }
        match &mut started {
            None => started = Some(start()?),
            Some(child) => {
                // It has failed. Whatever the reason is, this program meets it too, and can say it.
                if child.try_wait()?.is_some_and(|status| !status.success()) {
                    return Ok(answer);
                }
            }
        }
        if until.is_none_or(|until| Instant::now() > until) {
            return Ok(answer);
        }
        sleep(LOOK);
    }
}

/// Starts the program that has the windows. It outlives this command, and has nothing of whoever gave it: no terminal, no folder that could
/// not be unmounted, and nothing of git's, by whose variables it would take one repository for another.
fn start() -> Result<Child, Failure> {
    let mut command = Command::new(env::current_exe()?);
    command.arg(LISTEN).current_dir("/");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(name);
        }
    }
    Ok(command.spawn()?)
}

/// What a word of the command line means, with the whole path: the program that runs is in another folder.
fn target(word: &OsStr) -> Result<Target, Failure> {
    let target = Target::read(word, |path| path.symlink_metadata().is_ok());
    let path = absolute(&target.path)?;
    if OWN_FILES.iter().any(|own| path.starts_with(Path::new(own))) {
        return Err(format!("{}: only files that have a name can be opened", path.display()).into());
    }
    Ok(Target { path, ..target })
}
