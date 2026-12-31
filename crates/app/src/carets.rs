//! What makes several carets of one, as Sublime Text does it: the next that is the same, all of them, one for each line. The editor has the carets, and
//! types at each; here it is worked out where they are to be (docs/plan.md, section 7).

use std::ops::Range;
use std::time::{Duration, Instant};

use paranoid_ui::{MOST_CARETS, Selected, TextCopy};

/// So much of a text is looked through at a time, in bytes.
const PIECE: usize = 1 << 20;

/// So far from the caret the ends of a word are looked for. A longer one is no word.
const WORD: usize = 1024;

/// Steps that can be taken back. Each may have thousands of carets.
const STEPS: usize = 50;

/// How long after Ctrl+K the second key of the two may come.
const CHORD: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carets {
    /// Selects the word, and then the next that is the same as well.
    Next,
    /// The same, and leaves out the one that was selected last.
    Skip,
    /// The first of two keys: with `Next` after it, that is `Skip`.
    Chord,
    /// All that are the same as what is selected.
    All,
    /// One for each line that is selected.
    Lines,
    /// As they were before the last change of them.
    Back,
}

/// What became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// These, of which the last is brought in sight.
    These(Vec<Selected>),
    Nothing,
    TooMany,
}

/// What has been done with the carets of a text, as far as the next step depends on it.
#[derive(Debug, Default)]
pub(crate) struct Past {
    /// Those that a word was selected for, so that only whole words are the same.
    by_word: Vec<Selected>,
    chord: Option<Instant>,
    /// Those before, of the text with this number.
    steps: Vec<Vec<Selected>>,
    number: u64,
    now: Vec<Selected>,
}

fn is_letter(sign: char) -> bool {
    sign == '_' || sign.is_alphanumeric()
}

/// The word that a caret is in or at.
fn word_at(text: &TextCopy, byte: usize) -> Option<Range<usize>> {
    let line = text.line(text.line_and_column(byte).0);
    let before = text.part(line.start.max(byte.saturating_sub(WORD))..byte);
    let after = text.part(byte..line.end.min(byte.saturating_add(WORD)));
    let length = |signs: &mut dyn Iterator<Item = char>| -> usize {
        signs.take_while(|&sign| is_letter(sign)).map(char::len_utf8).sum()
    };
    let (before, after) = (length(&mut before.chars().rev()), length(&mut after.chars()));
    let word = byte.saturating_sub(before)..byte.saturating_add(after);
    (!word.is_empty()).then_some(word)
}

/// Whether there is no letter beside these bytes.
fn is_whole(text: &TextCopy, bytes: &Range<usize>) -> bool {
    // Four bytes have a letter, whichever it is.
    let before = text.part(bytes.start.saturating_sub(4)..bytes.start);
    let after = text.part(bytes.end..bytes.end.saturating_add(4).min(text.len()));
    !before.chars().next_back().is_some_and(is_letter)
        && !after.chars().next().is_some_and(is_letter)
}

/// Goes through all places of `what` within these bytes, none over another, until `take` says no.
fn find(
    text: &TextCopy,
    within: Range<usize>,
    what: &str,
    is_word: bool,
    mut take: impl FnMut(Range<usize>) -> bool,
) {
    if what.is_empty() {
        return;
    }
    let (mut piece, mut start, mut at) = (String::new(), within.start, 0_usize);
    let mut chunks = text.chunks();
    loop {
        // Some more, but for what is before.
        let mut is_end = true;
        for chunk in chunks.by_ref() {
            let own = at..at.saturating_add(chunk.len());
            at = own.end;
            if own.end <= within.start {
                continue;
            }
            let part = within.start.max(own.start).saturating_sub(own.start)
                ..within.end.min(own.end).saturating_sub(own.start);
            piece.push_str(chunk.get(part).unwrap_or_default());
            if at >= within.end {
                break;
            }
            if piece.len() >= PIECE.max(what.len().saturating_mul(2)) {
                is_end = false;
                break;
            }
        }
        let mut done = 0_usize;
        for (found, _) in piece.match_indices(what) {
            done = found.saturating_add(what.len());
            let bytes = start.saturating_add(found)..start.saturating_add(done);
            if (!is_word || is_whole(text, &bytes)) && !take(bytes) {
                return;
            }
        }
        if is_end {
            return;
        }
        // One that is only half here is found with the next piece.
        let mut keep = piece.len().saturating_sub(what.len()).max(done);
        while !piece.is_char_boundary(keep) {
            keep = keep.saturating_sub(1);
        }
        piece.drain(..keep);
        start = start.saturating_add(keep);
    }
}

