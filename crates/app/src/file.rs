//! An open file: its text, what the disk has of it, and what would be lost. In no window, so that none can take it along.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use foresheet_changes::{changes, lines};
use foresheet_git::Known;
use foresheet_instance::Reply;
use paranoid_ui::{
    Edit, EditorText, Indent, KeepAlive, LineEnds, MOST_CARETS, Proxy, TextCopy, Version,
};
use paranoid_ui_document::{
    Document, Encoding, FileText, FileVersion, Kept, Left, News, Over, ReadError, Recovery,
    RecoveryNews, SaveError, Saved, Watch, WithChanges, recovery_folder,
};

use crate::changed::{Changed, Marks};
use crate::colors::{self, Colors, Language};
use crate::indent;
use crate::memory;
use crate::program::Message;

/// The longest file, in bytes. The editor leaves out what is beyond, so we refuse. Below that it depends on how much memory there is: `memory.rs`.
pub(crate) const MOST: usize = 2 << 30;

/// The mark of a step that brought in what another program wrote.
const THEIRS: u64 = 1;

/// How long a comparison may take before the whole text between the first and the last difference is taken as one.
const TO_COMPARE: Duration = Duration::from_secs(1);

/// Which file. No two of a program ever have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileId(u64);

impl FileId {
    pub(crate) fn new() -> Self {
        /// The number of the next.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What has happened to a file.
#[derive(Clone)]
pub(crate) enum About {
    /// The user has changed the text.
    Edited,
    Saved(Arc<Done>),
    /// Another program has written it, or removed it.
    News(Arc<News>),
    /// How to get from the text that had this number to theirs.
    Compared(Arc<Compared>),
    /// What the disk has, asked for by the user.
    Reloaded(Arc<Result<FileText, ReadError>>),
    /// A save would have to write into the file itself.
    InPlace,
    Recovery(Arc<RecoveryNews>),
    /// What git has of it.
    Known(Arc<Known>),
    /// How it differs from that.
    Marked(Marks),
    /// What its parts are.
    Colors(Arc<colors::News>),
}

/// How a save went.
pub(crate) struct Done {
    version: Version,
    encoding: Encoding,
    result: Result<Saved, SaveError>,
    /// What the file has, if that was not what the text was made from.
    theirs: Option<Arc<FileText>>,
}

pub(crate) struct Compared {
    number: u64,
    /// In order; nothing if they are not worth having one by one.
    edits: Option<Vec<Edit>>,
    ends: LineEnds,
    theirs: Arc<FileText>,
}

/// Something the user has to know, with what can be done about it.
#[derive(Clone)]
pub(crate) enum Notice {
    /// Another program has written it, and here is something unsaved. A save was asked for, or not.
    Theirs {
        theirs: Arc<FileText>,
        is_save: bool,
    },
    /// The user went back past what another program wrote.
    TakesBack,
    Gone,
    Unreadable(String),
    NotSaved(String),
    /// The encoding lacks a character.
    Unencodable(String),
    /// It could not be read again.
    NotRead(String),
    /// Another tab has the file of that name.
    IsOpen(String),
    /// More carets were asked for than there can be.
    TooManyCarets,
    Recovered,
    NoRecovery(String),
}

/// The buttons of a notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    TakeTheirs,
    KeepMine,
    SaveOver,
    SaveAnyway,
    Redo,
    SaveUtf8,
    SaveAs,
    Reload,
    /// Opens the bar for that.
    Replace,
    Dismiss,
}

impl Notice {
    /// What it says, and its buttons.
    pub(crate) fn show(&self) -> (String, [(&'static str, Act); 2]) {
        let dismiss = ("Close", Act::Dismiss);
        match self {
            Self::Theirs { is_save: false, .. } => (
                "Another program has changed this file, and here is something unsaved.".into(),
                [("Take theirs", Act::TakeTheirs), ("Keep mine", Act::KeepMine)],
            ),
            Self::Theirs { is_save: true, .. } => (
                "Not saved: another program has changed this file.".into(),
                [("Take theirs", Act::TakeTheirs), ("Save mine over it", Act::SaveOver)],
            ),
            Self::TakesBack => (
                "This takes back what another program wrote. Nothing is saved yet.".into(),
                [("Bring it back", Act::Redo), ("Save so", Act::SaveAnyway)],
            ),
            Self::Gone => (
                "The file is gone. What is here is not saved anywhere else.".into(),
                [("Save it again", Act::SaveAnyway), dismiss],
            ),
            Self::Unreadable(why) => (
                format!("The file was changed: {why}. Here is what it was."),
                [("Save over it", Act::SaveAnyway), dismiss],
            ),
            Self::NotSaved(why) => {
                (format!("Not saved: {why}."), [("Try again", Act::SaveAnyway), dismiss])
            }
            Self::Unencodable(why) => {
                (format!("Not saved: {why}."), [("Save as UTF-8", Act::SaveUtf8), dismiss])
            }
            Self::NotRead(why) => {
                (format!("Not read again: {why}."), [("Try again", Act::Reload), dismiss])
            }
            Self::IsOpen(name) => (
                format!("Not saved: {name} is open in another tab."),
                [("Another name", Act::SaveAs), dismiss],
            ),
            Self::TooManyCarets => (
                format!(
                    "More than {MOST_CARETS} carets are too many. Replace all of them instead."
                ),
                [("Replace\u{2026}", Act::Replace), dismiss],
            ),
            Self::Recovered => (
                "This was not saved when Foresheet stopped the last time.".into(),
                [("Save", Act::SaveAnyway), dismiss],
            ),
            Self::NoRecovery(why) => (
                format!("If Foresheet stops now, unsaved text is lost: {why}."),
                [("Save", Act::SaveAnyway), dismiss],
            ),
        }
    }
}

/// Why a file is not opened.
#[derive(Debug)]
pub(crate) enum NotOpened {
    Read(ReadError),
    Memory(String),
}

impl fmt::Display for NotOpened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // In bytes nobody reads it.
            Self::Read(ReadError::TooLong { most }) => {
                write!(f, "the file has more than {}", memory::in_words(*most))
            }
            Self::Read(why) => why.fmt(f),
            Self::Memory(why) => f.write_str(why),
        }
    }
}

