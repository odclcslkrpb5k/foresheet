//! What git has of a file: the text in `HEAD`, or why there is nothing to compare with (docs/plan.md, section 6).
//!
//! This is the only crate that starts git, and `command.rs` the only place in it. A repository's own configuration can name programs, and whoever opens
//! one file of an unpacked archive has asked for none of them.

mod command;
mod follow;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};

use command::{Failed, git};
pub use follow::Follower;

/// The longest text that is compared, in bytes. More takes longer than a key may.
pub const LONGEST: usize = 5 << 20;

/// What there is to compare a file with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// The text in `HEAD`.
    Text(String),
    /// Git knows the file, and `HEAD` does not have it: all of it is new.
    New,
    None(Why),
}

/// Why there are no markers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// In no work tree, or not known to git there.
    NotInGit,
    /// There is no commit yet.
    NoCommit,
    TooLarge,
    /// The name of the filter that it goes through. Running that is the repository's wish and not the user's.
    Filter(String),
    /// `$Id$` is replaced when it is checked out.
    Ident,
    /// It is no UTF-8 there.
    NotText,
    /// Git has it only at its server.
    Missing,
    /// Git took too long, is not installed, or said something strange.
    Trouble(String),
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInGit => f.write_str("not in git"),
            Self::NoCommit => f.write_str("no commit yet"),
            Self::TooLarge => f.write_str("too large to compare with git"),
            Self::Filter(name) if name == "lfs" => f.write_str("in Git LFS, so not compared"),
            Self::Filter(name) => write!(f, "goes through the filter {name}, so not compared"),
            Self::Ident => f.write_str("git replaces $Id$ in it, so not compared"),
            Self::NotText => f.write_str("git's version is no text"),
            Self::Missing => f.write_str("git's version is only at the server"),
            Self::Trouble(what) => write!(f, "git: {what}"),
        }
    }
}

/// A folder to follow.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Folder {
    pub path: PathBuf,
    /// It is of the user's files, in which only `.gitattributes` counts, and not one of git's own.
    pub is_users: bool,
}

/// What git said of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub base: Base,
    /// The branch, or nothing between branches.
    pub branch: Option<String>,
    /// Folders in which something changes when `HEAD` becomes another, or what git makes of the file: for [`Follower::follow`].
    pub folders: Vec<Folder>,
}

impl Known {
    const fn none(why: Why) -> Self {
        Self { base: Base::None(why), branch: None, folders: Vec::new() }
    }
}

/// Asks git about a file. It takes some ten milliseconds, and never more than some seconds: on a thread.
#[must_use]
pub fn look_up(path: &Path) -> Known {
    // A link's own text in git is where it leads. The text that is shown is that of the file there.
    let Ok(path) = path.canonicalize() else { return Known::none(Why::NotInGit) };
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Known::none(Why::NotInGit);
    };
    match Asked::new(folder) {
        Ok(asked) => {
            let folders = asked.folders(folder);
            let base = asked.base(name).unwrap_or_else(|failed| Base::None(failed.into()));
            Known { base, branch: asked.branch, folders }
        }
        Err(why) => Known::none(why),
    }
}

impl From<Failed> for Why {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Said(_) => Self::Trouble("it does not know this file".into()),
            Failed::TooMuch => Self::TooLarge,
            Failed::TooLong => Self::Trouble("it took too long".into()),
            Failed::Io(why) => Self::Trouble(why.to_string()),
        }
    }
}

/// A folder in a work tree.
struct Asked<'f> {
    folder: &'f Path,
    top: PathBuf,
    /// The one of this work tree, and the one that all of a repository share.
    own: PathBuf,
    common: PathBuf,
    branch: Option<String>,
}

/// Enough for what is no file: some paths, a number, some attributes.
const SHORT: usize = 1 << 16;

fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.strip_suffix(b"\n").unwrap_or(bytes).split(|&byte| byte == b'\n').collect()
}

fn path(bytes: &[u8]) -> PathBuf {
    OsString::from_vec(bytes.to_vec()).into()
}

impl<'f> Asked<'f> {
    fn new(folder: &'f Path) -> Result<Self, Why> {
        let words = [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ];
        let said = match git(folder, words, SHORT) {
            Ok(said) => said,
            // No repository, one of somebody else's, a bare one, or within `.git`.
            Err(Failed::Said(_)) => return Err(Why::NotInGit),
            Err(why) => return Err(why.into()),
        };
        // A path with a line end in it makes more lines, and is given up.
        let [top, own, common] = lines(&said)[..] else { return Err(Why::NotInGit) };
        let (top, own, common) = (path(top), path(own), path(common));
        // `core.worktree` can say that the files are elsewhere. Then this is not one of them.
        if !folder.starts_with(&top) || folder.starts_with(&own) {
            return Err(Why::NotInGit);
        }
        let branch = git(folder, ["rev-parse", "--symbolic-full-name", "HEAD"], SHORT).ok();
        let branch = branch.and_then(|said| String::from_utf8(said).ok());
        let branch =
            branch.and_then(|name| Some(name.trim_end().strip_prefix("refs/heads/")?.to_owned()));
        Ok(Self { folder, top, own, common, branch })
    }