fn selected(bytes: &Range<usize>) -> Selected {
    Selected { anchor: bytes.start, caret: bytes.end }
}

impl Past {
    /// Works out where the carets are to be. `all` has them in the order of the text, and `last` is the one made last.
    pub(crate) fn make(
        &mut self,
        what: Carets,
        text: &TextCopy,
        all: &[Selected],
        last: &Range<usize>,
    ) -> Made {
        let is_chord = self.chord.take().is_some_and(|start| start.elapsed() < CHORD);
        match what {
            Carets::Chord => {
                self.chord = Some(Instant::now());
                Made::Nothing
            }
            Carets::Next => self.next(text, all, last, is_chord),
            Carets::Skip => self.next(text, all, last, true),
            Carets::All => self.all(text, last),
            Carets::Lines => lines(text, all),
            Carets::Back => match self.steps.pop() {
                Some(before) if self.number == text.number() => {
                    self.now.clone_from(&before);
                    Made::These(before)
                }
                Some(_) | None => Made::Nothing,
            },
        }
    }

    /// The carets are here now. To be told each time that they have moved, for `Back`.
    pub(crate) fn note(&mut self, number: u64, all: Vec<Selected>) {
        if self.number != number {
            // Places in another text.
            (self.number, self.now) = (number, all);
            self.steps.clear();
        } else if self.now != all {
            // One caret that goes from here to there is no work to be had back.
            let before = std::mem::replace(&mut self.now, all);
            if !before.is_empty() && (before.len() > 1 || self.now.len() > 1) {
                self.steps.push(before);
                let more = self.steps.len().saturating_sub(STEPS);
                self.steps.drain(..more);
            }
        }
    }

    /// The words that carets without a selection are in.
    fn words(&mut self, text: &TextCopy, all: &[Selected]) -> Made {
        let word = |one: &Selected| {
            let is_single = one.anchor == one.caret;
            let word = if is_single { word_at(text, one.caret) } else { None };
            word.map_or(*one, |word| selected(&word))
        };
        let words: Vec<_> = all.iter().map(word).collect();
        if words == all {
            return Made::Nothing;
        }
        self.by_word.clone_from(&words);
        Made::These(words)
    }

    fn next(
        &mut self,
        text: &TextCopy,
        all: &[Selected],
        last: &Range<usize>,
        is_skipping: bool,
    ) -> Made {
        if all.iter().any(|one| one.anchor == one.caret) {
            return self.words(text, all);
        }
        let is_word = same(&self.by_word, all);
        let what = text.part(last.clone());
        let is_free = |bytes: &Range<usize>| {
            let next = all.partition_point(|one| one.bytes().end <= bytes.start);
            all.get(next).is_none_or(|one| one.bytes().start >= bytes.end)
        };
        let mut found = None;
        // From the last on, and then from the start.
        for within in [last.end..text.len(), 0..last.start] {
            if found.is_none() {
                find(text, within, &what, is_word, |bytes| {
                    found = Some(bytes).filter(is_free);
                    found.is_none()
                });
            }
        }
        let Some(found) = found else { return Made::Nothing };
        let mut made: Vec<_> = all.to_vec();
        if is_skipping {
            made.retain(|one| one.bytes() != *last);
        }
        if made.len() >= MOST_CARETS {
            return Made::TooMany;
        }
        made.push(selected(&found));
        self.by_word = if is_word { made.clone() } else { Vec::new() };
        Made::These(made)
    }

    fn all(&mut self, text: &TextCopy, last: &Range<usize>) -> Made {
        let is_caret = last.is_empty();
        let own = if is_caret { word_at(text, last.start) } else { Some(last.clone()) };
        let Some(own) = own else { return Made::Nothing };
        let is_word = is_caret || self.by_word.iter().any(|one| one.bytes() == own);
        let what = text.part(own.clone());
        let mut made = Vec::new();
        let is_other = |bytes: &Range<usize>| bytes.end <= own.start || bytes.start >= own.end;
        // What is selected stays, even if others could be counted across it.
        for within in [0..own.start, own.end..text.len()] {
            find(text, within, &what, is_word, |bytes| {
                if is_other(&bytes) {
                    made.push(selected(&bytes));
                }
                made.len() < MOST_CARETS
            });
        }
        if made.len() >= MOST_CARETS {
            return Made::TooMany;
        }
        // The last one is brought in sight, and that is where the user looks.
        made.push(selected(&own));
        if is_word {
            self.by_word.clone_from(&made);
        }
        Made::These(made)
    }
}

