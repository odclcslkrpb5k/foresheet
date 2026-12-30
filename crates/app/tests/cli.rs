//! The program from outside: what it answers, and that a file gets on the screen. Xvfb is the X server.

use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// A folder of a test's own, removed at its end.
struct Folder(PathBuf);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("foresheet-{name}-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn file(&self, name: &str, text: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

struct Screen {
    server: Child,
    name: String,
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Screen {
    fn new() -> Self {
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
        Self { server, name: format!(":{}", number.trim()) }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        drop(self.server.kill());
        drop(self.server.wait());
    }
}

/// Runs it with a home of its own, so that no test leaves anything with whoever runs it.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn foresheet(home: &Folder, display: &str, words: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_foresheet"))
        // How commands find one program is in `one_program.rs`.
        .arg("--alone")
        .args(words)
        .env("DISPLAY", display)
        .env("HOME", &home.0)
        .env("XDG_CACHE_HOME", home.0.join("cache"))
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_STATE_HOME")
        .output()
        .unwrap()
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn said(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn a_wrong_command_line_is_answered_with_the_usage() {
    let home = Folder::new("usage");
    for words in [&[][..], &["--until-shown"], &["--no-such", "a"], &["--"]] {
        let output = foresheet(&home, "", words);
        assert_eq!(output.status.code(), Some(2), "{words:?}");
        assert!(said(&output).starts_with("usage: foresheet"), "{words:?}");
    }
}

#[test]
fn what_cannot_be_read_ends_the_program_with_the_reason() {
    let (home, screen) = (Folder::new("unreadable"), Screen::new());
    let missing = home.0.join("no/such");
    let binary = home.file("binary", b"a\0\x01b");
    for (path, reason) in [
        (&missing, "the file does not exist"),
        (&home.0, "it is not a regular file"),
        (&binary, "the file is not a text"),
    ] {
        let path = path.to_str().unwrap();
        let output = foresheet(&home, &screen.name, &[path]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(said(&output), format!("foresheet: {path}: {reason}\n"));
    }
}

#[test]
fn a_file_too_long_for_the_editor_is_refused_and_not_cut() {
    let (home, screen) = (Folder::new("long"), Screen::new());
    let path = home.file("long", b"");
    std::fs::File::options().write(true).open(&path).unwrap().set_len((64 << 20) + 1).unwrap();
    let output = foresheet(&home, &screen.name, &[path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        said(&output).ends_with("the file has more than 67108864 bytes\n"),
        "{}",
        said(&output)
    );
}

#[test]
fn a_file_is_shown_and_the_time_is_told() {
    let (home, screen) = (Folder::new("shown"), Screen::new());
    let path = home.file("a file.txt", "one\ntwo\n\u{e9}\n".as_bytes());
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros();
    let place = format!("{}:2:3", path.display());
    let before = now();
    let output = foresheet(&home, &screen.name, &["--until-shown", &place]);
    assert!(output.status.success(), "{}", said(&output));
    let printed = String::from_utf8(output.stdout).unwrap();
    let steps = printed.lines().map(|line| line.split_once(' ').unwrap());
    let (times, names): (Vec<_>, Vec<_>) =
        steps.map(|(time, name)| (time.parse::<u128>().unwrap(), name)).unzip();
    let all = ["started", "fonts and display", "file read", "window asked for", "drawn", "shown"];
    assert_eq!(names, all);
    assert!(times.is_sorted() && before <= times[0] && times[5] <= now(), "{printed}");
}

#[test]
fn without_a_display_it_says_so() {
    let home = Folder::new("display");
    let path = home.file("a", b"a");
    let output = foresheet(&home, "", &[path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(said(&output).starts_with("foresheet: "), "{}", said(&output));
}
