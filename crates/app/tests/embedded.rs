//! Foresheet in the window of another program: `foresheet-host`, which stands for Quoin. All are real processes.

mod desk;

use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use desk::{Desk, Shown, signal, wait_for};
use rustix::process::Signal;

/// X11's names of keys.
const F10: u32 = 0xffc7;
const ESCAPE: u32 = 0xff1b;

/// Shows a file in a host's window.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn host(desk: &Desk, file: &str) -> Child {
    // Built with the tests of the whole workspace, beside Foresheet.
    let own = Path::new(env!("CARGO_BIN_EXE_foresheet"));
    Command::new(own.with_file_name("foresheet-host"))
        .args([&desk.path(file), own.to_str().unwrap(), "--embedded"])
        .env("DISPLAY", &desk.display)
        .env("HOME", &desk.folder)
        .env("XDG_RUNTIME_DIR", &desk.folder)
        .env_remove("XDG_STATE_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn shown(desk: &Desk, host: &Child, title: &str) -> Shown {
    let window = desk.wait_for(&[title]).remove(0);
    assert_eq!(window.program, i32::try_from(host.id()).unwrap(), "it is the host's");
    desk.focus(window.window);
    window
}

fn wait_for_star(desk: &Desk, is_there: bool) {
    wait_for("the star in the title", || {
        desk.windows().first().filter(|one| one.title.starts_with('*') == is_there).map(|_| ())
    });
}

#[test]
fn a_file_is_edited_and_saved_in_another_programs_window() {
    let desk = Desk::new("view");
    let mut host = host(&desk, "a.txt");
    let window = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\ntwo\n");
    wait_for_star(&desk, false);
    // Nothing would be lost, so it closes, and nobody of ours is left.
    desk.close(window.window);
    assert!(host.wait().unwrap().success());
    sleep(Duration::from_millis(300));
    assert_eq!(desk.windows(), []);
}

#[test]
fn what_is_unsaved_outlives_the_program_that_showed_it() {
    let desk = Desk::new("orphan");
    let mut host = host(&desk, "a.txt");
    let view = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    host.kill().unwrap();
    host.wait().unwrap();
    let own = wait_for("a window of its own", || {
        desk.windows().into_iter().find(|one| one.program != view.program)
    });
    assert!(own.title.starts_with('*') && own.title.ends_with("/a.txt"), "{own:?}");
    assert_eq!(fs::read_to_string(desk.path("a.txt")).unwrap(), "one\ntwo\n");
    // It is a window like all others: it has its tabs at the top, and a new text goes in beside the first.
    desk.focus(own.window);
    sleep(Duration::from_millis(200));
    desk.click((300, 12));
    // It goes to the tab, and not into the text.
    desk.types("y");
    desk.ctrl('n');
    desk.wait_for(&["Untitled"]);
    desk.ctrl('w');
    desk.wait_for(&["/a.txt"]);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\ntwo\n");
}

#[test]
fn a_view_that_is_not_saved_is_not_closed() {
    let desk = Desk::new("stays");
    let mut host = host(&desk, "a.txt");
    let window = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.close(window.window);
    sleep(Duration::from_millis(500));
    assert!(host.try_wait().unwrap().is_none());
    desk.ctrl('z');
    wait_for_star(&desk, false);
    desk.close(window.window);
    assert!(host.wait().unwrap().success());
}

#[test]
fn a_view_has_nothing_of_a_window_and_takes_no_other_file() {
    let desk = Desk::new("bare");
    let mut host = host(&desk, "a.txt");
    let view = shown(&desk, &host, "/a.txt");
    // The text begins at the top, where a window has its tabs: a click there goes to the end of the first line.
    desk.click((300, 12));
    desk.types("x");
    wait_for_star(&desk, true);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "onex\ntwo\n");
    // A key of the window's does nothing, and the menu opens and closes.
    desk.ctrl('n');
    desk.press(F10, false);
    sleep(Duration::from_millis(200));
    desk.press(ESCAPE, false);
    assert_eq!(desk.wait_for(&["/a.txt"])[0].window, view.window);
    desk.asks(&["b.txt"]);
    let both = desk.wait_for(&["/a.txt", "/b.txt"]);
    let other = both.iter().find(|one| one.window != view.window).unwrap();
    assert!(other.title.ends_with("/b.txt") && other.program != view.program);
    host.kill().unwrap();
    host.wait().unwrap();
    desk.wait_for(&["/b.txt"]);
}

#[test]
fn what_cannot_be_shown_is_refused() {
    let desk = Desk::new("refused");
    fs::write(desk.path("binary"), b"a\0b").unwrap();
    for file in ["binary", "no-such-file"] {
        let mut host = host(&desk, file);
        assert!(host.wait().unwrap().success(), "the host closes its window");
        assert_eq!(desk.windows(), []);
    }
}

#[test]
fn what_was_not_saved_the_last_time_is_shown_there() {
    let desk = Desk::new("again");
    desk.asks(&["a.txt", "b.txt"]);
    let window = desk.wait_for(&["/b.txt"]).remove(0);
    desk.focus(window.window);
    desk.types("x");
    desk.wait_for_file_with(".local/state/foresheet/recovery/0.text", "xone\ntwo\n");
    signal(window.program, Signal::KILL);
    wait_for("its end", || desk.windows().is_empty().then_some(()));
    // Another file is not the one that was lost.
    let mut other = host(&desk, "a.txt");
    assert!(!shown(&desk, &other, "/a.txt").title.starts_with('*'));
    other.kill().unwrap();
    other.wait().unwrap();
    wait_for("its end", || desk.windows().is_empty().then_some(()));
    let mut host = host(&desk, "b.txt");
    assert!(shown(&desk, &host, "/b.txt").title.starts_with('*'));
    desk.ctrl('s');
    desk.wait_for_file("b.txt", "xone\ntwo\n");
    host.kill().unwrap();
    host.wait().unwrap();
}
