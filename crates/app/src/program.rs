//! The program that has the windows: which files are open, in which tabs, and who waits for them.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use foresheet_instance::{Ask, Claim, Home, Knock, Place, Reply, Target, leave_session, serve};
use paranoid_ui::{
    App, Column, Editor, Family, FrameNews, Id, KeepAlive, Options, Program, Size, TabBar, TabId,
    Ui, UiError, Window, WindowId, run,
};
use paranoid_ui_document::Document;

use crate::Failure;
use crate::steps::Steps;

/// The longest file, in bytes: what the toolkit's editor takes. It leaves out what is beyond, so we refuse.
const MOST: usize = 64 << 20;

/// How long a program that was started waits for the command that started it, before it takes that for gone.
const FIRST: Duration = Duration::from_secs(10);

#[derive(Clone)]
enum Message {
    /// A command asks whether this thread is alive.
    Knock(Knock),
    /// What a command wants, read.
    Open(Arc<Wanted>),
    /// No command came.
    NobodyCame,
    Selected(TabId),
    CloseTab(TabId),
    /// A window has gone, with all its tabs.
    WindowClosed,
    /// The first frame was handed to the X server.
    Sent,
    /// The X server has read it.
    Shown,
}

/// A file that is wanted.
struct Found {
    target: Target,
    text: Text,
}

enum Text {
    Read(String),
    /// It is open, by this path.
    IsOpen(PathBuf),
}

struct Wanted {
    files: Vec<Found>,
    /// Why others are not among them, a line for each.
    failed: Vec<String>,
    new_window: bool,
    /// Nobody, if this program was given the files itself.
    reply: Option<Arc<Reply>>,
}

/// The paths of what is open, for the threads that read files.
type Paths = Arc<Mutex<Vec<PathBuf>>>;

/// A file in its tab.
struct Open {
    path: PathBuf,
    window: WindowId,
    tab: TabId,
    page: Id<Column>,
    editor: Id<Editor<Message>>,
    /// Commands that wait until it is closed.
    waiting: Vec<Arc<Reply>>,
}

struct Foresheet {
    files: Vec<Open>,
    paths: Paths,
    windows: BTreeMap<WindowId, Id<TabBar<Message>>>,
    /// Until the first files are there: without it a program without a window ends.
    first: Option<KeepAlive>,
    /// While the first frame is waited for, if that was asked for.
    until_shown: Option<Steps>,
}

/// Is the program that all commands ask, if there is none yet.
pub(crate) fn listen() -> Result<(), Failure> {
    // Ctrl+C in the terminal, or its end, would close all windows.
    leave_session();
    let display = env::var_os("DISPLAY").unwrap_or_default();
    let home = Home::new(env::var_os("XDG_RUNTIME_DIR").as_deref(), &display)?;
    // Another was quicker. The command asks that one.
    let Some(claim) = home.claim()? else { return Ok(()) };
    run(Options::new("foresheet"), |program| {
        let paths = Paths::default();
        let first = Some(program.keep_alive());
        // Without the threads the command hears nothing and does it itself.
        if hear(program, claim, &paths).is_err() {
            return Err(UiError::Gone);
        }
        Ok(Foresheet {
            files: Vec::new(),
            paths,
            windows: BTreeMap::new(),
            first,
            until_shown: None,
        })
    })?;
    Ok(())
}

fn hear(program: &Program<Message>, claim: Claim, paths: &Paths) -> std::io::Result<()> {
    let (knocks, opens, late) = (program.proxy(), program.proxy(), program.proxy());
    let paths = Arc::clone(paths);
    serve(
        claim,
        move |knock| drop(knocks.send(Message::Knock(knock))),
        move |ask: Ask, reply| {
            let wanted = read(ask.targets, &paths, ask.new_window, Some(Arc::new(reply)));
            drop(opens.send(Message::Open(Arc::new(wanted))));
        },
    )?;
    let wait = move || {
        thread::sleep(FIRST);
        drop(late.send(Message::NobodyCame));
    };
    thread::Builder::new().name("first".into()).spawn(wait).map(drop)
}

