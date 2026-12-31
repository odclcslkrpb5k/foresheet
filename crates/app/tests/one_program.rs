//! Commands that ask one program: files become tabs of it.

mod desk;

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::thread::sleep;
use std::time::Duration;

use desk::{Desk, signal, wait_for};
use rustix::process::Signal;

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
fn files_that_are_dropped_open_where_they_are_dropped() {
    let desk = Desk::new("dropped");
    fs::write(desk.path("d \u{e9}.txt"), "four\n").unwrap();
    desk.asks(&["a.txt"]);
    let first = desk.wait_for(&["/a.txt"]).remove(0);
    desk.asks(&["--new-window", "b.txt"]);
    let both = desk.wait_for(&["/a.txt", "/b.txt"]);
    // The other one was used last.
    let last = both.iter().find(|one| one.window != first.window).unwrap();
    desk.focus(last.window);
    let uri = |name: &str| format!("file://{}\r\n", desk.path(name));
    desk.drop_on(first.window, "text/uri-list", &(uri("c.txt") + &uri("d%20%C3%A9.txt")));
    let now = desk.wait_for(&["/d \u{e9}.txt", "/b.txt"]);
    assert!(now.iter().any(|one| one.window == first.window && one.title.ends_with("\u{e9}.txt")));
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
    // The commands end when the files are open, which is a little before the window is on the screen.
    wait_for("a window", || (!desk.windows().is_empty()).then_some(()));
    // Another would come as quickly.
    sleep(Duration::from_millis(500));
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
fn a_tab_is_pulled_out_into_a_window_and_into_another() {
    let desk = Desk::new("pulled");
    desk.asks(&["a.txt", "b.txt"]);
    let first = desk.wait_for(&["/b.txt"]).remove(0);
    // The first tab, to where nothing is.
    desk.drag((40, 25), (950, 690));
    let both = desk.wait_for(&["/a.txt", "/b.txt"]);
    let new = both.iter().find(|one| one.window != first.window).unwrap();
    assert!(new.title.ends_with("/a.txt"), "{both:?}");
    assert_eq!(new.program, first.program);
    // The window with the last tab closes with it, and the program goes on.
    desk.close(new.window);
    assert_eq!(desk.wait_for(&["/b.txt"])[0].window, first.window);
    // Without a file the window comes forward, and there is no other.
    desk.asks(&[]);
    assert_eq!(desk.wait_for(&["/b.txt"])[0].window, first.window);
}

#[test]
fn what_cannot_be_opened_is_told_to_who_asked() {
    let desk = Desk::new("refused");
    fs::create_dir(desk.path("folder")).unwrap();
    let output = desk.command(&["a.txt", "folder"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = format!("foresheet: {}: it is not a regular file\n", desk.path("folder"));
    assert_eq!(String::from_utf8_lossy(&output.stderr), said);
    desk.wait_for(&["/a.txt"]);
    let output = desk.command(&["/dev/fd/0"]).output().unwrap();
    assert!(output.stderr.ends_with(b"only files that have a name can be opened\n"));
    // Without a folder to meet in, it says so and does it itself.
    let output = desk.command(&["no/such"]).env_remove("XDG_RUNTIME_DIR").output().unwrap();
    assert!(output.stderr.starts_with(b"foresheet: this is a program of its own: "), "{output:?}");
    // One that was started for nothing does not stay.
    let desk = Desk::new("nothing");
    let output = desk.command(&["no/such"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let lock = desk.folder.join("foresheet");
    let lock = fs::read_dir(lock).unwrap().map(|entry| entry.unwrap().path());
    let lock = lock.into_iter().find(|path| path.extension() == Some(&OsString::from("lock")));
    let lock = fs::File::open(lock.unwrap()).unwrap();
    wait_for("the program to end", || lock.try_lock().ok());
}
