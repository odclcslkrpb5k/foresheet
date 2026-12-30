//! The program that has the windows: which files are open, in which tabs, and who waits for them.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use foresheet_instance::{Ask, Claim, Home, Knock, Place, Reply, Target, leave_session, serve};
use paranoid_ui::{
    App, Dialog, Editor, Finding, FrameNews, KeepAlive, Options, Program, Proxy, TabId, UiError,
    Window, WindowId, run,
};
use paranoid_ui_document::{Found, recovery_folder};

use crate::Failure;
use crate::file::{About, Act, File, FileId, Loaded, MOST, Paths};
use crate::steps::Steps;
use crate::window::{Frame, Tab, act, go_to, name};

/// How long a program that was started waits for the command that started it, before it takes that for gone.
const FIRST: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(crate) enum Message {
    /// A command asks whether this thread is alive.
    Knock(Knock),
    /// What a command wants, read. Taken out by whoever handles it.
    Open(Arc<Mutex<Option<Wanted>>>),
    /// No command came.
    NobodyCame,
    File(FileId, About),
    /// The user has typed.
    Edited(FileId),
    /// The caret has gone elsewhere.
    Moved,
    Save,
    /// A button of the notice, from the left.
    Act(usize),
    OpenFind,
    Find(Finding),
    Selected(TabId),
    CloseTab(TabId),
    CloseSelected,
    CloseWindow,
    /// The answer to what is to become of these.
    Close(Arc<[FileId]>, Unsaved),
    /// A window has gone, with all its tabs.
    WindowClosed,
    /// The first frame was handed to the X server.
    Sent,
    /// The X server has read it.
    Shown,
}

/// What is to become of what is not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unsaved {
    Save,
    Discard,
    Keep,
}

/// Files that are wanted, and those that were not saved the last time.
pub(crate) struct Wanted {
    recovered: Vec<Loaded>,
    files: Vec<(What, Option<Place>)>,
    /// Why others are not among them, a line for each.
    failed: Vec<String>,
    new_window: bool,
    /// Nobody, if this program was given the files itself.
    reply: Option<Arc<Reply>>,
}

enum What {
    Read(Box<Loaded>),
    IsOpen(FileId),
}

type SharedPaths = Arc<Mutex<Paths>>;

struct Foresheet {
    proxy: Proxy<Message>,
    files: BTreeMap<FileId, File>,
    tabs: Vec<Tab>,
    paths: SharedPaths,
    windows: BTreeMap<WindowId, Frame>,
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
        let mut foresheet = Foresheet::new(program);
        foresheet.first = Some(program.keep_alive());
        // Without the threads the command hears nothing and does it itself.
        hear(program, claim, &foresheet.paths).map_err(|_no_threads| UiError::Gone)?;
        Ok(foresheet)
    })?;
    Ok(())
}