/// Whether these are the same carets, in whatever order.
fn same(some: &[Selected], all: &[Selected]) -> bool {
    let sorted = |carets: &[Selected]| {
        let mut bytes: Vec<_> =
            carets.iter().map(|one| (one.bytes().start, one.bytes().end)).collect();
        bytes.sort_unstable();
        bytes
    };
    some.len() == all.len() && sorted(some) == sorted(all)
}

/// Each selection is cut at the ends of its lines.
fn lines(text: &TextCopy, all: &[Selected]) -> Made {
    let mut made = Vec::new();
    for one in all {
        let bytes = one.bytes();
        let line = |byte: usize| text.line_and_column(byte).0;
        let (first, last) = (line(bytes.start), line(bytes.end));
        for number in first..=last {
            let line = text.line(number);
            let part = bytes.start.max(line.start)..bytes.end.min(line.end);
            // A selection that ends where a line begins does not mean that line.
            if number > first && number == last && part.is_empty() && bytes.end == line.start {
                continue;
            }
            made.push(selected(&part));
        }
        if made.len() > MOST_CARETS {
            return Made::TooMany;
        }
    }
    if same(&made, all) { Made::Nothing } else { Made::These(made) }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(anchor: usize, caret: usize) -> Selected {
        Selected { anchor, caret }
    }

    /// Does something some times over, each time from where the last one led, and gives back the bytes that are selected then.
    fn after(
        past: &mut Past,
        text: &str,
        start: &[Selected],
        what: &[Carets],
    ) -> Vec<(usize, usize)> {
        let copy = TextCopy::new(text);
        let mut made = start.to_vec();
        past.note(copy.number(), made.clone());
        for &what in what {
            let last = made.last().unwrap().bytes();
            let mut all = made.clone();
            all.sort_by_key(|one| one.bytes().start);
            if let Made::These(new) = past.make(what, &copy, &all, &last) {
                made = new;
            }
            past.note(copy.number(), made.clone());
        }
        made.iter().map(|one| (one.bytes().start, one.bytes().end)).collect()
    }

    fn made(text: &str, start: &[Selected], what: &[Carets]) -> Vec<(usize, usize)> {
        after(&mut Past::default(), text, start, what)
    }

    use Carets::{All, Back, Chord, Lines, Next, Skip};

    #[test]
    fn the_word_and_then_the_next_that_is_the_same() {
        let text = "let a = b;\nlet letter = let;\n";
        assert_eq!(made(text, &[at(1, 1)], &[Next]), [(0, 3)]);
        assert_eq!(made(text, &[at(1, 1)], &[Next, Next]), [(0, 3), (11, 14)]);
        // `letter` is another word, and after the last comes the first, which is taken: no more.
        let all = [(0, 3), (11, 14), (24, 27)];
        assert_eq!(made(text, &[at(1, 1)], &[Next, Next, Next, Next]), all);
        // From the middle on, and then around.
        assert_eq!(made(text, &[at(12, 12)], &[Next, Next, Next]), [(11, 14), (24, 27), (0, 3)]);
        assert_eq!(made(text, &[at(10, 10)], &[Next]), [(10, 10)], "no word there");
        // A caret behind a word means that.
        assert_eq!(made("\u{e9}t\u{e9} x", &[at(5, 5)], &[Next]), [(0, 5)]);
    }

    #[test]
    fn what_was_selected_by_hand_is_found_within_words_too() {
        let text = "at cat at";
        assert_eq!(made(text, &[at(0, 2)], &[Next, Next]), [(0, 2), (4, 6), (7, 9)]);
        assert_eq!(made(text, &[at(0, 0)], &[Next, Next]), [(0, 2), (7, 9)]);
        // Capitals are others.
        assert_eq!(made("a A a", &[at(0, 1)], &[Next]), [(0, 1), (4, 5)]);
        // Over the end of a line.
        assert_eq!(made("a\nb a\nb", &[at(0, 3)], &[Next]), [(0, 3), (4, 7)]);
    }

    #[test]
    fn one_is_left_out_by_two_keys() {
        let text = "a a a a";
        let wanted = [(0, 1), (4, 5)];
        assert_eq!(made(text, &[at(0, 1)], &[Next, Chord, Next]), wanted);
        assert_eq!(made(text, &[at(0, 1)], &[Next, Skip]), wanted);
        assert_eq!(made(text, &[at(0, 1)], &[Next, Chord, Next, Next]), [(0, 1), (4, 5), (6, 7)]);
    }

    #[test]
    fn all_that_are_the_same_at_once() {
        assert_eq!(made("ab abc ab", &[at(1, 1)], &[All]), [(7, 9), (0, 2)]);
        assert_eq!(made("ab abc ab", &[at(0, 2)], &[All]), [(3, 5), (7, 9), (0, 2)]);
        // Those that touch stay apart, and what is selected stays as it is.
        assert_eq!(made("aaaa", &[at(0, 1)], &[All]).len(), 4);
        assert_eq!(made("aaaaa", &[at(1, 3)], &[All]), [(3, 5), (1, 3)]);
        let many = "a ".repeat(MOST_CARETS + 1);
        let copy = TextCopy::new(&many);
        assert_eq!(Past::default().make(All, &copy, &[at(0, 1)], &(0..1)), Made::TooMany);
    }

    #[test]
    fn each_line_gets_its_own() {
        let text = "ab\n\ncd\nef";
        assert_eq!(made(text, &[at(1, 9)], &[Lines]), [(1, 2), (3, 3), (4, 6), (7, 9)]);
        // Up to the start of a line is without that line.
        assert_eq!(made(text, &[at(0, 7)], &[Lines]), [(0, 2), (3, 3), (4, 6)]);
        assert_eq!(made(text, &[at(0, 2)], &[Lines]), [(0, 2)]);
    }

    #[test]
    fn the_carets_go_back_as_long_as_the_text_is_the_same() {
        let mut past = Past::default();
        assert_eq!(after(&mut past, "a a a", &[at(0, 1)], &[Next, Next, Back]), [(0, 1), (2, 3)]);
        assert_eq!(after(&mut past, "a a a", &[at(0, 1), at(2, 3)], &[Back]), [(0, 1)]);
        past.note(7, vec![at(0, 1)]);
        past.note(7, vec![at(0, 1), at(2, 3)]);
        past.note(8, vec![at(0, 1)]);
        let copy = TextCopy::new("a a");
        assert_eq!(past.make(Back, &copy, &[at(0, 1)], &(0..1)), Made::Nothing);
    }

    #[test]
    fn what_lies_across_two_pieces_is_found() {
        let word = "a word that is long";
        let text = ["x".repeat(PIECE - 5), word.into(), "y".repeat(PIECE), word.into()].concat();
        let mut found = Vec::new();
        find(&TextCopy::new(&text), 0..text.len(), word, false, |bytes| {
            found.push(bytes.start);
            true
        });
        assert_eq!(found, [PIECE - 5, 2 * PIECE - 5 + word.len()]);
    }

    proptest! {
        /// Whatever is selected, all that is found says the same, lies over nothing else, and is all there is.
        #[test]
        fn all_are_the_same_and_none_is_left(text in "[ab\u{e9}\n ]{1,60}", from in 0_usize..60, to in 0_usize..60) {
            let floor = |byte: usize| (0..=byte.min(text.len())).rev().find(|&at| text.is_char_boundary(at)).unwrap();
            let (from, to) = (floor(from.min(to)), floor(from.max(to)));
            prop_assume!(from < to);
            let part = |from: usize, to: usize| text.get(from..to).unwrap();
            let what = part(from, to);
            let mut all = made(&text, &[at(from, to)], &[All]);
            prop_assert!(all.iter().all(|&(start, end)| part(start, end) == what));
            all.sort_unstable();
            prop_assert!(all.windows(2).all(|two| two[0].1 <= two[1].0));
            let others = part(0, from).matches(what).chain(part(to, text.len()).matches(what));
            prop_assert_eq!(all.len(), others.count().saturating_add(1));
            // One by one leads to as many, or fewer where the count goes on otherwise from the one before.
            let steps = vec![Next; all.len().saturating_add(2)];
            let mut one_by_one = made(&text, &[at(from, to)], &steps);
            one_by_one.sort_unstable();
            prop_assert!(one_by_one.windows(2).all(|two| two[0].1 <= two[1].0));
        }
    }
}