/// Shows files and is asked by nobody.
pub(crate) fn alone(targets: Vec<Target>, until_shown: Option<Steps>) -> Result<(), Failure> {
    let wanted = read(targets, &Paths::default(), true, None);
    if wanted.files.is_empty() {
        return Err(wanted.failed.join("\n").into());
    }
    for line in &wanted.failed {
        crate::complain(&format!("foresheet: {line}"));
    }
    let measures = until_shown.is_some();
    let mut steps = until_shown.unwrap_or_default();
    steps.done("file read");
    run(Options::new("foresheet"), |program| {
        steps.done("fonts and display");
        let mut foresheet = Foresheet {
            files: Vec::new(),
            paths: Paths::default(),
            windows: BTreeMap::new(),
            first: None,
            until_shown: None,
        };
        let window = foresheet.open(program, &wanted)?;
        if measures {
            steps.done("window asked for");
            foresheet.until_shown = Some(steps);
            if let Some(ui) = window.and_then(|window| program.window(window)) {
                ui.on_frame(|news| match news {
                    FrameNews::Sent { .. } => Some(Message::Sent),
                    FrameNews::Read { .. } => Some(Message::Shown),
                });
            }
        }
        Ok(foresheet)
    })?;
    Ok(())
}

/// Reads what is wanted, but for what is open already. For a thread that may wait.
fn read(
    targets: Vec<Target>,
    paths: &Paths,
    new_window: bool,
    reply: Option<Arc<Reply>>,
) -> Wanted {
    // If a thread has failed while it had them, a file may be opened twice. That is no harm.
    let open = paths.lock().map(|paths| paths.clone()).unwrap_or_default();
    let mut wanted = Wanted { files: Vec::new(), failed: Vec::new(), new_window, reply };
    for target in targets {
        let known = open.iter().find(|open| is_same(open, &target.path));
        let text = match known {
            Some(path) => Text::IsOpen(path.clone()),
            None => match Document::open(&target.path, MOST) {
                Ok((_, text)) => Text::Read(text.text),
                Err(why) => {
                    wanted.failed.push(format!("{}: {why}", target.path.display()));
                    continue;
                }
            },
        };
        wanted.files.push(Found { target, text });
    }
    wanted
}

/// Whether two names are one file now. They may not have been when the first was opened: whoever saves puts a new file in its place.
fn is_same(one: &Path, other: &Path) -> bool {
    let file = |path: &Path| fs::metadata(path).map(|found| (found.dev(), found.ino())).ok();
    one == other || file(one).is_some_and(|one| Some(one) == file(other))
}

impl App for Foresheet {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Knock(knock) => knock.answer(),
            Message::Open(wanted) => {
                self.open(program, &wanted)?;
                self.first = None;
                if let Some(reply) = &wanted.reply {
                    if wanted.failed.is_empty() {
                        reply.open();
                        let is_theirs =
                            |file: &Open| file.waiting.iter().any(|one| Arc::ptr_eq(one, reply));
                        // All that they asked for was closed while it was read.
                        if !self.files.iter().any(is_theirs) {
                            reply.closed();
                        }
                    } else {
                        reply.refuse(&wanted.failed.join("\n"));
                    }
                }
            }
            Message::NobodyCame => self.first = None,
            Message::Selected(tab) => self.selected(program, tab)?,
            Message::CloseTab(tab) => self.close(program, tab)?,
            Message::WindowClosed => {
                if let Some(window) = from {
                    self.windows.remove(&window);
                    self.forget(|file| file.window == window);
                }
            }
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

impl Foresheet {
    /// Shows files in the window that was used last, or in a new one, which is given back.
    fn open(
        &mut self,
        program: &mut Program<Message>,
        wanted: &Wanted,
    ) -> Result<Option<WindowId>, UiError> {
        let mut last = None;
        for file in &wanted.files {
            let at = match &file.text {
                Text::IsOpen(path) => self.files.iter().position(|open| open.path == *path),
                Text::Read(text) => {
                    // Two commands may have read it at the same time.
                    let known = self.files.iter().position(|open| open.path == file.target.path);
                    match known {
                        Some(at) => Some(at),
                        None => Some(self.add(program, &file.target.path, text, last, wanted)?),
                    }
                }
            };
            // It was open a moment ago, and the user has closed it since: then it is as they want it.
            let Some(open) = at.and_then(|at| self.files.get_mut(at)) else { continue };
            open.waiting.extend(wanted.reply.clone());
            last = Some(open.window);
            let (window, tab, editor) = (open.window, open.tab, open.editor);
            let bar = self.windows.get(&window).copied();
            if let (Some(ui), Some(bar)) = (program.window(window), bar) {
                ui.select_tab(bar, tab)?;
                if let Some(place) = file.target.place {
                    go_to(ui, editor, place)?;
                }
                self.selected(program, tab)?;
            }
        }
        if let Some(window) = last {
            program.raise(window);
        }
        Ok(last)
    }

