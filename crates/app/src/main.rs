//! Foresheet, a text editor. So far it shows files, in tabs, and cannot change them (docs/plan.md, M0 and M1).
//!
//! `foresheet FILE` only asks the program that has the windows to show it, and starts one if there is none (section 4 of the plan). Without
//! a place where they could meet, it is that program itself.

mod command;
mod program;
mod steps;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::ExitCode;

use steps::Steps;

const USAGE: &str = "\
usage: foresheet [--new-window] [--wait] [--] FILE[:LINE[:COLUMN]]...
  Shows files, each in a tab of the window that was used last. They cannot be changed yet.
  --new-window   in a window of their own
  --wait         ends when all of them were closed, and not before; with an error if Foresheet
                 ended otherwise. For programs that have a text edited, as git
  --alone        in a program of its own, which others do not share
  --until-shown  alone, and ends once the text is on the screen, and prints when each step until then
                 was done: the time of day in microseconds since 1970, and the step";

pub(crate) type Failure = Box<dyn std::error::Error>;

/// What the command line says.
#[derive(Debug, Default)]
struct Line {
    files: Vec<OsString>,
    new_window: bool,
    waits: bool,
    way: Way,
}

/// Which program shows the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Way {
    /// The one that has all windows.
    #[default]
    Shared,
    /// This one.
    Alone,
    /// This one, which ends once they are on the screen.
    UntilShown,
}

impl Line {
    fn read(words: impl Iterator<Item = OsString>) -> Option<Self> {
        let mut line = Self::default();
        let mut only_files = false;
        for word in words {
            match word.to_str() {
                _ if only_files => line.files.push(word),
                Some("--") => only_files = true,
                Some("--new-window") => line.new_window = true,
                Some("--wait") => line.waits = true,
                Some("--alone") => line.way = Way::Alone,
                Some("--until-shown") => line.way = Way::UntilShown,
                _ if word.as_encoded_bytes().starts_with(b"-") => return None,
                _ => line.files.push(word),
            }
        }
        (!line.files.is_empty()).then_some(line)
    }
}

/// To where errors go. If that is closed too, the exit status still tells.
pub(crate) fn complain(what: &dyn std::fmt::Display) {
    drop(writeln!(io::stderr(), "{what}"));
}

fn main() -> ExitCode {
    let mut steps = Steps::default();
    steps.done("started");
    let mut words = env::args_os().skip(1).peekable();
    let done = if words.next_if(|word| word == command::LISTEN).is_some() {
        program::listen()
    } else if words.next_if(|word| word == "--help").is_some() {
        drop(writeln!(io::stdout(), "{USAGE}"));
        Ok(())
    } else if let Some(line) = Line::read(words) {
        command::run(&line, steps)
    } else {
        complain(&USAGE);
        return ExitCode::from(2);
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            for line in why.to_string().lines() {
                complain(&format!("foresheet: {line}"));
            }
            ExitCode::FAILURE
        }
    }
}