/// A file as a thread has read it, to become a [`File`].
pub(crate) struct Loaded {
    pub(crate) id: FileId,
    /// None while it has no name.
    pub(crate) document: Option<Document>,
    encoding: Encoding,
    is_guess: bool,
    over: Over,
    copy: TextCopy,
    /// What its lines are put in with, if that can be seen.
    indent: Option<Indent>,
    /// What was not saved the last time, and is again.
    kept: Option<(Kept, Recovery)>,
    watch: Option<Watch>,
}

impl Loaded {
    /// Reads a file. With `makes` one that is not there yet is begun.
    pub(crate) fn read(
        path: &Path,
        makes: bool,
        proxy: &Proxy<Message>,
    ) -> Result<Self, NotOpened> {
        let refuse = |bytes: usize, lines: usize, free: Option<usize>| {
            memory::refuse(bytes, lines, free).map_or(Ok(()), |why| Err(NotOpened::Memory(why)))
        };
        let free = memory::free();
        // By its size alone, before it is read, and then by its lines, which take more than their text.
        let size = path.metadata().map_or(0, |found| found.len());
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        if size > MOST {
            return Err(NotOpened::Read(ReadError::TooLong { most: MOST }));
        }
        refuse(size, 0, free)?;
        let (document, text) = match Document::open(path, MOST) {
            Ok((document, text)) => {
                let ends = text.text.bytes().filter(|&byte| byte == b'\n').count();
                refuse(text.text.len(), ends, free)?;
                (document, Some(text))
            }
            // In a folder that is there. Otherwise it is a mistake, which is better told now than when it is saved.
            Err(ReadError::Missing) if makes && path.parent().is_some_and(Path::is_dir) => {
                (Document::at(path, MOST), None)
            }
            Err(why) => return Err(NotOpened::Read(why)),
        };
        Ok(Self::new(FileId::new(), Some(document), text.as_ref(), proxy))
    }

    /// A text that has no file yet.
    pub(crate) fn untitled(proxy: &Proxy<Message>) -> Self {
        Self::new(FileId::new(), None, None, proxy)
    }

    fn new(
        id: FileId,
        document: Option<Document>,
        text: Option<&FileText>,
        proxy: &Proxy<Message>,
    ) -> Self {
        // Without a watch, saving still notices.
        let watch = document.as_ref().and_then(|document| watch(id, document, proxy));
        let (encoding, is_guess) =
            text.map_or_else(Default::default, |text| (text.encoding, text.is_guess));
        let plain = text.map_or("", |text| text.text.as_str());
        Self {
            id,
            document,
            encoding,
            is_guess,
            copy: TextCopy::new(plain),
            indent: indent::find(plain),
            over: text.map_or(Over::Nothing, |text| Over::Version(text.version)),
            kept: None,
            watch,
        }
    }

