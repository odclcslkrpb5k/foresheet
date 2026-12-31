//! What has changed since git's last commit, as it is worked with. The old text of a change is shown in a block, which is told by its edges.

mod desk;

use std::fs;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use desk::{Desk, Shown, wait_for};

/// The theme's, for the dark edges of what is raised or sunken: the block with the old text has many.
const SHADE: [u8; 3] = [0x6b, 0x60, 0x5b];
/// Fewer points than those edges have, and more than typing changes.
const EDGES: usize = 100;

/// X11's names of keys.
const ALT: u32 = 0xffe9;
const DOWN: u32 = 0xff54;
const UP: u32 = 0xff52;
const BACKSPACE: u32 = 0xff08;
const ENTER: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;

/// Longer than it takes to ask git, to compare, and to draw.
const A_WHILE: Duration = Duration::from_millis(500);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn git(desk: &Desk, words: &str) {
    let done = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(words.split(' '))
        .current_dir(desk.path("repo"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(done.status.success(), "{words}: {}", String::from_utf8_lossy(&done.stderr));
}

/// Opens a file that is `base` in the last commit and `now` on the disk.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn open(name: &str, base: &str, now: &str) -> (Desk, Shown) {
    let desk = Desk::new(name);
    fs::create_dir(desk.path("repo")).unwrap();
    git(&desk, "init --quiet --initial-branch=main");
    fs::write(desk.path("repo/f.txt"), base).unwrap();
    git(&desk, "add f.txt");
    git(&desk, "commit --quiet --message=x");
    fs::write(desk.path("repo/f.txt"), now).unwrap();
    desk.asks(&["repo/f.txt"]);
    let window = desk.wait_for(&["/f.txt"]).remove(0);
    desk.focus(window.window);
    (desk, window)
}

/// The block with the old text, told from how the window looked without it.
struct Panel(usize);

impl Panel {
    /// To be asked while it is closed.
    fn new(desk: &Desk) -> Self {
        // The first frame may not be there yet.
        let edges = || Some(desk.count(SHADE)).filter(|edges| *edges > 0);
        wait_for("the window's edges", edges);
        sleep(A_WHILE);
        Self(desk.count(SHADE))
    }

    fn is_open(&self, desk: &Desk) -> bool {
        desk.count(SHADE) > self.0.saturating_add(EDGES)
    }

    /// Asks for the old text until there is a change to show. Git and the comparison take a moment.
    fn open(&self, desk: &Desk) {
        wait_for("the old text", || {
            desk.press_with(ENTER, &[ALT]);
            sleep(Duration::from_millis(100));
            self.is_open(desk).then_some(())
        });
    }

    fn wait_until_closed(&self, desk: &Desk) {
        wait_for("the block to close", || (!self.is_open(desk)).then_some(()));
    }

    fn stays_closed(&self, desk: &Desk) {
        sleep(A_WHILE);
        desk.press_with(ENTER, &[ALT]);
        sleep(A_WHILE);
        assert!(!self.is_open(desk), "there is no change to show");
    }
}

#[test]
fn changes_follow_what_is_typed_and_what_is_committed() {
    let (desk, _window) = open("follow", "1\n2\n3\n", "1\nx\n3\n");
    let panel = Panel::new(&desk);
    panel.open(&desk);
    // A console, or an agent.
    git(&desk, "commit --quiet --all --message=y");
    panel.wait_until_closed(&desk);
    panel.stays_closed(&desk);
    desk.types("x");
    panel.open(&desk);
    desk.ctrl('z');
    panel.wait_until_closed(&desk);
}

#[test]
fn the_keyboard_goes_from_change_to_change() {
    let (desk, _window) = open("goes", "1\n2\n3\n4\n5\n", "1\nb\n3\n4\ne\n");
    // This goes to the first.
    Panel::new(&desk).open(&desk);
    desk.press_with(DOWN, &[ALT]);
    desk.types("x");
    // After the last comes the first, and before that the last.
    desk.press_with(DOWN, &[ALT]);
    desk.types("y");
    desk.press_with(UP, &[ALT]);
    desk.types("z");
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "1\nyb\n3\n4\nzxe\n");
}

#[test]
fn the_old_text_of_a_change_is_put_back_as_one_step() {
    let (desk, window) = open("back", "1\n2\n3\n4\n5\n", "1\nb\nc\n4\ne\n");
    let panel = Panel::new(&desk);
    panel.open(&desk);
    desk.press(ESCAPE, false);
    panel.wait_until_closed(&desk);
    // Not before it is seen what comes back.
    desk.press_with(BACKSPACE, &[ALT]);
    sleep(A_WHILE);
    assert_eq!(desk.windows(), [window], "with no star, as nothing was changed");
    panel.open(&desk);
    desk.press_with(BACKSPACE, &[ALT]);
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "1\n2\n3\n4\ne\n");
    desk.ctrl('z');
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "1\nb\nc\n4\ne\n");
}

#[test]
fn a_file_that_is_added_is_all_new_and_one_that_is_not_has_no_changes() {
    let (desk, _window) = open("added", "1\n", "1\n");
    fs::write(desk.path("repo/new.txt"), "a\nb\n").unwrap();
    desk.asks(&["repo/new.txt"]);
    desk.wait_for(&["/new.txt"]);
    let panel = Panel::new(&desk);
    panel.stays_closed(&desk);
    git(&desk, "add new.txt");
    panel.open(&desk);
}

#[test]
fn the_old_text_has_buttons_that_do_what_the_keys_do() {
    let (desk, _window) = open("buttons", "one\ntwo\nthree\n", "one\n2\nthree\n");
    let panel = Panel::new(&desk);
    panel.open(&desk);
    // The first of them, under the second line: "Put Back".
    desk.click((90, 95));
    panel.wait_until_closed(&desk);
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "one\ntwo\nthree\n");
}

#[test]
fn what_is_typed_in_a_change_leaves_its_old_text_open() {
    let (desk, _window) = open("stays", "one\ntwo\nthree\n", "one\n2\nthree\n");
    let panel = Panel::new(&desk);
    panel.open(&desk);
    desk.types("x");
    sleep(A_WHILE);
    assert!(panel.is_open(&desk));
    // And it is still the old text of this one.
    desk.press_with(BACKSPACE, &[ALT]);
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "one\ntwo\nthree\n");
}

#[test]
fn the_old_text_of_a_file_that_was_written_anew_is_there_at_once() {
    let old = "a line of it\n".repeat(60_000);
    let (desk, _window) = open("anew", &old, "all is new\n");
    let panel = Panel::new(&desk);
    panel.open(&desk);
    let start = Instant::now();
    desk.press(ESCAPE, false);
    panel.wait_until_closed(&desk);
    desk.press_with(ENTER, &[ALT]);
    wait_for("the old text", || panel.is_open(&desk).then_some(()));
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    // And all of it comes back.
    desk.press_with(BACKSPACE, &[ALT]);
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", &old);
}
