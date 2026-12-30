//! Lines as numbers: two that are equal have the same one, so that comparing them costs nothing.

use std::collections::HashMap;

use crate::{Change, GaveUp, Patience};

/// The lines of a text, each with its end. A text that ends without one has a last line that is not equal to the same with one, as git
/// has it, and an empty text has none.
#[must_use]
pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A part of both texts, in the same numbers.
#[derive(Debug)]
pub(crate) struct Numbered {
    pub(crate) old: Vec<u32>,
    pub(crate) new: Vec<u32>,
    /// How many numbers there are.
    pub(crate) count: usize,
}

impl Numbered {
    pub(crate) fn new<'t>(
        old: &[&'t str],
        new: &[&'t str],
        part: &Change,
        patience: &mut Patience<'_>,
    ) -> Result<Self, GaveUp> {
        // With the standard library's random keys, so that no file can be made to have all its lines in one place of it.
        let mut known: HashMap<&str, u32> = HashMap::with_capacity(part.old.len());
        let old = number(old.get(part.old.clone()).unwrap_or_default(), &mut known, patience)?;
        let new = number(new.get(part.new.clone()).unwrap_or_default(), &mut known, patience)?;
        Ok(Self { old, new, count: known.len() })
    }
}

fn number<'t>(
    lines: &[&'t str],
    known: &mut HashMap<&'t str, u32>,
    patience: &mut Patience<'_>,
) -> Result<Vec<u32>, GaveUp> {
    let mut ids = Vec::with_capacity(lines.len());
    for line in lines {
        patience.spend(1)?;
        // 4 billion different lines have no room in memory.
        let next = u32::try_from(known.len()).unwrap_or(u32::MAX);
        ids.push(*known.entry(line).or_insert(next));
    }
    Ok(ids)
}