    /// What was not saved when a program stopped. Nothing if it cannot be had now: it stays where it is, for the next time.
    pub(crate) fn recover(left: Left, proxy: &Proxy<Message>) -> Option<Self> {
        let id = FileId::new();
        let (kept, recovery) = left.resume(tell_recovery(id, proxy)).ok()?;
        let document = kept.path.as_ref().map(|path| Document::at(path, MOST));
        let text = document.as_ref().and_then(|document| document.read(None).ok());
        Some(Self { kept: Some((kept, recovery)), ..Self::new(id, document, text.as_ref(), proxy) })
    }
}

fn watch(id: FileId, document: &Document, proxy: &Proxy<Message>) -> Option<Watch> {
    let proxy = proxy.clone();
    let tell = move |news| drop(proxy.send(Message::File(id, About::News(Arc::new(news)))));
    document.watch(tell).ok()
}

fn tell_recovery(id: FileId, proxy: &Proxy<Message>) -> impl FnMut(RecoveryNews) + Send + 'static {
    let proxy = proxy.clone();
    move |news| drop(proxy.send(Message::File(id, About::Recovery(Arc::new(news)))))
}

/// What of the disk makes this unsaved, whether anybody has typed or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Disk {
    HasIt,
    /// The file is gone, or something that is no text is in its place.
    Gone,
    /// The user went back past what another program wrote, and that is still there.
    HasLater,
}

/// One save at a time, as each says what the next one replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saving {
    No,
    UnderWay,
    /// And another was asked for meanwhile.
    ThenAgain,
    /// It would write into the file itself, and waits until the recovery copy of this number is on the disk.
    WaitsForCopy(u64),
}

/// What the user has said about closing a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Open,
    /// It closes once it is saved.
    OnceSaved,
    /// Its changes may be thrown away. They are there until its window is gone, and a further change takes it back.
    GivenUp,
}

pub(crate) struct File {
    pub(crate) id: FileId,
    pub(crate) text: EditorText,
    document: Option<Document>,
    /// What it is called while it has no name.
    number: usize,
    encoding: Encoding,
    /// The one that the file on the disk has.
    saved_encoding: Encoding,
    is_guess: bool,
    /// What its lines are put in with: as the user has said, and as is seen from the text.
    chosen_indent: Option<Indent>,
    found_indent: Option<Indent>,
    /// What the next save replaces.
    over: Over,
    /// What it was before it was saved under another name, until that went well.
    before: Option<(Option<Document>, Over, Option<Watch>)>,
    disk: Disk,
    saving: Saving,
    /// What the last save that was asked for writes, at least.
    writes: Option<(Version, Encoding)>,
    pub(crate) end: End,
    notice: Option<Notice>,
    /// Made at the first change: most files are only looked at.
    recovery: Option<Recovery>,
    no_recovery: Option<String>,
    proxy: Proxy<Message>,
    /// What of it is not in the last commit.
    pub(crate) changed: Changed,
    pub(crate) colors: Rc<Colors>,
    /// They are to be drawn anew.
    pub(crate) has_other_colors: bool,
    watch: Option<Watch>,
    /// Commands that wait until it is closed.
    pub(crate) waiting: Vec<Arc<Reply>>,
}

impl File {
    pub(crate) fn new(loaded: Loaded, number: usize, proxy: Proxy<Message>) -> Self {
        let Loaded { id, document, encoding, is_guess, over, copy, indent, kept, watch } = loaded;
        let text = EditorText::from_copy(copy);
        let colors = Rc::new(Colors::new(id, &text, proxy.clone()));
        let mut file = Self {
            id,
            text,
            document,
            number,
            encoding,
            saved_encoding: encoding,
            is_guess,
            chosen_indent: None,
            found_indent: indent,
            over,
            before: None,
            disk: Disk::HasIt,
            saving: Saving::No,
            writes: None,
            end: End::Open,
            notice: None,
            recovery: None,
            no_recovery: None,
            proxy,
            changed: Changed::default(),
            colors,
            has_other_colors: false,
            watch,
            waiting: Vec::new(),
        };
        if let Some((kept, recovery)) = kept {
            // Over what is in the file, so that undoing leads back to that.
            file.text.turn_into(&kept.text, None);
            file.found_indent = indent::find(&kept.text).or(file.found_indent);
            file.encoding = kept.encoding;
            // If the file has changed since, saving asks first.
            file.over = kept.over.map_or(Over::Nothing, Over::Version);
            file.recovery = Some(recovery);
            file.notice = Some(Notice::Recovered);
            file.keep_safe();
        }
        file.ask_git();
        file.set_language(Language::Found);
        file
    }

