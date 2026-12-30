//! Hears when something changes in a repository's own folders: a commit made in a console or by an agent, another branch, a file added.
//!
//! One thread and one of the 128 `inotify` instances that a user may have, for all files.

use std::collections::BTreeMap;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use rustix::io::Errno;

use crate::Folder;

/// How long it has to be quiet before it is told: a commit writes some ten files.
const QUIET: Duration = Duration::from_millis(100);

/// After so many events in a row it is told all the same.
const MOST: usize = 50;

/// Which folder it is by the number that the system gave it.
type Folders = Arc<Mutex<BTreeMap<i32, Folder>>>;

/// Follows folders until it is dropped.
#[derive(Debug)]
pub struct Follower {
    inotify: Arc<OwnedFd>,
    folders: Folders,
    /// Its end wakes the thread for the last time.
    _ends: OwnedFd,
}

impl Follower {
    /// Calls `tell` on a thread, with the folders in which something has changed.
    ///
    /// # Errors
    /// When the system has no more of what this needs.
    pub fn new(tell: impl Fn(Vec<PathBuf>) + Send + 'static) -> io::Result<Self> {
        let inotify = Arc::new(inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?);
        let (ended, ends) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
        let folders = Folders::default();
        let work = {
            let (inotify, folders) = (Arc::clone(&inotify), Arc::clone(&folders));
            move || hear(&inotify, &ended, &folders, &tell)
        };
        thread::Builder::new().name("git".into()).spawn(work)?;
        Ok(Self { inotify, folders, _ends: ends })
    }

    /// Follows these and no others. One that is not there is passed over.
    pub fn follow(&self, wanted: &[Folder]) {
        let Ok(mut folders) = self.folders.lock() else { return };
        let gone = folders.iter().filter(|(_, folder)| !wanted.contains(folder));
        for number in gone.map(|(number, _)| *number).collect::<Vec<_>>() {
            folders.remove(&number);
            // One that was removed itself is followed no more anyway.
            match inotify::remove_watch(&*self.inotify, number) {
                Ok(()) | Err(_) => {}
            }
        }
        let known: Vec<Folder> = folders.values().cloned().collect();
        let what = WatchFlags::CLOSE_WRITE
            | WatchFlags::MOVED_TO
            | WatchFlags::DELETE
            | WatchFlags::ONLYDIR;
        for folder in wanted.iter().filter(|folder| !known.contains(folder)) {
            if let Ok(number) = inotify::add_watch(&*self.inotify, &folder.path, what) {
                folders.insert(number, folder.clone());
            }
        }
    }
}

fn hear(inotify: &OwnedFd, ended: &OwnedFd, folders: &Folders, tell: &impl Fn(Vec<PathBuf>)) {
    let mut changed: Vec<(i32, bool)> = Vec::new();
    let mut events = 0_usize;
    loop {
        let quiet = Timespec::try_from(QUIET).ok();
        let wait = if changed.is_empty() { None } else { quiet };
        let mut sources = [PollFd::new(inotify, PollFlags::IN), PollFd::new(ended, PollFlags::IN)];
        let is_quiet = match poll(&mut sources, wait.as_ref()) {
            Ok(ready) => ready == 0,
            Err(Errno::INTR) => continue,
            Err(_) => return,
        };
        let [_, ended] = &sources;
        if !ended.revents().is_empty() {
            return;
        }
        if !is_quiet {
            let found = read(inotify);
            events = events.saturating_add(found.len());
            changed.extend(found);
        }
        if !changed.is_empty() && (is_quiet || events > MOST) {
            changed.sort_unstable();
            changed.dedup();
            let paths = |known: std::sync::MutexGuard<'_, BTreeMap<i32, Folder>>| {
                changed
                    .iter()
                    .filter_map(|(number, is_attributes)| {
                        let folder = known.get(number)?;
                        (!folder.is_users || *is_attributes).then(|| folder.path.clone())
                    })
                    .collect::<Vec<_>>()
            };
            let paths = folders.lock().map(paths).unwrap_or_default();
            (changed, events) = (Vec::new(), 0);
            if !paths.is_empty() {
                tell(paths);
            }
        }
    }
}

/// The numbers of the folders in which something changed that counts, and whether that was `.gitattributes`.
fn read(inotify: &OwnedFd) -> Vec<(i32, bool)> {
    // Room for some hundred events.
    let mut room = [const { MaybeUninit::<u8>::uninit() }; 8192];
    let mut reader = inotify::Reader::new(inotify, &mut room);
    let mut found = Vec::new();
    while let Ok(event) = reader.next() {
        // Git writes a lock first, and then puts it in the place of the file.
        let name = event.file_name().map_or(&b""[..], |name| name.to_bytes());
        if !name.is_empty() && !name.ends_with(b".lock") && !name.starts_with(b"tmp_") {
            found.push((event.wd(), name == b".gitattributes"));
        }
        if reader.is_buffer_empty() {
            break;
        }
    }
    found
}
