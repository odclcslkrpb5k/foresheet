//! With repositories that git makes here. Those of others may be made to harm: nothing that one names may run, and none may hold us up.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use foresheet_git::{Base, Follower, Why, look_up};

struct Repository(PathBuf);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Repository {
    /// One with a commit that has `a.txt`.
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("foresheet-git-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let new = Self(folder.canonicalize().unwrap());
        new.git("init --quiet --initial-branch=main");
        new.write("a.txt", "one\n");
        new.commit();
        new
    }

    /// Runs git as its user would, with nothing of whoever runs the tests.
    fn git(&self, words: &str) {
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
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(done.status.success(), "{words}: {}", String::from_utf8_lossy(&done.stderr));
    }

    fn commit(&self) {
        self.git("add --all");
        self.git("commit --quiet --message=x");
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    /// Adds lines to its configuration, as an archive could have them.
    fn configure(&self, lines: &str) {
        let path = self.path(".git/config");
        fs::write(&path, fs::read_to_string(&path).unwrap() + lines).unwrap();
    }

    fn base(&self, name: &str) -> Base {
        look_up(&self.path(name)).base
    }

    /// Takes the object of a file in `HEAD` away.
    fn lose(&self, name: &str) {
        let id = Command::new("git")
            .args(["rev-parse", &format!("HEAD:{name}")])
            .current_dir(&self.0)
            .output();
        let id = String::from_utf8(id.unwrap().stdout).unwrap();
        let (folder, file) = id.trim().split_at(2);
        fs::remove_file(self.path(".git/objects").join(folder).join(file)).unwrap();
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn text(text: &str) -> Base {
    Base::Text(text.into())
}

#[test]
fn a_file_is_compared_with_the_last_commit() {
    let own = Repository::new("plain");
    own.write("a.txt", "two\n");
    assert_eq!(own.base("a.txt"), text("one\n"));
    assert_eq!(look_up(&own.path("a.txt")).branch.as_deref(), Some("main"));
    own.git("add a.txt");
    assert_eq!(own.base("a.txt"), text("one\n"), "what is staged is not committed");
    own.commit();
    assert_eq!(own.base("a.txt"), text("two\n"));
    // Names that are options, patterns or places to git.
    fs::create_dir(own.path("in")).unwrap();
    let names = ["-x", ":0:a", "*", "a b", "HEAD", "\u{e9}", "in/a.txt"];
    for name in names {
        own.write(name, name);
    }
    own.commit();
    for name in names {
        assert_eq!(own.base(name), text(name));
    }
}

#[test]
fn what_is_not_in_the_last_commit_says_so() {
    let own = Repository::new("new");
    own.write("new.txt", "x");
    assert_eq!(own.base("new.txt"), Base::None(Why::NotInGit));
    own.git("add new.txt");
    assert_eq!(own.base("new.txt"), Base::New);
    assert_eq!(own.base(".git/config"), Base::None(Why::NotInGit));
    assert_eq!(look_up(Path::new("/dev/null")).base, Base::None(Why::NotInGit));
    let empty = std::env::temp_dir().join(format!("foresheet-git-empty-{}", std::process::id()));
    fs::create_dir(&empty).unwrap();
    let empty = Repository(empty);
    empty.git("init --quiet");
    empty.write("a", "x");
    assert_eq!(empty.base("a"), Base::None(Why::NoCommit));
}

#[test]
fn a_link_is_the_file_that_it_leads_to() {
    let own = Repository::new("link");
    std::os::unix::fs::symlink("a.txt", own.path("link")).unwrap();
    own.commit();
    assert_eq!(own.base("link"), text("one\n"));
}

#[test]
fn another_work_tree_has_its_own_commit() {
    let own = Repository::new("tree");
    own.git("worktree add --quiet -b other tree");
    fs::write(own.path("tree/a.txt"), "other\n").unwrap();
    let tree = Repository(own.path("tree"));
    tree.commit();
    let known = look_up(&tree.path("a.txt"));
    assert_eq!((known.base, known.branch.as_deref()), (text("other\n"), Some("other")));
    assert_eq!(own.base("a.txt"), text("one\n"));
}

#[test]
fn a_submodule_has_its_own_commit() {
    let (own, other) = (Repository::new("outer"), Repository::new("inner"));
    own.git(&format!(
        "-c protocol.file.allow=always submodule --quiet add {} sub",
        other.0.display()
    ));
    own.commit();
    own.write("sub/a.txt", "two\n");
    assert_eq!(own.base("sub/a.txt"), text("one\n"));
}

#[test]
fn another_encoding_on_the_disk_is_compared_as_text() {
    let own = Repository::new("encoded");
    own.write(".gitattributes", "*.txt working-tree-encoding=UTF-16LE\n");
    let bytes: Vec<u8> = "\u{e9}\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(own.path("b.txt"), bytes).unwrap();
    own.git("add b.txt");
    own.git("commit --quiet --message=x");
    assert_eq!(own.base("b.txt"), text("\u{e9}\n"));
}

#[test]
fn what_only_git_could_make_is_not_compared() {
    let own = Repository::new("made");
    own.write(".gitattributes", "*.big filter=lfs\n*.id ident\n*.none -filter\n");
    for name in ["a.big", "a.id", "a.none"] {
        own.write(name, "x\n");
    }
    fs::write(own.path("binary"), b"a\0b").unwrap();
    fs::write(own.path("latin"), b"\xe9\n").unwrap();
    fs::write(own.path("marked"), "\u{feff}a\n").unwrap();
    fs::write(own.path("large"), vec![b'a'; foresheet_git::LONGEST + 1]).unwrap();
    own.commit();
    assert_eq!(own.base("a.big"), Base::None(Why::Filter("lfs".into())));
    assert_eq!(own.base("a.id"), Base::None(Why::Ident));
    assert_eq!(own.base("a.none"), text("x\n"));
    assert_eq!(own.base("binary"), Base::None(Why::NotText));
    assert_eq!(own.base("latin"), Base::None(Why::NotText));
    assert_eq!(own.base("marked"), text("a\n"), "the mark is no part of the text");
    assert_eq!(own.base("large"), Base::None(Why::TooLarge));
}

#[test]
fn no_program_that_a_repository_names_is_run() {
    let own = Repository::new("trap");
    own.write(".gitattributes", "*.txt filter=trap diff=trap\n");
    own.write("plain", "one\n");
    own.commit();
    // Each leaves a file of its name, if it is run.
    let trap = |name: &str| format!("touch {}; false", own.path(name).display());
    let settings = [
        ("core", "fsmonitor"),
        ("core", "sshCommand"),
        ("core", "gitProxy"),
        ("core", "pager"),
        ("core", "editor"),
        ("core", "askPass"),
        ("core", "alternateRefsCommand"),
        ("pager", "cat-file"),
        ("pager", "rev-parse"),
        ("alias", "cat-file"),
        ("credential", "helper"),
        ("diff", "external"),
        ("filter \"trap\"", "smudge"),
        ("filter \"trap\"", "clean"),
        ("filter \"trap\"", "process"),
        ("diff \"trap\"", "textconv"),
        ("diff \"trap\"", "command"),
        ("uploadpack", "packObjectsHook"),
    ];
    let mut traps = Vec::new();
    for (section, name) in settings {
        let file = format!("ran-{}", traps.len());
        own.configure(&format!("[{section}]\n\t{name} = \"{}\"\n", trap(&file)));
        traps.push((format!("{section}.{name}"), file));
    }
    let nothing_ran = |after: &str| {
        for (setting, file) in &traps {
            assert!(!own.path(file).exists(), "{setting} ran {after}");
        }
        assert!(!own.path("ran-fetch").exists(), "a fetch ran {after}");
    };
    assert_eq!(own.base("plain"), text("one\n"));
    assert!(matches!(own.base("a.txt"), Base::None(Why::Filter(_))));
    nothing_ran("for plain files");

    // A partial clone fetches what is missing, in as many ways as git has.
    own.lose("plain");
    own.configure("[core]\n\trepositoryformatversion = 1\n[extensions]\n\tpartialClone = far\n");
    own.configure("[remote \"far\"]\n\tpromisor = true\n[protocol \"ext\"]\n\tallow = always\n[protocol]\n\tallow = always\n");
    let config = fs::read_to_string(own.path(".git/config")).unwrap();
    let fetch = trap("ran-fetch");
    for (kind, lines) in [
        ("ssh", format!("\turl = ssh://example.invalid/x\n[core]\n\tsshCommand = \"{fetch}\"\n")),
        ("ext", format!("\turl = \"ext::sh -c '{fetch}'\"\n")),
        ("a path", format!("\turl = {}\n\tuploadpack = \"{fetch}\"\n", own.0.display())),
    ] {
        let lines = config.clone() + "[remote \"far\"]\n" + &lines;
        fs::write(own.path(".git/config"), lines).unwrap();
        assert_eq!(own.base("plain"), Base::None(Why::Missing), "{kind}");
        nothing_ran(kind);
    }
}

#[test]
fn a_repository_cannot_hold_us_up() {
    let own = Repository::new("pipe");
    let done = Command::new("mkfifo").arg(own.path(".gitattributes")).status().unwrap();
    assert!(done.success());
    let start = Instant::now();
    assert!(matches!(own.base("a.txt"), Base::None(Why::Trouble(_))));
    assert!(start.elapsed() < Duration::from_secs(10));
    // And nothing of it goes on.
    let running = Command::new("pgrep").args(["-f", "check-attr.*filter"]).output().unwrap();
    assert!(running.stdout.is_empty(), "{running:?}");
}

#[test]
fn files_elsewhere_are_not_this_repositorys() {
    let own = Repository::new("elsewhere");
    own.configure("[core]\n\tworktree = /etc\n");
    assert_eq!(own.base("a.txt"), Base::None(Why::NotInGit));
}

#[test]
fn a_commit_made_elsewhere_is_heard_of() {
    let own = Repository::new("heard");
    // The log is what mostly tells. Without it only the branch's reference changes.
    own.git("config core.logAllRefUpdates false");
    fs::remove_dir_all(own.path(".git/logs")).unwrap();
    let (sender, heard) = channel();
    let follower = Follower::new(move |folders| drop(sender.send(folders))).unwrap();
    follower.follow(&look_up(&own.path("a.txt")).folders);
    let quickly = Duration::from_secs(5);
    let silence = |heard: &std::sync::mpsc::Receiver<Vec<PathBuf>>| {
        while heard.recv_timeout(Duration::from_millis(400)).is_ok() {}
    };

    own.write("a.txt", "two\n");
    assert!(heard.recv_timeout(Duration::from_millis(400)).is_err(), "a save is no commit");
    own.git("commit --quiet --all --message=x");
    assert!(heard.recv_timeout(quickly).is_ok());
    silence(&heard);
    own.write(".gitattributes", "*.txt filter=lfs\n");
    assert_eq!(heard.recv_timeout(quickly), Ok(vec![own.0.clone()]));
    silence(&heard);
    follower.follow(&[]);
    own.write(".gitattributes", "");
    assert!(heard.recv_timeout(Duration::from_millis(400)).is_err(), "it is followed no more");
}
