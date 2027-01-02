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
const ENTER: u32 = 0xff0d;
const HOME: u32 = 0xff50;
const CTRL: u32 = 0xffe3;
const SHIFT: u32 = 0xffe1;
const ALT: u32 = 0xffe9;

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

/// Waits for the end of a host, and says whether it was a good one.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn ends(host: &mut Child) -> bool {
    wait_for("the end of the host", || host.try_wait().unwrap()).success()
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
    assert!(ends(&mut host));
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
    // With the question over it, as if the user had closed it.
    let own = wait_for("a window of its own", || {
        desk.windows().into_iter().find(|one| one.program != view.program && one.title != "Close")
    });
    answer(&desk, own.window, ESCAPE, &[]);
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

/// Waits for the question what is to become of changes, and gives it the keyboard.
fn question(desk: &Desk) -> u32 {
    let found =
        wait_for("the question", || desk.windows().into_iter().find(|one| one.title == "Close"));
    desk.focus(found.window);
    sleep(Duration::from_millis(200));
    found.window
}

/// Answers it, and gives the keyboard back. That of another view may be there before this one has gone.
fn answer(desk: &Desk, view: u32, key: u32, held: &[u32]) {
    let question = question(desk);
    desk.press_with(key, held);
    wait_for("its end", || desk.windows().iter().all(|one| one.window != question).then_some(()));
    desk.focus(view);
}

/// Two files beside each other, both changed: the first begins with x, the other with y.
fn two_changed(name: &str) -> (Desk, Child, Shown) {
    let desk = Desk::new(name);
    let two = format!("a.txt,{}", desk.path("b.txt"));
    let host = host(&desk, &two);
    let window = wait_for("both", || {
        let all = desk.windows();
        all.into_iter().find(|one| one.title.matches(".txt").count() == 2)
    });
    desk.focus(window.window);
    sleep(Duration::from_millis(200));
    for (at, letter) in [((300, 300), "x"), ((750, 300), "y")] {
        desk.click(at);
        desk.press_with(HOME, &[CTRL]);
        desk.types(letter);
    }
    wait_for("two stars", || {
        desk.windows().first().filter(|one| one.title.matches('*').count() == 2).map(|_| ())
    });
    (desk, host, window)
}

#[test]
fn closing_a_view_asks_and_waits_for_the_save() {
    let desk = Desk::new("stays");
    let mut host = host(&desk, "a.txt");
    let window = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.close(window.window);
    answer(&desk, window.window, ESCAPE, &[]);
    sleep(Duration::from_millis(300));
    assert!(host.try_wait().unwrap().is_none(), "the user does not want it closed");
    desk.types("y");
    desk.close(window.window);
    answer(&desk, window.window, ENTER, &[]);
    assert!(ends(&mut host));
    assert_eq!(fs::read_to_string(desk.path("a.txt")).unwrap(), "xyone\ntwo\n");
}

#[test]
fn a_view_stays_if_it_cannot_be_saved() {
    let desk = Desk::new("fails");
    let mut host = host(&desk, "a.txt");
    let window = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    fs::write(desk.path("a.txt"), "theirs\n").unwrap();
    sleep(Duration::from_millis(500));
    desk.close(window.window);
    answer(&desk, window.window, ENTER, &[]);
    sleep(Duration::from_millis(500));
    assert!(host.try_wait().unwrap().is_none(), "it was not saved");
    assert_eq!(fs::read_to_string(desk.path("a.txt")).unwrap(), "theirs\n");
    // And it can be asked again.
    desk.close(window.window);
    answer(&desk, window.window, 'd'.into(), &[ALT]);
    assert!(ends(&mut host));
    assert_eq!(fs::read_to_string(desk.path("a.txt")).unwrap(), "theirs\n");
}

#[test]
fn what_is_given_up_is_there_until_all_say_yes() {
    let (desk, mut host, window) = two_changed("two");
    desk.close(window.window);
    answer(&desk, window.window, 'd'.into(), &[ALT]);
    // The other one says no, and so nothing is closed.
    answer(&desk, window.window, ESCAPE, &[]);
    sleep(Duration::from_millis(300));
    assert!(host.try_wait().unwrap().is_none());
    desk.click((300, 300));
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\ntwo\n");
    desk.press_with(HOME, &[CTRL]);
    desk.types("z");
    wait_for("two stars", || {
        desk.windows().first().filter(|one| one.title.matches('*').count() == 2).map(|_| ())
    });
    desk.close(window.window);
    answer(&desk, window.window, 'd'.into(), &[ALT]);
    answer(&desk, window.window, 'd'.into(), &[ALT]);
    assert!(ends(&mut host));
    sleep(Duration::from_millis(500));
    assert_eq!(desk.windows(), []);
    assert_eq!(fs::read_to_string(desk.path("a.txt")).unwrap(), "xone\ntwo\n");
    assert_eq!(fs::read_to_string(desk.path("b.txt")).unwrap(), "one\ntwo\n");
}