    /// Asks git what it has of this, now that there may be another commit, or another name.
    pub(crate) fn ask_git(&mut self) {
        if let Some(path) = self.path().map(Path::to_owned) {
            self.changed.ask(self.id, path, &self.proxy);
        }
    }

    fn compare_with_git(&mut self) {
        self.changed.compare(self.id, &self.text, &self.proxy);
    }

    /// Puts the old text of a change back, as one step to undo.
    pub(crate) fn put_back(&mut self, number: usize) {
        if let Some(edit) = self.changed.put_back(&self.text, number) {
            // One place is always in order.
            self.text.change(vec![edit], None, None).unwrap_or(());
        }
    }

    pub(crate) fn path(&self) -> Option<&Path> {
        self.document.as_ref().map(Document::path)
    }

    /// The number of a text that has no name.
    pub(crate) const fn number(&self) -> Option<usize> {
        if self.document.is_none() { Some(self.number) } else { None }
    }

    /// What its tab is called.
    pub(crate) fn name(&self) -> String {
        match self.path() {
            Some(path) => path.file_name().unwrap_or(OsStr::new("?")).display().to_string(),
            None if self.number <= 1 => "Untitled".into(),
            None => format!("Untitled {}", self.number),
        }
    }

    /// With the whole path, if it has one.
    pub(crate) fn whole_name(&self) -> String {
        self.path().map_or_else(|| self.name(), |path| path.display().to_string())
    }

    /// A new one that nobody has typed in.
    pub(crate) fn is_blank(&self) -> bool {
        self.document.is_none() && self.text.is_empty() && !self.text.can_undo()
    }

    /// Whether closing it would lose something. A new file that nobody has typed in is none.
    pub(crate) fn is_unsaved(&self) -> bool {
        // Without a name there is nothing on a disk that could have another encoding.
        let is_other = self.encoding != self.saved_encoding && self.document.is_some();
        self.text.is_changed() || is_other || self.disk == Disk::Gone
    }

    /// Whether all that is unsaved is being written just now. Closing waits for that, and asks nothing: if it fails, the file stays open.
    pub(crate) fn is_being_saved(&self) -> bool {
        self.saving != Saving::No && self.writes == Some((self.text.version(), self.encoding))
    }

    /// The encoding that it is saved in, and whether it was guessed.
    pub(crate) const fn encoding(&self) -> (Encoding, bool) {
        (self.encoding, self.is_guess)
    }

    /// The next save writes it so.
    pub(crate) fn set_encoding(&mut self, encoding: Encoding) {
        (self.encoding, self.is_guess) = (encoding, false);
        self.keep_safe();
    }

    /// All its lines end so from now on. That is a step to undo.
    pub(crate) fn set_line_ends(&mut self, ends: LineEnds) {
        // No place is always in order.
        self.text.change(Vec::new(), Some(ends), None).unwrap_or(());
    }

    /// What the Tab key puts lines in with.
    pub(crate) fn indent(&self) -> Indent {
        let own = self.chosen_indent.or(self.found_indent);
        own.unwrap_or_else(|| indent::usual(self.colors.is()))
    }

    pub(crate) const fn set_indent(&mut self, indent: Indent) {
        self.chosen_indent = Some(indent);
    }

    pub(crate) fn set_language(&self, language: Language) {
        self.colors.start(language, self.path());
    }

    /// The encoding in words, with a question mark where it was guessed.
    pub(crate) fn encoding_name(&self) -> String {
        format!("{}{}", self.encoding, if self.is_guess { "?" } else { "" })
    }

    pub(crate) fn notice(&self) -> Option<Notice> {
        let no_recovery = || self.no_recovery.clone().filter(|_| self.is_unsaved());
        self.notice.clone().or_else(|| no_recovery().map(Notice::NoRecovery))
    }

