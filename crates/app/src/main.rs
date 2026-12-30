//! Foresheet, a text editor. So far it only shows one file: enough to measure how soon that is on the screen
//! (docs/plan.md, M0).

use std::env;
use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use foresheet_instance::Target;
use paranoid_ui::{
    App, Editor, Family, FrameNews, Options, Program, Size, UiError, Window, WindowId, run,
};
use paranoid_ui_document::Document;

const USAGE: &str = "\
usage: foresheet [--until-shown] FILE[:LINE[:COLUMN]]
  Shows a file. It cannot be changed yet.
  --until-shown  ends once the text is on the screen, and prints when each step until then was done:
                 the time of day in microseconds since 1970, and the step";

/// The longest file, in bytes: what the toolkit's editor takes. It leaves out what is beyond, so we refuse.
const MOST: usize = 64 << 20;

type Failure = Box<dyn std::error::Error>;

#[derive(Clone)]
enum Message {
    /// The first frame was handed to the X server.
    Sent,
    /// The X server has read it.
    Shown,
}

/// When each step was done.
struct Steps(Vec<(&'static str, SystemTime)>);

impl Steps {
    fn done(&mut self, step: &'static str) {
        self.0.push((step, SystemTime::now()));
    }

    fn print(&self) {
        let mut out = io::stdout().lock();
        for (step, time) in &self.0 {
            let time = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
            // Whoever asked and does not listen has no use for a failure.
            drop(writeln!(out, "{time} {step}"));
        }
    }
}

struct Foresheet {
    /// While the first frame is waited for, if that was asked for.
    until_shown: Option<Steps>,
}

impl App for Foresheet {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Sent => {
                if let Some(steps) = &mut self.until_shown {
                    steps.done("drawn");
                }
            }
            Message::Shown => {
                if let Some(mut steps) = self.until_shown.take() {
                    steps.done("shown");
                    steps.print();
                    program.quit();
                }
            }
        }
        Ok(())
    }
}

/// What the command line asks for.
struct Asked {
    file: OsString,
    ends_when_shown: bool,
}

fn asked(words: impl Iterator<Item = OsString>) -> Option<Asked> {
    let (mut file, mut ends_when_shown) = (None, false);
    for word in words {
        if word == "--until-shown" {
            ends_when_shown = true;
        } else if word.as_encoded_bytes().starts_with(b"-") || file.replace(word).is_some() {
            return None;
        }
    }
    Some(Asked { file: file?, ends_when_shown })
}

fn show(asked: &Asked, mut steps: Steps) -> Result<(), Failure> {
    let target = Target::read(&asked.file, |path| path.symlink_metadata().is_ok());
    let name = target.path.display().to_string();
    let (_, text) = Document::open(&target.path, MOST).map_err(|why| format!("{name}: {why}"))?;
    steps.done("file read");
    let ends_when_shown = asked.ends_when_shown;
    run(Options::new("foresheet"), |program| {
        steps.done("fonts and display");
        let window = Window::new(name).size(Size::new(900, 650));
        program.open(window, |ui| {
            let editor = Editor::new()
                .family(Family::Mono)
                .line_numbers()
                .without_wrapping()
                .read_only()
                .with_text(&text.text);
            let editor = ui.add_view(ui.root(), editor, Size::new(200, 100))?;
            if let Some(place) = target.place {
                let byte = place.byte_in(&text.text);
                ui.update_view(editor, |editor| editor.select(byte..byte))?;
            }
            if ends_when_shown {
                ui.on_frame(|news| match news {
                    FrameNews::Read { .. } => Some(Message::Shown),
                    FrameNews::Sent { .. } => Some(Message::Sent),
                });
            }
            ui.focus(editor)
        })?;
        steps.done("window asked for");
        Ok(Foresheet { until_shown: ends_when_shown.then_some(steps) })
    })?;
    Ok(())
}

/// To where errors go. If that is closed too, the exit status still tells.
fn complain(what: &dyn std::fmt::Display) {
    drop(writeln!(io::stderr(), "{what}"));
}

fn main() -> ExitCode {
    let mut steps = Steps(Vec::new());
    steps.done("started");
    let Some(asked) = asked(env::args_os().skip(1)) else {
        complain(&USAGE);
        return ExitCode::from(2);
    };
    match show(&asked, steps) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            complain(&format!("foresheet: {why}"));
            ExitCode::FAILURE
        }
    }
}
