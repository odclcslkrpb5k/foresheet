//! A program that shows another one in its window, as Quoin is to show Foresheet: `foresheet-host FILE[,FILE] PROGRAM [ARGUMENT...]`. For tests, and given to nobody.
//! After paranoid-ui's `embed`, by the same owner. The title is what the application says, so that tests of a window can look at a view. Two files are beside each
//! other, and there is no room for more: what a view wants opened is opened if there is but one. Ctrl+Shift+N
//! moves the last view to another window, and Ctrl+Shift+W makes a window of its own application's of it.

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use paranoid_ui::{
    App, Application, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Key, Options, Program, Row,
    Size, Ui, UiError, Window, WindowId, run,
};

#[derive(Clone, Debug)]
enum Message {
    /// What the view of this number says.
    Embed(usize, EmbedNews),
    /// The user wants to close a window.
    Close,
    /// All in this window are closed, or all stay.
    Closed(WindowId, bool),
    /// Ctrl+Shift+N: the last view goes to another window of this program.
    Move,
    /// Ctrl+Shift+W: the last view becomes a window of its own program's, as if its tab had been dropped on no window.
    Home,
}

struct View {
    window: WindowId,
    embed: Id<Embed<Message>>,
    title: String,
    is_there: bool,
}

struct Host {
    views: Vec<View>,
    application: Application,
}

impl Host {
    fn open(program: &mut Program<Message>) -> Result<(WindowId, Id<Row>), UiError> {
        let window = Window::new("Host").size(Size::new(900, 650)).on_close(Message::Close);
        let opened = program.open(window, |ui| {
            ui.set_margin(0);
            ui.on_key(|key, held| {
                let Key::Char(letter) = key else { return None };
                match letter.to_ascii_lowercase() {
                    'n' if held.ctrl && held.shift => Some(Message::Move),
                    'w' if held.ctrl && held.shift => Some(Message::Home),
                    _ => None,
                }
            });
            ui.add_expanding(ui.root(), Row::new())
        })?;
        opened.ok_or(UiError::Gone)
    }

    /// Makes room for a view.
    fn add(
        &mut self,
        ui: &mut Ui<Message>,
        window: WindowId,
        row: Id<Row>,
    ) -> Result<Id<Embed<Message>>, UiError> {
        let number = self.views.len();
        let least = Size::new(100, 100);
        let embed = ui.add_embed(row, least, move |news| Message::Embed(number, news))?;
        ui.focus(embed)?;
        self.views.push(View { window, embed, title: String::new(), is_there: true });
        Ok(embed)
    }

    fn of(&self, window: WindowId) -> impl Iterator<Item = &View> {
        self.views.iter().filter(move |view| view.is_there && view.window == window)
    }

    fn last(&self) -> Option<(WindowId, Id<Embed<Message>>)> {
        let last = self.views.iter().rfind(|view| view.is_there);
        last.map(|view| (view.window, view.embed))
    }

    fn heard(
        &mut self,
        program: &mut Program<Message>,
        number: usize,
        news: EmbedNews,
    ) -> Result<(), UiError> {
        let Some(view) = self.views.get_mut(number) else { return Ok(()) };
        let (window, embed) = (view.window, view.embed);
        match news {
            EmbedNews::Title(title) => {
                view.title = title;
                let titles: Vec<&str> = self.of(window).map(|view| view.title.as_str()).collect();
                if let Some(ui) = program.window(window) {
                    ui.set_title(titles.join(" | "));
                }
            }
            EmbedNews::Refused(why) => {
                say(&why);
                program.close(window);
            }
            EmbedNews::Moved => {
                view.is_there = false;
                if self.of(window).next().is_none() {
                    program.close(window);
                }
            }
            EmbedNews::CloseMe | EmbedNews::Elsewhere => program.close(window),
            EmbedNews::BringForward | EmbedNews::Asking => program.raise(window),
            EmbedNews::OpenOther { ask, file } => {
                let is_open = self.views.len() < 2;
                let Some(ui) = program.window(window) else { return Ok(()) };
                if is_open {
                    let row = ui.add_expanding(ui.root(), Row::new())?;
                    let other = self.add(ui, window, row)?;
                    ui.show_in(other, &self.application, file)?;
                }
                ui.update_view(embed, |embed| embed.opened(ask, is_open))?;
            }
            EmbedNews::Stays { .. }
            | EmbedNews::Status(_)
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

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Close => {
                let Some(window) = from else { return Ok(()) };
                let all: Vec<_> = self.of(window).map(|view| (window, view.embed)).collect();
                program.close_embeds(&all, move |closed| {
                    Message::Closed(window, matches!(closed, EmbedsClosed::All))
                });
            }
            Message::Closed(window, true) => program.close(window),
            Message::Closed(_, false) => {}
            Message::Home => {
                if let Some((window, embed)) = self.last() {
                    program.send_home(window, embed)?;
                }
            }
            Message::Move => {
                let Some(old) = self.last() else { return Ok(()) };
                let (window, row) = Self::open(program)?;
                let ui = program.window(window).ok_or(UiError::Gone)?;
                let embed = self.add(ui, window, row)?;
                program.move_embed(old, (window, embed))?;
            }
            Message::Embed(number, news) => self.heard(program, number, news)?,
        }
        Ok(())
    }
}

fn start(
    program: &mut Program<Message>,
    files: Vec<EmbedFile>,
    application: Application,
) -> Result<Host, UiError> {
    let (window, row) = Host::open(program)?;
    let mut host = Host { views: Vec::new(), application };
    let ui = program.window(window).ok_or(UiError::Gone)?;
    for file in files {
        let embed = host.add(ui, window, row)?;
        ui.show_in(embed, &host.application, file)?;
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
