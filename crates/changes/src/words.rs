//! Which words of some lines are others now, for lines that were changed and not only added or taken out.

use std::ops::Range;

use crate::{GaveUp, changes};

/// A run of letters and digits, or of spaces, or one other sign.
fn words(text: &str) -> Vec<&str> {
    let kind = |sign: char| match sign {
        '\n' => 0,
        _ if sign.is_whitespace() => 1,
        _ if sign == '_' || sign.is_alphanumeric() => 2,
        _ => 3,
    };
    let mut words = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let is_run = matches!(kind(first), 1 | 2);
        let same = |sign: &char| is_run && kind(*sign) == kind(first);
        let more: usize = rest.chars().skip(1).take_while(same).map(char::len_utf8).sum();
        let Some((word, after)) = rest.split_at_checked(first.len_utf8().saturating_add(more))
        else {
            break;
        };
        words.push(word);
        rest = after;
    }
    words
}

/// The parts of the old text that the new one does not have, in bytes. None if so little is left that all of it is another.
///
/// # Errors
/// When `goes_on` says no: see [`changes`].
pub fn words_gone(
    old: &str,
    new: &str,
    goes_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<Range<usize>>, GaveUp> {
    // The same comparison as for lines, with a word on each. The end of a line is a word as well.
    let as_lines = |words: &[&str]| -> String {
        words.iter().flat_map(|word| [if *word == "\n" { "\0" } else { word }, "\n"]).collect()
    };
    let old_words = words(old);
    let found = changes(&as_lines(&old_words), &as_lines(&words(new)), goes_on)?;
    let (mut gone, mut starts, mut at) = (Vec::new(), Vec::new(), 0_usize);
    for word in &old_words {
        starts.push(at);
        at = at.saturating_add(word.len());
    }
    starts.push(at);
    for change in found.iter().filter(|change| !change.old.is_empty()) {
        if let (Some(&start), Some(&end)) =
            (starts.get(change.old.start), starts.get(change.old.end))
        {
            gone.push(start..end);
        }
    }
    // Two with only a space between them are one to the eye.
    let mut joined: Vec<Range<usize>> = Vec::with_capacity(gone.len());
    for part in gone {
        match joined.last_mut() {
            Some(last)
                if old
                    .get(last.end..part.start)
                    .is_some_and(|text| text.trim().is_empty() && !text.contains('\n')) =>
            {
                last.end = part.end;
            }
            _ => joined.push(part),
        }
    }
    let letters = |text: &str| text.chars().filter(|sign| sign.is_alphanumeric()).count();
    let is_gone: usize = joined.iter().filter_map(|part| old.get(part.clone())).map(letters).sum();
    // Where four of five letters are marked, the marks tell nothing.
    let is_other = is_gone.saturating_mul(5) > letters(old).saturating_mul(4);
    Ok(if is_other { Vec::new() } else { joined })
}
