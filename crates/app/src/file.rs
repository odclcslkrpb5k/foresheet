//! An open file: its text, what the disk has of it, and what would be lost. In no window, so that none can take it along.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use foresheet_changes::{changes, lines};
use foresheet_instance::Reply;
use paranoid_ui::{Edit, EditorText, KeepAlive, LineEnds, Proxy, TextCopy, Version};
use paranoid_ui_document::{
    Document, Encoding, FileText, FileVersion, Kept, Left, News, Over, ReadError, Recovery,
    RecoveryNews, SaveError, Saved, Watch, recovery_folder,
};

use crate::program::Message;

/// The longest file, in bytes: what the toolkit's editor takes. It leaves out what is beyond, so we refuse.
pub(crate) const MOST: usize = 64 << 20;

/// The mark of a step that brought in what another program wrote.
const THEIRS: u64 = 1;

/// The longest line, in bytes, for which the caret's place is told. Counting its column goes through all that is before it, at each move: 344 ms in the middle of
/// 100 MB in one line.
const COUNTED: usize = 1 << 18;

/// How long a comparison may take before the whole text between the first and the last difference is taken as one.
const TO_COMPARE: Duration = Duration::from_secs(1);

/// Which file. No two of a program ever have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileId(u64);

impl FileId {
    fn new() -> Self {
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
    Recovery(Arc<RecoveryNews>),
}

/// How a save went.
pub(crate) struct Done {
    version: Version,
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

/// A file as a thread has read it, to become a [`File`].
pub(crate) struct Loaded {
    pub(crate) id: FileId,
    pub(crate) document: Document,
    encoding: Encoding,
    is_guess: bool,
    over: Over,
    copy: TextCopy,
    has_long_line: bool,
    /// What was not saved the last time, and is again.
    kept: Option<(Kept, Recovery)>,
    watch: Option<Watch>,
}

impl Loaded {
    /// Reads a file, or begins one that is not there yet.
    pub(crate) fn read(path: &Path, proxy: &Proxy<Message>) -> Result<Self, ReadError> {
        let (document, text) = match Document::open(path, MOST) {
            Ok((document, text)) => (document, Some(text)),
            // In a folder that is there. Otherwise it is a mistake, which is better told now than when it is saved.
            Err(ReadError::Missing) if path.parent().is_some_and(Path::is_dir) => {
                (Document::at(path, MOST), None)
            }
            Err(why) => return Err(why),
        };
        Ok(Self::new(FileId::new(), document, text.as_ref(), proxy))
    }

    fn new(
        id: FileId,
        document: Document,
        text: Option<&FileText>,
        proxy: &Proxy<Message>,
    ) -> Self {
        let news = proxy.clone();
        let tell = move |what| drop(news.send(Message::File(id, About::News(Arc::new(what)))));
        // Without a watch, saving still notices.
        let watch = document.watch(tell).ok();
        let (encoding, is_guess) =
            text.map_or_else(Default::default, |text| (text.encoding, text.is_guess));
        let plain = text.map_or("", |text| text.text.as_str());
        Self {
            id,
            document,
            encoding,
            is_guess,
            has_long_line: lines(plain).iter().any(|line| line.len() > COUNTED),
            copy: TextCopy::new(plain),
            over: text.map_or(Over::Nothing, |text| Over::Version(text.version)),
            kept: None,
            watch,
        }
    }

    /// What was not saved when a program stopped. Nothing if it cannot be had now: it stays where it is, for the next time.
    pub(crate) fn recover(left: Left, proxy: &Proxy<Message>) -> Option<Self> {
        let path = left.kept.path.clone()?;
        let id = FileId::new();
        let (kept, recovery) = left.resume(tell_recovery(id, proxy)).ok()?;
        let document = Document::at(path, MOST);
        let text = document.read(None).ok();
        Some(Self { kept: Some((kept, recovery)), ..Self::new(id, document, text.as_ref(), proxy) })
    }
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
}

pub(crate) struct File {
    pub(crate) id: FileId,
    pub(crate) text: EditorText,
    /// One that was there when it was opened.
    pub(crate) has_long_line: bool,
    document: Document,
    encoding: Encoding,
    is_guess: bool,
    /// What the next save replaces.
    over: Over,
    disk: Disk,
    saving: Saving,
    /// The user has said to save and close.
    pub(crate) closes: bool,
    notice: Option<Notice>,
    /// Made at the first change: most files are only looked at.
    recovery: Option<Recovery>,
    no_recovery: Option<String>,
    proxy: Proxy<Message>,
    _watch: Option<Watch>,
    /// Commands that wait until it is closed.
    pub(crate) waiting: Vec<Arc<Reply>>,
}

impl File {
    pub(crate) fn new(loaded: Loaded, proxy: Proxy<Message>) -> Self {
        let Loaded { id, document, encoding, is_guess, over, copy, has_long_line, kept, watch } =
            loaded;
        let mut file = Self {
            id,
            text: EditorText::from_copy(copy),
            has_long_line,
            document,
            encoding,
            is_guess,
            over,
            disk: Disk::HasIt,
            saving: Saving::No,
            closes: false,
            notice: None,
            recovery: None,
            no_recovery: None,
            proxy,
            _watch: watch,
            waiting: Vec::new(),
        };
        if let Some((kept, recovery)) = kept {
            // Over what is in the file, so that undoing leads back to that.
            file.text.turn_into(&kept.text, None);
            file.encoding = kept.encoding;
            // If the file has changed since, saving asks first.
            file.over = kept.over.map_or(Over::Nothing, Over::Version);
            file.recovery = Some(recovery);
            file.notice = Some(Notice::Recovered);
            file.keep_safe();
        }
        file
    }

