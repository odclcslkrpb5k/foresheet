//! What goes over the socket: nothing but whole questions is taken, whatever comes.

use std::ffi::OsStr;
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt as _;

use foresheet_instance::{Ask, NotAnAsk, Place, Target};
use proptest::prelude::*;

#[expect(clippy::unwrap_used, reason = "numbers from 1 on are not 0")]
fn target() -> impl Strategy<Value = Target> {
    let number = || (1_usize..).prop_map(|n| NonZeroUsize::new(n).unwrap());
    let place = proptest::option::of((number(), number()));
    let path = proptest::collection::vec(1_u8.., 0..9);
    (path, place).prop_map(|(path, place)| Target {
        path: OsStr::from_bytes(&[b"/", &path[..]].concat()).into(),
        place: place.map(|(line, column)| Place { line, column }),
    })
}

prop_compose! {
    fn asked()(targets in proptest::collection::vec(target(), 0..4), new_window: bool, waits: bool, token: Vec<u8>) -> Ask {
        Ask { targets, new_window, waits, token }
    }
}

proptest! {
    #[test]
    fn a_question_comes_as_it_was_asked(ask in asked()) {
        prop_assert_eq!(Ask::from_bytes(&ask.to_bytes().unwrap()), Ok(ask));
    }

    #[test]
    fn a_part_of_one_is_none(ask in asked(), at: prop::sample::Index) {
        let bytes = ask.to_bytes().unwrap();
        let cut = at.index(bytes.len());
        // Unless it ends where a file does: then it is a question for fewer.
        if let Ok(less) = Ask::from_bytes(&bytes[..cut]) {
            prop_assert!(ask.targets.starts_with(&less.targets) && less.targets.len() < ask.targets.len());
        }
        prop_assert_eq!(Ask::from_bytes(&[&bytes[..], &[0]].concat()), Err(NotAnAsk));
    }

    #[test]
    fn whatever_is_taken_is_a_question_for_whole_paths(bytes in proptest::collection::vec(prop_oneof![0_u8..4, Just(b'/'), any::<u8>()], 0..60)) {
        if let Ok(ask) = Ask::from_bytes(&bytes) {
            prop_assert!(ask.targets.iter().all(|target| target.path.is_absolute()));
            prop_assert_eq!(ask.to_bytes(), Some(bytes));
        }
    }
}

#[test]
fn what_only_the_command_knows_is_refused() {
    let ask = |path: &str| Ask {
        targets: vec![Target { path: path.into(), place: None }],
        ..Ask::default()
    };
    let read = |path| Ask::from_bytes(&ask(path).to_bytes().unwrap());
    assert!(read("/a").is_ok());
    assert_eq!(read("a"), Err(NotAnAsk), "in which folder?");
    assert_eq!(read("/a\0b"), Err(NotAnAsk));
    assert_eq!(ask(&"x".repeat(1 << 20)).to_bytes(), None, "longer than is heard");
}
