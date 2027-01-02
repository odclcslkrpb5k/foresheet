//! The program that has the windows: which files are open, in which tabs, and who waits for them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::env;
use std::fs;
use std::num::NonZeroUsize;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{self, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use foresheet_git::Follower;
use foresheet_instance::{Ask, Claim, Home, Knock, Place, Reply, Target, leave_session, serve};
use paranoid_ui::{
    App, Button, Color, Dialog, Editor, EditorPlace, EmbedFile, Entry, FileAnswer, FileDialog,
    FileEvent, FileRequest, Finding, Got, HostNews, Id, KeepAlive, Label, Options, Program, Proxy,
    Row, TabId, UiError, ViewAsked, Window, WindowId, run,
};
use paranoid_ui_document::{Found, recovery_folder};

use crate::Failure;
use crate::carets::Carets;
use crate::changed::{at, beside};
use crate::dropped;
use crate::file::{About, Act, End, File, FileId, Loaded, MOST, Paths};
use crate::look::{read_color, theme, write_color};
use crate::memory::in_words;
use crate::pane::{self, Around, Do, Look, Which, act, go_to};
use crate::remembered::{Remembered, SIZES};
use crate::steps::Steps;
use crate::window::{Frame, Tab};

/// How long a program that was started waits for the command that started it, before it takes that for gone.
const FIRST: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(crate) enum Message {
    /// A command asks whether this thread is alive.
    Knock(Knock),
    /// A large file is being read, which takes a while.
    Reads(Arc<Reading>),
    /// What a command wants, read. Taken out by whoever handles it.
    Open(Arc<Mutex<Option<Wanted>>>),
    /// No command came.
    NobodyCame,
    /// The question what is to become of these was closed without an answer.
    Unanswered(Arc<[FileId]>),
    /// Of a program that shows windows of ours in its own.
    There(There),
    File(FileId, About),
    /// Something is to be done with a document.
    Do(FileId, Do),
    /// The same by a key, with the one that is seen.
    Key(Do),
    /// Something is to be done with the window.
    Around(Around),
    Selected(TabId),
    CloseTab(TabId),
    /// It was pulled out of its window.
    TabOut(TabId),
    /// It was pulled out of another window into this one, before the tab of that number.
    TabCame(TabId, usize),
    /// Something was dropped on a window.
    Dropped(Arc<Got>),
    /// The answer to what is to become of these.
    Close(Arc<[FileId]>, Unsaved),
    /// The dialog that asks for a file.
    Asked(FileEvent),
    /// The line to go to was typed.
    Go,
    /// A window has gone, with all its tabs.
    WindowClosed,
    /// A question was answered with nothing to do.
    Nothing,
    /// A window has the keyboard now.
    Focused,
    /// Another colour was typed for what is behind texts.
    Background(String),
    /// What was typed is to stay, or the window that asked is gone.
    KeepBackground,
    BackgroundClosed,
    /// In one of these folders, git has changed something.
    Git(Arc<[PathBuf]>),
    /// A frame was handed to the X server.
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
#[derive(Default)]
pub(crate) struct Wanted {
    recovered: Vec<Loaded>,
    files: Vec<(What, Option<Place>)>,
    /// Why others are not among them, a line for each.
    failed: Vec<String>,
    new_window: bool,
    /// The user has closed the window that waited for them.
    is_given_up: bool,
    /// Where the user wants them, or the window that was used last.
    window: Option<WindowId>,
    /// The number of the `Reading` that was told.
    reading: Option<u64>,
    /// Who asks, if that is a command.
    command: Option<Command>,
}

/// What is wanted and still read. The user sees a window meanwhile.
pub(crate) struct Reading {
    /// By which `Wanted` is known to be the same.
    number: u64,
    what: String,
    new_window: bool,
    window: Option<WindowId>,
    token: Option<String>,
}

/// A file from this size on is said to be read, in bytes. What is smaller is there in a tenth of a second.
const LARGE: u64 = 8 << 20;

struct Command {
    reply: Arc<Reply>,
    /// By which the desktop knows that the user asked for this.
    token: Option<String>,
}

enum What {
    Read(Box<Loaded>),
    IsOpen(FileId),
}

/// What comes of a program that shows windows of ours in its own.
#[derive(Clone)]
pub(crate) enum There {
    /// A command has handed on the line to one. Taken out by whoever handles it.
    Line(Arc<(Mutex<Option<OwnedFd>>, Reply)>),
    /// A window that another program has shown is one of ours now.
    Moved,
    /// Whether the program that shows one of our windows has opened this file.
    Opened(PathBuf, bool),
    /// Another program wants to show a file in its window.
    Show(ViewAsked),
    /// That file, read, or why it is not. Taken out by whoever handles it.
    Showing(Arc<Showing>),
}

/// A file for another program's window, as a thread has read it.
pub(crate) struct Showing {
    asked: ViewAsked,
    read: Mutex<Option<Result<Loaded, String>>>,
}

type SharedPaths = Arc<Mutex<Paths>>;

/// What the dialog that is open asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AsksFor {
    /// Files to open, for this window.
    Files(WindowId),
    /// The name that a file is to have.
    NameOf(FileId),
}

struct Foresheet {
    proxy: Proxy<Message>,
    files: BTreeMap<FileId, File>,
    tabs: Vec<Tab>,
    paths: SharedPaths,
    windows: BTreeMap<WindowId, Frame>,
    /// Those in another program's window that are to close once their file is saved. Their host waits for an answer.
    leaving: BTreeSet<WindowId>,
    look: Remembered,
    /// Hears of commits. Without it they are noticed when a file is opened.
    follower: Option<Follower>,
    /// Windows that wait for a large file, by the number of the `Reading`.
    reading: BTreeMap<u64, WindowId>,
    asks: Option<(FileDialog<Message>, AsksFor)>,
    /// Files that have to be given a name, one after the other.
    to_name: VecDeque<FileId>,
    /// The window that asks for a line, what is typed there, and the file.
    goes: Option<(WindowId, Id<Entry<Message>>, FileId)>,
    /// The window that asks for a colour, and what it was before.
    asks_background: Option<(WindowId, Option<Color>)>,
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
    let (came, comes) = channel();
    let (paths, first) = (Arc::clone(paths), Mutex::new(true));
    serve(
        claim,
        move |knock| drop(knocks.send(Message::Knock(knock))),
        move |ask: Ask, line, reply| {
            // If nobody waits for the first any more, it came late, and is done all the same.
            came.send(()).unwrap_or(());
            if let Some(line) = line {
                // What was not saved the last time is left for the first command that wants a window of ours, but for the file that the host asks for.
                let line = Arc::new((Mutex::new(Some(line)), reply));
                drop(opens.send(Message::There(There::Line(line))));
                return;
            }
            // Held while the first reads, so that a second command does not open a file that is about to be recovered.
            let mut first = match first.lock() {
                Ok(first) => first,
                // One that reads has failed. What is left is offered the next time.
                Err(poisoned) => poisoned.into_inner(),
            };
            let token = String::from_utf8(ask.token).ok().filter(|token| !token.is_empty());
            let command = Command { reply: Arc::new(reply), token };
            let mut wanted =
                Wanted { new_window: ask.new_window, command: Some(command), ..Wanted::default() };
            if std::mem::take(&mut *first) {
                let size = recovery_folder("foresheet").map_or(0, |folder| size_of_all(&folder));
                tell_large(&mut wanted, "what was not saved", size, &opens);
                wanted.recovered = recover(&opens);
            }
            let wanted = read(wanted, ask.targets, true, &paths, &opens);
            drop(opens.send(Message::Open(Arc::new(Mutex::new(Some(wanted))))));
        },
    )?;
    let wait = move || {
        if nobody_came(&comes, FIRST) {
            drop(late.send(Message::NobodyCame));
        }
    };
    thread::Builder::new().name("first".into()).spawn(wait).map(drop)
}

/// Waits for the first command. Once it is there its files may take as long as they do: a disk can be slow.
fn nobody_came(comes: &Receiver<()>, patience: Duration) -> bool {
    comes.recv_timeout(patience).is_err()
}

/// Shows files and is asked by nobody.
pub(crate) fn alone(targets: Vec<Target>, until_shown: Option<Steps>) -> Result<(), Failure> {
    let measures = until_shown.is_some();
    let mut steps = until_shown.unwrap_or_default();
    let mut failed = Vec::new();
    let ran = run(Options::new("foresheet"), |program| {
        steps.done("fonts and display");
        let mut foresheet = Foresheet::new(program);
        let recovered = if measures { Vec::new() } else { recover(&foresheet.proxy) };
        let wanted = Wanted { recovered, new_window: true, ..Wanted::default() };
        let mut wanted = read(wanted, targets, true, &foresheet.paths, &foresheet.proxy);
        steps.done("file read");
        failed = std::mem::take(&mut wanted.failed);
        if !failed.is_empty() && wanted.files.is_empty() && wanted.recovered.is_empty() {
            return Ok(foresheet);
        }
        foresheet.open(program, wanted)?;
        if measures {
            steps.done("window asked for");
            foresheet.until_shown = Some(steps);
        }
        Ok(foresheet)
    });
    // What the user wants to know is why there was no file, and not what became of the program without one.
    if failed.is_empty() {
        return Ok(ran?);
    }
    Err(failed.join("\n").into())
}

/// Shows files in the window of another program, which has given us this line (docs/plan.md, section 9). Only if the program that has all windows
/// cannot do it: this is then another, beside that.
pub(crate) fn embedded(line: OwnedFd) -> Result<(), Failure> {
    // The host's terminal is not ours, and what is unsaved outlives the host.
    leave_session();
    run(Options::new("foresheet"), |program| {
        program.serve(line, |asked| Message::There(There::Show(asked)));
        Ok(Foresheet::new(program))
    })?;
    Ok(())
}

/// Reads a file to be shown in another program's window. If it was not saved the last time, that is what is shown.
fn read_one(path: &Path, proxy: &Proxy<Message>) -> Result<Loaded, String> {
    let found = recovery_folder("foresheet").and_then(|folder| Found::look(&folder, MOST).ok());
    let mut left = found.map(|found| found.left).unwrap_or_default().into_iter();
    // The others stay where they are, for the next start of a program with windows.
    let own = left.find(|left| left.kept.path.as_ref().is_some_and(|own| is_same(own, path)));
    drop(left);
    if let Some(loaded) = own.and_then(|own| Loaded::recover(own, proxy)) {
        return Ok(loaded);
    }
    Loaded::read(path, false, proxy).map_err(|why| why.to_string())
}

/// Opens files as a command does, in the program that has the windows.
fn open_outside(paths: Vec<PathBuf>) {
    let Ok(program) = env::current_exe() else { return };
    let mut command = process::Command::new(program);
    command.arg("--").args(paths).stdin(Stdio::null()).stdout(Stdio::null());
    // It has to be waited for, or it stays as a dead process.
    let wait = move || drop(command.status());
    drop(thread::Builder::new().name("outside".into()).spawn(wait));
}

/// What was not saved when a program stopped. For a thread that may wait.
fn recover(proxy: &Proxy<Message>) -> Vec<Loaded> {
    let found = recovery_folder("foresheet").and_then(|folder| Found::look(&folder, MOST).ok());
    let left = found.map(|found| found.left).unwrap_or_default();
    left.into_iter().filter_map(|left| Loaded::recover(left, proxy)).collect()
}

/// Reads what is wanted, but for what is open already. With `makes`, what is not there yet is begun. For a thread that may wait.
fn read(
    mut wanted: Wanted,
    targets: Vec<Target>,
    makes: bool,
    paths: &SharedPaths,
    proxy: &Proxy<Message>,
) -> Wanted {
    // If a thread has failed while it had them, a file may be opened twice. Saving notices.
    let mut open = paths.lock().map(|paths| paths.clone()).unwrap_or_default();
    let path = |file: &Loaded| Some((file.id, file.document.as_ref()?.path().to_owned()));
    open.extend(wanted.recovered.iter().filter_map(path));
    for target in targets {
        let known = open.iter().find(|(_, path)| is_same(path, &target.path));
        let what = if let Some((id, _)) = known {
            What::IsOpen(*id)
        } else {
            let size = fs::metadata(&target.path).ok().filter(fs::Metadata::is_file);
            let size = size.map_or(0, |found| found.len());
            // One that is too long is refused at once.
            if usize::try_from(size).is_ok_and(|size| size <= MOST) {
                let name = target.path.file_name().unwrap_or_default().to_string_lossy();
                tell_large(&mut wanted, &name, size, proxy);
            }
            match Loaded::read(&target.path, makes, proxy) {
                Ok(loaded) => {
                    open.push((loaded.id, target.path));
                    What::Read(Box::new(loaded))
                }
                Err(why) => {
                    wanted.failed.push(format!("{}: {why}", target.path.display()));
                    continue;
                }
            }
        };
        wanted.files.push((what, target.place));
    }
    wanted
}

/// The bytes of all files in a folder.
fn size_of_all(folder: &Path) -> u64 {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter_map(|file| Some(file.metadata().ok()?.len())).fold(0, u64::saturating_add)
}

/// Has it said in a window that something large is being read.
fn tell_large(wanted: &mut Wanted, name: &str, size: u64, proxy: &Proxy<Message>) {
    /// The number of the next.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if size < LARGE {
        return;
    }
    let number = *wanted.reading.get_or_insert_with(|| NEXT.fetch_add(1, Ordering::Relaxed));
    let size = in_words(usize::try_from(size).unwrap_or(usize::MAX));
    let reading = Reading {
        number,
        what: format!("Reading {name}, {size}\u{2026}"),
        new_window: wanted.new_window,
        window: wanted.window,
        token: wanted.command.as_ref().and_then(|command| command.token.clone()),
    };
    drop(proxy.send(Message::Reads(Arc::new(reading))));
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
            Message::Reads(reading) => self.reads(program, &reading)?,
            Message::Open(wanted) => {
                if let Some(wanted) = wanted.lock().ok().and_then(|mut wanted| wanted.take()) {
                    self.open_for(program, wanted)?;
                }
                self.first = None;
            }
            Message::NobodyCame => self.first = None,
            Message::Unanswered(files) => {
                if let Some(question) = from {
                    program.close(question);
                }
                self.close_all(program, &files, Unsaved::Keep)?;
            }
            Message::There(what) => self.there(program, from, what)?,
            Message::File(id, about) => self.heard(program, id, about)?,
            Message::Do(id, what) => self.act(program, id, what)?,
            Message::Key(what) => {
                if let Some(id) = from.and_then(|window| self.seen_in(program, window)) {
                    self.act(program, id, what)?;
                }
            }
            Message::Around(what) => {
                if let Some(window) = from {
                    self.around(program, window, what)?;
                }
            }
            Message::Selected(tab) => self.selected(program, tab)?,
            Message::CloseTab(tab) => {
                let file = self.tabs.iter().find(|one| one.id == tab).map(|tab| tab.pane.file);
                self.ask_to_close(program, from, file.into_iter().collect())?;
            }
            Message::TabOut(tab) => self.move_tab(program, tab, None)?,
            Message::TabCame(tab, before) => {
                self.move_tab(program, tab, from.map(|window| (window, before)))?;
            }
            Message::Dropped(got) => {
                let (files, failed) = dropped::read(&got);
                self.open_paths(files, failed, from);
            }
            Message::Close(files, unsaved) => self.close_all(program, &files, unsaved)?,
            Message::Asked(event) => self.answered(program, event)?,
            Message::Go => self.go(program)?,
            Message::WindowClosed => {
                if let Some(window) = from {
                    self.window_closed(program, window)?;
                }
            }
            Message::Nothing => {}
            Message::Focused => {
                // Where nothing tells of commits, as on a network drive, they are seen now.
                let seen = from.and_then(|window| self.seen_in(program, window));
                if let Some(file) = seen.and_then(|id| self.files.get_mut(&id)) {
                    file.ask_git();
                }
            }
            Message::Background(text) => {
                if let Some(color) = read_color(&text) {
                    self.look.background = Some(color);
                    self.set_look(program, false)?;
                }
            }
            Message::KeepBackground => {
                if let Some((window, _)) = self.asks_background.take() {
                    self.look.keep();
                    program.close(window);
                }
            }
            Message::BackgroundClosed => {
                // Without an answer it is what it was.
                if let Some((_, before)) = self.asks_background.take() {
                    self.look.background = before;
                    self.set_look(program, true)?;
                }
            }
            Message::Git(folders) => {
                for file in self.files.values_mut() {
                    if file.changed.folders().iter().any(|own| folders.contains(&own.path)) {
                        file.ask_git();
                    }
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

impl Drop for Foresheet {
    /// The program ends, and if the user had closed the files there would be none: the X server has gone, as at the end of a session, say.
    fn drop(&mut self) {
        for file in self.files.values() {
            file.keep_now();
        }
    }
}

/// A tab with its window.
type At<'a> = (&'a Tab, Frame, &'a mut paranoid_ui::Ui<Message>);

impl Foresheet {
    fn new(program: &Program<Message>) -> Self {
        let proxy = program.proxy();
        Self {
            proxy: program.proxy(),
            files: BTreeMap::new(),
            tabs: Vec::new(),
            paths: SharedPaths::default(),
            windows: BTreeMap::new(),
            leaving: BTreeSet::new(),
            look: Remembered::load(),
            follower: Follower::new(move |folders| drop(proxy.send(Message::Git(folders.into()))))
                .ok(),
            reading: BTreeMap::new(),
            asks: None,
            to_name: VecDeque::new(),
            goes: None,
            asks_background: None,
            first: None,
            until_shown: None,
        }
    }

    /// The document that is seen in a window.
    fn seen_in(&self, program: &mut Program<Message>, window: WindowId) -> Option<FileId> {
        let bar = self.windows.get(&window)?.bar;
        let selected = program.window(window)?.selected_tab(bar).ok()??;
        self.tabs.iter().find(|tab| tab.id == selected).map(|tab| tab.pane.file)
    }

    fn tab_of(&self, file: FileId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.pane.file == file)
    }

    fn at<'a>(&'a self, program: &'a mut Program<Message>, file: FileId) -> Option<At<'a>> {
        let tab = self.tab_of(file)?;
        Some((tab, *self.windows.get(&tab.window)?, program.window(tab.window)?))
    }

    /// Shows what is now to be said of a file.
    fn tell(&self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        if let (Some((tab, frame, ui)), Some(file)) = (self.at(program, id), self.files.get(&id)) {
            frame.tell(ui, tab, file)?;
        }
        if let (Some(tab), Some(file)) = (self.tab_of(id), self.files.get(&id)) {
            // For a window of ours this does nothing. What was said last decides what becomes of a view whose host is gone.
            let window = tab.window;
            // What the user wants thrown away is no news. Saying so again would take back that the window may close.
            if file.end != End::GivenUp {
                program.tell_host(window, HostNews::Unsaved(file.is_unsaved()));
            }
            if let Some(path) = file.path() {
                program.tell_host(window, HostNews::File(path.to_owned()));
            }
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
        let before = file.path().map(Path::to_owned);
        let is_known = matches!(about, About::Known(_));
        let is_marked = matches!(about, About::Marked(_));
        let is_edited = matches!(about, About::Edited);
        file.hear(about, || program.keep_alive());
        let now = file.path().map(Path::to_owned);
        let is_other = std::mem::take(&mut file.has_other_colors);
        let is_done = file.end == End::OnceSaved && !file.is_unsaved();
        if now != before {
            // A save under another name went wrong, and it has its old one again.
            self.tell_paths();
        }
        if is_done {
            return self.may_go(program, id);
        }
        if is_known {
            self.follow_git();
        }
        if is_marked {
            self.show_again(program, id)?;
        }
        if let (Some((tab, _, ui)), Some(file)) = (self.at(program, id), self.files.get(&id)) {
            if is_marked {
                tab.pane.set_marks(ui, file)?;
            }
            if is_other {
                tab.pane.restyle(ui)?;
            }
            if is_edited {
                tab.pane.see(ui, file)?;
            }
        }
        self.tell(program, id)?;
        self.may_stay(program, id);
        Ok(())
    }

    /// Does something with a document.
    fn act(&mut self, program: &mut Program<Message>, id: FileId, what: Do) -> Result<(), UiError> {
        match what {
            Do::Edited => return self.heard(program, id, About::Edited),
            Do::Moved => {
                if let Some((tab, _, ui)) = self.at(program, id) {
                    tab.pane.tell_place(ui)?;
                }
                self.see(program, id)?;
            }
            Do::Act(button) => return self.press(program, id, button),
            Do::Menu => self.open_menu(program, id)?,
            Do::Save => return self.save(program, id),
            Do::SaveAs => {
                self.to_name.push_back(id);
                return self.ask_for_name(program);
            }
            Do::Reload => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.reload();
                }
            }
            Do::OpenFind => {
                if let Some((tab, _, ui)) = self.at(program, id) {
                    tab.pane.open_find(ui)?;
                }
            }
            Do::Find(what) => {
                if what == Finding::Close {
                    self.act(program, id, Do::HideChange)?;
                }
                if let Some((tab, _, ui)) = self.at(program, id) {
                    tab.pane.find(ui, what)?;
                }
            }
            Do::GoToLine => self.ask_for_line(program, id)?,
            Do::Carets(what) => return self.make_carets(program, id, what),
            Do::AltEnter => return self.alt_enter(program, id),
            Do::Change(which) => return self.go_to_change(program, id, which),
            Do::PutBack => {
                let shown = self.tab_of(id).and_then(|tab| tab.pane.shown.as_ref());
                let shown = shown.map(|shown| shown.number);
                if let (Some(number), Some(file)) = (shown, self.files.get_mut(&id)) {
                    file.put_back(number);
                    self.act(program, id, Do::HideChange)?;
                    return self.heard(program, id, About::Edited);
                }
            }
            Do::HideChange => {
                let tab = self.tabs.iter_mut().find(|tab| tab.pane.file == id);
                if let Some(tab) = tab
                    && let Some(ui) = program.window(tab.window)
                {
                    tab.pane.hide_change(ui)?;
                    ui.focus(tab.pane.editor)?;
                }
            }
            Do::Scrolled => self.see(program, id)?,
            Do::Look(look) => self.look(program, id, look)?,
            Do::Fact(fact) => {
                if let (Some((tab, _, ui)), Some(file)) =
                    (self.at(program, id), self.files.get(&id))
                {
                    tab.pane.open_fact(ui, file, &self.look, fact)?;
                }
            }
            Do::Language(language) => {
                if let (Some((tab, _, ui)), Some(file)) =
                    (self.at(program, id), self.files.get(&id))
                {
                    file.set_language(language);
                    tab.pane.restyle(ui)?;
                }
                self.see(program, id)?;
                return self.tell(program, id);
            }
            Do::Indent(indent) => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.set_indent(indent);
                }
                return self.tell(program, id);
            }
            Do::ReadAs(encoding) => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.read_as(Some(encoding));
                }
            }
            Do::SaveAsEncoding(encoding) => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.set_encoding(encoding);
                }
                return self.tell(program, id);
            }
            Do::Ends(ends) => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.set_line_ends(ends);
                }
                return self.heard(program, id, About::Edited);
            }
        }
        Ok(())
    }

    fn there(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        what: There,
    ) -> Result<(), UiError> {
        match what {
            There::Line(line) => {
                if let Some(taken) = line.0.lock().ok().and_then(|mut line| line.take()) {
                    program.serve(taken, |asked| Message::There(There::Show(asked)));
                    line.1.open();
                }
                self.first = None;
            }
            There::Moved => {
                if let Some(window) = from {
                    self.dress(program, window)?;
                }
            }
            There::Opened(path, is_open) => {
                if !is_open {
                    self.open_here(program, vec![path]);
                }
            }
            There::Show(asked) => self.show(program, asked)?,
            There::Showing(read) => {
                if let Some(loaded) = read.read.lock().ok().and_then(|mut read| read.take()) {
                    self.showing(program, &read.asked, loaded)?;
                }
            }
        }
        Ok(())
    }

    /// Opens files in a window of ours.
    fn open_here(&mut self, program: &Program<Message>, paths: Vec<PathBuf>) {
        if self.last_used(program).is_some() {
            self.open_paths(paths, Vec::new(), None);
        } else {
            // There are only views in another program's windows.
            open_outside(paths);
        }
    }

    /// One document has one place: if a file is open, that comes forward, in a window of ours or a host's, and the host that asks hears so.
    fn is_elsewhere(
        &mut self,
        program: &mut Program<Message>,
        asked: &ViewAsked,
    ) -> Result<bool, UiError> {
        let known = self
            .files
            .values()
            .find(|file| file.path().is_some_and(|path| is_same(path, &asked.path)));
        let Some(tab) = known.and_then(|file| self.tab_of(file.id)) else { return Ok(false) };
        let (window, tab) = (tab.window, tab.id);
        program.asked_by(asked.token.as_deref());
        if let Some((frame, ui)) = self.windows.get(&window).zip(program.window(window)) {
            ui.select_tab(frame.bar, tab)?;
        }
        self.selected(program, tab)?;
        program.raise(window);
        program.shown_elsewhere(asked);
        Ok(true)
    }

    /// Another program wants to show a file in its window.
    fn show(&mut self, program: &mut Program<Message>, asked: ViewAsked) -> Result<(), UiError> {
        if self.is_elsewhere(program, &asked)? {
            return Ok(());
        }
        let proxy = self.proxy.clone();
        let host = asked.clone();
        let read = move || {
            let read = read_one(&asked.path, &proxy);
            let read = Showing { asked, read: Mutex::new(Some(read)) };
            drop(proxy.send(Message::There(There::Showing(Arc::new(read)))));
        };
        if let Err(why) = thread::Builder::new().name("show".into()).spawn(read) {
            program.refuse(&host, why.to_string());
        }
        Ok(())
    }

    /// It was read, or not.
    fn showing(
        &mut self,
        program: &mut Program<Message>,
        asked: &ViewAsked,
        read: Result<Loaded, String>,
    ) -> Result<(), UiError> {
        let loaded = match read {
            Ok(loaded) => loaded,
            Err(why) => {
                program.refuse(asked, why);
                return Ok(());
            }
        };
        // Two may have asked for it at the same time.
        if self.is_elsewhere(program, asked)? {
            return Ok(());
        }
        // If the host is gone meanwhile, nobody wants it.
        let (window, frame) = match Frame::open(program, &self.look, Some(asked)) {
            Ok(opened) => opened,
            Err(UiError::Gone) => return Ok(()),
            Err(why) => return Err(why),
        };
        self.windows.insert(window, frame);
        let id = loaded.id;
        self.add(program, loaded, Some(window))?;
        let number = |number: u32| NonZeroUsize::new(usize::try_from(number).ok()?);
        let place = asked.line.and_then(|(line, column)| {
            Some(Place { line: number(line)?, column: number(column).unwrap_or(NonZeroUsize::MIN) })
        });
        if let (Some(place), Some((tab, _, ui))) = (place, self.at(program, id)) {
            go_to(ui, tab.pane.editor, place)?;
        }
        Ok(())
    }

    /// A view whose host is gone is a window of ours, and has what those have.
    fn dress(&self, program: &mut Program<Message>, window: WindowId) -> Result<(), UiError> {
        let is_bare = program.is_in_host(window);
        if let Some((frame, ui)) = self.windows.get(&window).zip(program.window(window)) {
            frame.set_bare(ui, is_bare)?;
        }
        Ok(())
    }

    /// A window has gone. One of ours asks before, and has no files any more. A view goes with its file, and only now is thrown away what the user has given up.
    fn window_closed(
        &mut self,
        program: &mut Program<Message>,
        window: WindowId,
    ) -> Result<(), UiError> {
        self.windows.remove(&window);
        self.leaving.remove(&window);
        let (gone, tabs) =
            std::mem::take(&mut self.tabs).into_iter().partition(|tab| tab.window == window);
        self.tabs = tabs;
        let gone: Vec<Tab> = gone;
        for id in gone.into_iter().map(|tab| tab.pane.file) {
            if self.files.get(&id).is_some_and(|file| file.is_unsaved() && file.end != End::GivenUp)
            {
                self.put(program, id, None, None)?;
            } else {
                self.close(program, id)?;
            }
        }
        Ok(())
    }

    /// Does something with a window, or with what is seen in it.
    fn around(
        &mut self,
        program: &mut Program<Message>,
        window: WindowId,
        what: Around,
    ) -> Result<(), UiError> {
        let seen = self.seen_in(program, window);
        if program.is_in_host(window) && !matches!(what, Around::Open | Around::CloseWindow) {
            // All else around a document is the host's.
            return Ok(());
        }
        match what {
            Around::New => {
                let loaded = Loaded::untitled(&self.proxy);
                self.add(program, loaded, Some(window))?;
            }
            Around::NewWindow => {
                let loaded = Loaded::untitled(&self.proxy);
                self.add(program, loaded, None)?;
            }
            Around::Open => {
                // A host is asked for one file each time.
                let is_in_host = program.is_in_host(window);
                let request =
                    if is_in_host { FileRequest::open() } else { FileRequest::open_several() };
                let mut request = request.follows(window);
                let path = seen.and_then(|id| self.files.get(&id)?.path());
                if let Some(folder) = path.and_then(Path::parent) {
                    request = request.folder(folder);
                }
                self.ask(program, request, AsksFor::Files(window))?;
            }
            Around::Recent(at) => {
                let path = self.look.recent.get(at).cloned();
                self.open_paths(path.into_iter().collect(), Vec::new(), Some(window));
            }
            Around::SaveAll => {
                let unsaved = self.files.values().filter(|file| file.is_unsaved());
                for id in unsaved.map(|file| file.id).collect::<Vec<_>>() {
                    self.save(program, id)?;
                }
            }
            Around::CloseTab => {
                self.ask_to_close(program, Some(window), seen.into_iter().collect())?;
            }
            Around::ToNewWindow => {
                if let Some(tab) = seen.and_then(|id| self.tab_of(id)).map(|tab| tab.id) {
                    self.move_tab(program, tab, None)?;
                }
            }
            Around::CloseWindow => {
                if !self.has_tabs(window) {
                    // It waits for a file, and the user does not.
                    program.close(window);
                    return Ok(());
                }
                let files = self.tabs.iter().filter(|tab| tab.window == window);
                self.ask_to_close(program, Some(window), files.map(|tab| tab.pane.file).collect())?;
            }
        }
        Ok(())
    }

    /// Hears of commits in the repositories of what is open.
    fn follow_git(&self) {
        if let Some(follower) = &self.follower {
            let mut folders: Vec<_> =
                self.files.values().flat_map(|file| file.changed.folders()).cloned().collect();
            folders.sort_unstable();
            folders.dedup();
            follower.follow(&folders);
        }
    }

    /// The changes are others now. The old text that is shown is that of the change which is there now, or of none.
    fn show_again(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.pane.file == id) else { return Ok(()) };
        let (Some(file), Some(ui)) = (self.files.get(&id), program.window(tab.window)) else {
            return Ok(());
        };
        tab.pane.tell_old(ui, file)
    }

    /// Goes to a change, by its number or from where the caret is.
    fn go_to_change(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        which: Which,
    ) -> Result<(), UiError> {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.pane.file == id) else { return Ok(()) };
        let (Some(file), Some(ui)) = (self.files.get(&id), program.window(tab.window)) else {
            return Ok(());
        };
        let changes = file.changed.changes();
        let line = ui.view(tab.pane.editor)?.line_and_column().0;
        let number = match which {
            Which::Number(number) => Some(number),
            Which::Here => {
                let here = changes.iter().position(|change| at(change).contains(&line));
                here.or_else(|| beside(&changes, line, true))
            }
            Which::Last => beside(&changes, line, false),
            Which::Next => beside(&changes, line, true),
        };
        let is_wanted = matches!(which, Which::Here | Which::Number(_));
        if let Some(number) = number {
            tab.pane.show_change(ui, file, number, is_wanted)?;
        }
        ui.focus(tab.pane.editor)?;
        self.tell(program, id)
    }

    fn open_menu(&self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let is_in_host = self.tab_of(id).is_some_and(|tab| program.is_in_host(tab.window));
        let (Some((tab, _, ui)), Some(file)) = (self.at(program, id), self.files.get(&id)) else {
            return Ok(());
        };
        let own = self.tabs.iter().filter(|other| other.window == tab.window);
        let window = pane::Window {
            has_several_tabs: own.count() > 1,
            has_unsaved: self.files.values().any(File::is_unsaved),
        };
        let window = (!is_in_host).then_some(window);
        tab.pane.open_menu(ui, file, &self.look, window)
    }

    fn make_carets(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        what: Carets,
    ) -> Result<(), UiError> {
        let Some((tab, _, ui)) = self.at(program, id) else { return Ok(()) };
        let is_too_many = tab.pane.make_carets(ui, what)?;
        self.made_carets(program, id, is_too_many)
    }

    /// Selects all that is found, or without the bar for that shows the old text of a change.
    fn alt_enter(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let Some((tab, _, ui)) = self.at(program, id) else { return Ok(()) };
        if !tab.pane.is_finding() {
            return self.go_to_change(program, id, Which::Here);
        }
        let is_too_many = tab.pane.select_found(ui)?;
        self.made_carets(program, id, is_too_many)
    }

    fn made_carets(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        is_too_many: bool,
    ) -> Result<(), UiError> {
        if let Some(file) = self.files.get_mut(&id).filter(|_| is_too_many) {
            file.too_many_carets();
            self.tell(program, id)?;
        }
        self.see(program, id)
    }

    /// The lines that are seen get their colours first.
    fn see(&self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        if let (Some((tab, _, ui)), Some(file)) = (self.at(program, id), self.files.get(&id)) {
            tab.pane.see(ui, file)?;
        }
        Ok(())
    }

    /// Shows all texts in another way.
    fn look(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        what: Look,
    ) -> Result<(), UiError> {
        // So many percent at a time.
        const STEP: u16 = 10;
        let look = &mut self.look;
        let size = match what {
            Look::Larger => look.size.saturating_add(STEP),
            Look::Smaller => look.size.saturating_sub(STEP),
            Look::AsLargeAsOthers => 100,
            Look::Wrap => {
                look.wraps = !look.wraps;
                look.size
            }
            Look::Numbers => {
                look.numbers = !look.numbers;
                look.size
            }
            Look::Background(color) => {
                look.background = color;
                look.size
            }
            Look::Tab(letters) => {
                look.tab = letters;
                look.size
            }
            Look::AskForBackground => return self.ask_for_background(program, id),
        };
        look.size = size.clamp(*SIZES.start(), *SIZES.end());
        self.set_look(program, true)
    }

    /// Asks for a colour. What is typed is seen at once.
    fn ask_for_background(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
    ) -> Result<(), UiError> {
        let Some(window) = self.tab_of(id).map(|tab| tab.window) else { return Ok(()) };
        let before = self.look.background;
        let now = write_color(theme(before).view);
        let window = Window::new("Background").follows(window).modal();
        let opened = program.open(window.on_closed(Message::BackgroundClosed), |ui| {
            let row = ui.add(ui.root(), Row::new())?;
            ui.add(row, Label::new("Colour, such as #1e1e1e"))?;
            let entry = Entry::new().value(&now).columns(10);
            let entry = entry.on_change(|text| Message::Background(text.to_owned()));
            let entry = ui.add_expanding(row, entry.on_submit(Message::KeepBackground))?;
            let row = ui.add(ui.root(), Row::new())?;
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", Message::Nothing).closes())?;
            ui.add(row, Button::new("Use It", Message::KeepBackground))?;
            ui.focus(entry)
        })?;
        self.asks_background = opened.map(|(window, ())| (window, before));
        Ok(())
    }

    /// Shows all texts as is wanted now, and remembers that if it is to stay.
    fn set_look(&mut self, program: &mut Program<Message>, stays: bool) -> Result<(), UiError> {
        if stays {
            self.look.keep();
        }
        for &window in self.windows.keys() {
            if let Some(ui) = program.window(window) {
                ui.set_theme(theme(self.look.background));
            }
        }
        for tab in &self.tabs {
            let (Some(ui), Some(file)) =
                (program.window(tab.window), self.files.get(&tab.pane.file))
            else {
                continue;
            };
            tab.pane.set_look(ui, file, &self.look)?;
        }
        if !stays {
            return Ok(());
        }
        for window in self.windows.keys().copied().collect::<Vec<_>>() {
            if let Some(id) = self.seen_in(program, window)
                && let Some((tab, _, ui)) = self.at(program, id)
            {
                ui.focus(tab.pane.editor)?;
            }
        }
        Ok(())
    }

    /// A button of a notice.
    fn press(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        button: usize,
    ) -> Result<(), UiError> {
        let Some(what) = self.files.get(&id).and_then(|file| act(file, button)) else {
            return Ok(());
        };
        if what == Act::Redo
            && let Some((tab, _, ui)) = self.at(program, id)
        {
            ui.update_view(tab.pane.editor, Editor::redo)?;
        }
        let Some(file) = self.files.get_mut(&id) else { return Ok(()) };
        if what == Act::Redo {
            file.hear(About::Edited, || program.keep_alive());
        }
        // A text without a name, which was recovered, say.
        let needs_name = file.path().is_none() && matches!(what, Act::SaveAnyway | Act::SaveUtf8);
        file.act(what, || program.keep_alive());
        if let Some((tab, _, ui)) = self.at(program, id) {
            ui.focus(tab.pane.editor)?;
        }
        self.tell(program, id)?;
        if what == Act::Replace {
            self.act(program, id, Do::OpenFind)?;
        }
        if needs_name || what == Act::SaveAs {
            self.to_name.push_back(id);
            self.ask_for_name(program)?;
        }
        Ok(())
    }

    fn save(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let Some(file) = self.files.get_mut(&id) else { return Ok(()) };
        if file.path().is_none() {
            self.to_name.push_back(id);
            return self.ask_for_name(program);
        }
        file.save(|| program.keep_alive());
        self.tell(program, id)?;
        self.may_stay(program, id);
        Ok(())
    }

    /// Opens a dialog, unless one is open: that comes forward.
    fn ask(
        &mut self,
        program: &mut Program<Message>,
        request: FileRequest,
        what: AsksFor,
    ) -> Result<(), UiError> {
        if self.asks.is_none() {
            let dialog = request.start(program, Message::Asked)?;
            self.asks = dialog.map(|dialog| (dialog, what));
        }
        Ok(())
    }

    /// Asks for a name for the next that needs one.
    fn ask_for_name(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        while self.asks.is_none()
            && let Some(id) = self.to_name.pop_front()
        {
            let (Some(tab), Some(file)) = (self.tab_of(id), self.files.get(&id)) else { continue };
            let (window, tab) = (tab.window, tab.id);
            let name =
                if file.path().is_some() { file.name() } else { format!("{}.txt", file.name()) };
            let mut request = FileRequest::save(name).follows(window);
            if let Some(folder) = file.path().and_then(Path::parent) {
                request = request.folder(folder);
            }
            // The user sees which it is about.
            if let Some((tab, frame, ui)) = self.at(program, id) {
                ui.select_tab(frame.bar, tab.id)?;
            }
            self.selected(program, tab)?;
            self.ask(program, request, AsksFor::NameOf(id))?;
        }
        Ok(())
    }

    /// Something has happened in the dialog.
    fn answered(
        &mut self,
        program: &mut Program<Message>,
        event: FileEvent,
    ) -> Result<(), UiError> {
        let Some((dialog, what)) = &mut self.asks else { return Ok(()) };
        let (answer, what) = (dialog.update(program, event)?, *what);
        if answer == FileAnswer::Waiting {
            return Ok(());
        }
        self.asks = None;
        match (answer, what) {
            (FileAnswer::Open(paths), AsksFor::Files(window)) if program.is_in_host(window) => {
                for path in paths {
                    // What it is, the host finds out as for any other file.
                    if let Some(file) = EmbedFile::new(&path, "") {
                        program.open_in_host(window, file, |is_open| {
                            Message::There(There::Opened(path, is_open))
                        });
                    }
                }
            }
            (FileAnswer::Open(paths), AsksFor::Files(_)) => self.open_here(program, paths),
            (FileAnswer::Save { path, replaces }, AsksFor::NameOf(id)) => {
                let other = self.files.values().find(|file| {
                    file.id != id && file.path().is_some_and(|known| is_same(known, &path))
                });
                let other = other.map(File::name);
                if let Some(file) = self.files.get_mut(&id) {
                    match other {
                        Some(name) => file.is_open_elsewhere(&name),
                        // Its own name again is a save like any other, which asks if somebody else has written it.
                        None if file.path() == Some(&path) => file.save(|| program.keep_alive()),
                        None => {
                            file.save_as(path.clone(), replaces, || program.keep_alive());
                            self.remember(&path);
                        }
                    }
                }
                self.tell_paths();
                self.tell(program, id)?;
            }
            (FileAnswer::Cancelled, AsksFor::NameOf(id)) => {
                if let Some(file) = self.files.get_mut(&id) {
                    file.end = End::Open;
                }
            }
            (
                FileAnswer::Waiting
                | FileAnswer::Cancelled
                | FileAnswer::Open(_)
                | FileAnswer::Save { .. },
                _,
            ) => {}
        }
        self.ask_for_name(program)
    }

    /// Opens files that the user has chosen here. They are read on a thread. `failed` says what is wrong with others.
    fn open_paths(&self, files: Vec<PathBuf>, failed: Vec<String>, window: Option<WindowId>) {
        if files.is_empty() && failed.is_empty() {
            return;
        }
        let (paths, proxy) = (Arc::clone(&self.paths), self.proxy.clone());
        let targets = files.into_iter().map(|path| Target { path, place: None }).collect();
        let wanted = Wanted { failed, window, ..Wanted::default() };
        let open = move || {
            let wanted = read(wanted, targets, false, &paths, &proxy);
            drop(proxy.send(Message::Open(Arc::new(Mutex::new(Some(wanted))))));
        };
        // Without a thread nothing happens, and the user tries again.
        drop(thread::Builder::new().name("open".into()).spawn(open));
    }

    fn ask_for_line(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let (Some(tab), Some(file)) = (self.tab_of(id), self.files.get(&id)) else { return Ok(()) };
        let last = file.text.copy().lines();
        let window = Window::new("Go to Line").follows(tab.window).modal();
        let opened = program.open(window, |ui| {
            let row = ui.add(ui.root(), Row::new())?;
            ui.add(row, Label::new(format!("Line (1 to {last})")))?;
            let line = ui.add_expanding(row, Entry::new().on_submit(Message::Go))?;
            let row = ui.add(ui.root(), Row::new())?;
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", Message::Nothing).closes())?;
            ui.add(row, Button::new("Go", Message::Go))?;
            ui.focus(line)?;
            Ok(line)
        })?;
        self.goes = opened.map(|(window, line)| (window, line, id));
        Ok(())
    }

    fn go(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, line, id)) = self.goes.take() else { return Ok(()) };
        let line = program
            .window(window)
            .map(|ui| ui.get(line).map(|line| line.text().trim().parse().ok()))
            .transpose()?;
        program.close(window);
        // Anything but a number goes nowhere, and one that is too large to the last line.
        if let (Some(line), Some((tab, _, ui))) = (line.flatten(), self.at(program, id)) {
            go_to(ui, tab.pane.editor, Place { line, column: NonZeroUsize::MIN })?;
            ui.focus(tab.pane.editor)?;
        }
        self.tell(program, id)
    }

    fn has_tabs(&self, window: WindowId) -> bool {
        self.tabs.iter().any(|tab| tab.window == window)
    }

    /// Shows that a large file is being read, in the window that it will be in.
    fn reads(&mut self, program: &mut Program<Message>, what: &Reading) -> Result<(), UiError> {
        let known = self.reading.get(&what.number).copied();
        let window = if let Some(window) = known {
            window
        } else {
            program.asked_by(what.token.as_deref());
            let own = what.window.filter(|window| self.windows.contains_key(window));
            let own = own.or_else(|| self.last_used(program)).filter(|_| !what.new_window);
            let window = if let Some(window) = own {
                window
            } else {
                let (window, frame) = Frame::open(program, &self.look, None)?;
                self.windows.insert(window, frame);
                window
            };
            self.reading.insert(what.number, window);
            program.raise(window);
            window
        };
        // The user may have closed it.
        if let (Some(frame), Some(ui)) = (self.windows.get(&window), program.window(window)) {
            frame.reads(ui, Some(&what.what))?;
        }
        Ok(())
    }

    /// It has been read. What was wanted goes to the window that waited, and if the user has closed that, nowhere.
    fn has_read(
        &mut self,
        program: &mut Program<Message>,
        wanted: &mut Wanted,
    ) -> Result<Option<WindowId>, UiError> {
        let Some(window) = wanted.reading.and_then(|number| self.reading.remove(&number)) else {
            return Ok(None);
        };
        if let (Some(frame), Some(ui)) = (self.windows.get(&window), program.window(window)) {
            frame.reads(ui, None)?;
            (wanted.window, wanted.new_window) = (Some(window), false);
        } else {
            wanted.files.clear();
            wanted.is_given_up = true;
        }
        Ok(Some(window))
    }

    fn open_for(
        &mut self,
        program: &mut Program<Message>,
        mut wanted: Wanted,
    ) -> Result<(), UiError> {
        let own = self.has_read(program, &mut wanted)?;
        let failed = std::mem::take(&mut wanted.failed).join("\n");
        let is_nothing = wanted.files.is_empty()
            && wanted.recovered.is_empty()
            && (!failed.is_empty() || wanted.is_given_up);
        let command = wanted.command.as_ref();
        let reply = command.map(|command| Arc::clone(&command.reply));
        if let Some(command) = command {
            // So what comes up now gets the keyboard, though the user looked at another program.
            program.asked_by(command.token.as_deref());
        }
        if !is_nothing {
            self.open(program, wanted)?;
        }
        if let Some(window) = own.filter(|window| !self.has_tabs(*window)) {
            // Nothing came of it.
            program.close(window);
        }
        let Some(reply) = reply else {
            if !failed.is_empty() {
                let mut window = Window::new("Open");
                if let Some(parent) = program.last_used() {
                    window = window.follows(parent).modal();
                }
                Dialog::new(window, "Not opened", failed)
                    .default_button("Close", Message::Nothing)
                    .open(program)?;
            }
            return Ok(());
        };
        if !failed.is_empty() {
            reply.refuse(&failed);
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

    /// Shows files in the window that was used last, or in a new one. Without any, that window comes forward, or a new text is begun.
    /// Gives back the window of the last.
    fn open(
        &mut self,
        program: &mut Program<Message>,
        wanted: Wanted,
    ) -> Result<Option<WindowId>, UiError> {
        let Wanted { recovered, files, new_window, window, command, .. } = wanted;
        // It may have been closed meanwhile.
        let last = window.filter(|window| self.windows.contains_key(window));
        let last = last.or_else(|| self.last_used(program)).filter(|_| !new_window);
        // A new text that nobody has typed in makes room for a file.
        let blank = last.and_then(|window| self.seen_in(program, window));
        let blank = blank.filter(|id| self.files.get(id).is_some_and(File::is_blank));
        let mut window = None;
        // What comes forward: a window of ours, or one in a host's, where no other file may go.
        let mut front = None;
        for loaded in recovered {
            window = Some(self.add(program, loaded, window.or(last))?);
        }
        if files.is_empty() && window.is_none() {
            window = last;
            if window.is_none() {
                let loaded = Loaded::untitled(&self.proxy);
                window = Some(self.add(program, loaded, None)?);
            }
        }
        for (what, place) in files {
            let id = match what {
                What::IsOpen(id) => id,
                What::Read(loaded) => {
                    let path = loaded.document.as_ref().map(|document| document.path().to_owned());
                    // Two commands may have read it at the same time.
                    let known = self.files.values().find(|file| file.path() == path.as_deref());
                    if let Some(known) = known.filter(|_| path.is_some()) {
                        known.id
                    } else {
                        let id = loaded.id;
                        self.add(program, *loaded, window.or(last))?;
                        if let Some(path) = path {
                            self.remember(&path);
                        }
                        id
                    }
                }
            };
            // It was open a moment ago, and the user has closed it since: then it is as they want it.
            let Some(tab) = self.tab_of(id).map(|tab| tab.id) else { continue };
            if let (Some(file), Some(command)) = (self.files.get_mut(&id), &command) {
                file.waiting.push(Arc::clone(&command.reply));
            }
            if let Some((tab, frame, ui)) = self.at(program, id) {
                front = Some(tab.window);
                ui.select_tab(frame.bar, tab.id)?;
                if let Some(place) = place {
                    go_to(ui, tab.pane.editor, place)?;
                }
            }
            self.selected(program, tab)?;
            window = front.filter(|front| !program.is_in_host(*front)).or(window);
        }
        if let Some(blank) = blank.filter(|_| window.is_some() && self.tabs.len() > 1) {
            let is_seen = last.and_then(|window| self.seen_in(program, window)) == Some(blank);
            if !is_seen {
                self.close(program, blank)?;
            }
        }
        if let Some(front) = front.or(window) {
            program.raise(front);
        }
        Ok(window)
    }

    /// The window with documents that was used last. A question to the user may have been used later.
    fn last_used(&self, program: &Program<Message>) -> Option<WindowId> {
        // A view in another program's window has one document and no room for others.
        let is_own = |window: &WindowId| !program.is_in_host(*window);
        let last = program.last_used().filter(|window| self.windows.contains_key(window));
        last.filter(is_own).or_else(|| self.windows.keys().copied().rfind(is_own))
    }

    /// Adds a file to a window, or to a new one, and gives back which.
    fn add(
        &mut self,
        program: &mut Program<Message>,
        loaded: Loaded,
        window: Option<WindowId>,
    ) -> Result<WindowId, UiError> {
        let numbers: Vec<_> = self.files.values().filter_map(File::number).collect();
        let number = (1..=numbers.len()).find(|number| !numbers.contains(number));
        let number = number.unwrap_or(numbers.len().saturating_add(1));
        let file = File::new(loaded, number, self.proxy.clone());
        let id = file.id;
        self.files.insert(id, file);
        self.tell_paths();
        self.put(program, id, window.map(|window| (window, usize::MAX)), None)
    }

    /// Makes a tab for a file, in a window before the tab of that number, or in a new window.
    fn put(
        &mut self,
        program: &mut Program<Message>,
        id: FileId,
        to: Option<(WindowId, usize)>,
        at: Option<EditorPlace>,
    ) -> Result<WindowId, UiError> {
        let known = to.filter(|(window, _)| self.windows.contains_key(window));
        let (window, before) = if let Some(known) = known {
            known
        } else {
            let (window, frame) = Frame::open(program, &self.look, None)?;
            self.windows.insert(window, frame);
            (window, usize::MAX)
        };
        let frame = self.windows.get(&window).copied().ok_or(UiError::Gone)?;
        let ui = program.window(window).ok_or(UiError::Gone)?;
        let file = self.files.get(&id).ok_or(UiError::Gone)?;
        let tab = frame.add(ui, window, file, &self.look, (before, at))?;
        tab.pane.set_marks(ui, file)?;
        let number = tab.id;
        ui.select_tab(frame.bar, number)?;
        self.tabs.push(tab);
        self.selected(program, number)?;
        Ok(window)
    }

    /// Moves a tab to another window, or to a new one. The text is in no window, so nothing of it moves, and nothing can be lost.
    fn move_tab(
        &mut self,
        program: &mut Program<Message>,
        tab: TabId,
        to: Option<(WindowId, usize)>,
    ) -> Result<(), UiError> {
        let Some(old) = self.tabs.iter().find(|one| one.id == tab) else { return Ok(()) };
        let (id, from) = (old.pane.file, old.window);
        let is_alone = self.tabs.iter().filter(|one| one.window == from).count() == 1;
        if to.is_none() && is_alone {
            // It has a window of its own already.
            return Ok(());
        }
        let at = program
            .window(from)
            .map(|ui| ui.view(old.pane.editor).map(Editor::place))
            .transpose()?;
        // First the new one, then the old one goes.
        let window = self.put(program, id, to, at)?;
        self.take_out(program, tab)?;
        // While there were two, what is said of the file went to the old one.
        if let Some(new) = self.tab_of(id).map(|tab| tab.id) {
            self.selected(program, new)?;
        }
        program.raise(window);
        Ok(())
    }

    /// Removes a tab, and the window with the last of them.
    fn take_out(&mut self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        let Some(at) = self.tabs.iter().position(|one| one.id == tab) else { return Ok(()) };
        let tab = self.tabs.remove(at);
        let frame = self.windows.get(&tab.window).copied();
        let (Some(frame), Some(ui)) = (frame, program.window(tab.window)) else { return Ok(()) };
        frame.remove(ui, &tab)?;
        if let Some(next) = ui.selected_tab(frame.bar)? {
            return self.selected(program, next);
        }
        program.close(tab.window);
        Ok(())
    }

    /// The keyboard and the title go with the tab.
    fn selected(&self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        let Some(id) = self.tabs.iter().find(|one| one.id == tab).map(|tab| tab.pane.file) else {
            return Ok(());
        };
        if let Some((tab, _, ui)) = self.at(program, id) {
            ui.focus(tab.pane.editor)?;
        }
        self.tell(program, id)
    }

    /// Closes files, once the user has said what is to become of what is not saved.
    fn ask_to_close(
        &mut self,
        program: &mut Program<Message>,
        window: Option<WindowId>,
        files: Vec<FileId>,
    ) -> Result<(), UiError> {
        for id in &files {
            if let Some(file) = self.files.get_mut(id) {
                // Asked again, as the host did not close it the last time.
                file.end = End::Open;
            }
        }
        let unsaved: Vec<_> = files
            .iter()
            .filter_map(|id| self.files.get(id))
            .filter(|file| file.is_unsaved() && !file.is_being_saved())
            .collect();
        if unsaved.is_empty() {
            return self.close_all(program, &files, Unsaved::Discard);
        }
        // Without a window there is nobody to ask, and so nothing is closed.
        let Some(window) = window else { return Ok(()) };
        let names: Vec<String> = unsaved.iter().map(|file| file.name()).collect();
        let text = match names.as_slice() {
            [name] => format!("{name} has changes that are not saved."),
            names => format!("These have changes that are not saved:\n{}", names.join("\n")),
        };
        let files: Arc<[FileId]> = files.into();
        let close = |unsaved| Message::Close(Arc::clone(&files), unsaved);
        let question = Window::new("Close").follows(window).modal();
        // A host waits for an answer, and so Escape is one.
        let question = question.on_close(Message::Unanswered(Arc::clone(&files)));
        Dialog::new(question, "Save the changes?", text)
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
            let window = self.tab_of(id).map(|tab| tab.window);
            let Some(file) = self.files.get_mut(&id) else { continue };
            match unsaved {
                Unsaved::Keep => {
                    if let Some(window) = window {
                        program.keep_open(window);
                    }
                }
                // The user has saved it, whatever is said of the others.
                Unsaved::Save | Unsaved::Discard if file.is_unsaved() && file.is_being_saved() => {
                    file.end = End::OnceSaved;
                    self.leaving.extend(window);
                }
                Unsaved::Save if file.is_unsaved() => {
                    file.end = End::OnceSaved;
                    self.leaving.extend(window);
                    self.save(program, id)?;
                }
                Unsaved::Save | Unsaved::Discard => {
                    if file.is_unsaved() {
                        file.end = End::GivenUp;
                    }
                    self.may_go(program, id)?;
                }
            }
        }
        Ok(())
    }

    /// Nothing stands against closing a file. Our own windows close it. One in a host's has to wait for the host, as another tab there may yet say no: until
    /// then nothing is thrown away.
    fn may_go(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let window = self.tab_of(id).map(|tab| tab.window);
        let Some(window) = window.filter(|window| program.is_in_host(*window)) else {
            return self.close(program, id);
        };
        if let Some(file) = self.files.get_mut(&id).filter(|file| file.end == End::OnceSaved) {
            file.end = End::Open;
        }
        self.leaving.remove(&window);
        self.tell(program, id)?;
        program.allow_close(window);
        Ok(())
    }

    /// If a file was to close once it is saved, and that has failed, its host hears that it stays.
    fn may_stay(&mut self, program: &mut Program<Message>, id: FileId) {
        let closes = self.files.get(&id).is_some_and(|file| file.end == End::OnceSaved);
        let window = self.tab_of(id).map(|tab| tab.window);
        if let Some(window) = window.filter(|window| !closes && self.leaving.remove(window)) {
            program.keep_open(window);
        }
    }

    /// Closes a file and its tab.
    fn close(&mut self, program: &mut Program<Message>, id: FileId) -> Result<(), UiError> {
        let tab = self.tab_of(id).map(|tab| tab.id);
        let waiting = self.files.remove(&id).map(File::close).unwrap_or_default();
        self.tell_paths();
        for reply in waiting {
            // One for each file that a command asked for: with the last, all are closed.
            if let Some(reply) = Arc::into_inner(reply) {
                reply.closed();
            }
        }
        tab.map_or(Ok(()), |tab| self.take_out(program, tab))
    }

    /// This file was opened last, for the menu.
    fn remember(&mut self, path: &Path) {
        if self.look.opened(path) {
            self.look.keep();
        }
    }

    fn tell_paths(&self) {
        if let Ok(mut paths) = self.paths.lock() {
            let path = |file: &File| Some((file.id, file.path()?.to_owned()));
            *paths = self.files.values().filter_map(path).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_was_asked_does_not_end_because_reading_takes_long() {
        let (came, comes) = channel();
        came.send(()).unwrap();
        assert!(!nobody_came(&comes, Duration::ZERO));
        let (_came, comes) = channel();
        assert!(nobody_came(&comes, Duration::from_millis(1)));
    }
}