/// The host dies between the two answers: the user has given up one text, and the host never said that it is closed.
#[test]
fn what_is_given_up_is_asked_about_again_if_the_host_dies() {
    let (desk, mut host, window) = two_changed("dies");
    desk.close(window.window);
    answer(&desk, window.window, 'd'.into(), &[ALT]);
    question(&desk);
    host.kill().unwrap();
    host.wait().unwrap();
    wait_for("both as windows of their own", || {
        let all = desk.windows();
        (all.iter().filter(|one| one.title.starts_with('*')).count() == 2).then_some(())
    });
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

/// To another window of the host, which then dies.
#[test]
fn a_view_moves_with_its_text_and_what_can_be_undone() {
    let desk = Desk::new("moves");
    let mut host = host(&desk, "a.txt");
    let old = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.press_with('n'.into(), &[CTRL, SHIFT]);
    let new = wait_for("the other window", || {
        let all = desk.windows();
        all.into_iter().find(|one| one.window != old.window && one.title.ends_with("/a.txt"))
    });
    wait_for("the end of the first", || (desk.windows().len() == 1).then_some(()));
    assert!(new.title.starts_with('*') && new.program == old.program, "{new:?}");
    desk.focus(new.window);
    sleep(Duration::from_millis(200));
    desk.ctrl('z');
    wait_for_star(&desk, false);
    // The caret is where it was, and the question comes here too.
    desk.types("yz");
    wait_for_star(&desk, true);
    desk.close(new.window);
    answer(&desk, new.window, ESCAPE, &[]);
    host.kill().unwrap();
    host.wait().unwrap();
    let own = wait_for("a window of its own", || {
        let all = desk.windows();
        all.into_iter().find(|one| one.program != old.program && one.title != "Close")
    });
    answer(&desk, own.window, ESCAPE, &[]);
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "yzone\ntwo\n");
}

/// The user drags its tab out of the host and drops it on no window.
#[test]
fn a_view_that_is_taken_out_is_a_window_like_all_others() {
    let desk = Desk::new("home");
    let mut host = host(&desk, "a.txt");
    let view = shown(&desk, &host, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.press_with('w'.into(), &[CTRL, SHIFT]);
    let own = wait_for("a window of its own", || {
        desk.windows().into_iter().find(|one| one.program != view.program)
    });
    assert!(own.title.starts_with('*') && own.title.ends_with("/a.txt"), "{own:?}");
    assert!(ends(&mut host), "the host has nothing left");
    sleep(Duration::from_millis(500));
    // Nothing is closed, and so there is no question.
    assert_eq!(desk.wait_for(&["/a.txt"])[0].window, own.window);
    desk.focus(own.window);
    desk.ctrl('z');
    wait_for_star(&desk, false);
    // It has tabs, and what a window does.
    desk.ctrl('n');
    desk.wait_for(&["Untitled"]);
    desk.ctrl('w');
    desk.wait_for(&["/a.txt"]);
    desk.types("y");
    wait_for_star(&desk, true);
    desk.close(own.window);
    answer(&desk, own.window, ENTER, &[]);
    desk.wait_for_file("a.txt", "yone\ntwo\n");
    desk.wait_for(&[]);
}

/// The one program behind all windows but the hosts'.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn is_one_program(desk: &Desk, hosts: &[&Child]) -> i32 {
    let hosts: Vec<_> = hosts.iter().map(|host| i32::try_from(host.id()).unwrap()).collect();
    let mut all: Vec<_> = desk.windows().iter().map(|one| one.program).collect();
    all.retain(|one| !hosts.contains(one));
    all.dedup();
    assert_eq!(all.len(), 1, "{:?}", desk.windows());
    all.remove(0)
}

#[test]
fn a_file_that_is_open_in_a_window_is_not_opened_in_a_host_too() {
    let desk = Desk::new("window-first");
    desk.asks(&["a.txt", "b.txt"]);
    let own = desk.wait_for(&["/b.txt"]).remove(0);
    let mut host = host(&desk, "a.txt");
    assert!(ends(&mut host), "it is shown elsewhere, and the host's tab goes");
    let now = desk.wait_for(&["/a.txt"]).remove(0);
    assert_eq!(now.window, own.window, "its tab came forward");
}

