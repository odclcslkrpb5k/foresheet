//! The probe with Foresheet as the program that is measured. Xvfb is the X server.

use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};

struct Screen {
    server: Child,
    name: String,
    folder: PathBuf,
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
        // No two servers that run have the same number.
        let folder = format!("foresheet-probe-{}-{}", std::process::id(), number.trim());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir(&folder).unwrap();
        Self { server, name: format!(":{}", number.trim()), folder }
    }

    fn probe(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_foresheet-probe"))
            .args(words)
            .env("DISPLAY", &self.name)
            .env("HOME", &self.folder)
            .env("XDG_CACHE_HOME", &self.folder)
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        drop(self.server.kill());
        drop(self.server.wait());
        drop(std::fs::remove_dir_all(&self.folder));
    }
}

#[test]
fn an_editor_is_timed() {
    let screen = Screen::new();
    // As on a desktop where much is open. Looking through them all took a second with so many, which was added to the time of the editor.
    let (x, number) = x11rb::connect(Some(&screen.name)).unwrap();
    let root = x.setup().roots[number].root;
    for _ in 0..4000 {
        let (id, class) = (x.generate_id().unwrap(), WindowClass::INPUT_OUTPUT);
        x.create_window(0, id, root, 0, 0, 1, 1, 0, class, 0, &CreateWindowAux::new()).unwrap();
    }
    x.get_input_focus().unwrap().reply().unwrap();
    let file = screen.folder.join("measured.txt");
    std::fs::write(&file, "a line that can be seen\n".repeat(100)).unwrap();
    // Built with the tests of the whole workspace, beside this one.
    let editor = Path::new(env!("CARGO_BIN_EXE_foresheet-probe")).with_file_name("foresheet");
    let (editor, file) = (editor.to_str().unwrap(), file.to_str().unwrap());
    let output = screen.probe(&["open", "3", "measured.txt", "--", "ours", editor, file]);
    let (out, err) = (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr));
    assert!(output.status.success(), "{err:?}");
    let row: Vec<&str> = out.lines().last().unwrap().split_whitespace().collect();
    assert_eq!(row[..2], ["ours", "3"], "{out}");
    let [window, least] = [2, 3].map(|at| row[at].parse::<f64>().unwrap());
    assert!(0.0 < window && window <= least, "{out}");
    assert!(window < 500.0, "{out}");
}

#[test]
fn a_wrong_command_line_is_answered_with_the_usage() {
    let screen = Screen::new();
    for words in [
        &[][..],
        &["open", "3", "a"],
        &["open", "x", "a", "--", "b", "c"],
        &["open", "3", "a", "--", "b"],
        &["no", "3", "a", "--", "b", "c"],
    ] {
        let output = screen.probe(words);
        assert!(!output.status.success(), "{words:?}");
        assert!(output.stderr.starts_with(b"usage: foresheet-probe"), "{words:?}");
    }
}