    /// Sees to it that what is not saved is written elsewhere, and what is saved is not.
    fn keep_safe(&mut self) {
        if !self.is_unsaved() {
            self.disk = Disk::HasIt;
            self.no_recovery = None;
            if matches!(self.notice, Some(Notice::TakesBack | Notice::Recovered)) {
                self.notice = None;
            }
            if let Some(recovery) = &self.recovery {
                recovery.clear();
            }
            return;
        }
        self.make_recovery();
        if let Some(recovery) = &self.recovery {
            recovery.changed();
        }
    }

    /// Takes in what has happened. `keep` keeps the program running while a thread writes.
    pub(crate) fn hear(&mut self, about: About, keep: impl Fn() -> KeepAlive) {
        let number = self.text.number();
        match about {
            About::Known(known) => {
                if self.changed.known(&known) {
                    self.ask_git();
                }
                self.compare_with_git();
                return;
            }
            About::Marked(marks) => {
                if self.changed.marked(marks) {
                    self.compare_with_git();
                }
                return;
            }
            About::Colors(news) => {
                self.has_other_colors |= self.colors.hear(&news);
                return;
            }
            About::Edited => {
                // Whatever was said about closing was not about this.
                self.end = End::Open;
                self.colors.follow();
                self.compare_with_git();
                if self.text.undone() == Some(THEIRS) {
                    self.disk = Disk::HasLater;
                    self.notice = Some(Notice::TakesBack);
                }
                self.keep_safe();
            }
            About::Saved(done) => self.saved(&done, keep),
            About::News(news) => self.news(&news),
            About::Compared(compared) => self.compared(&compared),
            About::Reloaded(read) => match &*read {
                Ok(theirs) => self.take(theirs, None),
                Err(why) => self.notice = Some(Notice::NotRead(why.to_string())),
            },
            About::InPlace => self.wait_for_copy(keep),
            About::Recovery(news) => match &*news {
                RecoveryNews::Wanted => self.keep_copy(),
                RecoveryNews::Written(number) => {
                    self.no_recovery = None;
                    if matches!(self.saving, Saving::WaitsForCopy(wanted) if wanted <= *number) {
                        self.saving = Saving::No;
                        self.write_now(keep, true);
                    }
                }
                RecoveryNews::Failed(why) => {
                    self.no_recovery = Some(why.to_string());
                    // The user has asked for it, and there will be no copy.
                    if matches!(self.saving, Saving::WaitsForCopy(_)) {
                        self.saving = Saving::No;
                        self.write_now(keep, true);
                    }
                }
            },
        }
        if self.text.number() != number {
            // Theirs was taken.
            self.colors.follow();
            self.compare_with_git();
        }
    }

    /// What is not saved.
    fn kept(&self) -> Kept<WithChanges<TextCopy>> {
        let (path, copy) = (self.path().map(Path::to_owned), self.text.copy());
        let (encoding, over) = (self.encoding, self.made_from());
        // Of a long text only what has changed since the last copy is written.
        let text = WithChanges { text: copy, since: TextCopy::changes_since };
        Kept { path, encoding, over, text }
    }

    fn keep_copy(&self) {
        if let Some(recovery) = &self.recovery
            && self.is_unsaved()
        {
            recovery.keep({
                let kept = self.kept();
                move || kept
            });
        }
    }

    /// The program ends without having asked. What is not saved is on the disk when this comes back, if it can be.
    pub(crate) fn keep_now(&self) {
        if let Some(recovery) = &self.recovery
            && self.is_unsaved()
        {
            // There is nobody left to tell. The copy before it is still there.
            drop(recovery.keep_now(self.kept()));
        }
    }

    /// Writing into the file could leave half of each text. So first a copy of ours is on the disk.
    fn wait_for_copy(&mut self, keep: impl Fn() -> KeepAlive) {
        self.make_recovery();
        if let Some(recovery) = &self.recovery {
            self.saving = Saving::WaitsForCopy(recovery.keep({
                let kept = self.kept();
                move || kept
            }));
        } else {
            self.saving = Saving::No;
            self.write_now(keep, true);
        }
    }

    fn make_recovery(&mut self) {
        if self.recovery.is_some() {
            return;
        }
        let made = recovery_folder("foresheet").ok_or_else(|| "there is no home folder".into());
        let made = made.and_then(|folder| {
            let tell = tell_recovery(self.id, &self.proxy);
            Recovery::new(&folder, tell).map_err(|why| why.to_string())
        });
        match made {
            Ok(recovery) => self.recovery = Some(recovery),
            Err(why) => self.no_recovery = Some(why),
        }
    }

