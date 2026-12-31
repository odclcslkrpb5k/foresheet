//! What the lines of a file are put in with: tabs, or so many spaces. That is found from the file, so that the Tab key does what those did who wrote it.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use paranoid_ui::Indent;

/// So many lines and bytes of a file are looked at. What is not seen from them is not to be known.
const LINES: usize = 5000;
const BYTES: usize = 1 << 18;

/// The widest step of spaces that is believed.
const WIDEST: usize = 8;

/// Where a file does not show it: languages that are written with tabs, and with two spaces. All others have four.
const WITH_TABS: [&str; 6] =
    ["Plain Text", "Makefile", "Go", "Gomod", "Git Config", "Tab Separated Values"];
const WITH_TWO: [&str; 20] = [
    "YAML",
    "JSON",
    "HTML",
    "XML",
    "CSS",
    "SCSS",
    "Sass",
    "JavaScript",
    "TypeScript",
    "TypeScriptReact",
    "Vue Component",
    "Svelte",
    "Ruby",
    "Lua",
    "Nix",
    "Dart",
    "Terraform",
    "Markdown",
    "GraphQL",
    "Bourne Again Shell (bash)",
];

pub(crate) fn spaces(count: u8) -> Indent {
    NonZeroU8::new(count).map_or(Indent::Tab, Indent::Spaces)
}

/// What is usual in a language.
pub(crate) fn usual(language: Option<&str>) -> Indent {
    let language = language.unwrap_or("Plain Text");
    if WITH_TABS.contains(&language) {
        Indent::Tab
    } else if WITH_TWO.contains(&language) {
        spaces(2)
    } else {
        spaces(4)
    }
}

pub(crate) fn describe(indent: Indent) -> String {
    match indent {
        Indent::Tab => "Tabs".into(),
        Indent::Spaces(count) => format!("{count} Spaces"),
    }
}

/// What a text is put in with, if that can be seen. Lines are compared with those before them: how much further in a line is, is a step.
pub(crate) fn find(text: &str) -> Option<Indent> {
    let mut end = text.len().min(BYTES);
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let text = text.get(..end).unwrap_or_default();
    let (mut with_tabs, mut with_spaces, mut before) = (0_usize, 0_usize, 0_usize);
    let mut steps: BTreeMap<usize, usize> = BTreeMap::new();
    for line in text.lines().take(LINES) {
        let rest = line.trim_start_matches([' ', '\t']);
        // Nothing, or a comment of several lines, which has a space more.
        if rest.is_empty() || rest.starts_with("* ") || rest.starts_with("*/") || rest == "*" {
            continue;
        }
        if line.starts_with('\t') {
            with_tabs = with_tabs.saturating_add(1);
            before = 0;
            continue;
        }
        let own = line.len().saturating_sub(rest.len());
        with_spaces = with_spaces.saturating_add(usize::from(own > 1));
        // Only further in: a line can go out by several steps at once. And only one that begins at a step itself, or it stands below something.
        let step = own.saturating_sub(before);
        if (2..=WIDEST).contains(&step) && own.checked_rem(step) == Some(0) {
            let count = steps.entry(step).or_default();
            *count = count.saturating_add(1);
        }
        before = own;
    }
    if with_tabs > with_spaces {
        return Some(Indent::Tab);
    }
    // Of two that are as common, the smaller.
    let step = steps.into_iter().max_by_key(|&(step, count)| (count, std::cmp::Reverse(step)));
    step.and_then(|(step, _)| u8::try_from(step).ok()).map(spaces)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_file_shows_what_it_is_put_in_with() {
        let two = "a:\n  b:\n    c: 1\n  d:\n    - e\nf:\n  g: 2\n";
        let four =
            "/*\n * a\n * b\n */\nfn a() {\n    if b {\n        c(d,\n          e);\n    }\n}\n";
        let tabs = "a:\n\tb\n\tc\n\n  # one that somebody added\n";
        for (text, wanted) in [
            (two, Some(spaces(2))),
            (four, Some(spaces(4))),
            (tabs, Some(Indent::Tab)),
            ("a\nb\n", None),
            ("", None),
            ("a\n b\n c\n", None),
        ] {
            assert_eq!(find(text), wanted, "{text:?}");
        }
        // This one's own.
        assert_eq!(find(include_str!("indent.rs")), Some(spaces(4)));
    }

    #[test]
    fn where_nothing_shows_it_the_language_says() {
        let usual = ["Python", "YAML", "Makefile", "INI"].map(|name| usual(Some(name)));
        assert_eq!(usual, [spaces(4), spaces(2), Indent::Tab, spaces(4)]);
        assert_eq!(super::usual(None), Indent::Tab);
        let known = foresheet_colors::Grammar::names();
        let named = WITH_TABS.iter().chain(&WITH_TWO).filter(|name| **name != "Plain Text");
        let unknown: Vec<_> = named.filter(|name| !known.contains(name)).collect();
        assert!(unknown.is_empty(), "{unknown:?}");
    }

    proptest! {
        #[test]
        fn whatever_the_text_something_is_said(text in "[ \t\na*\u{e9}]{0,200}") {
            prop_assert!(matches!(find(&text), None | Some(Indent::Tab | Indent::Spaces(_))));
        }
    }
}
