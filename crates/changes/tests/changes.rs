//! Whether the changes make the new text of the old one, whatever the two are.

use foresheet_changes::{Change, GaveUp, changes, lines};
use proptest::prelude::*;

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn found(old: &str, new: &str) -> Vec<Change> {
    changes(old, new, &mut || true).unwrap()
}

/// Makes them, and looks that each is as it is promised.
#[expect(clippy::indexing_slicing, reason = "a test helper: a panic is the failure")]
fn made(old: &str, new: &str, changes: &[Change]) -> String {
    let (old, new) = (lines(old), lines(new));
    let (mut text, mut at, mut at_new) = (String::new(), 0, 0);
    for (number, change) in changes.iter().enumerate() {
        assert!(!change.old.is_empty() || !change.new.is_empty(), "nothing changed: {change:?}");
        let stayed = &old[at..change.old.start];
        assert!(number == 0 || !stayed.is_empty(), "two changes that are one: {changes:?}");
        assert_eq!(stayed, &new[at_new..change.new.start], "what is between them is the same");
        text.push_str(&stayed.concat());
        text.push_str(&new[change.new.clone()].concat());
        (at, at_new) = (change.old.end, change.new.end);
    }
    text + &old[at..].concat()
}

#[test]
fn a_change_says_which_lines() {
    let change = |old, new| Change { old, new };
    for (old, new, wanted) in [
        ("", "", vec![]),
        ("a\nb\n", "a\nb\n", vec![]),
        ("", "a\n", vec![change(0..0, 0..1)]),
        ("a\nb\nc\n", "a\nc\n", vec![change(1..2, 1..1)]),
        ("a\nb\nc\n", "a\nx\ny\nc\n", vec![change(1..2, 1..3)]),
        ("a\nb\nc\nd\n", "x\nb\nc\ny\n", vec![change(0..1, 0..1), change(3..4, 3..4)]),
        // The end of the last line counts.
        ("a\nb", "a\nb\n", vec![change(1..2, 1..2)]),
    ] {
        assert_eq!(found(old, new), wanted, "{old:?} {new:?}");
    }
}

#[test]
fn a_function_is_held_by_its_name_and_not_by_its_braces() {
    let one = "fn one() {\n    a();\n}\n";
    let two = "fn two() {\n    b();\n}\n";
    let (old, new) = ([one, "\n", two].concat(), [two, "\n", one].concat());
    // One of both stays whole.
    let changes = found(&old, &new);
    let gone: usize = changes.iter().map(|change| change.old.len()).sum();
    assert_eq!(made(&old, &new, &changes), new);
    assert_eq!(gone, 4, "{changes:?}");
}

#[test]
fn it_gives_up_when_it_is_told_to() {
    // Few kinds of lines in no order, which no way of comparing is quick at.
    let text = |seed: u32| -> String {
        let mut n = seed;
        let line = |_| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            format!("{}\n", (n >> 16) % 200)
        };
        (0..200_000).map(line).collect()
    };
    let mut asked = 0;
    let answer = changes(&text(1), &text(2), &mut || {
        asked += 1;
        asked < 50
    });
    assert_eq!((answer, asked), (Err(GaveUp), 50));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]
    #[test]
    fn the_changes_make_the_new_text(old in "([abc ]{0,2}\n){0,12}[ab]?", new in "([abc ]{0,2}\n){0,12}[ab]?") {
        let changes = found(&old, &new);
        prop_assert_eq!(made(&old, &new, &changes), new);
    }

    #[test]
    fn lines_that_are_everywhere_are_compared_too(old in proptest::collection::vec(0..3_u8, 0..400), new in proptest::collection::vec(0..3_u8, 0..400)) {
        let text = |lines: &[u8]| lines.iter().map(|&line| ["a\n", "b\n", "c\n"][usize::from(line)]).collect::<String>();
        let (old, new) = (text(&old), text(&new));
        let changes = found(&old, &new);
        prop_assert_eq!(made(&old, &new, &changes), new);
    }
}

#[test]
fn the_new_one_of_two_equal_blocks_begins_where_the_text_is_parted() {
    let change = |old, new| Change { old, new };
    let block = |name: &str| format!("fn {name}() {{\n    go();\n}}\n\n");
    let (one, two, three) = (block("one"), block("two"), block("three"));
    let (old, new) = ([&*one, &three].concat(), [&*one, &two, &three].concat());
    // And not the brace and the empty line of the one before.
    assert_eq!(found(&old, &new), [change(4..4, 4..8)]);
    assert_eq!(found(&new, &old), [change(4..8, 4..4)]);
    // The next one begins with the same line, which is not taken for the end of this.
    let test = |name: &str| format!("#[test]\nfn {name}() {{}}\n\n");
    let (one, two, three) = (test("one"), test("two"), test("three"));
    let (old, new) = ([&*one, &three].concat(), [&*one, &two, &three].concat());
    assert_eq!(found(&old, &new), [change(3..3, 3..6)]);
    // Of lines that are all equal, the last.
    assert_eq!(found("a\na\n", "a\na\na\n"), [change(2..2, 2..3)]);
    // It moves up to the change before it at most, and is one with it then.
    let changes = found("x\nb\nb\n", "y\nb\nb\nb\n");
    assert_eq!(made("x\nb\nb\n", "y\nb\nb\nb\n", &changes), "y\nb\nb\nb\n");
}

#[test]
fn a_long_text_with_many_changes_takes_few_steps() {
    let text = |other: &str| -> String {
        let line = |n: u32| if n % 10 == 3 { [other, "\n"].concat() } else { n.to_string() + "\n" };
        (0..100_000).map(line).collect()
    };
    let (old, new) = (text("a"), text("b"));
    let mut asked = 0;
    let found = changes(&old, &new, &mut || {
        asked += 1;
        true
    });
    assert_eq!(found.map(|changes| changes.len()), Ok(10_000));
    // 1,971 when this was written. Always the first of equal runs would be ten times that and more.
    assert!(asked < 4000, "{asked}");
}
