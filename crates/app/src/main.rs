//! Foresheet, a text editor (docs/plan.md).
//!
//! `foresheet FILE` only asks the program that has the windows to show it, and starts one if there is none (section 4 of the plan). Without
//! a place where they could meet, it is that program itself.

mod carets;
mod changed;
mod colors;
mod command;
mod dropped;
mod file;
mod hosts;
mod indent;
mod look;
mod memory;
mod pane;
mod program;
mod remembered;
mod steps;
mod window;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::ExitCode;

use paranoid_ui::take_line;
use steps::Steps;

const USAGE: &str = "\
usage: foresheet [--new-window] [--wait] [--] [FILE[:LINE[:COLUMN]]...]
  Edits files, each in a tab of the window that was used last. One that is not there yet is made
  when it is saved. Without any, a new text is begun, or the window that is open comes forward.
  --new-window   in a window of their own
  --wait         ends when all of them were closed, and not before; with an error if Foresheet
                 ended otherwise. For programs that have a text edited, as git
  --alone        in a program of its own, which others do not share
  --until-shown  alone, and ends once the text is on the screen, and prints when each step until then
                 was done: the time of day in microseconds since 1970, and the step
  --notices      prints the licences of the grammars that colour code";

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
        // Nobody could close what was not opened.
        (!line.files.is_empty() || !line.waits).then_some(line)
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
    } else if words.next_if(|word| word == "--embedded").is_some() {
        // Before there is a thread, or a program that this one starts would have the line too.
        match take_line() {
            Ok(Some(line)) => program::embedded(line),
            Ok(None) => Err("--embedded is for programs that show this one in their window".into()),
            Err(why) => Err(why.into()),
        }
    } else if words.next_if(|word| word == "--hosts-find-us").is_some() {
        hosts::find_us()
    } else if words.next_if(|word| word == "--help").is_some() {
        drop(writeln!(io::stdout(), "{USAGE}"));
        Ok(())
    } else if words.next_if(|word| word == "--notices").is_some() {
        drop(writeln!(io::stdout(), "{}", foresheet_colors::NOTICES));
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
