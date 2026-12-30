//! What has changed since git's last commit, as it is seen on the screen and worked with. The marks are told by their colours, which nothing else has.

mod desk;

use std::fs;
use std::process::Command;

use desk::{Desk, Shown, wait_for};

/// The theme's, for lines that are others, gone and new.
const BLUE: [u8; 3] = [0x11, 0x66, 0x99];
const RED: [u8; 3] = [0xbb, 0x11, 0x00];
const GREEN: [u8; 3] = [0x11, 0x66, 0x33];

/// X11's names of keys.
const ALT: u32 = 0xffe9;
const DOWN: u32 = 0xff54;
const UP: u32 = 0xff52;
const BACKSPACE: u32 = 0xff08;
const ENTER: u32 = 0xff0d;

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

/// Waits until these colours are on the screen, and no other of the three.
fn wait_for_marks(desk: &Desk, wanted: &[[u8; 3]]) {
    wait_for(&format!("marks of {wanted:x?} alone"), || {
        let is_right = |color| (desk.count(color) > 0) == wanted.contains(&color);
        [BLUE, RED, GREEN].into_iter().all(is_right).then_some(())
    });
}

#[test]
fn marks_follow_what_is_typed_and_what_is_committed() {
    let (desk, _window) = open("marks", "1\n2\n3\n4\n5\n6\n", "1\n2\nx\n4\n6\nnew\n");
    wait_for_marks(&desk, &[BLUE, RED, GREEN]);
    // A console, or an agent.
    git(&desk, "commit --quiet --all --message=y");
    wait_for_marks(&desk, &[]);
    desk.types("x");
    wait_for_marks(&desk, &[BLUE]);
    desk.ctrl('z');
    wait_for_marks(&desk, &[]);
    git(&desk, "checkout --quiet HEAD~1");
    wait_for_marks(&desk, &[]);
}

#[test]
fn the_keyboard_goes_from_change_to_change() {
    let (desk, _window) = open("goes", "1\n2\n3\n4\n5\n", "1\nb\n3\n4\ne\n");
    wait_for_marks(&desk, &[BLUE]);
    desk.press_with(DOWN, &[ALT]);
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
    let (desk, _window) = open("back", "1\n2\n3\n4\n5\n", "1\nb\nc\n4\ne\n");
    wait_for_marks(&desk, &[BLUE]);
    // Not before it is seen what comes back.
    desk.press_with(BACKSPACE, &[ALT]);
    desk.press_with(ENTER, &[ALT]);
    desk.press_with(BACKSPACE, &[ALT]);
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "1\n2\n3\n4\ne\n");
    desk.ctrl('z');
    desk.ctrl('s');
    desk.wait_for_file("repo/f.txt", "1\nb\nc\n4\ne\n");
}

#[test]
fn a_file_that_is_added_is_all_new_and_one_that_is_not_has_no_marks() {
    let (desk, _window) = open("added", "1\n", "1\n");
    fs::write(desk.path("repo/new.txt"), "a\nb\n").unwrap();
    desk.asks(&["repo/new.txt"]);
    desk.wait_for(&["/new.txt"]);
    wait_for_marks(&desk, &[]);
    git(&desk, "add new.txt");
    wait_for_marks(&desk, &[GREEN]);
}
