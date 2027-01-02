//! The side of the command.

use std::io::{self, IoSlice, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};

use crate::message::{Answer, GO_ON};
use crate::server::read;
use crate::{Ask, Home};

/// Why the program that runs did not do it.
#[derive(Debug)]
pub enum NoAnswer {
    /// There is none, or it ended before it had taken the question. Another can be started and asked.
    NoProgram,
    /// It is there and says nothing. It will not do it later either.
    Frozen,
    /// It ended while it was at it. Whether the files were opened nobody knows.
    Lost(io::Error),
    /// It said why.
    Refused(String),
    /// More than can be said in one question.
    TooMuch,
}

/// The files are open.
#[derive(Debug)]
pub struct Asked(UnixStream);

impl Asked {
    /// Waits until the last of them was closed, for days if need be. Only if the question said so.
    ///
    /// # Errors
    /// When the program ended without a word: whoever waits should not go on as if the user were done.
    pub fn wait(&self) -> io::Result<()> {
        match answer(&self.0, None)? {
            Answer::Closed => Ok(()),
            Answer::Here | Answer::Open | Answer::Refused(_) => {
                Err(io::ErrorKind::InvalidData.into())
            }
        }
    }
}

/// Asks the program that runs. It has `patience` to say that it is there; after that the files take as long as they take.
///
/// # Errors
/// See [`NoAnswer`].
pub fn ask(home: &Home, ask: &Ask, patience: Duration) -> Result<Asked, NoAnswer> {
    send(home, ask, None, patience)
}

/// Hands the program that runs a line to another program, which it then serves. **Only once it has said that it is there:** a line that lies unread with a
/// frozen program would look to the other end like one that is served, and would be, some day, by two.
///
/// # Errors
/// See [`NoAnswer`]. Only after `Lost` has it had the line: after all others nobody has, and the caller may serve it itself.
pub fn hand(home: &Home, line: BorrowedFd<'_>, patience: Duration) -> Result<(), NoAnswer> {
    send(home, &Ask::default(), Some(line), patience).map(drop)
}

fn send(
    home: &Home,
    ask: &Ask,
    line: Option<BorrowedFd<'_>>,
    patience: Duration,
) -> Result<Asked, NoAnswer> {
    let bytes = ask.to_bytes_with(line.is_some()).ok_or(NoAnswer::TooMuch)?;
    let length = u32::try_from(bytes.len()).map_err(|_too_long| NoAnswer::TooMuch)?;
    let until = Instant::now().checked_add(patience);
    let is_there = |stream: &mut UnixStream| -> io::Result<Answer> {
        stream.set_write_timeout(Some(patience))?;
        stream.write_all(&length.to_be_bytes())?;
        stream.write_all(&bytes)?;
        answer(stream, until)
    };
    let mut stream = UnixStream::connect(home.socket()).map_err(|_nobody| NoAnswer::NoProgram)?;
    match is_there(&mut stream) {
        Ok(Answer::Here) => {}
        Ok(Answer::Refused(why)) => return Err(NoAnswer::Refused(why)),
        Ok(Answer::Open | Answer::Closed) => return Err(NoAnswer::Frozen),
        Err(why) if matches!(why.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
            return Err(NoAnswer::Frozen);
        }
        // It was just ending. Without our word to go on it has opened nothing.
        Err(_) => return Err(NoAnswer::NoProgram),
    }
    go_on(&stream, line).map_err(|_gone| NoAnswer::NoProgram)?;
    match answer(&stream, None).map_err(NoAnswer::Lost)? {
        Answer::Open => Ok(Asked(stream)),
        Answer::Refused(why) => Err(NoAnswer::Refused(why)),
        Answer::Here | Answer::Closed => Err(NoAnswer::Lost(io::ErrorKind::InvalidData.into())),
    }
}

/// Says the word to go on, with the line if there is one. Both arrive, or neither.
fn go_on(stream: &UnixStream, line: Option<BorrowedFd<'_>>) -> io::Result<()> {
    let mut room = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut with = SendAncillaryBuffer::new(&mut room);
    let lines = line.as_slice();
    if !lines.is_empty() && !with.push(SendAncillaryMessage::ScmRights(lines)) {
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    let word = [GO_ON];
    sendmsg(stream, &[IoSlice::new(&word)], &mut with, SendFlags::NOSIGNAL)?;
    Ok(())
}

fn answer(stream: &UnixStream, until: Option<Instant>) -> io::Result<Answer> {
    let mut head = [0; 3];
    read(stream, &mut head, until)?;
    let mut reason = vec![0; Answer::rest(head)];
    read(stream, &mut reason, until)?;
    Answer::from_parts(head, reason).ok_or_else(|| io::ErrorKind::InvalidData.into())
}