    /// Makes a tab, and gives its place among the files.
    fn add(
        &mut self,
        program: &mut Program<Message>,
        path: &Path,
        text: &str,
        last: Option<WindowId>,
        wanted: &Wanted,
    ) -> Result<usize, UiError> {
        let known = if wanted.new_window { None } else { program.last_used() };
        let window = match last.or(known) {
            Some(window) => window,
            None => self.window(program)?,
        };
        let bar = self.windows.get(&window).copied().ok_or(UiError::Gone)?;
        let ui = program.window(window).ok_or(UiError::Gone)?;
        let tab = ui.add_tab(bar, name(path))?;
        ui.set_tab_tip(bar, tab, path.display().to_string())?;
        let page = ui.add_expanding(ui.root(), Column::new())?;
        ui.set_tab_page(bar, tab, page)?;
        let editor = Editor::new()
            .family(Family::Mono)
            .line_numbers()
            .without_wrapping()
            .read_only()
            .with_text(text);
        let editor = ui.add_view(page, editor, Size::new(200, 100))?;
        let path = path.to_owned();
        self.files.push(Open { path, window, tab, page, editor, waiting: Vec::new() });
        self.tell_paths();
        Ok(self.files.len().saturating_sub(1))
    }

    fn window(&mut self, program: &mut Program<Message>) -> Result<WindowId, UiError> {
        let window = Window::new("Foresheet").size(Size::new(900, 650));
        let opened = program.open(window.on_closed(Message::WindowClosed), |ui| {
            let bar = TabBar::new().hides_single().on_select(Message::Selected);
            ui.add(
                ui.root(),
                bar.on_close(Message::CloseTab).on_move(|tab, _| Message::Selected(tab)),
            )
        })?;
        // Only a window that follows a closed one does not open.
        let (window, bar) = opened.ok_or(UiError::Gone)?;
        self.windows.insert(window, bar);
        Ok(window)
    }

    /// The keyboard and the title go with the tab.
    fn selected(&self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        if let Some(file) = self.files.iter().find(|file| file.tab == tab)
            && let Some(ui) = program.window(file.window)
        {
            ui.set_title(file.path.display().to_string());
            ui.focus(file.editor)?;
        }
        Ok(())
    }

    fn close(&mut self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        let Some(file) = self.files.iter().find(|file| file.tab == tab) else { return Ok(()) };
        let (window, page) = (file.window, file.page);
        self.forget(|file| file.tab == tab);
        let bar = self.windows.get(&window).copied();
        let (Some(bar), Some(ui)) = (bar, program.window(window)) else { return Ok(()) };
        ui.remove_tab(bar, tab)?;
        ui.remove(page)?;
        if let Some(next) = ui.selected_tab(bar)? {
            return self.selected(program, next);
        }
        program.close(window);
        Ok(())
    }

    /// These were closed by the user. Whoever waited for the last of theirs hears it.
    fn forget(&mut self, is_closed: impl Fn(&Open) -> bool) {
        let (closed, left) = std::mem::take(&mut self.files).into_iter().partition(&is_closed);
        self.files = left;
        self.tell_paths();
        let closed: Vec<Open> = closed;
        for reply in closed.into_iter().flat_map(|file| file.waiting) {
            // One for each file that a command asked for: with the last, all are closed.
            if let Some(reply) = Arc::into_inner(reply) {
                reply.closed();
            }
        }
    }

    fn tell_paths(&self) {
        if let Ok(mut paths) = self.paths.lock() {
            *paths = self.files.iter().map(|file| file.path.clone()).collect();
        }
    }
}

fn go_to(ui: &mut Ui<Message>, editor: Id<Editor<Message>>, place: Place) -> Result<(), UiError> {
    let byte = place.byte_in(&ui.view(editor)?.text());
    ui.update_view(editor, |editor| editor.select(byte..byte))
}

/// What a tab is called.
fn name(path: &Path) -> String {
    path.file_name().unwrap_or(OsStr::new("?")).display().to_string()
}
