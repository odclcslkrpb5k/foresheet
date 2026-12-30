//! What a user does to a file, and other programs do meanwhile. Nothing may be lost: not theirs, and not the user's.

mod desk;

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::thread::sleep;
use std::time::{Duration, Instant};

use desk::{Desk, Shown, signal, wait_for};
use rustix::process::Signal;

/// X11's names of keys.
const ESCAPE: u32 = 0xff1b;
const ENTER: u32 = 0xff0d;

/// Longer than it takes to hear of another program's write, and to do something wrong about it.
const A_WHILE: Duration = Duration::from_millis(700);

/// Opens `a.txt`, with this in it, and gives it the keyboard.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn open(name: &str, text: &str) -> (Desk, Shown) {
    let desk = Desk::new(name);
    fs::write(desk.path("a.txt"), text).unwrap();
    desk.asks(&["a.txt"]);
    let window = desk.wait_for(&["/a.txt"]).remove(0);
    desk.focus(window.window);
    (desk, window)
}

/// Waits until the title says that there is something unsaved, or nothing.
fn wait_until_unsaved(desk: &Desk, window: &Shown, is_unsaved: bool) {
    wait_for(if is_unsaved { "a star in the title" } else { "no star in the title" }, || {
        let windows = desk.windows();
        let own = windows.iter().find(|one| one.window == window.window)?;
        (own.title.starts_with('*') == is_unsaved).then_some(())
    });
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn read(desk: &Desk) -> String {
    fs::read_to_string(desk.path("a.txt")).unwrap()
}

#[test]
fn what_is_typed_is_saved_and_the_rest_stays_to_the_byte() {
    let (desk, window) = open("saved", "one\r\ntwo\r\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    assert_eq!(read(&desk), "one\r\ntwo\r\n", "only Ctrl+S saves");
    desk.press(ENTER, false);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "x\r\none\r\ntwo\r\n");
    wait_until_unsaved(&desk, &window, false);
    desk.ctrl('z');
    desk.ctrl('z');
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "one\r\ntwo\r\n");
}

#[test]
fn a_file_that_is_not_there_is_made_when_it_is_saved() {
    let desk = Desk::new("made");
    desk.asks(&["new.txt"]);
    let window = desk.wait_for(&["/new.txt"]).remove(0);
    desk.focus(window.window);
    desk.types("a");
    wait_until_unsaved(&desk, &window, true);
    assert!(!fs::exists(desk.path("new.txt")).unwrap());
    desk.ctrl('s');
    desk.wait_for_file("new.txt", "a");
}

#[test]
fn what_another_program_writes_is_taken_with_its_line_ends() {
    let (desk, window) = open("taken", "one\r\ntwo\r\n");
    fs::write(desk.path("a.txt"), "zero\none\nTWO\n").unwrap();
    sleep(A_WHILE);
    wait_until_unsaved(&desk, &window, false);
    // The caret has stayed at its text, which was the first line.
    desk.types("x");
    desk.ctrl('s');
    wait_until_unsaved(&desk, &window, false);
    let text = wait_for("the save", || Some(read(&desk)).filter(|text| text.contains('x')));
    assert_eq!(text.replace('x', ""), "zero\none\nTWO\n");
}

#[test]
fn going_back_past_what_another_program_wrote_does_not_save_over_it() {
    let (desk, window) = open("back", "one\n");
    fs::write(desk.path("a.txt"), "theirs\n").unwrap();
    sleep(A_WHILE);
    desk.ctrl('z');
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    sleep(A_WHILE);
    assert_eq!(read(&desk), "theirs\n", "it asks");
    wait_until_unsaved(&desk, &window, true);
}