    const fn made_from(&self) -> Option<FileVersion> {
        if let Over::Version(version) = self.over { Some(version) } else { None }
    }

    /// Ctrl+S. A text without a name has to be given one first: see `path` and `save_as`.
    pub(crate) fn save(&mut self, keep: impl Fn() -> KeepAlive) {
        if self.disk == Disk::HasLater {
            // The notice asks, and its button saves.
            self.notice = Some(Notice::TakesBack);
            self.end = End::Open;
        } else if let Some(Notice::Theirs { theirs, .. }) = &self.notice {
            self.notice = Some(Notice::Theirs { theirs: Arc::clone(theirs), is_save: true });
            self.end = End::Open;
        } else {
            self.write(keep);
        }
    }

    /// Saves it under another name, which is its own from then on if that goes well. `replaces` says that the user wants the file gone that is
    /// there.
    pub(crate) fn save_as(&mut self, path: PathBuf, replaces: bool, keep: impl Fn() -> KeepAlive) {
        if self.saving != Saving::No {
            self.not_saved(Notice::NotSaved("the last save is still under way".into()));
            return;
        }
        let document = Document::at(path, MOST);
        let watch = watch(self.id, &document, &self.proxy);
        let over = if replaces { Over::Whatever } else { Over::Nothing };
        self.before = Some((
            self.document.replace(document),
            std::mem::replace(&mut self.over, over),
            std::mem::replace(&mut self.watch, watch),
        ));
        self.notice = None;
        self.write(keep);
    }

    pub(crate) fn too_many_carets(&mut self) {
        // What is said about the file is more important.
        self.notice.get_or_insert(Notice::TooManyCarets);
    }

    pub(crate) fn is_open_elsewhere(&mut self, name: &str) {
        self.not_saved(Notice::IsOpen(name.into()));
    }

    /// Reads it again, whatever is here. That is a step to undo.
    pub(crate) fn reload(&mut self) {
        self.read_as(None);
    }

    /// The same, as if it were in this encoding.
    pub(crate) fn read_as(&mut self, encoding: Option<Encoding>) {
        let Some(document) = self.document.clone() else { return };
        let (id, proxy) = (self.id, self.proxy.clone());
        let read = move || {
            let read = Arc::new(document.read(encoding));
            drop(proxy.send(Message::File(id, About::Reloaded(read))));
        };
        if let Err(why) = thread::Builder::new().name("read".into()).spawn(read) {
            self.notice = Some(Notice::NotRead(why.to_string()));
        }
    }

    fn write(&mut self, keep: impl Fn() -> KeepAlive) {
        self.write_now(keep, false);
    }

    /// `has_copy` says that a recovery copy is on the disk, or that there can be none.
    fn write_now(&mut self, keep: impl Fn() -> KeepAlive, has_copy: bool) {
        self.writes = Some((self.text.version(), self.encoding));
        if self.saving != Saving::No {
            if self.saving == Saving::UnderWay {
                self.saving = Saving::ThenAgain;
            }
            return;
        }
        let Some(document) = self.document.clone() else { return };
        let (copy, proxy) = (self.text.copy(), self.proxy.clone());
        let (id, encoding, over, keep) = (self.id, self.encoding, self.over, keep());
        let write = move || {
            let about = if !has_copy && document.in_place().is_ok_and(|why| why.is_some()) {
                About::InPlace
            } else {
                let result = document.save(&copy, encoding, over);
                let is_other = matches!(result, Err(SaveError::Changed | SaveError::Exists));
                let theirs = if is_other { document.read(None).ok().map(Arc::new) } else { None };
                About::Saved(Arc::new(Done { version: copy.version(), encoding, result, theirs }))
            };
            drop(proxy.send(Message::File(id, about)));
            drop(keep);
        };
        match thread::Builder::new().name("save".into()).spawn(write) {
            Ok(_) => self.saving = Saving::UnderWay,
            Err(why) => self.not_saved(Notice::NotSaved(why.to_string())),
        }
    }

    fn not_saved(&mut self, notice: Notice) {
        self.notice = Some(notice);
        self.end = End::Open;
        if let Some((document, over, watch)) = self.before.take() {
            // It keeps the name that it had.
            (self.document, self.over, self.watch) = (document, over, watch);
        }
    }