    /// The number of an object, if there is one.
    fn object(&self, name: impl AsRef<OsStr>) -> Result<Option<String>, Failed> {
        let words =
            [OsStr::new("rev-parse"), "--verify".as_ref(), "--quiet".as_ref(), name.as_ref()];
        match git(self.folder, words, SHORT) {
            Ok(said) => Ok(String::from_utf8(said).ok().map(|id| id.trim_end().to_owned())),
            Err(Failed::Said(_)) => Ok(None),
            Err(why) => Err(why),
        }
    }

    fn base(&self, name: &OsStr) -> Result<Base, Failed> {
        // So that no name is taken for an option or a pattern.
        let named = |before: &str| {
            let mut word = OsString::from(before);
            word.push(name);
            word
        };
        if self.object("HEAD^{commit}")?.is_none() {
            return Ok(Base::None(Why::NoCommit));
        }
        // Its number is asked for once, so that a commit in between cannot mix two versions.
        let Some(id) = self.object(named("HEAD:./"))? else {
            let is_known = self.object(named(":0:./"))?.is_some();
            return Ok(if is_known { Base::New } else { Base::None(Why::NotInGit) });
        };
        if let Some(why) = self.is_made_by_git(&named("./"))? {
            return Ok(Base::None(why));
        }
        let about =
            |what: &'static str, most| git(self.folder, ["cat-file", what, id.as_str()], most);
        let size = match about("-s", SHORT) {
            Ok(size) => size,
            // Its number is known, and it is not here.
            Err(Failed::Said(_)) => return Ok(Base::None(Why::Missing)),
            Err(why) => return Err(why),
        };
        let size: Option<usize> =
            str::from_utf8(&size).ok().and_then(|size| size.trim_end().parse().ok());
        if size.is_none_or(|size| size > LONGEST) {
            return Ok(Base::None(Why::TooLarge));
        }
        let text = match about("blob", LONGEST) {
            Ok(text) => text,
            // It was a folder in `HEAD`.
            Err(Failed::Said(_)) => return Ok(Base::New),
            Err(why) => return Err(why),
        };
        Ok(String::from_utf8(text).map_or(Base::None(Why::NotText), |text| {
            let text = text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text);
            if text.contains('\0') { Base::None(Why::NotText) } else { Base::Text(text) }
        }))
    }

    /// Whether what is checked out is another text than what is stored, in a way that only git or a program of the repository's knows.
    fn is_made_by_git(&self, name: &OsStr) -> Result<Option<Why>, Failed> {
        let words = ["check-attr", "-z", "filter", "ident", "--"].map(OsStr::new);
        let said = git(self.folder, words.into_iter().chain([name]), SHORT)?;
        let fields: Vec<&[u8]> = said.split(|&byte| byte == 0).collect();
        for field in fields.as_chunks::<3>().0 {
            let [_, attribute, value] = field;
            match (*attribute, *value) {
                (_, b"unspecified" | b"unset") => {}
                (b"ident", _) => return Ok(Some(Why::Ident)),
                (_, value) => {
                    return Ok(Some(Why::Filter(String::from_utf8_lossy(value).into_owned())));
                }
            }
        }
        Ok(None)
    }

    fn folders(&self, folder: &Path) -> Vec<Folder> {
        let mut gits = vec![
            // `HEAD` and the index, the log of `HEAD`, packed references, and those of the newer kind.
            self.own.clone(),
            self.own.join("logs"),
            self.common.clone(),
            self.common.join("reftable"),
            self.common.join("info"),
        ];
        // The branch's own reference: without a log it is all that changes.
        if let Some(branch) = &self.branch {
            let branch = self.common.join("refs/heads").join(branch);
            gits.extend(branch.parent().map(Path::to_owned));
        }
        let gits = gits.into_iter().map(|path| Folder { path, is_users: false });
        // `.gitattributes` counts from the top down to the file.
        let users = folder.ancestors().take_while(|above| above.starts_with(&self.top));
        let users = users.map(|path| Folder { path: path.to_owned(), is_users: true });
        let mut folders: Vec<Folder> = gits.chain(users).collect();
        folders.sort_unstable();
        folders.dedup();
        folders
    }
}
