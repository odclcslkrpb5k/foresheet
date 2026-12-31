//! Reading with grammars: what comes out for some languages, and that a text that was changed is read as if it were new.

use foresheet_colors::{Class, Grammar, Line, Lines, Reader};
use proptest::prelude::*;

struct Text(Vec<String>);

impl Text {
    fn new(text: &str) -> Self {
        Self(text.lines().map(str::to_owned).collect())
    }
}

impl Lines for Text {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn line(&self, number: usize) -> String {
        self.0.get(number).cloned().unwrap_or_default()
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn whole(grammar: Grammar, text: &Text) -> Vec<Line> {
    Reader::new(grammar).read(text, usize::MAX, || true).unwrap().lines
}

/// The parts of a text that are of a class.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn parts(file: &str, text: &str, class: Class) -> Vec<String> {
    let text = Text::new(text);
    let grammar = Grammar::of(file, &text.line(0)).unwrap();
    let lines = whole(grammar, &text).into_iter().zip(&text.0);
    let part = |(tokens, line): (Line, &String)| -> Vec<String> {
        let own = tokens.iter().filter(|token| token.class == class);
        own.map(|token| line.get(token.start..token.end).unwrap().trim().to_owned()).collect()
    };
    lines.flat_map(part).collect()
}

#[test]
fn the_parts_of_a_program_are_told_apart() {
    let rust = "// one\nfn main() { let a = \"b\\n\"; } /* two\nthree */ struct S(u8);\n";
    assert_eq!(parts("a.rs", rust, Class::Comment), ["// one", "/* two", "three */"]);
    assert_eq!(parts("a.rs", rust, Class::Escape), ["\\n"]);
    assert_eq!(parts("a.rs", rust, Class::Function), ["main"]);
    assert!(parts("a.rs", rust, Class::Keyword).contains(&"fn".into()));
    let python = "def f():\n    return f\"a {b} c\"\n";
    assert_eq!(parts("a.py", python, Class::Keyword), ["def", "return", "f"]);
    assert_eq!(parts("a.py", python, Class::String), ["\"a", "c\""], "what is within is no string");
    let diff = "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n";
    assert_eq!(parts("a.diff", diff, Class::Inserted), ["+y"]);
    assert_eq!(parts("a.diff", diff, Class::Deleted), ["-x"]);
}

#[test]
fn our_own_grammar_reads_settings() {
    let text = "; one\n[Desktop Entry]\nName=A \"b\" c\nTerminal=false\nSize = 12 # two\nExec=a %F\n[open\nx=\"y\nz=1\n";
    assert_eq!(parts("a.desktop", text, Class::Comment), ["; one", "# two"]);
    assert_eq!(parts("a.desktop", text, Class::Type), ["Desktop Entry", "open"]);
    let names = ["Name", "Terminal", "Size", "Exec", "x", "z"];
    assert_eq!(parts("a.desktop", text, Class::Function), names);
    assert_eq!(parts("a.desktop", text, Class::Constant), ["false", "12", "1"]);
    assert_eq!(parts("a.desktop", text, Class::String), ["\"b\"", "\"y"]);
}

#[test]
fn files_are_known_by_their_names_and_first_lines() {
    let name = |file, line| Grammar::of(file, line).map(Grammar::name);
    for (file, wanted) in [
        ("a.rs", "Rust"),
        ("Makefile", "Makefile"),
        (".bashrc", "Bourne Again Shell (bash)"),
        ("Dockerfile", "Dockerfile"),
        ("Cargo.toml", "TOML"),
        ("Cargo.lock", "TOML"),
        ("a.ini", "INI"),
        ("foresheet.desktop", "INI"),
        ("a.service", "INI"),
        ("a.md", "Markdown"),
        ("a.ts", "TypeScript"),
        ("a.tsx", "TypeScriptReact"),
        ("a.jsonc", "JSON"),
        ("a.yml", "YAML"),
        ("a.py~", "Python"),
        ("a.rs.orig", "Rust"),
        ("CMakeLists.txt", "CMake"),
        (".gitignore", "Git Ignore"),
        ("COMMIT_EDITMSG", "Git Commit"),
        ("a.h", "C++"),
        ("meson.build", "Python"),
        (".dockerignore", "Git Ignore"),
        ("a.desktop.in", "INI"),
    ] {
        assert_eq!(name(file, ""), Some(wanted), "{file}");
    }
    assert_eq!(name("run", "#!/usr/bin/env python3"), Some("Python"));
    assert_eq!(name("run", "#!/bin/sh"), Some("Bourne Again Shell (bash)"));
    assert_eq!((name("a.txt", "words"), name("notes", "")), (None, None));
    let names = Grammar::names();
    assert!(names.len() > 100 && names.contains(&"INI") && !names.contains(&"SSH Config"));
    assert!(names.iter().all(|name| Grammar::named(name).is_some()));
}

#[test]
fn after_a_key_little_is_read_again() {
    let mut text = Text((0..2000).map(|n| format!("let a{n} = \"{n}\";")).collect());
    let mut reader = Reader::new(Grammar::named("Rust").unwrap());
    assert_eq!(reader.read(&text, usize::MAX, || true).unwrap().lines.len(), 2000);
    text.0[1000].push('x');
    reader.changed(1000, 1001, 1001);
    let read = reader.read(&text, usize::MAX, || true).unwrap();
    assert!(
        read.start <= 1000 && read.lines.len() <= 65,
        "{} from {}",
        read.lines.len(),
        read.start
    );
    assert_eq!(reader.at(), 2000);
    // A comment that is opened goes on to the end.
    text.0[1000].insert_str(0, "/*");
    reader.changed(1000, 1001, 1001);
    let read = reader.read(&text, usize::MAX, || true).unwrap();
    assert_eq!(read.start.saturating_add(read.lines.len()), 2000);
    assert_eq!(read.lines.last().unwrap()[0].class, Class::Comment);
}

#[test]
fn a_line_that_is_far_too_long_is_plain_and_the_next_is_not() {
    let text = Text::new(&format!("// a\n// {}\n// b\n", "x".repeat(5000)));
    let lines = whole(Grammar::named("Rust").unwrap(), &text);
    assert_eq!(lines.iter().map(|line| line.len()).collect::<Vec<_>>(), [1, 0, 1]);
}

/// Lines that open and close what goes over several.
fn some_line() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "/*",
        "*/",
        "\"",
        "r#\"",
        "\"#",
        "fn a() {",
        "}",
        "let a = 1;",
        "// x",
        "",
    ])
    .prop_map(str::to_owned)
}

