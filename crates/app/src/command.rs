//! The command: it asks the program that runs, or starts one and asks that.

use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, absolute};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use foresheet_instance::{Ask, Home, NoAnswer, NoHome, Target, ask};

use crate::steps::Steps;
use crate::{Failure, Line, Way, complain, program};

/// The word by which a command starts the program that has the windows. Not for people, so the usage does not have it.
pub(crate) const LISTEN: &str = "--listen";

/// How long the program that runs may take to say that it is there. Somebody waits for a file meanwhile, and a program that is only busy
/// answers in some milliseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// The same for one that was started just now: its fonts and its files may still be on a slow disk.
const TO_START: Duration = Duration::from_secs(15);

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
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].into_iter().find_map(env::var_os);
    let question = Ask {
        targets,
        new_window: line.new_window,
        waits: line.waits,
        token: token.map(OsString::into_vec).unwrap_or_default(),
    };

    let mut started: Option<Child> = None;
    let until = Instant::now().checked_add(TO_START);
    loop {
        let patience = if started.is_some() { TO_START } else { PATIENCE };
        match ask(&home, &question, patience) {
            Ok(asked) if line.waits => {
                return asked
                    .wait()
                    .map_err(|_lost| "Foresheet ended before the file was closed".into());
            }
            Ok(_) => return Ok(()),
            Err(NoAnswer::Refused(why)) => return Err(why.into()),
            Err(NoAnswer::Lost(_)) => return Err("Foresheet ended while it opened this".into()),
            Err(NoAnswer::TooMuch) => return Err("too many files at once".into()),
            Err(NoAnswer::Frozen) => {
                complain(&"foresheet: the one that runs does not answer, so this is another");
                break;
            }
            Err(NoAnswer::NoProgram) => {}
        }
        match &mut started {
            None => started = Some(start()?),
            Some(child) => {
                // It has failed. Whatever the reason is, this program meets it too, and can say it.
                if child.try_wait()?.is_some_and(|status| !status.success()) {
                    break;
                }
            }
        }
        if until.is_none_or(|until| Instant::now() > until) {
            break;
        }
        sleep(LOOK);
    }
    program::alone(question.targets, None)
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
