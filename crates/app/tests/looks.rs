//! How texts look, by the colours that are on the screen: of code, of what is behind it, and of the marks beside it. And what the line at the bottom changes.

mod desk;

use std::fs;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use desk::{Desk, Shown, wait_for};

/// What is behind the text in these tests, and on it: comments, words of the language, and the three marks.
const GROUND: [u8; 3] = [0xff, 0xff, 0xff];
const COMMENT: [u8; 3] = [0x5f, 0x65, 0x6d];
const KEYWORD: [u8; 3] = [0xb0, 0x00, 0x4b];
const BLUE: [u8; 3] = [0x11, 0x66, 0x99];
const RED: [u8; 3] = [0xbb, 0x11, 0x00];
const GREEN: [u8; 3] = [0x11, 0x66, 0x33];

/// X11's names of keys.
const DOWN: u32 = 0xff54;
const ENTER: u32 = 0xff0d;
const END: u32 = 0xff57;

/// Opens a file with this in it, on white.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn open(name: &str, file: &str, text: &str) -> (Desk, Shown) {
    let desk = Desk::new(name);
    fs::create_dir_all(desk.path(".local/state/foresheet")).unwrap();
    fs::write(desk.path(".local/state/foresheet/remembered"), "background #ffffff\n").unwrap();
    fs::write(desk.path(file), text).unwrap();
    desk.asks(&[file]);
    let window = desk.wait_for(&[&format!("/{file}")]).remove(0);
    desk.focus(window.window);
    (desk, window)
}

fn wait_for_color(desk: &Desk, color: [u8; 3], is_there: bool) {
    wait_for(&format!("{color:x?}: {is_there}"), || {
        ((desk.count(color) > 0) == is_there).then_some(())
    });
}

#[test]
fn code_has_colours_that_follow_what_is_typed() {
    let (desk, _window) = open("code", "a.rs", "fn main() {}\nlet a = 1;\n");
    wait_for_color(&desk, KEYWORD, true);
    assert_eq!(desk.count(COMMENT), 0);
    assert!(desk.count(GROUND) > 200_000);
    // A comment that is not closed goes on to the end.
    desk.types("/");
    // Shift and 8 make an asterisk.
    desk.press_with('8'.into(), &[0xffe1]);
    wait_for_color(&desk, COMMENT, true);
    wait_for_color(&desk, KEYWORD, false);
    desk.ctrl('z');
    desk.ctrl('z');
    wait_for_color(&desk, KEYWORD, true);
    wait_for_color(&desk, COMMENT, false);
}

#[test]
fn the_end_of_a_long_file_has_colours_when_it_is_gone_to() {
    let text = "let a = 1;\n".repeat(60_000) + "// the end\n";
    let (desk, _window) = open("far", "a.rs", &text);
    wait_for_color(&desk, KEYWORD, true);
    assert_eq!(desk.count(COMMENT), 0);
    desk.press_with(END, &[0xffe3]);
    // Reading all that is before it takes seconds, and this does not.
    let start = std::time::Instant::now();
    wait_for_color(&desk, COMMENT, true);
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
}

#[test]
fn marks_beside_the_text_follow_what_is_typed() {
    let (desk, _window) = open("marks", "a.txt", "1\n2\n3\n4\n5\n6\n");
    let git = |words: &str| {
        let own = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        let command = Command::new("git")
            .args(own)
            .args(words.split(' '))
            .current_dir(desk.path(""))
            .status();
        assert!(command.unwrap().success(), "{words}");
    };
    git("init --quiet");
    git("add a.txt");
    git("-c commit.gpgsign=false commit --quiet --message=x");
    // It was opened before there was a repository, so nothing tells of one: a save by another program does not either, but another opening.
    let (one, other) = (desk.windows().remove(0), "1\n2\nx\n4\n6\nnew\n");
    desk.close(one.window);
    wait_for("the program to end", || desk.windows().is_empty().then_some(()));
    fs::write(desk.path("a.txt"), other).unwrap();
    desk.asks(&["a.txt"]);
    let window = desk.wait_for(&["/a.txt"]).remove(0);
    desk.focus(window.window);
    for color in [BLUE, RED, GREEN] {
        wait_for_color(&desk, color, true);
    }
    git("-c commit.gpgsign=false commit --quiet --all --message=y");
    for color in [BLUE, RED, GREEN] {
        wait_for_color(&desk, color, false);
    }
    desk.types("x");
    wait_for_color(&desk, BLUE, true);
}