#[test]
fn what_is_unsaved_and_what_another_program_wrote_are_both_kept() {
    let (desk, window) = open("both", "one\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    fs::write(desk.path("a.txt"), "theirs\n").unwrap();
    sleep(A_WHILE);
    desk.ctrl('s');
    sleep(A_WHILE);
    assert_eq!(read(&desk), "theirs\n", "it asks");
    wait_until_unsaved(&desk, &window, true);
}

#[test]
fn a_save_before_the_other_write_was_heard_of_does_not_replace_it() {
    let (desk, window) = open("moment", "one\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    // Others' writes are told once it is quiet, 0.2 s later. So only the save itself can notice.
    fs::write(desk.path("a.txt"), "theirs\n").unwrap();
    desk.ctrl('s');
    sleep(A_WHILE);
    assert_eq!(read(&desk), "theirs\n");
    wait_until_unsaved(&desk, &window, true);
}

#[test]
fn closing_asks_if_something_would_be_lost() {
    let (desk, window) = open("asks", "one\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    desk.close(window.window);
    let question = desk.wait_for(&["/a.txt", "Close"]);
    let question = question.iter().find(|one| one.window != window.window).unwrap().window;
    desk.focus(question);
    desk.press(ESCAPE, false);
    desk.wait_for(&["/a.txt"]);
    // Enter is Save.
    desk.close(window.window);
    let question = desk.wait_for(&["/a.txt", "Close"]);
    desk.focus(question.iter().find(|one| one.window != window.window).unwrap().window);
    desk.press(ENTER, false);
    desk.wait_for_file("a.txt", "xone\n");
    desk.wait_for(&[]);
}

#[test]
fn a_file_that_was_removed_is_not_closed_without_asking() {
    let (desk, window) = open("removed", "one\n");
    fs::remove_file(desk.path("a.txt")).unwrap();
    wait_until_unsaved(&desk, &window, true);
    desk.close(window.window);
    let question = desk.wait_for(&["/a.txt", "Close"]);
    desk.focus(question.iter().find(|one| one.window != window.window).unwrap().window);
    desk.press(ENTER, false);
    desk.wait_for_file("a.txt", "one\n");
    desk.wait_for(&[]);
}

#[test]
fn what_was_not_saved_is_there_again_after_a_crash() {
    let (desk, window) = open("crash", "one\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    // The copy is made 2 s after the last key.
    // It is written under another name until it is whole.
    let copy = || fs::read_to_string(desk.path(".local/state/foresheet/recovery/0.text")).ok();
    wait_for("a recovery copy", || copy().filter(|text| text.ends_with("xone\n")));
    signal(window.program, Signal::KILL);
    desk.wait_for(&[]);
    desk.asks(&["b.txt"]);
    let window = desk.wait_for(&["/b.txt"]).remove(0);
    // It is in a tab beside, with the star. The same file asked for is that one.
    desk.asks(&["a.txt"]);
    wait_until_unsaved(&desk, &window, true);
    assert_eq!(read(&desk), "one\n");
    desk.focus(window.window);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\n");
    // And then no more.
    wait_until_unsaved(&desk, &window, false);
    wait_for("no recovery copy", || copy().is_none().then_some(()));
}

#[test]
fn a_new_text_is_given_a_name_when_it_is_saved() {
    let desk = Desk::new("named");
    desk.asks(&[]);
    let window = desk.wait_for(&["Untitled"]).remove(0);
    desk.focus(window.window);
    desk.types("abc");
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    let asks = desk.wait_for(&["Untitled", "Save As"]);
    desk.focus(asks.iter().find(|one| one.window != window.window).unwrap().window);
    // What is suggested is selected but for its end, so that typing replaces it.
    desk.types(&desk.path("d"));
    desk.press(ENTER, false);
    desk.wait_for_file("d.txt", "abc");
    desk.wait_for(&["/d.txt"]);
    // From now on it is that file.
    desk.focus(window.window);
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("d.txt", "abcx");
}

#[test]
fn a_file_with_two_names_is_written_into_after_a_copy_is_safe() {
    // So long that the copy is there for a while.
    let text = "a line of the file\n".repeat(1_000_000);
    let (desk, window) = open("two-names", &text);
    fs::hard_link(desk.path("a.txt"), desk.path("same.txt")).unwrap();
    let copy = desk.path(".local/state/foresheet/recovery/0.text");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    assert!(!fs::exists(&copy).unwrap(), "two seconds are not over");
    desk.ctrl('s');
    let start = Instant::now();
    let is_saved =
        || fs::metadata(desk.path("same.txt")).unwrap().len() > u64::try_from(text.len()).unwrap();
    let mut was_safe = false;
    while !is_saved() {
        was_safe |= fs::exists(&copy).unwrap();
        assert!(start.elapsed() < Duration::from_secs(20), "never saved");
    }
    assert!(was_safe, "the file was written into, and no copy was on the disk");
    wait_until_unsaved(&desk, &window, false);
    let new = format!("x{text}");
    assert!(read(&desk) == new && fs::read_to_string(desk.path("same.txt")).unwrap() == new);
}

#[test]
fn what_is_unsaved_is_kept_when_the_screen_goes() {
    let (mut desk, window) = open("logout", "one\n");
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    // As at the end of a session: at once, and not two seconds later.
    desk.server.kill().unwrap();
    desk.wait_for_file_with(".local/state/foresheet/recovery/0.text", "xone\n");
    assert_eq!(read(&desk), "one\n");
}

#[test]
fn a_line_is_gone_to() {
    let (desk, window) = open("line", "one\ntwo\nthree\n");
    desk.ctrl('g');
    let asks = desk.wait_for(&["/a.txt", "Go to Line"]);
    desk.focus(asks.iter().find(|one| one.window != window.window).unwrap().window);
    desk.types("3");
    desk.press(ENTER, false);
    desk.wait_for(&["/a.txt"]);
    desk.focus(window.window);
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "one\ntwo\nxthree\n");
}

#[test]
fn a_new_name_that_cannot_be_had_leaves_the_old_one() {
    let (desk, window) = open("old-name", "one\n");
    fs::create_dir(desk.path("closed")).unwrap();
    fs::set_permissions(desk.path("closed"), Permissions::from_mode(0o500)).unwrap();
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl_shift('s');
    let asks = desk.wait_for(&["/a.txt", "Save As"]);
    desk.focus(asks.iter().find(|one| one.window != window.window).unwrap().window);
    desk.types(&desk.path("closed/b"));
    desk.press(ENTER, false);
    // It has its name again, and is still unsaved.
    desk.wait_for(&["/a.txt"]);
    sleep(A_WHILE);
    wait_until_unsaved(&desk, &window, true);
    assert_eq!(read(&desk), "one\n");
    desk.focus(window.window);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\n");
}
