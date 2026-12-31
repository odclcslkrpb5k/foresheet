//! A screen with Foresheet on it, for the tests. Xvfb is the X server. Not for root, who shares no program with anybody.
#![expect(clippy::redundant_pub_crate, reason = "it is a module of several test binaries")]
#![allow(dead_code, reason = "not each of them uses all of it")]

use std::fs::{self, Permissions};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use x11rb::CURRENT_TIME;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent, ConnectionExt as _,
    CreateWindowAux, EventMask, ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT, MapState, PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
    WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(20);

/// A screen, and a home and a runtime folder with nothing in them.
pub(crate) struct Desk {
    pub(crate) folder: PathBuf,
    pub(crate) server: Child,
    pub(crate) display: String,
    pub(crate) x: RustConnection,
    pub(crate) root: u32,
}

/// A window of Foresheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) window: u32,
    pub(crate) title: String,
    pub(crate) program: i32,
}

pub(crate) fn wait_for<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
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
    pub(crate) fn new(name: &str) -> Self {
        // It begins anew whenever nobody is connected any more, and refuses who comes just then: not with `-noreset`.
        let mut server = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1000x700x24",
                "-nolisten",
                "tcp",
                "-noreset",
            ])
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

    pub(crate) fn path(&self, name: &str) -> String {
        self.folder.join(name).to_str().unwrap().to_owned()
    }

    pub(crate) fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_foresheet"));
        command
            .args(words)
            .current_dir(&self.folder)
            .env("DISPLAY", &self.display)
            .env("HOME", &self.folder)
            .env("XDG_RUNTIME_DIR", &self.folder)
            .env_remove("XDG_STATE_HOME")
            .env_remove("XDG_CACHE_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .stderr(Stdio::piped());
        command
    }

    /// Runs one to its end, which has to be a good one.
    pub(crate) fn asks(&self, words: &[&str]) {
        let output = self.command(words).output().unwrap();
        assert!(output.status.success(), "{words:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    /// Text of a property, or nothing if the window has gone.
    pub(crate) fn property(&self, window: u32, name: u32) -> Option<Vec<u8>> {
        let found = self.x.get_property(false, window, name, AtomEnum::ANY, 0, 1024).unwrap();
        found.reply().ok().map(|found| found.value)
    }

    pub(crate) fn atom(&self, name: &str) -> u32 {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    pub(crate) fn windows(&self) -> Vec<Shown> {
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
    pub(crate) fn wait_for(&self, titles: &[&str]) -> Vec<Shown> {
        wait_for(&format!("windows of {titles:?}"), || {
            let windows = self.windows();
            let fits = |title: &&str| windows.iter().any(|window| window.title.ends_with(*title));
            (windows.len() == titles.len() && titles.iter().all(fits)).then_some(windows)
        })
    }

    /// Gives a window the keyboard, as no window manager runs here to do it.
    pub(crate) fn focus(&self, window: u32) {
        self.x.set_input_focus(InputFocus::PARENT, window, 0_u32).unwrap();
        self.x.get_input_focus().unwrap().reply().unwrap();
    }

    /// Presses a key by its sign, or by what X11 calls it, with Ctrl or without.
    pub(crate) fn press(&self, keysym: u32, ctrl: bool) {
        /// Ctrl's own.
        const CONTROL: u32 = 0xffe3;
        self.press_with(keysym, if ctrl { &[CONTROL] } else { &[] });
    }

    pub(crate) fn ctrl_shift(&self, sign: char) {
        // Ctrl's and Shift's own.
        self.press_with(sign.into(), &[0xffe3, 0xffe1]);
    }

    pub(crate) fn press_with(&self, keysym: u32, held: &[u32]) {
        let setup = self.x.setup();
        let first = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(first);
        let map = self.x.get_keyboard_mapping(first, count).unwrap().reply().unwrap();
        let code = |keysym: u32| {
            let mut rows = map.keysyms.chunks(map.keysyms_per_keycode.into());
            let at = rows.position(|row| row.first() == Some(&keysym)).unwrap();
            first.saturating_add(u8::try_from(at).unwrap())
        };
        let fake = |kind, code| {
            self.x.xtest_fake_input(kind, code, 0, self.root, 0, 0, 0).unwrap();
        };
        for &key in held {
            fake(KEY_PRESS_EVENT, code(key));
        }
        fake(KEY_PRESS_EVENT, code(keysym));
        fake(KEY_RELEASE_EVENT, code(keysym));
        for &key in held {
            fake(KEY_RELEASE_EVENT, code(key));
        }
        self.x.get_input_focus().unwrap().reply().unwrap();
    }

    /// Pulls with the left button from one place on the screen to another.
    pub(crate) fn drag(&self, from: (i16, i16), to: (i16, i16)) {
        let fake = |kind, detail, (x, y): (i16, i16)| {
            self.x.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
            self.x.get_input_focus().unwrap().reply().unwrap();
            // As a hand does it: a program that sees all at once sees no drag.
            sleep(Duration::from_millis(30));
        };
        fake(MOTION_NOTIFY_EVENT, 0, from);
        fake(BUTTON_PRESS_EVENT, 1, from);
        let step = |from: i16, to: i16, n: i16| {
            let way = i32::from(to).saturating_sub(from.into()).saturating_mul(n.into());
            from.saturating_add(i16::try_from(way.div_euclid(10)).unwrap())
        };
        for n in 1..=10 {
            fake(MOTION_NOTIFY_EVENT, 0, (step(from.0, to.0, n), step(from.1, to.1, n)));
        }
        fake(BUTTON_RELEASE_EVENT, 1, to);
    }

    pub(crate) fn types(&self, text: &str) {
        for sign in text.chars() {
            self.press(sign.into(), false);
        }
    }

    pub(crate) fn ctrl(&self, sign: char) {
        self.press(sign.into(), true);
    }

    /// Waits until a file has this in it.
    /// Drops something on a window as a file manager does, by XDND 5.
    pub(crate) fn drop_on(&self, window: u32, format: &str, text: &str) {
        let own = self.x.generate_id().unwrap();
        let (class, look) = (WindowClass::INPUT_ONLY, CreateWindowAux::new());
        self.x.create_window(0, own, self.root, 0, 0, 1, 1, 0, class, 0, &look).unwrap();
        let (selection, format) = (self.atom("XdndSelection"), self.atom(format));
        self.x.set_selection_owner(own, selection, CURRENT_TIME).unwrap();
        let copy = self.atom("XdndActionCopy");
        let say = |what: &str, data: [u32; 4]| {
            let [a, b, c, d] = data;
            let event = ClientMessageEvent::new(32, window, self.atom(what), [own, a, b, c, d]);
            self.x.send_event(false, window, EventMask::NO_EVENT, event).unwrap();
            self.x.flush().unwrap();
        };
        // Version 5, and one format.
        say("XdndEnter", [5 << 24, format, 0, 0]);
        // Both halves of the place in one number.
        say("XdndPosition", [0, 0x00c8_00c8, CURRENT_TIME, copy]);
        let status = self.atom("XdndStatus");
        let finished = self.atom("XdndFinished");
        wait_for("the drop to be taken", || {
            let event = self.x.poll_for_event().unwrap()?;
            if let Event::SelectionRequest(asks) = event {
                let (to, place) = (asks.requestor, asks.property);
                let bytes = text.as_bytes();
                self.x.change_property8(PropMode::REPLACE, to, place, asks.target, bytes).unwrap();
                let answer = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: asks.time,
                    requestor: to,
                    selection,
                    target: asks.target,
                    property: place,
                };
                self.x.send_event(false, to, EventMask::NO_EVENT, answer).unwrap();
                self.x.flush().unwrap();
                return None;
            }
            let Event::ClientMessage(answer) = event else { return None };
            if answer.type_ == status {
                assert_eq!(answer.data.as_data32()[1] & 1, 1, "it is not wanted");
                say("XdndDrop", [0, CURRENT_TIME, 0, 0]);
            }
            (answer.type_ == finished).then_some(())
        });
    }

    pub(crate) fn click(&self, at: (i16, i16)) {
        for (kind, detail) in
            [(MOTION_NOTIFY_EVENT, 0), (BUTTON_PRESS_EVENT, 1), (BUTTON_RELEASE_EVENT, 1)]
        {
            self.x.xtest_fake_input(kind, detail, 0, self.root, at.0, at.1, 0).unwrap();
            self.x.get_input_focus().unwrap().reply().unwrap();
        }
    }

    /// How many points of the screen have this colour, as red, green and blue.
    pub(crate) fn count(&self, color: [u8; 3]) -> usize {
        let size = self.x.get_geometry(self.root).unwrap().reply().unwrap();
        let picture = self.x.get_image(
            ImageFormat::Z_PIXMAP,
            self.root,
            0,
            0,
            size.width,
            size.height,
            u32::MAX,
        );
        // The server has 24 bits in 32, the lowest first.
        let [red, green, blue] = color;
        let picture = picture.unwrap().reply().unwrap().data;
        picture.chunks(4).filter(|point| point.starts_with(&[blue, green, red])).count()
    }

    pub(crate) fn wait_for_file(&self, name: &str, text: &str) {
        let mut last = String::new();
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            last = fs::read_to_string(self.path(name)).unwrap_or_default();
            if last == text {
                return;
            }
            sleep(Duration::from_millis(5));
        }
        assert_eq!(last, text, "{name} after {PATIENCE:?}");
    }

    /// Waits until the text of a file ends with this.
    pub(crate) fn wait_for_file_with(&self, name: &str, end: &str) {
        wait_for(name, || {
            let text = fs::read_to_string(self.path(name)).ok()?;
            text.ends_with(end).then_some(())
        });
    }

    /// As the cross in a window's title does.
    pub(crate) fn close(&self, window: u32) {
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
pub(crate) fn signal(program: i32, signal: Signal) {
    kill_process(Pid::from_raw(program).unwrap(), signal).unwrap();
}
