//! A program and a command that talk, both here. Not for root, who has no home.

use std::fs::{self, Permissions};
use std::io::{Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread::{sleep, spawn};
use std::time::Duration;

use foresheet_instance::{Ask, Home, Knock, NoAnswer, Reply, Target, ask, hand, serve};

/// The patience of commands here, and well more than that.
const SHORT: Duration = Duration::from_millis(100);
const LONG: Duration = Duration::from_millis(400);

struct Folder(PathBuf);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("foresheet-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        Self(folder)
    }

    fn home(&self) -> Home {
        Home::new(Some(self.0.as_os_str()), ":0".as_ref()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn question(waits: bool) -> Ask {
    let target = Target { path: "/a".into(), place: None };
    Ask { targets: vec![target], waits, ..Ask::default() }
}

/// Serves, and hands on what it is asked to open.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn program(home: &Home, knocks: impl Fn(Knock) + Send + Sync + 'static) -> Receiver<(Ask, Reply)> {
    let (opens, asked) = channel();
    let claim = home.claim().unwrap().unwrap();
    serve(claim, knocks, move |ask, _line, reply| drop(opens.send((ask, reply)))).unwrap();
    asked
}

#[test]
fn a_question_is_answered_step_by_step() {
    let folder = Folder::new("steps");
    let home = folder.home();
    assert!(matches!(ask(&home, &question(false), SHORT), Err(NoAnswer::NoProgram)));
    let asked = program(&home, |knock| knock.answer());
    let command = spawn({
        let home = home.clone();
        move || ask(&home, &question(true), LONG).map(|asked| asked.wait())
    });
    let (ask_heard, reply) = asked.recv().unwrap();
    assert_eq!(ask_heard, question(true));
    // Files take as long as they take.
    sleep(LONG);
    reply.open();
    sleep(SHORT);
    assert!(!command.is_finished(), "it waits until they are closed");
    reply.closed();
    assert!(matches!(command.join().unwrap(), Ok(Ok(()))));

    let command = spawn(move || ask(&home, &question(false), LONG));
    asked.recv().unwrap().1.refuse("no such file");
    assert!(
        matches!(command.join().unwrap(), Err(NoAnswer::Refused(why)) if why == "no such file")
    );
}

#[test]
fn what_a_frozen_window_was_asked_is_not_done_later() {
    let folder = Folder::new("late");
    // The thread of the windows is busy for longer than the command waits. The socket's is not.
    let asked = program(&folder.home(), |knock| {
        spawn(move || {
            sleep(LONG);
            knock.answer();
        });
    });
    assert!(matches!(ask(&folder.home(), &question(false), SHORT), Err(NoAnswer::Frozen)));
    assert!(asked.recv_timeout(LONG.saturating_mul(2)).is_err(), "or it would be opened twice");
}

#[test]
fn nonsense_and_silence_keep_nobody_else_waiting() {
    let folder = Folder::new("nonsense");
    let home = folder.home();
    let asked = program(&home, |knock| knock.answer());
    let socket =
        fs::read_dir(folder.0.join("foresheet")).unwrap().map(|entry| entry.unwrap().path());
    let socket =
        socket.into_iter().find(|path| path.extension().is_some_and(|e| e == "socket")).unwrap();
    let say = |bytes: &[u8]| {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(bytes).unwrap();
        stream
    };
    // Longer than is allowed, no question, one that stops in the middle, and one who says nothing.
    let _kept = [say(&[255; 4]), say(&[0, 0, 0, 1, 9]), say(&[0, 0, 0, 9, 1]), say(&[])];
    let command = spawn(move || ask(&home, &question(false), LONG));
    asked.recv_timeout(LONG).unwrap().1.open();
    assert!(command.join().unwrap().is_ok());
}

/// Two ends that talk, as those of a host and a view do.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn line() -> (UnixStream, UnixStream) {
    let (host, line) = UnixStream::pair().unwrap();
    host.set_read_timeout(Some(LONG)).unwrap();
    (host, line)
}

#[test]
fn a_line_is_handed_on_and_works() {
    let folder = Folder::new("line");
    let home = folder.home();
    let (opens, asked) = channel();
    let take = move |ask: Ask, line, reply| drop(opens.send((ask, line, reply)));
    serve(home.claim().unwrap().unwrap(), |knock| knock.answer(), take).unwrap();
    let (mut host, line) = line();
    let command = spawn({
        let home = home.clone();
        // The command's own copy goes with it.
        move || hand(&home, line.as_fd(), LONG)
    });
    let (empty, line, reply) = asked.recv().unwrap();
    assert_eq!(empty, Ask::default());
    reply.open();
    command.join().unwrap().unwrap();
    let mut line = UnixStream::from(line.unwrap());
    line.write_all(b"here").unwrap();
    let mut heard = [0; 4];
    host.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"here");
    drop(line);
    assert_eq!(host.read(&mut heard).unwrap(), 0, "nobody else has it");
    // Without one there is none.
    let command = spawn(move || ask(&home, &question(false), LONG));
    let (_, none, reply) = asked.recv().unwrap();
    assert!(none.is_none());
    reply.open();
    command.join().unwrap().unwrap();
}

/// Otherwise the host would hear of no end, and two programs would serve it some day.
#[test]
fn a_frozen_program_never_has_the_line() {
    let folder = Folder::new("unread");
    let home = folder.home();
    let asked = program(&home, |_knock| {});
    let (mut host, line) = line();
    assert!(matches!(hand(&home, line.as_fd(), SHORT), Err(NoAnswer::Frozen)));
    drop(line);
    assert_eq!(host.read(&mut [0]).unwrap(), 0, "the end is heard at once");
    assert!(asked.recv_timeout(LONG).is_err());
}
