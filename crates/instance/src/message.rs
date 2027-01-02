//! What goes over the socket, as bytes. Both sides are Foresheet, but not always the same version, and any program of the user's can
//! connect: what comes is read whole or refused.

use std::ffi::OsStr;
use std::fmt;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use crate::{Place, Target};

/// The first byte. Another version of what follows gets another number, and is refused.
const VERSION: u8 = 1;

/// The longest question, in bytes: some thousands of files at once.
pub(crate) const LONGEST: usize = 1 << 20;

/// The bits of the second byte.
const NEW_WINDOW: u8 = 1;
const WAITS: u8 = 2;
const HAS_LINE: u8 = 4;

/// What a command asks of the program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    /// With whole paths.
    pub targets: Vec<Target>,
    pub new_window: bool,
    /// It wants to hear when the last of them was closed.
    pub waits: bool,
    /// By which the window manager knows that the user asked for this. Empty for none.
    pub token: Vec<u8>,
}

/// These bytes are no question that we know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAnAsk;

impl fmt::Display for NotAnAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the running Foresheet is of another version")
    }
}

impl std::error::Error for NotAnAsk {}

impl Ask {
    /// As bytes, or nothing if that is too long.
    #[must_use]
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        self.to_bytes_with(false)
    }

    /// The same, and whether a line to another program comes with the word to go on: see [`crate::hand`]. One that does not know of this refuses it.
    pub(crate) fn to_bytes_with(&self, has_line: bool) -> Option<Vec<u8>> {
        let mut flags = 0;
        if self.new_window {
            flags |= NEW_WINDOW;
        }
        if self.waits {
            flags |= WAITS;
        }
        if has_line {
            flags |= HAS_LINE;
        }
        let mut bytes = vec![VERSION, flags];
        put(&mut bytes, &self.token)?;
        for target in &self.targets {
            put(&mut bytes, target.path.as_os_str().as_bytes())?;
            // 0 is no line, and no place.
            let place = target.place.map_or((0, 0), |place| (place.line.get(), place.column.get()));
            for number in [place.0, place.1] {
                bytes.extend(u64::try_from(number).ok()?.to_be_bytes());
            }
        }
        (bytes.len() <= LONGEST).then_some(bytes)
    }

    /// # Errors
    /// When they are anything but one whole question.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NotAnAsk> {
        let (ask, has_line) = Self::from_bytes_with(bytes)?;
        if has_line { Err(NotAnAsk) } else { Ok(ask) }
    }

    /// The same, and whether a line comes with the word to go on.
    pub(crate) fn from_bytes_with(bytes: &[u8]) -> Result<(Self, bool), NotAnAsk> {
        let [VERSION, flags, rest @ ..] = bytes else { return Err(NotAnAsk) };
        if flags & !(NEW_WINDOW | WAITS | HAS_LINE) != 0 {
            return Err(NotAnAsk);
        }
        let (token, mut rest) = take(rest)?;
        let mut targets = Vec::new();
        while !rest.is_empty() {
            let (path, after) = take(rest)?;
            let (line, after) = number(after)?;
            let (column, after) = number(after)?;
            rest = after;
            let path = Path::new(OsStr::from_bytes(path));
            // What the folder is that a path starts in, only the command knows.
            if !path.is_absolute() || path.as_os_str().as_bytes().contains(&0) {
                return Err(NotAnAsk);
            }
            let place = match (line, column) {
                (Some(line), Some(column)) => Some(Place { line, column }),
                (None, None) => None,
                _ => return Err(NotAnAsk),
            };
            targets.push(Target { path: path.into(), place });
        }
        let ask = Self {
            targets,
            new_window: flags & NEW_WINDOW != 0,
            waits: flags & WAITS != 0,
            token: token.into(),
        };
        Ok((ask, flags & HAS_LINE != 0))
    }
}

/// Some bytes after their length.
fn put(bytes: &mut Vec<u8>, what: &[u8]) -> Option<()> {
    bytes.extend(u32::try_from(what.len()).ok()?.to_be_bytes());
    bytes.extend(what);
    Some(())
}

fn take(bytes: &[u8]) -> Result<(&[u8], &[u8]), NotAnAsk> {
    let (length, rest) = bytes.split_first_chunk().ok_or(NotAnAsk)?;
    let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_too_long| NotAnAsk)?;
    rest.split_at_checked(length).ok_or(NotAnAsk)
}

fn number(bytes: &[u8]) -> Result<(Option<NonZeroUsize>, &[u8]), NotAnAsk> {
    let (number, rest) = bytes.split_first_chunk().ok_or(NotAnAsk)?;
    let number = usize::try_from(u64::from_be_bytes(*number)).map_err(|_too_large| NotAnAsk)?;
    Ok((NonZeroUsize::new(number), rest))
}

/// What the program answers, by its first byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Here,
    Open,
    /// With the reason, for people.
    Refused(String),
    Closed,
}

/// The longest reason, in bytes. A longer one is cut.
const LONGEST_REASON: usize = 4096;

impl Answer {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let (kind, reason) = match self {
            Self::Here => (1, ""),
            Self::Open => (2, ""),
            Self::Refused(reason) => (3, reason.as_str()),
            Self::Closed => (4, ""),
        };
        let reason = reason.get(..reason.floor_char_boundary(LONGEST_REASON)).unwrap_or_default();
        let length = u16::try_from(reason.len()).unwrap_or(0);
        [&[kind], &length.to_be_bytes()[..], reason.as_bytes()].concat()
    }

    /// The first three bytes say how many come after them.
    pub(crate) fn rest(head: [u8; 3]) -> usize {
        let [_, high, low] = head;
        u16::from_be_bytes([high, low]).into()
    }

    pub(crate) fn from_parts(head: [u8; 3], reason: Vec<u8>) -> Option<Self> {
        match (head, reason.is_empty()) {
            ([1, ..], true) => Some(Self::Here),
            ([2, ..], true) => Some(Self::Open),
            ([3, ..], _) => String::from_utf8(reason).ok().map(Self::Refused),
            ([4, ..], true) => Some(Self::Closed),
            _ => None,
        }
    }
}

/// The command's word that it is still there.
pub(crate) const GO_ON: u8 = 1;