    pub(crate) fn path(&self) -> &Path {
        self.document.path()
    }

    /// Whether closing it would lose something. A new file that nobody has typed in is none.
    pub(crate) fn is_unsaved(&self) -> bool {
        self.text.is_changed() || self.disk == Disk::Gone
    }

    /// The encoding, with a question mark where it was guessed.
    pub(crate) fn encoding(&self) -> String {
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
        if self.recovery.is_none() {
            let made = recovery_folder("foresheet").ok_or_else(|| "there is no home folder".into());
            let made = made.and_then(|folder| {
                Recovery::new(&folder, tell_recovery(self.id, &self.proxy))
                    .map_err(|why| why.to_string())
            });
            match made {
                Ok(recovery) => self.recovery = Some(recovery),
                Err(why) => self.no_recovery = Some(why),
            }
        }
        if let Some(recovery) = &self.recovery {
            recovery.changed();
        }
    }

    /// Takes in what has happened. `keep` keeps the program running while a thread writes.
    pub(crate) fn hear(&mut self, about: About, keep: impl Fn() -> KeepAlive) {
        match about {
            About::Edited => {
                if self.text.undone() == Some(THEIRS) {
                    self.disk = Disk::HasLater;
                    self.notice = Some(Notice::TakesBack);
                }
                self.keep_safe();
            }
            About::Saved(done) => self.saved(&done, keep),
            About::News(news) => self.news(&news),
            About::Compared(compared) => self.compared(&compared),
            About::Recovery(news) => match &*news {
                RecoveryNews::Wanted => self.keep_copy(),
                RecoveryNews::Failed(why) => {
                    self.no_recovery = Some(why.to_string());
                }
            },
        }
    }

    fn keep_copy(&mut self) {
        if let Some(recovery) = &self.recovery
            && self.is_unsaved()
        {
            self.no_recovery = None;
            recovery.keep(Kept {
                path: Some(self.path().to_owned()),
                encoding: self.encoding,
                over: self.made_from(),
                text: self.text.copy().to_string(),
            });
        }
    }

    const fn made_from(&self) -> Option<FileVersion> {
        if let Over::Version(version) = self.over { Some(version) } else { None }
    }

    /// Ctrl+S.
    pub(crate) fn save(&mut self, keep: impl Fn() -> KeepAlive) {
        if self.disk == Disk::HasLater {
            // The notice asks, and its button saves.
            self.notice = Some(Notice::TakesBack);
            self.closes = false;
        } else if let Some(Notice::Theirs { theirs, .. }) = &self.notice {
            self.notice = Some(Notice::Theirs { theirs: Arc::clone(theirs), is_save: true });
            self.closes = false;
        } else {
            self.write(keep);
        }
    }

    fn write(&mut self, keep: impl Fn() -> KeepAlive) {
        if self.saving != Saving::No {
            self.saving = Saving::ThenAgain;
            return;
        }
        let (copy, document, proxy) = (self.text.copy(), self.document.clone(), self.proxy.clone());
        let (id, encoding, over, keep) = (self.id, self.encoding, self.over, keep());
        let write = move || {
            let result = document.save(&copy.to_string(), encoding, over);
            let is_other = matches!(result, Err(SaveError::Changed | SaveError::Exists));
            let theirs = if is_other { document.read(None).ok().map(Arc::new) } else { None };
            let done = Done { version: copy.version(), result, theirs };
            drop(proxy.send(Message::File(id, About::Saved(Arc::new(done)))));
            drop(keep);
        };
        match thread::Builder::new().name("save".into()).spawn(write) {
            Ok(_) => self.saving = Saving::UnderWay,
            Err(why) => self.not_saved(Notice::NotSaved(why.to_string())),
        }
    }

    fn not_saved(&mut self, notice: Notice) {
        self.notice = Some(notice);
        self.closes = false;
    }

    fn saved(&mut self, done: &Done, keep: impl Fn() -> KeepAlive) {
        let saves_again = self.saving == Saving::ThenAgain;
        self.saving = Saving::No;
        match &done.result {
            Ok(saved) => {
                self.over = Over::Version(saved.version);
                self.text.saved(done.version);
                (self.disk, self.notice) = (Disk::HasIt, None);
                self.keep_safe();
                if saves_again && self.is_unsaved() {
                    self.write(keep);
                }
            }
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
        self.over = Over::Version(theirs.version);
        (self.disk, self.notice) = (Disk::HasIt, None);
        self.keep_safe();
    }

    /// A button of the notice.
    pub(crate) fn act(&mut self, act: Act, keep: impl Fn() -> KeepAlive) {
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
            (Act::Redo | Act::Dismiss, _) => self.notice = None,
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
