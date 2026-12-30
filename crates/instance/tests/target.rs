//! What a word of the command line means.

use std::ffi::{OsStr, OsString};
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use foresheet_instance::{Place, Target};
use proptest::prelude::*;

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn place(line: usize, column: usize) -> Place {
    Place { line: NonZeroUsize::new(line).unwrap(), column: NonZeroUsize::new(column).unwrap() }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn read(word: &str) -> (String, Option<Place>) {
    let target = Target::read(OsStr::new(word), |_| false);
    (target.path.to_str().unwrap().to_owned(), target.place)
}

#[test]
fn a_place_is_read_as_compilers_write_it() {
    for (word, path, line, column) in [
        ("main.rs:12", "main.rs", 12, 1),
        ("main.rs:12:5", "main.rs", 12, 5),
        ("main.rs:12:5:", "main.rs", 12, 5),
        ("main.rs:12:", "main.rs", 12, 1),
        ("/a b/c:d:3:4", "/a b/c:d", 3, 4),
        ("a:1:2:3", "a:1", 2, 3),
    ] {
        assert_eq!(read(word), (path.to_owned(), Some(place(line, column))), "{word}");
    }
}

#[test]
fn what_is_no_place_is_part_of_the_name() {
    let too_large = "a:99999999999999999999999";
    for word in ["a", "", ":", ":12", "a:", "a:b", "a:0", "a:+3", "a:-3", "a: 3", "a/:3", too_large]
    {
        assert_eq!(read(word), (word.to_owned(), None), "{word}");
    }
}

#[test]
fn a_file_of_that_very_name_wins() {
    let target = Target::read(OsStr::new("notes:12"), |path| path == Path::new("notes:12"));
    assert_eq!(target, Target { path: "notes:12".into(), place: None });
}

#[test]
fn a_place_is_a_byte_of_the_text() {
    let text = "ab\n\u{e9}cd\r\n\nlast";
    for (line, column, byte) in [
        (1, 1, 0),
        (1, 3, 2),
        // Past the end of its line.
        (1, 9, 2),
        (2, 1, 3),
        // After a letter of two bytes, and never behind the \r.
        (2, 2, 5),
        (2, 9, 7),
        (3, 1, 9),
        (4, 2, 11),
        // Past the last line.
        (9, 2, 11),
    ] {
        assert_eq!(place(line, column).byte_in(text), byte, "{line}:{column}");
    }
    assert_eq!(place(3, 3).byte_in(""), 0);
}

proptest! {
    #[test]
    fn a_name_with_a_place_gives_both_back(name in "[a-z:/ .\u{e9}]{0,12}[a-z]", line in 1_usize.., column in 1_usize..) {
        let target = Target::read(OsStr::new(&format!("{name}:{line}:{column}")), |_| false);
        prop_assert_eq!(target, Target { path: name.into(), place: Some(place(line, column)) });
    }

    #[test]
    fn no_byte_of_a_name_is_lost(bytes in proptest::collection::vec(prop_oneof![Just(b':'), b'0'..=b'9', any::<u8>()], 0..12)) {
        let word: OsString = OsStr::from_bytes(&bytes).into();
        let target = Target::read(&word, |_| false);
        prop_assert!(bytes.starts_with(target.path.as_os_str().as_bytes()));
        if target.place.is_none() {
            prop_assert_eq!(target.path.as_os_str(), word.as_os_str());
        }
    }

    #[test]
    fn a_place_is_never_within_a_character(text in "[a\u{e9}\u{4e2d}\r\n]{0,20}", line in 1_usize..9, column in 1_usize..9) {
        prop_assert!(text.is_char_boundary(place(line, column).byte_in(&text)));
    }
}
