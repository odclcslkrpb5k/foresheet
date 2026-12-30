//! Commands that ask one program: files become tabs of it. Xvfb is the X server.
//!
//! Not for root, who shares no program with anybody.

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, MapState,
};
use x11rb::rust_connection::RustConnection;

/// Far longer than anything here takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(20);

/// A screen, and a home and a runtime folder with nothing in them.
struct Desk {
    folder: PathBuf,
    server: Child,
    display: String,
    x: RustConnection,
    root: u32,
}

/// A window of Foresheet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    window: u32,
    title: String,
    program: i32,
}

fn wait_for<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        sleep(Duration::from_millis(5));
    }
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new(name: &str) -> Self {
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "1000x700x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let display = format!(":{}", number.trim());
        let (x, screen) = x11rb::connect(Some(&display)).unwrap();
        let root = x.setup().roots.get(screen).unwrap().root;
        let folder = std::env::temp_dir().join(format!("foresheet-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(folder.join(name), "one\ntwo\n").unwrap();
        }
        Self { folder, server, display, x, root }
    }

    fn path(&self, name: &str) -> String {
        self.folder.join(name).to_str().unwrap().to_owned()
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_foresheet"));
        command
            .args(words)
            .current_dir(&self.folder)
            .env("DISPLAY", &self.display)
            .env("HOME", &self.folder)
            .env("XDG_RUNTIME_DIR", &self.folder)
            .env_remove("XDG_CACHE_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .stderr(Stdio::piped());
        command
    }

    /// Runs one to its end, which has to be a good one.
    fn asks(&self, words: &[&str]) {
        let output = self.command(words).output().unwrap();
        assert!(output.status.success(), "{words:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    /// Text of a property, or nothing if the window has gone.
    fn property(&self, window: u32, name: u32) -> Option<Vec<u8>> {
        let found = self.x.get_property(false, window, name, AtomEnum::ANY, 0, 1024).unwrap();
        found.reply().ok().map(|found| found.value)
    }

    fn atom(&self, name: &str) -> u32 {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    fn windows(&self) -> Vec<Shown> {
        let (title, pid) = (self.atom("_NET_WM_NAME"), self.atom("_NET_WM_PID"));
        let children = self.x.query_tree(self.root).unwrap().reply().unwrap().children;
        let shown = |window| {
            let state = self.x.get_window_attributes(window).unwrap().reply().ok()?.map_state;
            let title = String::from_utf8(self.property(window, title)?).unwrap();
            let program = i32::from_ne_bytes(self.property(window, pid)?.try_into().ok()?);
            (state == MapState::VIEWABLE).then_some(Shown { window, title, program })
        };
        children.into_iter().filter_map(shown).collect()
    }

    /// Waits until there are so many windows, with these at the end of their titles.
    fn wait_for(&self, titles: &[&str]) -> Vec<Shown> {
        wait_for(&format!("windows of {titles:?}"), || {
            let windows = self.windows();
            let fits = |title: &&str| windows.iter().any(|window| window.title.ends_with(*title));
            (windows.len() == titles.len() && titles.iter().all(fits)).then_some(windows)
        })
    }

    /// As the cross in a window's title does.
    fn close(&self, window: u32) {
        let (kind, what) = (self.atom("WM_PROTOCOLS"), self.atom("WM_DELETE_WINDOW"));
        let event = ClientMessageEvent::new(32, window, kind, [what, 0, 0, 0, 0]);
        self.x.send_event(false, window, EventMask::NO_EVENT, event).unwrap();
        self.x.get_input_focus().unwrap().reply().unwrap();
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // The programs end with their server, and without anybody's leave.
        drop(self.server.kill());
        drop(self.server.wait());
        drop(fs::remove_dir_all(&self.folder));
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn signal(program: i32, signal: Signal) {
    kill_process(Pid::from_raw(program).unwrap(), signal).unwrap();
}

#[test]
fn files_become_tabs_of_one_program_and_none_is_there_twice() {
    let desk = Desk::new("tabs");
    desk.asks(&["a.txt"]);
    let first = desk.wait_for(&["/a.txt"]);
    desk.asks(&["b.txt:2"]);
    let second = desk.wait_for(&["/b.txt"]);
    assert_eq!((second[0].window, second[0].program), (first[0].window, first[0].program));

    // By another name, and after a save has put another file in its place.
    std::os::unix::fs::symlink(desk.path("a.txt"), desk.path("link")).unwrap();
    fs::write(desk.path("new"), "three\n").unwrap();
    fs::rename(desk.path("new"), desk.path("a.txt")).unwrap();
    desk.asks(&["link"]);
    desk.wait_for(&["/a.txt"]);

    desk.asks(&["--new-window", "c.txt"]);
    let both = desk.wait_for(&["/a.txt", "/c.txt"]);
    assert!(both.iter().all(|window| window.program == first[0].program), "{both:?}");
}

#[test]
fn of_several_that_start_at_once_one_is_the_program() {
    let desk = Desk::new("race");
    let words = [["a.txt"], ["b.txt"], ["c.txt"], ["a.txt"], ["b.txt"], ["c.txt"]];
    let commands: Vec<Child> = words.iter().map(|w| desk.command(w).spawn().unwrap()).collect();
    for command in commands {
        let output = command.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
    assert_eq!(desk.windows().len(), 1);
}

#[test]
fn who_waits_hears_when_the_last_of_the_files_is_closed() {
    let desk = Desk::new("wait");
    desk.asks(&["a.txt"]);
    let first = desk.wait_for(&["/a.txt"]).remove(0);
    let mut waits = desk.command(&["--wait", "--new-window", "b.txt"]).spawn().unwrap();
    let windows = desk.wait_for(&["/a.txt", "/b.txt"]);
    // Another's window is not what it waits for.
    let own = windows.iter().find(|window| window.window != first.window).unwrap();
    assert!(waits.try_wait().unwrap().is_none());
    desk.close(own.window);
    assert!(waits.wait().unwrap().success());
    assert_eq!(desk.wait_for(&["/a.txt"])[0].program, first.program, "the program goes on");
}

#[test]
fn who_waits_fails_if_the_program_does() {
    let desk = Desk::new("killed");
    let waits = desk.command(&["--wait", "a.txt"]).spawn().unwrap();
    let program = desk.wait_for(&["/a.txt"])[0].program;
    signal(program, Signal::KILL);
    let output = waits.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "or git would commit half a message");
    assert!(output.stderr.starts_with(b"foresheet: Foresheet ended before"), "{output:?}");
    // The socket is still there, and nobody behind it.
    desk.asks(&["b.txt"]);
    assert_ne!(desk.wait_for(&["/b.txt"])[0].program, program);
}

#[test]
fn a_frozen_program_does_not_keep_anybody_and_opens_nothing_later() {
    let desk = Desk::new("frozen");
    desk.asks(&["a.txt"]);
    let frozen = desk.wait_for(&["/a.txt"]).remove(0);
    signal(frozen.program, Signal::STOP);
    let mut other = desk.command(&["b.txt"]).spawn().unwrap();
    let windows = desk.wait_for(&["/a.txt", "/b.txt"]);
    let own = windows.iter().find(|window| window.window != frozen.window).unwrap();
    assert_ne!(own.program, frozen.program);
    signal(frozen.program, Signal::CONT);
    // It answers again. Had it taken the file now, that would be its title.
    desk.asks(&["c.txt"]);
    desk.wait_for(&["/b.txt", "/c.txt"]);
    drop(other.kill());
    drop(other.wait());
    desk.asks(&["a.txt"]);
    assert_eq!(desk.wait_for(&["/a.txt"])[0].window, frozen.window);
}

#[test]
fn the_program_has_nothing_of_whoever_started_it() {
    let desk = Desk::new("detached");
    let mut command = desk.command(&["a.txt"]);
    let output = command.env("GIT_DIR", "/of/another").env("GIT_INDEX_FILE", "x").output().unwrap();
    assert!(output.status.success());
    let program = desk.wait_for(&["/a.txt"])[0].program;
    let environment = fs::read(format!("/proc/{program}/environ")).unwrap();
    assert!(!environment.split(|&byte| byte == 0).any(|one| one.starts_with(b"GIT_")));
    assert_eq!(fs::read_link(format!("/proc/{program}/cwd")).unwrap(), PathBuf::from("/"));
    // The sixth of its numbers is the session's, which is its own.
    let stat = fs::read_to_string(format!("/proc/{program}/stat")).unwrap();
    let after_name = stat.rsplit_once(')').unwrap().1;
    assert_eq!(after_name.split_whitespace().nth(3), Some(&*program.to_string()));
}

#[test]
fn what_cannot_be_opened_is_told_to_who_asked() {
    let desk = Desk::new("refused");
    let output = desk.command(&["a.txt", "missing"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = format!("foresheet: {}: the file does not exist\n", desk.path("missing"));
    assert_eq!(String::from_utf8_lossy(&output.stderr), said);
    desk.wait_for(&["/a.txt"]);
    let output = desk.command(&["/dev/fd/0"]).output().unwrap();
    assert!(output.stderr.ends_with(b"only files that have a name can be opened\n"));
    // Without a folder to meet in, it says so and does it itself.
    let output = desk.command(&["missing"]).env_remove("XDG_RUNTIME_DIR").output().unwrap();
    assert!(output.stderr.starts_with(b"foresheet: this is a program of its own: "), "{output:?}");
    // One that was started for nothing does not stay.
    let desk = Desk::new("nothing");
    let output = desk.command(&["missing"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let lock = desk.folder.join("foresheet");
    let lock = fs::read_dir(lock).unwrap().map(|entry| entry.unwrap().path());
    let lock = lock.into_iter().find(|path| path.extension() == Some(&OsString::from("lock")));
    let lock = fs::File::open(lock.unwrap()).unwrap();
    wait_for("the program to end", || lock.try_lock().ok());
}
