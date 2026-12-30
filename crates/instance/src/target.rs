//! `FILE`, `FILE:LINE` and `FILE:LINE:COLUMN`, as compilers and agents write them.

use std::ffi::OsStr;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

/// A place in a text, counted from 1 as compilers do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub line: NonZeroUsize,
    /// In characters.
    pub column: NonZeroUsize,
}

impl Place {
    /// The byte of the text that is there. A line or a column that the text does not have is its last.
    #[must_use]
    pub fn byte_in(self, text: &str) -> usize {
        let mut start = 0_usize;
        let mut line = "";
        for part in text.split('\n').take(self.line.get()) {
            // What came before, and the end of its line.
            if !std::ptr::eq(part.as_ptr(), text.as_ptr()) {
                start = start.saturating_add(line.len()).saturating_add(1);
            }
            line = part;
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let before = self.column.get().saturating_sub(1);
        let within = line.char_indices().nth(before).map_or(line.len(), |(at, _)| at);
        start.saturating_add(within)
    }
}

/// A file to open, and where in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub place: Option<Place>,
}

impl Target {
    /// Reads a word of the command line. `is_there` says whether a file has that name: one that is really called `notes:12`
    /// wins over line 12 of `notes`.
    #[must_use]
    pub fn read(word: &OsStr, is_there: impl FnOnce(&Path) -> bool) -> Self {
        let whole = Path::new(word);
        let place = split(word.as_bytes()).filter(|_| !is_there(whole));
        match place {
            Some((path, place)) => {
                Self { path: OsStr::from_bytes(path).into(), place: Some(place) }
            }
            None => Self { path: whole.into(), place: None },
        }
    }
}

/// The name and the place, if the word ends with one. A colon after it, which compilers write before their message, is
/// passed over.
fn split(word: &[u8]) -> Option<(&[u8], Place)> {
    let word = word.strip_suffix(b":").unwrap_or(word);
    let (before, last) = number_at_end(word)?;
    let (path, line, column) = match number_at_end(before) {
        Some((path, line)) => (path, line, last),
        None => (before, last, NonZeroUsize::MIN),
    };
    // A folder is no file to go to a line of, and nor is nothing.
    let is_name = !path.is_empty() && !path.ends_with(b"/");
    is_name.then_some((path, Place { line, column }))
}

/// What is before `:NUMBER`, and the number.
fn number_at_end(word: &[u8]) -> Option<(&[u8], NonZeroUsize)> {
    let colon = word.iter().rposition(|&byte| byte == b':')?;
    let (before, number) = word.split_at_checked(colon)?;
    let number = number.strip_prefix(b":")?;
    // `parse` alone would take a sign.
    if !number.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some((before, str::from_utf8(number).ok()?.parse().ok()?))
}
