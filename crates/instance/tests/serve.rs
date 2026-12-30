//! A program and a command that talk, both here. Not for root, who has no home.

use std::fs::{self, Permissions};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread::{sleep, spawn};
use std::time::Duration;

use foresheet_instance::{Ask, Home, Knock, NoAnswer, Reply, Target, ask, serve};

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
    serve(claim, knocks, move |ask, reply| drop(opens.send((ask, reply)))).unwrap();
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