    fn saved(&mut self, done: &Done, keep: impl Fn() -> KeepAlive) {
        let saves_again = self.saving == Saving::ThenAgain;
        self.saving = Saving::No;
        match &done.result {
            Ok(saved) => {
                if self.before.take().is_some() {
                    // Under its new name git may know it, or not, and it may be in another language.
                    self.ask_git();
                    self.set_language(self.colors.language());
                }
                self.over = Over::Version(saved.version);
                self.saved_encoding = done.encoding;
                self.text.saved(done.version);
                (self.disk, self.notice) = (Disk::HasIt, None);
                self.keep_safe();
                if saves_again && self.is_unsaved() {
                    self.write(keep);
                }
            }
            // It keeps the name that it had, so nothing can be offered that is about the other file.
            Err(why) if self.before.is_some() => self.not_saved(match why {
                SaveError::Unencodable(_) => Notice::Unencodable(why.to_string()),
                SaveError::Changed
                | SaveError::Gone
                | SaveError::Exists
                | SaveError::ReadOnly
                | SaveError::NotAFile
                | SaveError::Io(_)
                | SaveError::Damaged(_) => Notice::NotSaved(why.to_string()),
            }),
            Err(SaveError::Gone) => {
                (self.disk, self.over) = (Disk::Gone, Over::Nothing);
                self.not_saved(Notice::Gone);
            }
            Err(SaveError::Changed | SaveError::Exists) => {
                self.not_saved(match &done.theirs {
                    Some(theirs) => Notice::Theirs { theirs: Arc::clone(theirs), is_save: true },
                    None => Notice::Unreadable("what it has now cannot be shown".into()),
                });
            }
            Err(why @ SaveError::Unencodable(_)) => {
                self.not_saved(Notice::Unencodable(why.to_string()));
            }
            Err(why) => self.not_saved(Notice::NotSaved(why.to_string())),
        }
    }

    fn news(&mut self, news: &News) {
        match news {
            News::Changed(theirs) => {
                let theirs = Arc::new(theirs.clone());
                // One that is gone and back is no reason to ask, if nobody has typed.
                if self.text.is_changed() {
                    self.disk = Disk::HasIt;
                    self.notice = Some(Notice::Theirs { theirs, is_save: false });
                    self.keep_safe();
                } else {
                    self.compare(&theirs);
                }
            }
            News::Gone => {
                (self.disk, self.over) = (Disk::Gone, Over::Nothing);
                self.notice = Some(Notice::Gone);
                self.keep_safe();
            }
            News::Unreadable(why) => {
                self.disk = Disk::Gone;
                self.notice = Some(Notice::Unreadable(why.to_string()));
                self.keep_safe();
            }
        }
    }

    /// Finds out, on a thread, how to get to their text.
    fn compare(&mut self, theirs: &Arc<FileText>) {
        let (id, copy, proxy) = (self.id, self.text.copy(), self.proxy.clone());
        let work = {
            let theirs = Arc::clone(theirs);
            move || {
                let old = copy.part(0..usize::MAX);
                let (ends, new) = LineEnds::read(&theirs.text);
                let edits = edits(&old, &new);
                let compared = Compared { number: copy.number(), edits, ends, theirs };
                drop(proxy.send(Message::File(id, About::Compared(Arc::new(compared)))));
            }
        };
        if thread::Builder::new().name("compare".into()).spawn(work).is_err() {
            self.take(theirs, None);
        }
    }

    fn compared(&mut self, compared: &Compared) {
        if self.text.number() == compared.number {
            let edits = compared.edits.clone().map(|edits| (edits, compared.ends));
            self.take(&compared.theirs, edits);
        } else if self.text.is_changed() {
            // Typed meanwhile.
            let theirs = Arc::clone(&compared.theirs);
            self.notice = Some(Notice::Theirs { theirs, is_save: false });
        } else {
            self.compare(&compared.theirs);
        }
    }

    /// Their text is ours now, as one step to undo.
    fn take(&mut self, theirs: &FileText, edits: Option<(Vec<Edit>, LineEnds)>) {
        let is_done = edits
            .is_some_and(|(edits, ends)| self.text.change(edits, Some(ends), Some(THEIRS)).is_ok());
        if !is_done {
            self.text.turn_into(&theirs.text, Some(THEIRS));
        }
        self.text.saved(self.text.version());
        (self.encoding, self.is_guess) = (theirs.encoding, theirs.is_guess);
        self.saved_encoding = theirs.encoding;
        self.found_indent = indent::find(&theirs.text).or(self.found_indent);
        self.over = Over::Version(theirs.version);
        (self.disk, self.notice) = (Disk::HasIt, None);
        self.keep_safe();
    }

