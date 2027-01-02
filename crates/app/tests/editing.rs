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
const DOWN: u32 = 0xff54;
const CTRL: u32 = 0xffe3;
const ALT: u32 = 0xffe9;
const SHIFT: u32 = 0xffe1;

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

/// As one does it: Ctrl+S and Ctrl+W, and the disk is not done yet. The text is large, so that it takes a while.
#[test]
fn closing_waits_for_a_save_and_does_not_ask() {
    let text = "one\n".repeat(8 << 20);
    let (desk, window) = open("at-once", &text);
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    desk.ctrl('w');
    desk.wait_for(&[]);
    let saved = read(&desk);
    assert!(saved.len() == text.len() + 1 && saved.starts_with("xone\n"), "{}", saved.len());
}

/// What is typed after that is not in the save, and so it is not closed.
#[test]
fn what_is_typed_while_it_is_saved_is_not_closed() {
    let (desk, window) = open("and-typed", &"one\n".repeat(8 << 20));
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    desk.types("y");
    desk.ctrl('w');
    desk.wait_for(&["/a.txt", "Close"]);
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

#[test]
fn several_carets_type_at_once_and_go_back_as_one_step() {
    let (desk, _window) = open("carets", "one two one\none\n");
    for _ in 0..3 {
        desk.ctrl('d');
    }
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "x two x\nx\n");
    desk.types("y");
    desk.press(ESCAPE, false);
    // One is left, the last that was made.
    desk.types("z");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xy two xy\nxyz\n");
    for _ in 0..4 {
        desk.ctrl('z');
    }
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "one two one\none\n");
}

#[test]
fn a_caret_for_each_line_and_one_below() {
    let (desk, _window) = open("lines", "1\n2\n3\n");
    desk.press_with(DOWN, &[ALT, SHIFT]);
    desk.types("a");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "a1\na2\n3\n");
    desk.press(ESCAPE, false);
    desk.ctrl('a');
    desk.ctrl_shift('l');
    // All of each line is selected.
    desk.types("b");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "b\nb\nb\n");
}

#[test]
fn one_is_left_out_and_the_last_step_is_taken_back() {
    let (desk, _window) = open("skipped", "a a a a\n");
    desk.ctrl('d');
    desk.ctrl('d');
    desk.press_with('k'.into(), &[CTRL]);
    desk.ctrl('d');
    desk.ctrl('d');
    desk.ctrl('u');
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "x a x a\n");
}

#[test]
fn all_that_is_found_is_selected() {
    let (desk, _window) = open("found", "an ant\nAN\n");
    desk.ctrl('f');
    desk.types("an");
    sleep(Duration::from_millis(200));
    desk.press_with(ENTER, &[ALT]);
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "x xt\nx\n");
}

#[test]
fn all_that_are_the_same_are_selected_by_one_key() {
    let (desk, _window) = open("same", "ab abc ab\nab\n");
    desk.ctrl_shift('d');
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "x abc x\nx\n");
}

/// So many lines that the file has more than the editor took once, 64 MB.
const MANY: usize = 1_600_000;

#[test]
fn a_large_file_is_edited_and_saved_to_the_byte() {
    let line = "0123456789 the quick brown fox jumps over the dog\r\n";
    let desk = Desk::new("large");
    fs::write(desk.path("a.txt"), line.repeat(MANY)).unwrap();
    let mut command = desk.command(&["a.txt:800001"]).spawn().unwrap();
    let window = desk.wait_for(&["/a.txt"]).remove(0);
    assert!(command.wait().unwrap().success());
    desk.focus(window.window);
    desk.types("x");
    wait_until_unsaved(&desk, &window, true);
    desk.ctrl('s');
    wait_until_unsaved(&desk, &window, false);
    let now = fs::read(desk.path("a.txt")).unwrap();
    let half = line.len().saturating_mul(800_000);
    let (before, after) = now.split_at(half);
    let rest = after.strip_prefix(b"x").expect("the letter in the middle");
    assert_eq!((before.len(), rest.len()), (half, half));
    assert!(now.len() > 64 << 20);
    for part in [before, rest] {
        assert!(part.chunks(line.len()).all(|own| own == line.as_bytes()));
    }
}

#[test]
fn who_closes_the_window_that_waits_wants_the_file_no_more() {
    let desk = Desk::new("given-up");
    fs::write(desk.path("a.txt"), "a line of it\n".repeat(8_000_000)).unwrap();
    let command = desk.command(&["--wait", "a.txt"]).spawn().unwrap();
    let window = desk.wait_for(&["Foresheet"]).remove(0);
    desk.close(window.window);
    let output = command.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(desk.windows(), []);
}

#[test]
fn of_a_long_text_only_what_was_typed_is_kept_again() {
    let (desk, window) = open("kept-again", &"a line of it\n".repeat(200_000));
    let place = |name: &str| desk.path(&format!(".local/state/foresheet/recovery/{name}"));
    desk.types("x");
    wait_for("the whole text", || fs::exists(place("0.text")).unwrap().then_some(()));
    let whole = fs::read(place("0.text")).unwrap();
    desk.types("y");
    wait_for("the change", || {
        let changes = fs::read(place("0.changes")).ok()?;
        assert!(changes.len() < 1000, "{} bytes for a letter", changes.len());
        // The file is there before what was typed is in it, and on a disk that is slow for a while.
        changes.ends_with(b"\ny\n").then_some(())
    });
    let is_same = fs::read(place("0.text")).unwrap() == whole;
    assert!(is_same, "the whole text was written again");
    // And both letters come back.
    signal(window.program, Signal::KILL);
    wait_for("its end", || desk.windows().is_empty().then_some(()));
    desk.asks(&[]);
    let window = desk.wait_for(&["/a.txt"]).remove(0);
    desk.focus(window.window);
    desk.ctrl('s');
    wait_until_unsaved(&desk, &window, false);
    let start: String = read(&desk).chars().take(20).collect();
    assert_eq!(start, "xya line of it\na lin");
}
