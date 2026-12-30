//! Where the program is found: a folder of the user's own, with a lock and a socket for each display.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, DirBuilder, File, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

/// Why there is no such place. Then each command is a program of its own.
#[derive(Debug)]
pub enum NoHome {
    /// Root shares nothing with anybody: `sudo foresheet` is not the user's program.
    Root,
    /// `XDG_RUNTIME_DIR` is not set, or no folder of the user's own.
    NoFolder,
    Io(io::Error),
}

impl fmt::Display for NoHome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => f.write_str("root shares no program"),
            Self::NoFolder => f.write_str("XDG_RUNTIME_DIR is no folder of this user's own"),
            Self::Io(why) => write!(f, "the folder in XDG_RUNTIME_DIR: {why}"),
        }
    }
}

impl std::error::Error for NoHome {}

impl From<io::Error> for NoHome {
    fn from(why: io::Error) -> Self {
        Self::Io(why)
    }
}

/// The two files of one display.
#[derive(Clone, Debug)]
pub struct Home {
    lock: PathBuf,
    socket: PathBuf,
}

/// The lock, which says who the program is, and the socket that it listens on. The system lets go of the lock when the program ends, however
/// it does.
#[derive(Debug)]
pub struct Claim {
    pub(crate) listener: UnixListener,
    pub(crate) lock: File,
}

impl Home {
    /// In `runtime`, the user's folder for what lasts as long as the session, for a display such as `:0`.
    ///
    /// # Errors
    /// See [`NoHome`].
    pub fn new(runtime: Option<&OsStr>, display: &OsStr) -> Result<Self, NoHome> {
        let user = rustix::process::geteuid();
        if user.is_root() {
            return Err(NoHome::Root);
        }
        Self::of_user(user.as_raw(), runtime, display)
    }

    fn of_user(user: u32, runtime: Option<&OsStr>, display: &OsStr) -> Result<Self, NoHome> {
        let runtime = Path::new(runtime.ok_or(NoHome::NoFolder)?);
        let is_own = |folder: &Path| -> io::Result<bool> {
            let found = fs::symlink_metadata(folder)?;
            // Nobody else may put a socket there for ours.
            Ok(found.is_dir() && found.uid() == user && found.permissions().mode() & 0o022 == 0)
        };
        if !runtime.is_absolute() || !is_own(runtime)? {
            return Err(NoHome::NoFolder);
        }
        let folder = runtime.join("foresheet");
        match DirBuilder::new().mode(0o700).create(&folder) {
            Err(why) if why.kind() != io::ErrorKind::AlreadyExists => return Err(why.into()),
            Ok(()) | Err(_) => {}
        }
        if !is_own(&folder)? {
            return Err(NoHome::NoFolder);
        }
        let name = display_name(display.as_bytes());
        Ok(Self {
            lock: folder.join(format!("{name}.lock")),
            socket: folder.join(format!("{name}.socket")),
        })
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Becomes the program that all are asked for. Nothing if another is it already.
    ///
    /// # Errors
    /// When a file there cannot be made.
    pub fn claim(&self) -> io::Result<Option<Claim>> {
        let lock = File::options().create(true).append(true).open(&self.lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(why)) => return Err(why),
        }
        // Whoever has the lock is alone here, so a socket that is there is one of a program that has ended.
        match fs::remove_file(&self.socket) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
            Ok(()) | Err(_) => {}
        }
        Ok(Some(Claim { listener: UnixListener::bind(&self.socket)?, lock }))
    }
}

/// Leaves the terminal and the session of whoever started this, so that their end is not ours. One who leads a group of programs already
/// cannot, and stays.
pub fn leave_session() {
    match rustix::process::setsid() {
        Ok(_) | Err(_) => {}
    }
}

/// `:0.1` is a screen of `:0`, where windows go from one to the other. As a file's name, whatever is in it.
fn display_name(display: &[u8]) -> String {
    let colon = display.iter().rposition(|&byte| byte == b':').unwrap_or(0);
    let screen = display.iter().rposition(|&byte| byte == b'.').filter(|&dot| dot > colon);
    let display = display.get(..screen.unwrap_or(display.len())).unwrap_or_default();
    let mut name = String::from("display");
    for &byte in display {
        if byte.is_ascii_alphanumeric() {
            name.push(byte.into());
        } else {
            name.push('-');
            for digit in [byte >> 4, byte & 15] {
                name.extend(char::from_digit(digit.into(), 16));
            }
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_of_a_display_are_one_and_displays_are_not() {
        let name = |display: &str| display_name(display.as_bytes());
        assert_eq!(name(":0"), "display-3a0");
        assert_eq!(name(":0.0"), name(":0"));
        assert_eq!(name(":0.1"), name(":0"));
        let all = [":0", ":1", ":10", "host:0", "ho.st:0", "ho/st:0", "", "a", "a.b"];
        let names: std::collections::BTreeSet<_> = all.map(name).into_iter().collect();
        assert_eq!(names.len(), all.len() - 1, "only a.b is a: {names:?}");
        assert!(names.iter().all(|name| !name.contains(['/', '.', ':'])));
    }

    #[test]
    fn a_folder_that_others_can_write_in_is_no_home() {
        let folder = std::env::temp_dir().join(format!("foresheet-home-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let user = fs::metadata(&folder).unwrap().uid();
        let home = |user| Home::of_user(user, Some(folder.as_os_str()), OsStr::new(":0"));
        let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o700);
        let good = home(user).unwrap();
        assert!(matches!(home(user + 1), Err(NoHome::NoFolder)), "another user's");
        allow(0o777);
        assert!(matches!(home(user), Err(NoHome::NoFolder)), "everybody's");
        assert!(matches!(Home::of_user(user, None, OsStr::new(":0")), Err(NoHome::NoFolder)));
        // Of two, one is the program, until it ends.
        let claim = good.claim().unwrap();
        assert!(claim.is_some());
        assert!(good.claim().unwrap().is_none());
        drop(claim);
        assert!(good.claim().unwrap().is_some(), "with the socket of the last one still there");
        fs::remove_dir_all(&folder).unwrap();
    }
}