/// The button at the right end of the line at the bottom, for how lines end.
const ENDS: (i16, i16) = (870, 628);

#[test]
fn how_lines_end_is_changed_and_undone() {
    let (desk, _window) = open("ends", "a.txt", "one\ntwo\n");
    desk.click(ENDS);
    sleep(Duration::from_millis(200));
    // The second is CRLF.
    desk.press(DOWN, false);
    desk.press(DOWN, false);
    desk.press(ENTER, false);
    wait_for("a star in the title", || desk.windows()[0].title.starts_with('*').then_some(()));
    // The keyboard is the text's again, without a click there.
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "one\r\ntwo\r\n");
    desk.ctrl('z');
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "one\ntwo\n");
}

/// The button left of that, for the encoding.
const ENCODING: (i16, i16) = (820, 628);
const RIGHT: u32 = 0xff53;

#[test]
fn another_encoding_is_unsaved_until_it_is_saved() {
    let (desk, _window) = open("encoding", "a.txt", "\u{e9}\n");
    desk.click(ENCODING);
    sleep(Duration::from_millis(200));
    // "Save as", and there the second: UTF-8 with a mark.
    for key in [DOWN, RIGHT, DOWN, ENTER] {
        desk.press(key, false);
        sleep(Duration::from_millis(50));
    }
    wait_for("a star in the title", || desk.windows()[0].title.starts_with('*').then_some(()));
    assert_eq!(fs::read(desk.path("a.txt")).unwrap(), "\u{e9}\n".as_bytes());
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "\u{feff}\u{e9}\n");
    wait_for("no star in the title", || (!desk.windows()[0].title.starts_with('*')).then_some(()));
}

const TAB: u32 = 0xff09;
const SHIFT: u32 = 0xffe1;

#[test]
fn the_tab_key_does_as_the_file_does() {
    let (desk, _window) = open("indent", "a.py", "if a:\n  b\n");
    desk.press(TAB, false);
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.py", "  xif a:\n  b\n");
    // All of it in by a step, and out by two.
    desk.ctrl('a');
    desk.press(TAB, false);
    desk.ctrl('s');
    desk.wait_for_file("a.py", "    xif a:\n    b\n");
    desk.press_with(TAB, &[SHIFT]);
    desk.press_with(TAB, &[SHIFT]);
    desk.ctrl('s');
    desk.wait_for_file("a.py", "xif a:\nb\n");
}

#[test]
fn where_a_file_does_not_show_it_the_tab_key_goes_by_the_language() {
    let (desk, _window) = open("usual", "a.rs", "let a = 1;\n");
    // The language is known once a thread has said so.
    wait_for_color(&desk, KEYWORD, true);
    desk.press(TAB, false);
    desk.ctrl('s');
    desk.wait_for_file("a.rs", "    let a = 1;\n");
    desk.asks(&["b.txt"]);
    desk.wait_for(&["/b.txt"]);
    desk.press(TAB, false);
    desk.ctrl('s');
    desk.wait_for_file("b.txt", "\tone\ntwo\n");
}

/// The button for what the Tab key types, where it says "Tabs".
const INDENT: (i16, i16) = (755, 628);

#[test]
fn what_the_tab_key_types_is_chosen() {
    let (desk, _window) = open("chosen", "a.txt", "a\n");
    desk.click(INDENT);
    sleep(Duration::from_millis(200));
    // Two spaces, after tabs.
    for key in [DOWN, DOWN, ENTER] {
        desk.press(key, false);
        sleep(Duration::from_millis(50));
    }
    desk.press(TAB, false);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "  a\n");
}
