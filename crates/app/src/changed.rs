//! What of a file is another than in git's last commit, and what became of asking (docs/plan.md, section 6). The work is done on threads: git is asked by
//! one, the texts are compared by another, and of each there is one at a time for a file. What comes meanwhile makes it begin again.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use foresheet_changes::{Change, changes, lines};
use foresheet_git::{Base, Folder, Known, LONGEST, look_up};
use paranoid_ui::{Edit, EditorText, Proxy, TextCopy};

use crate::file::{About, FileId};
use crate::program::Message;

/// How long a comparison may take. One key in a text of a megabyte takes some milliseconds.
const PATIENCE: Duration = Duration::from_secs(1);

/// Work that is done by one thread at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Work {
    #[default]
    None,
    UnderWay,
    /// What it is about has changed meanwhile.
    ThenAgain,
}

impl Work {
    /// Says whether to begin now.
    fn begin(&mut self) -> bool {
        let is_free = *self == Self::None;
        *self = if is_free { Self::UnderWay } else { Self::ThenAgain };
        is_free
    }

    /// Says whether to begin again.
    fn end(&mut self) -> bool {
        std::mem::take(self) == Self::ThenAgain
    }
}

/// What a file is compared with.
#[derive(Clone, Debug, Default)]
enum Against {
    /// Nobody has asked yet.
    #[default]
    Unknown,
    /// With `\n` for the ends of lines, whatever they are in git.
    Text(Arc<str>),
    New,
    Nothing(String),
}

/// The changes between two texts. They are of use with these alone: by now there may be another commit, or something typed.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    /// Lines are counted from 0.
    changes: Arc<[Change]>,
    base: Arc<str>,
    of: TextCopy,
}

/// The changes, or why there are none.
pub(crate) type Marks = Result<Found, String>;

#[derive(Default)]
pub(crate) struct Changed {
    against: Against,
    branch: Option<String>,
    folders: Vec<Folder>,
    marks: Option<Marks>,
    asking: Work,
    comparing: Work,
}

impl Changed {
    /// Asks git about a file, on a thread.
    pub(crate) fn ask(&mut self, id: FileId, path: PathBuf, proxy: &Proxy<Message>) {
        if !self.asking.begin() {
            return;
        }
        let proxy = proxy.clone();
        let ask = move || {
            let known = Arc::new(look_up(&path));
            drop(proxy.send(Message::File(id, About::Known(known))));
        };
        if thread::Builder::new().name("git".into()).spawn(ask).is_err() {
            self.asking = Work::None;
        }
    }

    /// Git has answered. Says whether to ask again, as something has changed meanwhile.
    pub(crate) fn known(&mut self, known: &Known) -> bool {
        self.against = match &known.base {
            Base::Text(text) => Against::Text(plain(text).into()),
            Base::New => Against::New,
            Base::None(why) => Against::Nothing(why.to_string()),
        };
        self.branch.clone_from(&known.branch);
        self.folders.clone_from(&known.folders);
        self.asking.end()
    }

    /// Compares the text as it is now, on a thread. What there was stays until that is done.
    pub(crate) fn compare(&mut self, id: FileId, text: &EditorText, proxy: &Proxy<Message>) {
        let base = match &self.against {
            Against::Unknown => return,
            Against::Nothing(why) => {
                self.marks = Some(Err(why.clone()));
                return;
            }
            Against::New => Arc::default(),
            Against::Text(base) => Arc::clone(base),
        };
        if !self.comparing.begin() {
            return;
        }
        let copy = text.copy();
        let proxy = proxy.clone();
        let compare = move || {
            let marks = marks(base, &copy);
            drop(proxy.send(Message::File(id, About::Marked(marks))));
        };
        if thread::Builder::new().name("changes".into()).spawn(compare).is_err() {
            self.comparing = Work::None;
        }
    }

    /// The texts were compared. Says whether to do so again.
    pub(crate) fn marked(&mut self, marks: Marks) -> bool {
        self.marks = Some(marks);
        self.comparing.end()
    }

    pub(crate) fn changes(&self) -> Arc<[Change]> {
        match &self.marks {
            Some(Ok(found)) => Arc::clone(&found.changes),
            Some(Err(_)) | None => Arc::default(),
        }
    }

    /// The changes with the text that they were found in, for the marks beside it. Nothing if there are none to be shown.
    pub(crate) fn found(&self) -> Option<(&TextCopy, &[Change])> {
        match &self.marks {
            Some(Ok(found)) => Some((&found.of, &found.changes)),
            Some(Err(_)) | None => None,
        }
    }

    /// For the line at the bottom: the branch and how many changes there are, or why that is not known.
    pub(crate) fn say(&self) -> String {
        match &self.marks {
            None => String::new(),
            Some(Err(why)) => why.clone(),
            Some(Ok(found)) => {
                let branch = self.branch.as_deref().unwrap_or("no branch");
                match found.changes.len() {
                    0 => branch.to_owned(),
                    1 => format!("{branch}, 1 change"),
                    many => format!("{branch}, {many} changes"),
                }
            }
        }
    }

    pub(crate) fn folders(&self) -> &[Folder] {
        &self.folders
    }

    /// The old text of a change.
    pub(crate) fn old(&self, change: &Change) -> String {
        let Some(Ok(found)) = &self.marks else { return String::new() };
        lines(&found.base).get(change.old.clone()).unwrap_or_default().concat()
    }

    /// What puts the old text of a change back. Nothing if something was typed since the texts were compared: the lines may be others now.
    pub(crate) fn put_back(&self, text: &EditorText, number: usize) -> Option<Edit> {
        let Some(Ok(found)) = &self.marks else { return None };
        let change = found.changes.get(number)?;
        (found.of.number() == text.number())
            .then(|| put_back(&text.copy(), change, self.old(change)))
    }
}

