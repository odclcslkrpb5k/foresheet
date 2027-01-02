//! A program that shows another one in its window, as Quoin is to show Foresheet: `foresheet-host FILE[,FILE] PROGRAM [ARGUMENT...]`. For tests, and given to nobody.
//! After paranoid-ui's `embed`, by the same owner. The title is what the application says, so that tests of a window can look at a view. Two files are beside each
//! other, and there is no room for more: what a view wants opened is opened if there is but one.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use paranoid_ui::{
    App, Application, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Options, Program, Row, Size,
    Ui, UiError, Window, WindowId, run,
};

#[derive(Clone, Debug)]
enum Message {
    /// What the view of this number says.
    Embed(usize, EmbedNews),
    /// The user wants to close the window.
    Close,
    /// All are closed, or all stay.
    Closed(bool),
}

struct Host {
    window: WindowId,
    row: Id<Row>,
    views: Vec<(Id<Embed<Message>>, String)>,
    application: Application,
}

impl Host {
    fn add(&mut self, ui: &mut Ui<Message>, file: EmbedFile) -> Result<(), UiError> {
        let number = self.views.len();
        let least = Size::new(100, 100);
        let embed = ui.add_embed(self.row, least, move |news| Message::Embed(number, news))?;
        ui.show_in(embed, &self.application, file)?;
        ui.focus(embed)?;
        self.views.push((embed, String::new()));
        Ok(())
    }
}

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        let (number, news) = match message {
            Message::Close => {
                let all: Vec<_> =
                    self.views.iter().map(|(embed, _)| (self.window, *embed)).collect();
                program.close_embeds(&all, |closed| {
                    Message::Closed(matches!(closed, EmbedsClosed::All))
                });
                return Ok(());
            }
            Message::Closed(all) => {
                if all {
                    program.close(self.window);
                }
                return Ok(());
            }
            Message::Embed(number, news) => (number, news),
        };
        let Some(&(embed, _)) = self.views.get(number) else { return Ok(()) };
        match news {
            EmbedNews::Title(title) => {
                if let Some((_, known)) = self.views.get_mut(number) {
                    *known = title;
                }
                let titles: Vec<&str> =
                    self.views.iter().map(|(_, title)| title.as_str()).collect();
                if let Some(ui) = program.window(self.window) {
                    ui.set_title(titles.join(" | "));
                }
            }
            EmbedNews::Refused(why) => {
                say(&why);
                program.close(self.window);
            }
            EmbedNews::CloseMe | EmbedNews::Elsewhere => program.close(self.window),
            EmbedNews::BringForward | EmbedNews::Asking => program.raise(self.window),
            EmbedNews::OpenOther { ask, file } => {
                let Some(ui) = program.window(self.window) else { return Ok(()) };
                let is_open = self.views.len() < 2;
                if is_open {
                    self.add(ui, file)?;
                }
                ui.update_view(embed, |embed| embed.opened(ask, is_open))?;
            }
            EmbedNews::Status(_)
            | EmbedNews::Progress { .. }
            | EmbedNews::Unsaved(_)
            | EmbedNews::File(_)
            | EmbedNews::Unused(..)
            | EmbedNews::Hangs(_)
            | EmbedNews::Ended(_)
            | EmbedNews::OpenedAgain => {}
        }
        Ok(())
    }
}

fn start(
    program: &mut Program<Message>,
    files: Vec<EmbedFile>,
    application: Application,
) -> Result<Host, UiError> {
    let window = Window::new("Host").size(Size::new(900, 650)).on_close(Message::Close);
    let opened = program.open(window, |ui| {
        ui.set_margin(0);
        ui.add_expanding(ui.root(), Row::new())
    })?;
    let (window, row) = opened.ok_or(UiError::Gone)?;
    let mut host = Host { window, row, views: Vec::new(), application };
    let ui = program.window(window).ok_or(UiError::Gone)?;
    for file in files {
        host.add(ui, file)?;
    }
    Ok(host)
}

/// The files that a word names, with commas between them.
fn files(word: &OsString) -> Option<Vec<EmbedFile>> {
    let path = |name| std::path::absolute(Path::new(name)).ok();
    word.to_str()?.split(',').map(|name| EmbedFile::new(&path(name)?, "text/plain")).collect()
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(names), Some(program)) = (arguments.next(), arguments.next()) else {
        return say("usage: foresheet-host FILE[,FILE] PROGRAM [ARGUMENT...]");
    };
    let Some(files) = files(&names) else { return say("no such name") };
    // An application is started by its whole path.
    let program = match std::path::absolute(program) {
        Ok(program) => program,
        Err(why) => return say(&why.to_string()),
    };
    let application = arguments.fold(Application::new("Guest", program), Application::argument);
    match run(Options::new("foresheet-host"), |program| start(program, files, application)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => say(&why.to_string()),
    }
}

#[expect(clippy::print_stderr, reason = "a program says why it ends")]
fn say(why: &str) -> ExitCode {
    eprintln!("foresheet-host: {why}");
    ExitCode::FAILURE
}
