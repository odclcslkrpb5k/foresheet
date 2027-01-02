//! The side of the program that has the windows.

use std::io::{self, IoSliceMut, Read as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};

use crate::message::{Answer, GO_ON, LONGEST};
use crate::{Ask, Claim};

/// How long a command may take to say what it wants, and then that it is still there. Both are a matter of microseconds.
const PATIENCE: Duration = Duration::from_secs(2);

/// How long an answer may wait for a command that does not read.
const TO_WRITE: Duration = Duration::from_millis(200);

/// Commands that are heard at the same time. Those that wait for a file to be closed are not among them.
const AT_ONCE: usize = 32;

/// Somebody is at the door. To be handed to the thread of the windows, which answers.
#[derive(Clone, Debug)]
pub struct Knock(Arc<UnixStream>);

impl Knock {
    /// Says that this program is there, and not frozen.
    pub fn answer(&self) {
        // One that has gone meanwhile needs no answer.
        drop(say(&self.0, &Answer::Here));
    }
}

/// Where the answers to one command go.
#[derive(Debug)]
pub struct Reply {
    stream: UnixStream,
    waits: bool,
}

impl Reply {
    /// The files are open.
    pub fn open(&self) {
        drop(say(&self.stream, &Answer::Open));
    }

    /// Not all of them are, for this reason.
    pub fn refuse(&self, reason: &str) {
        drop(say(&self.stream, &Answer::Refused(reason.to_owned())));
    }

    /// The last of them was closed by the user. To be said if the command waits for it, and never otherwise: a program that ends without a word has
    /// failed.
    pub fn closed(&self) {
        if self.waits {
            drop(say(&self.stream, &Answer::Closed));
        }
    }
}

fn say(mut stream: &UnixStream, answer: &Answer) -> io::Result<()> {
    stream.write_all(&answer.to_bytes())
}

/// Hears commands from now on, on threads of its own, as long as the program runs.
///
/// `knocks` hands a knock to the thread of the windows. `opens` is called once the command has said that it is still there, on a thread
/// that may read files. If the command has handed on a line to another program, that is the second it gets, and the question is empty.
///
/// # Errors
/// When there is no thread to be had.
pub fn serve(
    claim: Claim,
    knocks: impl Fn(Knock) + Send + Sync + 'static,
    opens: impl Fn(Ask, Option<OwnedFd>, Reply) + Send + Sync + 'static,
) -> io::Result<()> {
    let calls = Arc::new((knocks, opens));
    let places = Arc::new(());
    let hear = move || {
        let Claim { listener, lock } = claim;
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // No descriptor is left, say. The next may do better, and not at once.
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            if Arc::strong_count(&places) > AT_ONCE || !is_same_user(&stream) {
                continue;
            }
            let (calls, place) = (Arc::clone(&calls), Arc::clone(&places));
            // Without a thread the command hears nothing, and starts a program of its own.
            drop(thread::Builder::new().name("command".into()).spawn(move || {
                // A command that goes away in the middle has asked for nothing.
                drop(hear_out(stream, &calls.0, &calls.1));
                drop(place);
            }));
        }
        // `incoming` never ends, so that the lock is held for as long as the program runs.
        drop(lock);
    };
    thread::Builder::new().name("socket".into()).spawn(hear).map(drop)
}

fn is_same_user(stream: &UnixStream) -> bool {
    let user = rustix::process::geteuid();
    rustix::net::sockopt::socket_peercred(stream).is_ok_and(|other| other.uid == user)
}

fn hear_out(
    stream: UnixStream,
    knocks: &impl Fn(Knock),
    opens: &impl Fn(Ask, Option<OwnedFd>, Reply),
) -> io::Result<()> {
    stream.set_write_timeout(Some(TO_WRITE))?;
    let until = Instant::now().checked_add(PATIENCE);
    let mut length = [0; 4];
    read(&stream, &mut length, until)?;
    let length = usize::try_from(u32::from_be_bytes(length)).unwrap_or(usize::MAX);
    if length > LONGEST {
        return Ok(());
    }
    let mut bytes = vec![0; length];
    read(&stream, &mut bytes, until)?;
    let (ask, has_line) = match Ask::from_bytes_with(&bytes) {
        Ok(ask) => ask,
        Err(why) => return say(&stream, &Answer::Refused(why.to_string())),
    };
    knocks(Knock(Arc::new(stream.try_clone()?)));
    // The window's thread may take its time. Whether that was too long, the command says.
    let (word, line) = word(&stream, PATIENCE.saturating_mul(2))?;
    // Without the line that it was to bring, it has asked for nothing. One that nobody asked for is closed.
    if word == GO_ON && has_line == line.is_some() {
        let waits = ask.waits;
        opens(ask, line, Reply { stream, waits });
    }
    Ok(())
}

/// Reads one byte, and the line that came with it.
fn word(stream: &UnixStream, patience: Duration) -> io::Result<(u8, Option<OwnedFd>)> {
    stream.set_read_timeout(Some(patience))?;
    let mut word = [0];
    let mut room = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut with = RecvAncillaryBuffer::new(&mut room);
    let into = &mut [IoSliceMut::new(&mut word)];
    // No program that this one starts may have it too.
    let got =
        rustix::io::retry_on_intr(|| recvmsg(stream, into, &mut with, RecvFlags::CMSG_CLOEXEC))?;
    if got.bytes == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let line = with.drain().find_map(|message| {
        if let RecvAncillaryMessage::ScmRights(mut lines) = message { lines.next() } else { None }
    });
    Ok((word[0], line))
}

/// Reads all of it until then: a point in time, and not a time for each part, or one that sends a byte now and then would be heard for ever.
pub(crate) fn read(
    mut stream: &UnixStream,
    bytes: &mut [u8],
    until: Option<Instant>,
) -> io::Result<()> {
    let mut done = 0;
    while let Some(rest) = bytes.get_mut(done..).filter(|rest| !rest.is_empty()) {
        if let Some(until) = until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            stream.set_read_timeout(Some(left))?;
        } else {
            stream.set_read_timeout(None)?;
        }
        match stream.read(rest) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(more) => done = done.saturating_add(more),
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            // How Linux says that the time is over.
            Err(why) if why.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(why) => return Err(why),
        }
    }
    Ok(())
}
