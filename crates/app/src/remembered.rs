//! What is the same the next time: how texts are shown, and which files were open last. In a file of a few lines, which a user can read, change
//! or throw away.

use std::ffi::OsString;
use std::io::Write as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::{env, fs, io, thread};

use paranoid_ui::Color;

use crate::look::{read_color, write_color};

/// Files that are remembered. More than a menu is quick to look through would be of no use.
const RECENT: usize = 12;

/// How wide a tab can be shown.
pub(crate) const TABS: std::ops::RangeInclusive<u8> = 1..=16;

/// How small and how large text can be, in percent.
pub(crate) const SIZES: std::ops::RangeInclusive<u16> = 50..=400;

/// The longest file that is read, in bytes: far more than so many paths take.
const LONGEST: u64 = 1 << 18;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Remembered {
    pub(crate) wraps: bool,
    pub(crate) numbers: bool,
    /// How large text is, in percent of what the desktop has.
    pub(crate) size: u16,
    /// How wide a tab is shown, in letters.
    pub(crate) tab: u8,
    /// What is behind texts, if that is not the toolkit's own.
    pub(crate) background: Option<Color>,
    /// The last one first.
    pub(crate) recent: Vec<PathBuf>,
}

impl Default for Remembered {
    fn default() -> Self {
        Self {
            wraps: false,
            numbers: true,
            size: 100,
            tab: 4,
            background: None,
            recent: Vec::new(),
        }
    }
}

/// What stands behind the first word of a line.
fn rest(line: &[u8]) -> Option<&str> {
    Some(str::from_utf8(line).ok()?.split_once(' ')?.1)
}

fn place() -> Option<PathBuf> {
    let own = |name| env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let state = own("XDG_STATE_HOME").or_else(|| Some(own("HOME")?.join(".local/state")))?;
    Some(state.join("foresheet/remembered"))
}

impl Remembered {
    /// As it was the last time. What is not there or not understood is as it is at first.
    pub(crate) fn load() -> Self {
        let read = |path: PathBuf| {
            let is_short =
                fs::metadata(&path).is_ok_and(|found| found.is_file() && found.len() <= LONGEST);
            if is_short { fs::read(path).ok() } else { None }
        };
        place().and_then(read).map_or_else(Self::default, |bytes| Self::parse(&bytes))
    }

    fn parse(bytes: &[u8]) -> Self {
        let mut known = Self::default();
        for line in bytes.split(|&byte| byte == b'\n') {
            match line {
                b"wrap yes" => known.wraps = true,
                b"wrap no" => known.wraps = false,
                b"numbers yes" => known.numbers = true,
                b"numbers no" => known.numbers = false,
                _ if line.starts_with(b"size ") => {
                    let size = rest(line).and_then(|size| size.parse().ok());
                    known.size = size.filter(|size| SIZES.contains(size)).unwrap_or(known.size);
                }
                _ if line.starts_with(b"tab ") => {
                    let tab = rest(line).and_then(|tab| tab.parse().ok());
                    known.tab = tab.filter(|tab| TABS.contains(tab)).unwrap_or(known.tab);
                }
                _ if line.starts_with(b"background ") => {
                    known.background = rest(line).and_then(read_color);
                }
                _ => {
                    let path =
                        line.strip_prefix(b"recent ").map(|path| OsString::from_vec(path.into()));
                    let path = path.map(PathBuf::from).filter(|path| path.is_absolute());
                    known.recent.extend(path.filter(|_| known.recent.len() < RECENT));
                }
            }
        }
        known
    }

    fn to_bytes(&self) -> Vec<u8> {
        let word = |is_on| if is_on { "yes" } else { "no" };
        let mut looks = format!(
            "wrap {}\nnumbers {}\nsize {}\ntab {}\n",
            word(self.wraps),
            word(self.numbers),
            self.size,
            self.tab
        );
        if let Some(color) = self.background {
            looks.extend(["background ", &write_color(color), "\n"]);
        }
        let mut bytes = looks.into_bytes();
        for path in &self.recent {
            bytes.extend(b"recent ");
            bytes.extend(path.as_os_str().as_bytes());
            bytes.push(b'\n');
        }
        bytes
    }

    /// This one was opened just now. Says whether that is news.
    pub(crate) fn opened(&mut self, path: &Path) -> bool {
        // A name with a line end in it would be read as two.
        if self.recent.first().is_some_and(|first| first == path)
            || path.as_os_str().as_bytes().contains(&b'\n')
        {
            return false;
        }
        self.recent.retain(|known| known != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT);
        true
    }

    /// Writes it, on a thread. If that fails, what was before is there the next time, which is no harm.
    pub(crate) fn keep(&self) {
        let (bytes, place) = (self.to_bytes(), place());
        let write = move || place.map(|path| write(&path, &bytes));
        drop(thread::Builder::new().name("remember".into()).spawn(write));
    }
}

/// In one step, so that a program that starts just now reads all or nothing of it.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    if let Some(folder) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    let new = path.with_extension(format!("new-{}", std::process::id()));
    // For this user's eyes: it says what was read.
    let mut file =
        fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_read_again_and_nonsense_is_passed_over() {
        let mut known = Remembered {
            wraps: true,
            numbers: false,
            size: 130,
            tab: 8,
            background: read_color("#1e1e1e"),
            recent: Vec::new(),
        };
        for name in ["/a", "/b c", "/a", "/\u{e9}"] {
            known.opened(Path::new(name));
        }
        assert_eq!(known.recent, ["/\u{e9}", "/a", "/b c"].map(PathBuf::from));
        assert!(!known.opened(Path::new("/x\nwrap no")));
        assert_eq!(Remembered::parse(&known.to_bytes()), known);
        let strange = Remembered::parse(
            b"wrap perhaps\nsize 9\nsize x\ntab 0\nbackground pink\nrecent a\n\xff\xfe\nrecent /a",
        );
        assert_eq!(strange.recent, [PathBuf::from("/a")]);
        assert_eq!((strange.size, strange.tab, strange.background), (100, 4, None));
        for n in 0..30 {
            known.opened(Path::new(&format!("/{n}")));
        }
        assert_eq!(known.recent.len(), RECENT);
    }
}
