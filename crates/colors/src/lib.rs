//! What the parts of a program's text are, to be shown in colours: comments, words of the language, strings. Runs the grammars of Sublime Text by `syntect`.
//!
//! A grammar reads a text from its start, line by line, with a state that goes from each line to the next: whether a comment is open, say. [`Reader`] keeps
//! that state for some lines, so that after a change it reads on from the last one before it, and stops as soon as the state is again what it was.
//!
//! It is slow, some 3 ms for a KiB, so it belongs on a thread. It has no thread, clock or window itself.

mod classes;
mod reader;

use std::sync::OnceLock;

pub use classes::{Class, Token};
pub use reader::{Line, Lines, Read, Reader, Unreadable};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// What the licences of the grammars want to be given along.
pub const NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/grammar-notices.md"));

/// Only the name of a grammar that is not in the set, or one for something that is no file.
const HIDDEN: [&str; 1] = ["Plain Text"];

/// Files that the grammars do not know by their names, or take for something else, and what they are like.
const ALIKE: [(&str, &str); 27] = [
    // Bat has it as Objective-C, which few of them are here.
    ("h", "cpp"),
    // And this as NAnt, of 2001.
    ("meson.build", "py"),
    ("meson_options.txt", "py"),
    ("jsonc", "json"),
    ("json5", "json"),
    ("webmanifest", "json"),
    ("jsx", "tsx"),
    ("mts", "ts"),
    ("cts", "ts"),
    ("mjs", "js"),
    ("cjs", "js"),
    ("dockerfile", "Dockerfile"),
    ("containerfile", "Dockerfile"),
    (".dockerignore", ".gitignore"),
    (".containerignore", ".gitignore"),
    (".clang-format", "yml"),
    (".clang-tidy", "yml"),
    (".bash_aliases", "sh"),
    (".xsessionrc", "sh"),
    ("less", "scss"),
    ("svg", "xml"),
    ("xsd", "xml"),
    ("plist", "xml"),
    ("csproj", "xml"),
    ("props", "xml"),
    ("lock", "toml"),
    ("mdx", "md"),
];

/// What saving, packages and build systems add to the name of a file, which is like the one without.
const ENDS: [&str; 7] = [".orig", ".bak", ".rej", "~", ".dpkg-dist", ".dpkg-old", ".in"];

fn set() -> Option<&'static SyntaxSet> {
    static SET: OnceLock<Option<SyntaxSet>> = OnceLock::new();
    let load = || {
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/syntaxes.packdump"));
        syntect::dumps::from_uncompressed_data(bytes).ok()
    };
    SET.get_or_init(load).as_ref()
}

/// A language that can be read.
#[derive(Clone, Copy, Debug)]
pub struct Grammar(&'static SyntaxReference);

impl PartialEq for Grammar {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}

impl Grammar {
    /// The names of all, by the alphabet. The first call of this or the next takes some 20 ms, to load them.
    #[must_use]
    pub fn names() -> Vec<&'static str> {
        let all = set().map(SyntaxSet::syntaxes).unwrap_or_default();
        let shown = all.iter().filter(|one| !one.hidden && !HIDDEN.contains(&&*one.name));
        let mut names: Vec<_> = shown.map(|one| &*one.name).collect();
        names.sort_unstable_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        set()?.find_syntax_by_name(name).map(Self)
    }

    /// The one for a file, by its name or by the first line of its text: `#!/bin/sh`.
    #[must_use]
    pub fn of(file: &str, first_line: &str) -> Option<Self> {
        let set = set()?;
        let known = |word: &str| {
            let alike = ALIKE.iter().find(|(own, _)| own.eq_ignore_ascii_case(word));
            set.find_syntax_by_extension(alike.map_or(word, |(_, alike)| alike))
        };
        let file = ENDS.iter().find_map(|end| file.strip_suffix(end)).unwrap_or(file);
        let end = file.rsplit_once('.').map(|(_, end)| end);
        known(file)
            .or_else(|| known(end?))
            .or_else(|| set.find_syntax_by_first_line(first_line))
            .filter(|found| !HIDDEN.contains(&&*found.name))
            .map(Self)
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        &self.0.name
    }
}

/// What a grammar says of each line of a text, as it says it: for a test, which compares it with the set that ours is made from.
#[doc(hidden)]
#[must_use]
pub fn steps_of(name: &str, text: &str) -> Vec<Vec<(usize, syntect::parsing::ScopeStackOp)>> {
    let (Some(set), Some(grammar)) = (set(), Grammar::named(name)) else { return Vec::new() };
    let mut state = syntect::parsing::ParseState::new(grammar.0);
    text.lines()
        .map(|line| state.parse_line(&format!("{line}\n"), set).unwrap_or_default())
        .collect()
}