fn steps() -> impl Strategy<Value = Vec<(usize, usize, Vec<String>, usize)>> {
    let new = prop::collection::vec(some_line(), 0..40);
    prop::collection::vec((0_usize..400, 0_usize..50, new, 0_usize..500), 1..8)
}

proptest! {
    #![proptest_config(ProptestConfig { ..ProptestConfig::default() })]

    /// Whatever is changed, and however little is read in between, in the end each line is as if the text had been read anew.
    #[test]
    fn a_changed_text_is_read_as_a_new_one(
        first in prop::collection::vec(some_line(), 1..400),
        steps in steps(),
    ) {
        let grammar = Grammar::named("Rust").unwrap();
        let mut text = Text(first);
        let mut reader = Reader::new(grammar);
        let mut known: Vec<Line> = vec![Line::default(); text.count()];
        let take = |reader: &mut Reader, known: &mut Vec<Line>, text: &Text, until: usize| {
            // It may stop where all is as before, and then goes on after that.
            while reader.at() < until.min(text.count()) {
                let read = reader.read(text, until, || true).unwrap();
                for (at, line) in (read.start..).zip(read.lines) {
                    known[at] = line;
                }
            }
        };
        for (from, gone, new, until) in steps {
            take(&mut reader, &mut known, &text, until);
            let from = from.min(text.count());
            let old_end = from.saturating_add(gone).min(text.count());
            let new_end = from.saturating_add(new.len());
            known.splice(from..old_end, vec![Line::default(); new.len()]);
            text.0.splice(from..old_end, new);
            reader.changed(from, old_end, new_end);
        }
        take(&mut reader, &mut known, &text, usize::MAX);
        prop_assert_eq!(known, whole(grammar, &text));
    }
}

/// Those that were left out have changed the numbers by which grammars refer to each other.
#[test]
fn every_grammar_that_is_kept_reads_as_in_the_whole_set() {
    let theirs = two_face::syntax::extra_newlines();
    // Some of what most languages have.
    let text = "# a\n<a b=\"c\">\n// d /* e */\nfn f(x: u8) -> 'g' { \"h\\n\" }\n```js\nvar a = `b ${c}`;\n```\nif true: return 12\n";
    for name in Grammar::names().into_iter().filter(|name| *name != "INI") {
        let Some(their) = theirs.find_syntax_by_name(name) else { panic!("{name}") };
        let mut state = syntect::parsing::ParseState::new(their);
        let wanted: Vec<_> = text
            .lines()
            .map(|line| state.parse_line(&format!("{line}\n"), &theirs).unwrap())
            .collect();
        assert_eq!(foresheet_colors::steps_of(name, text), wanted, "{name}");
    }
}