/// With `\n` alone at the end of lines. How they end is told of the whole text and not of each line.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn marks(base: Arc<str>, copy: &TextCopy) -> Marks {
    if copy.len() > LONGEST {
        return Err("too large to compare with git".into());
    }
    let text = plain(&copy.part(0..usize::MAX));
    let start = Instant::now();
    let changes = changes(&base, &text, &mut || start.elapsed() < PATIENCE);
    let changes = changes.map_err(|_gave_up| "too different from git's to compare")?.into();
    Ok(Found { changes, base, of: copy.clone() })
}

fn put_back(copy: &TextCopy, change: &Change, old: String) -> Edit {
    let line = |number: usize| {
        // After the last line there is no other.
        if number < copy.lines() { copy.line(number).start } else { copy.len() }
    };
    let bytes = line(change.new.start)..line(change.new.end);
    // Behind a last line without an end, what comes has to begin a new one.
    let is_joined = bytes.start == copy.len()
        && bytes.start > 0
        && !copy.part(bytes.start.saturating_sub(1)..bytes.start).ends_with('\n');
    let text = if is_joined && !old.is_empty() { format!("\n{old}") } else { old };
    Edit { bytes, text }
}

/// Which change comes next from a line, or the one before. After the last comes the first.
pub(crate) fn beside(changes: &[Change], line: usize, is_forward: bool) -> Option<usize> {
    let is_here = |change: &Change| at(change).contains(&line);
    if is_forward {
        let next = changes.iter().position(|change| change.new.start > line && !is_here(change));
        next.or(if changes.is_empty() { None } else { Some(0) })
    } else {
        let last = changes.iter().rposition(|change| at(change).end <= line);
        last.or_else(|| changes.len().checked_sub(1))
    }
}

/// The lines at which a change is seen: where some are gone, that which came after them.
pub(crate) fn at(change: &Change) -> Range<usize> {
    change.new.start..change.new.end.max(change.new.start.saturating_add(1))
}

/// In words, for people.
pub(crate) fn describe(change: &Change) -> String {
    let some = |lines: &Range<usize>| match lines.len() {
        1 => "1 line".to_owned(),
        many => format!("{many} lines"),
    };
    let first = change.new.start.saturating_add(1);
    if change.old.is_empty() {
        format!("{} added at line {first}", some(&change.new))
    } else if change.new.is_empty() {
        format!("{} removed before line {first}", some(&change.old))
    } else {
        format!("{} changed at line {first}", some(&change.new))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compared(base: &str, text: &EditorText) -> Changed {
        let marks = Some(marks(plain(base).into(), &text.copy()));
        Changed { marks, ..Changed::default() }
    }

    #[test]
    fn putting_all_back_gives_gits_text() {
        for (base, now) in [
            ("a\nb\nc\n", "a\nX\nY\nc\n"),
            ("a\nb\nc\n", "a\nc\n"),
            ("a\nc\n", "a\nb\nc\n"),
            ("a\n", ""),
            ("", "a\n"),
            ("a\nb\n", "a\n"),
            ("a\nb", "a"),
            ("a", "a\n"),
            ("a\nb\nc", "X\nb\nc\nd\n"),
        ] {
            let text = EditorText::new(now);
            let changed = compared(base, &text);
            // From the last to the first, or the lines before would move those after.
            for change in changed.changes().iter().rev() {
                let edit = put_back(&text.copy(), change, changed.old(change));
                text.change(vec![edit], None, None).unwrap();
            }
            let left = compared(base, &text).changes();
            assert!(left.is_empty(), "{base:?} {now:?} gave {:?}", text.copy().to_string());
        }
    }

    #[test]
    fn line_ends_alone_are_no_change() {
        let text = EditorText::new("a\r\nb\r\n");
        assert_eq!(compared("a\nb\n", &text).changes().len(), 0);
        // Nor where only some are of the other kind.
        let text = EditorText::new("a\r\nb\n");
        assert_eq!(compared("a\r\nb\r\n", &text).changes().len(), 0);
    }

    #[test]
    fn nothing_is_put_back_into_another_text_or_from_another_commit() {
        let text = EditorText::new("a\nX\n");
        let mut changed = compared("a\nb\n", &text);
        assert!(changed.put_back(&text, 0).is_some());
        // There is another commit, and the texts are not compared again yet.
        let base = Base::Text("0\n1\n2\n".into());
        assert!(!changed.known(&Known { base, branch: None, folders: Vec::new() }));
        assert_eq!(changed.old(&changed.changes()[0]), "b\n");
        text.change(vec![Edit { bytes: 0..0, text: "new\n".into() }], None, None).unwrap();
        assert!(changed.put_back(&text, 0).is_none());
    }

    #[test]
    fn the_next_change_is_after_the_caret_and_then_the_first() {
        let change = |new: Range<usize>| Change { old: 0..1, new };
        let all = [change(2..4), change(7..7), change(9..10)];
        let next = [(0, 0), (2, 1), (3, 1), (7, 2), (9, 0), (50, 0)];
        assert_eq!(next.map(|(line, _)| (line, beside(&all, line, true).unwrap())), next);
        let last = [(0, 2), (2, 2), (5, 0), (7, 0), (8, 1), (50, 2)];
        assert_eq!(last.map(|(line, _)| (line, beside(&all, line, false).unwrap())), last);
        assert_eq!((beside(&[], 3, true), beside(&[], 3, false)), (None, None));
    }
}