    /// A button of the notice.
    pub(crate) fn act(&mut self, act: Act, keep: impl Fn() -> KeepAlive) {
        let number = self.text.number();
        let theirs = match &self.notice {
            Some(Notice::Theirs { theirs, .. }) => Some(Arc::clone(theirs)),
            _ => None,
        };
        match (act, theirs) {
            // What is thrown away can be had back by undoing.
            (Act::TakeTheirs, Some(theirs)) => self.take(&theirs, None),
            (Act::KeepMine, Some(theirs)) => {
                self.over = Over::Version(theirs.version);
                self.notice = None;
            }
            (Act::SaveOver, Some(theirs)) => {
                // Over that one and no later one, which the user has not heard of.
                self.over = Over::Version(theirs.version);
                self.notice = None;
                self.write(keep);
            }
            (Act::TakeTheirs | Act::KeepMine | Act::SaveOver, None) => {}
            (Act::SaveAnyway, _) => {
                if let Some(Notice::Unreadable(_)) = self.notice {
                    self.over = Over::Whatever;
                }
                // What the disk has stays as it is said to be until the write went well: if it fails, closing still asks.
                self.notice = None;
                self.write(keep);
            }
            (Act::SaveUtf8, _) => {
                (self.encoding, self.is_guess, self.notice) = (Encoding::Utf8, false, None);
                self.write(keep);
            }
            // Redoing is the editor's: the program does it, and then nothing is unsaved.
            // And a new name is asked for by the program.
            (Act::Redo | Act::SaveAs | Act::Replace | Act::Dismiss, _) => self.notice = None,
            (Act::Reload, _) => {
                self.notice = None;
                self.reload();
            }
        }
        if self.text.number() != number {
            self.colors.follow();
            self.compare_with_git();
        }
    }

    /// It is closed, and nothing of it is needed any more.
    pub(crate) fn close(self) -> Vec<Arc<Reply>> {
        if let Some(recovery) = self.recovery {
            // What cannot be removed is offered again the next time, which is no loss.
            drop(recovery.finish());
        }
        self.waiting
    }
}

/// The changes from one text to another, both with `\n` for the ends of lines, in bytes of the old one. Nothing if that took too long.
fn edits(old: &str, new: &str) -> Option<Vec<Edit>> {
    let start = Instant::now();
    let found = changes(old, new, &mut || start.elapsed() < TO_COMPARE).ok()?;
    let (old_starts, new_starts) = (starts(old), starts(new));
    let bytes = |starts: &[usize], lines: &std::ops::Range<usize>| {
        Some(*starts.get(lines.start)?..*starts.get(lines.end)?)
    };
    found
        .iter()
        .map(|change| {
            let text = new.get(bytes(&new_starts, &change.new)?)?.to_owned();
            Some(Edit { bytes: bytes(&old_starts, &change.old)?, text })
        })
        .collect()
}

/// The byte that each line starts at, and the end of all.
fn starts(text: &str) -> Vec<usize> {
    let mut at = 0_usize;
    let mut starts = vec![0];
    for line in lines(text) {
        at = at.saturating_add(line.len());
        starts.push(at);
    }
    starts
}

/// The paths of what is open, for the threads that read files.
pub(crate) type Paths = Vec<(FileId, PathBuf)>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_are_a_step_to_undo() {
        let text = EditorText::new("a\n");
        text.change(Vec::new(), Some(LineEnds::Dos), None).unwrap();
        assert!(text.is_changed());
        text.saved(text.version());
        let mut editor = paranoid_ui::Editor::<()>::showing(&text);
        drop(editor.undo());
        assert_eq!(text.copy().to_string(), "a\n");
        assert!(text.is_changed());
    }

    #[test]
    fn edits_lead_from_one_text_to_the_other() {
        for (old, new) in [
            ("", "a\n"),
            ("a\nb\nc\n", "a\nX\nc\nd"),
            ("\u{e9}\nb", "\u{e9}\nb\n"),
            ("a\nb\nc\nd\ne\n", "b\nc\nY\ne\n"),
        ] {
            let text = EditorText::new(old);
            text.change(edits(old, new).unwrap(), None, None).unwrap();
            assert_eq!(text.copy().to_string(), new);
        }
        assert_eq!(edits("a\nb\nc\nd\n", "x\nb\nc\ny\n").map(|edits| edits.len()), Some(2));
    }
}