fn hear(program: &Program<Message>, claim: Claim, paths: &SharedPaths) -> std::io::Result<()> {
    let (knocks, opens, late) = (program.proxy(), program.proxy(), program.proxy());
    let (paths, is_first) = (Arc::clone(paths), Mutex::new(true));
    serve(
        claim,
        move |knock| drop(knocks.send(Message::Knock(knock))),
        move |ask: Ask, reply| {
            // Held while the first reads, so that a second command does not open a file that is about to be recovered.
            let mut is_first = match is_first.lock() {
                Ok(is_first) => is_first,
                // One that reads has failed. What is left is offered the next time.
                Err(poisoned) => poisoned.into_inner(),
            };
            let recovered =
                if std::mem::take(&mut *is_first) { recover(&opens) } else { Vec::new() };
            let wanted = Wanted {
                recovered,
                new_window: ask.new_window,
                reply: Some(Arc::new(reply)),
                files: Vec::new(),
                failed: Vec::new(),
            };
            let wanted = read(wanted, ask.targets, &paths, &opens);
            drop(opens.send(Message::Open(Arc::new(Mutex::new(Some(wanted))))));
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
    let measures = until_shown.is_some();
    let mut steps = until_shown.unwrap_or_default();
    let mut failed = Vec::new();
    let ran = run(Options::new("foresheet"), |program| {
        steps.done("fonts and display");
        let mut foresheet = Foresheet::new(program);
        let wanted = Wanted {
            recovered: if measures { Vec::new() } else { recover(&foresheet.proxy) },
            files: Vec::new(),
            failed: Vec::new(),
            new_window: true,
            reply: None,
        };
        let wanted = read(wanted, targets, &foresheet.paths, &foresheet.proxy);
        steps.done("file read");
        failed.clone_from(&wanted.failed);
        let window = foresheet.open(program, wanted)?;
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
    });
    // What the user wants to know is why there was no file, and not what became of the program without one.
    if failed.is_empty() {
        return Ok(ran?);
    }
    Err(failed.join("\n").into())
}

/// What was not saved when a program stopped. For a thread that may wait.
fn recover(proxy: &Proxy<Message>) -> Vec<Loaded> {
    let found = recovery_folder("foresheet").and_then(|folder| Found::look(&folder, MOST).ok());
    let left = found.map(|found| found.left).unwrap_or_default();
    left.into_iter().filter_map(|left| Loaded::recover(left, proxy)).collect()
}

/// Reads what is wanted, but for what is open already. For a thread that may wait.
fn read(
    mut wanted: Wanted,
    targets: Vec<Target>,
    paths: &SharedPaths,
    proxy: &Proxy<Message>,
) -> Wanted {
    // If a thread has failed while it had them, a file may be opened twice. Saving notices.
    let mut open = paths.lock().map(|paths| paths.clone()).unwrap_or_default();
    open.extend(wanted.recovered.iter().map(|file| (file.id, file.document.path().to_owned())));
    for target in targets {
        let known = open.iter().find(|(_, path)| is_same(path, &target.path));
        let what = match known {
            Some((id, _)) => What::IsOpen(*id),
            None => match Loaded::read(&target.path, proxy) {
                Ok(loaded) => {
                    open.push((loaded.id, target.path));
                    What::Read(Box::new(loaded))
                }
                Err(why) => {
                    wanted.failed.push(format!("{}: {why}", target.path.display()));
                    continue;
                }
            },
        };
        wanted.files.push((what, target.place));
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
        let selected = from.and_then(|window| self.selected_in(program, window));
        match message {
            Message::Knock(knock) => knock.answer(),
            Message::Open(wanted) => {
                if let Some(wanted) = wanted.lock().ok().and_then(|mut wanted| wanted.take()) {
                    self.open_for(program, wanted)?;
                }
                self.first = None;
            }
            Message::NobodyCame => self.first = None,
            Message::File(id, about) => self.heard(program, id, about)?,
            Message::Edited(id) => self.heard(program, id, About::Edited)?,
            Message::Moved => {
                if let Some(tab) = selected
                    && let (Some(file), Some(frame)) =
                        (self.files.get(&tab.file), self.windows.get(&tab.window))
                    && let Some(ui) = program.window(tab.window)
                {
                    frame.tell_place(ui, &tab, file)?;
                }
            }
            Message::Save => {
                if let Some(file) = selected.and_then(|tab| self.files.get_mut(&tab.file)) {
                    file.save(|| program.keep_alive());
                    let id = file.id;
                    self.tell(program, id)?;
                }
            }
            Message::Act(button) => {
                if let Some(tab) = selected {
                    self.act(program, tab, button)?;
                }
            }
            Message::OpenFind => {
                if let Some((tab, frame, ui)) = self.at(program, selected) {
                    frame.find.open(ui, tab.editor)?;
                }
            }
            Message::Find(what) => {
                if let Some((tab, frame, ui)) = self.at(program, selected) {
                    match what {
                        Finding::Close => {
                            frame.find.close(ui, tab.editor)?;
                            ui.focus(tab.editor)?;
                        }
                        Finding::Changed
                        | Finding::Previous
                        | Finding::Next
                        | Finding::Replace
                        | Finding::ReplaceAll => frame.find.act(ui, tab.editor, what)?,
                    }
                }
            }
            Message::Selected(tab) => self.selected(program, tab)?,
            Message::CloseTab(tab) => {
                let file = self.tabs.iter().find(|one| one.id == tab).map(|tab| tab.file);
                self.ask_to_close(program, from, file.into_iter().collect())?;
            }
            Message::CloseSelected => {
                self.ask_to_close(
                    program,
                    from,
                    selected.map(|tab| tab.file).into_iter().collect(),
                )?;
            }
            Message::CloseWindow => {
                let files = self.tabs.iter().filter(|tab| Some(tab.window) == from);
                self.ask_to_close(program, from, files.map(|tab| tab.file).collect())?;
            }
            Message::Close(files, unsaved) => self.close_all(program, &files, unsaved)?,
            Message::WindowClosed => {
                if let Some(window) = from {
                    self.windows.remove(&window);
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

/// A tab with its window.
type At<'p> = (Tab, Frame, &'p mut paranoid_ui::Ui<Message>);

impl Foresheet {
    fn new(program: &Program<Message>) -> Self {
        Self {
            proxy: program.proxy(),
            files: BTreeMap::new(),
            tabs: Vec::new(),
            paths: SharedPaths::default(),
            windows: BTreeMap::new(),
            first: None,
            until_shown: None,
        }
    }

    /// The tab that is seen in a window.
    fn selected_in(&self, program: &mut Program<Message>, window: WindowId) -> Option<Tab> {
        let bar = self.windows.get(&window)?.bar;
        let selected = program.window(window)?.selected_tab(bar).ok()??;
        self.tabs.iter().find(|tab| tab.id == selected).copied()
    }

    fn at<'p>(&self, program: &'p mut Program<Message>, tab: Option<Tab>) -> Option<At<'p>> {
        let tab = tab?;
        Some((tab, *self.windows.get(&tab.window)?, program.window(tab.window)?))
    }

    fn tab_of(&self, file: FileId) -> Option<Tab> {
        self.tabs.iter().find(|tab| tab.file == file).copied()
    }

    /// Shows what is now to be said of a file.
    fn tell(&self, program: &mut Program<Message>, file: FileId) -> Result<(), UiError> {
        if let Some((tab, frame, ui)) = self.at(program, self.tab_of(file))
            && let Some(file) = self.files.get(&file)
        {
            frame.tell(ui, &tab, file)?;
        }
        Ok(())
    }

    fn heard(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        about: About,
    ) -> Result<(), UiError> {
        // One that was closed meanwhile has no more to hear.
        let Some(file) = self.files.get_mut(&id) else { return Ok(()) };
        file.hear(about, || program.keep_alive());
        if file.closes && !file.is_unsaved() {
            return self.close(program, id);
        }
        self.tell(program, id)
    }

    fn act(
        &mut self,
        program: &mut Program<Message>,
        tab: Tab,
        button: usize,
    ) -> Result<(), UiError> {
        let Some(file) = self.files.get_mut(&tab.file) else { return Ok(()) };
        let Some(what) = act(file, button) else { return Ok(()) };
        if what == Act::Redo
            && let Some(ui) = program.window(tab.window)
        {
            ui.update_view(tab.editor, Editor::redo)?;
            file.hear(About::Edited, || program.keep_alive());
        }
        file.act(what, || program.keep_alive());
        if let Some(ui) = program.window(tab.window) {
            ui.focus(tab.editor)?;
        }
        self.tell(program, tab.file)
    }

    fn open_for(
        &mut self,
        program: &mut Program<Message>,
        mut wanted: Wanted,
    ) -> Result<(), UiError> {
        let (reply, failed) = (wanted.reply.clone(), std::mem::take(&mut wanted.failed));
        self.open(program, wanted)?;
        let Some(reply) = reply else { return Ok(()) };
        if !failed.is_empty() {
            reply.refuse(&failed.join("\n"));
            return Ok(());
        }
        reply.open();
        let mut waiting = self.files.values().flat_map(|file| &file.waiting);
        if !waiting.any(|one| Arc::ptr_eq(one, &reply)) {
            // All that they asked for was closed while it was read.
            reply.closed();
        }
        Ok(())
    }

    /// Shows files in the window that was used last, or in a new one. Gives back the window of the last.
    fn open(
        &mut self,
        program: &mut Program<Message>,
        wanted: Wanted,
    ) -> Result<Option<WindowId>, UiError> {
        let Wanted { recovered, files, new_window, reply, .. } = wanted;
        let mut window = None;
        let known = |program: &Program<Message>| program.last_used().filter(|_| !new_window);
        for loaded in recovered {
            let at = window.or_else(|| known(program));
            window = Some(self.add(program, loaded, at)?.window);
        }
        for (what, place) in files {
            let tab = match what {
                What::IsOpen(id) => self.tab_of(id),
                What::Read(loaded) => {
                    // Two commands may have read it at the same time.
                    let same =
                        self.files.values().find(|file| file.path() == loaded.document.path());
                    if let Some(id) = same.map(|file| file.id) {
                        self.tab_of(id)
                    } else {
                        let at = window.or_else(|| known(program));
                        Some(self.add(program, *loaded, at)?)
                    }
                }
            };
            // It was open a moment ago, and the user has closed it since: then it is as they want it.
            let Some(tab) = tab else { continue };
            if let Some(file) = self.files.get_mut(&tab.file) {
                file.waiting.extend(reply.clone());
            }
            window = Some(tab.window);
            if let Some((tab, frame, ui)) = self.at(program, Some(tab)) {
                ui.select_tab(frame.bar, tab.id)?;
                if let Some(place) = place {
                    go_to(ui, tab.editor, place)?;
                }
            }
            self.selected(program, tab.id)?;
        }
        if let Some(window) = window {
            program.raise(window);
        }
        Ok(window)
    }

    fn add(
        &mut self,
        program: &mut Program<Message>,
        loaded: Loaded,
        window: Option<WindowId>,
    ) -> Result<Tab, UiError> {
        // A question to the user may be the window that was used last.
        let known = window.filter(|window| self.windows.contains_key(window));
        let window = if let Some(window) = known {
            window
        } else {
            let (window, frame) = Frame::open(program)?;
            self.windows.insert(window, frame);
            window
        };
        let frame = self.windows.get(&window).copied().ok_or(UiError::Gone)?;
        let ui = program.window(window).ok_or(UiError::Gone)?;
        let file = File::new(loaded, self.proxy.clone());
        let tab = frame.add(ui, window, &file)?;
        self.tabs.push(tab);
        self.files.insert(file.id, file);
        self.tell_paths();
        self.selected(program, tab.id)?;
        Ok(tab)
    }

    /// The keyboard and all that is said go with the tab.
    fn selected(&self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        let tab = self.tabs.iter().find(|one| one.id == tab).copied();
        if let Some((tab, _, ui)) = self.at(program, tab) {
            ui.focus(tab.editor)?;
            self.tell(program, tab.file)?;
        }
        Ok(())
    }

    /// Closes files, once the user has said what is to become of what is not saved.
    fn ask_to_close(
        &mut self,
        program: &mut Program<Message>,
        window: Option<WindowId>,
        files: Vec<FileId>,
    ) -> Result<(), UiError> {
        let unsaved: Vec<_> = files
            .iter()
            .filter_map(|id| self.files.get(id))
            .filter(|file| file.is_unsaved())
            .collect();
        if unsaved.is_empty() {
            return self.close_all(program, &files, Unsaved::Discard);
        }
        // Without a window there is nobody to ask, and so nothing is closed.
        let Some(window) = window else { return Ok(()) };
        let names: Vec<String> = unsaved.iter().map(|file| name(file.path())).collect();
        let text = match names.as_slice() {
            [name] => format!("{name} has changes that are not saved."),
            names => format!("These have changes that are not saved:\n{}", names.join("\n")),
        };
        let files: Arc<[FileId]> = files.into();
        let close = |unsaved| Message::Close(Arc::clone(&files), unsaved);
        Dialog::new(Window::new("Close").follows(window).modal(), "Save the changes?", text)
            .button("Discard", close(Unsaved::Discard))
            .letter('d')
            .button("Cancel", close(Unsaved::Keep))
            .default_button("Save", close(Unsaved::Save))
            .letter('s')
            .open(program)
            .map(drop)
    }

    fn close_all(
        &mut self,
        program: &mut Program<Message>,
        files: &[FileId],
        unsaved: Unsaved,
    ) -> Result<(), UiError> {
        for &id in files {
            let Some(file) = self.files.get_mut(&id) else { continue };
            match unsaved {
                Unsaved::Keep => {}
                Unsaved::Save if file.is_unsaved() => {
                    file.closes = true;
                    file.save(|| program.keep_alive());
                    self.tell(program, id)?;
                }
                Unsaved::Save | Unsaved::Discard => self.close(program, id)?,
            }
        }
        Ok(())
    }

    /// Closes a file and its tab, and the window with the last of them.
    fn close(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let tab = self.tab_of(id);
        self.tabs.retain(|tab| tab.file != id);
        let waiting = self.files.remove(&id).map(File::close).unwrap_or_default();
        self.tell_paths();
        for reply in waiting {
            // One for each file that a command asked for: with the last, all are closed.
            if let Some(reply) = Arc::into_inner(reply) {
                reply.closed();
            }
        }
        let Some((tab, frame, ui)) = self.at(program, tab) else { return Ok(()) };
        frame.remove(ui, &tab)?;
        if let Some(next) = ui.selected_tab(frame.bar)? {
            return self.selected(program, next);
        }
        program.close(tab.window);
        Ok(())
    }

    fn tell_paths(&self) {
        if let Ok(mut paths) = self.paths.lock() {
            *paths = self.files.values().map(|file| (file.id, file.path().to_owned())).collect();
        }
    }
}