#[test]
fn a_file_that_is_open_in_a_host_is_not_opened_in_a_window_too() {
    let desk = Desk::new("host-first");
    let mut first = host(&desk, "a.txt");
    let view = shown(&desk, &first, "/a.txt");
    desk.types("x");
    wait_for_star(&desk, true);
    desk.asks(&["a.txt"]);
    // Nor in another host.
    let mut second = host(&desk, "a.txt");
    assert!(ends(&mut second));
    assert_eq!(desk.wait_for(&["/a.txt"])[0].window, view.window);
    // A command's other file does not go into the host's window.
    desk.asks(&["a.txt", "b.txt"]);
    desk.wait_for(&["/a.txt", "/b.txt"]);
    let program = is_one_program(&desk, &[&first]);
    // Taken out, it is a window of the same program, and the one that was used last.
    desk.focus(view.window);
    sleep(Duration::from_millis(200));
    desk.press_with('w'.into(), &[CTRL, SHIFT]);
    assert!(ends(&mut first));
    let out = wait_for("the window", || {
        desk.windows().into_iter().find(|one| one.title.ends_with("/a.txt"))
    });
    assert!(out.title.starts_with('*') && out.program == program, "{out:?}");
    desk.focus(out.window);
    sleep(Duration::from_millis(200));
    fs::write(desk.path("c.txt"), "three\n").unwrap();
    desk.asks(&["c.txt"]);
    let all = desk.wait_for(&["/b.txt", "/c.txt"]);
    assert!(all.iter().any(|one| one.window == out.window), "{all:?}");
}

#[test]
fn who_waits_for_a_file_in_a_host_hears_when_it_is_closed() {
    let desk = Desk::new("waits-there");
    let mut host = host(&desk, "a.txt");
    let view = shown(&desk, &host, "/a.txt");
    let mut command = desk.command(&["--wait", "a.txt"]).spawn().unwrap();
    sleep(Duration::from_millis(500));
    assert!(command.try_wait().unwrap().is_none());
    desk.close(view.window);
    assert!(ends(&mut host));
    assert!(command.wait().unwrap().success());
}

/// The file is then open in two programs, and nothing else can be done.
#[test]
fn a_frozen_program_does_not_keep_a_host() {
    let desk = Desk::new("frozen-there");
    desk.asks(&["b.txt"]);
    let frozen = desk.wait_for(&["/b.txt"]).remove(0);
    signal(frozen.program, Signal::STOP);
    let mut host = host(&desk, "a.txt");
    let all = desk.wait_for(&["/a.txt", "/b.txt"]);
    let view = all.iter().find(|one| one.window != frozen.window).unwrap().window;
    signal(frozen.program, Signal::CONT);
    sleep(Duration::from_millis(500));
    desk.focus(view);
    desk.types("x");
    desk.ctrl('s');
    desk.wait_for_file("a.txt", "xone\ntwo\n");
    desk.close(view);
    assert!(ends(&mut host));
    desk.wait_for(&["/b.txt"]);
}

/// Chooses a file in the dialog of Ctrl+O.
fn choose(desk: &Desk, name: &str) {
    desk.ctrl('o');
    let found =
        wait_for("the dialog", || desk.windows().into_iter().find(|one| one.title == "Open"));
    desk.focus(found.window);
    sleep(Duration::from_millis(500));
    desk.types(name);
    sleep(Duration::from_millis(300));
    desk.press(ENTER, false);
    wait_for("its end", || desk.windows().iter().all(|one| one.title != "Open").then_some(()));
}

/// The host has room for two.
#[test]
fn another_file_is_opened_by_the_host_or_in_a_window_of_ours() {
    let desk = Desk::new("other");
    fs::write(desk.path("c.txt"), "three\n").unwrap();
    let mut host = host(&desk, "a.txt");
    let view = shown(&desk, &host, "/a.txt");
    choose(&desk, "b.txt");
    wait_for("both there", || {
        let all = desk.windows();
        (all.len() == 1 && all[0].title.ends_with("/b.txt") && all[0].title.contains("/a.txt"))
            .then_some(())
    });
    desk.focus(view.window);
    desk.click((300, 300));
    choose(&desk, "c.txt");
    let own = wait_for("a window of ours", || {
        desk.windows().into_iter().find(|one| one.title.ends_with("/c.txt"))
    });
    assert_ne!(own.window, view.window);
    host.kill().unwrap();
    host.wait().unwrap();
}

#[test]
fn what_cannot_be_shown_is_refused() {
    let desk = Desk::new("refused");
    fs::write(desk.path("binary"), b"a\0b").unwrap();
    for file in ["binary", "no-such-file"] {
        let mut host = host(&desk, file);
        assert!(ends(&mut host), "the host closes its window");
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
