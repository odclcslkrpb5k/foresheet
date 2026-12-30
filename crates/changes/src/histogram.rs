//! Splits both texts at the run of equal lines that is the rarest in the old one, then each half again.

use std::ops::Range;

use crate::lines::Numbered;
use crate::{Change, GaveUp, Patience, myers, push};

/// A line that is more often than this in a part of the old text says nothing, and trying each would take for ever.
const MOST_OFTEN: usize = 64;

/// In a part of more lines than this, that run is taken of equally good ones that is nearest to the middle, and else the first, as git does. With the first,
/// a long text with many changes is gone through as often as it has changes: 1 MB with 2,000 of them took 133 ms, and 15 so. With the middle for all, 97.3%
/// of 4,025 files had git's lines, and 99.47% with the first.
const LONG: usize = 4096;

/// No line of that number, or none after this.
const NONE: usize = usize::MAX;

/// Where the lines of a part of the old text are, by their number.
struct Index {
    /// By a line's number: the first in the part, and how many there are.
    first: Vec<usize>,
    often: Vec<usize>,
    /// By place: the next that is equal.
    next: Vec<usize>,
}

/// A run of equal lines.
#[derive(Clone, Debug)]
struct Run {
    old: Range<usize>,
    new: Range<usize>,
    /// How often its rarest line is in the part.
    rarest: usize,
}

impl Index {
    fn new(texts: &Numbered) -> Self {
        Self {
            first: vec![NONE; texts.count],
            often: vec![0; texts.count],
            next: vec![NONE; texts.old.len()],
        }
    }

    /// Knows this part and no other. `then` is done with it, and it is forgotten.
    fn with<T>(&mut self, old: &[u32], part: &Range<usize>, then: impl FnOnce(&Self) -> T) -> T {
        let ids = old.get(part.clone()).unwrap_or_default();
        // From the last to the first, so that each points on.
        for (&id, at) in ids.iter().zip(part.clone()).rev() {
            let id = widen(id);
            if let (Some(first), Some(often), Some(next)) =
                (self.first.get_mut(id), self.often.get_mut(id), self.next.get_mut(at))
            {
                *next = std::mem::replace(first, at);
                *often = often.saturating_add(1);
            }
        }
        let done = then(self);
        for &id in ids {
            let id = widen(id);
            if let (Some(first), Some(often)) = (self.first.get_mut(id), self.often.get_mut(id)) {
                (*first, *often) = (NONE, 0);
            }
        }
        done
    }

    fn often(&self, id: u32) -> usize {
        self.often.get(widen(id)).copied().unwrap_or(0)
    }

    fn places(&self, id: u32) -> impl Iterator<Item = usize> {
        let place = |at: Option<&usize>| at.copied().filter(|&at| at != NONE);
        std::iter::successors(place(self.first.get(widen(id))), move |&at| place(self.next.get(at)))
    }
}

/// Never cut short: a `usize` is no shorter where this runs.
fn widen(id: u32) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

/// What a part has to split it at.
enum Split {
    At(Run),
    /// They have no line in common.
    Nothing,
    /// They have, and only such as are everywhere.
    OnlyCommon,
}

pub(crate) fn compare(
    texts: &Numbered,
    whole: Change,
    patience: &mut Patience<'_>,
) -> Result<Vec<Change>, GaveUp> {
    let mut index = Index::new(texts);
    let mut done = Vec::new();
    // Kept here and not by calling itself, or a file could be made to use up the stack.
    let mut open = vec![whole];
    while let Some(part) = open.pop() {
        if part.old.is_empty() || part.new.is_empty() {
            push(&mut done, part);
            continue;
        }
        patience.spend(part.old.len())?;
        let split = index.with(&texts.old, &part.old, |index| split(index, texts, &part, patience));
        match split? {
            Split::At(run) => {
                // The first half is the next to be done.
                open.push(Change {
                    old: run.old.end..part.old.end,
                    new: run.new.end..part.new.end,
                });
                open.push(Change {
                    old: part.old.start..run.old.start,
                    new: part.new.start..run.new.start,
                });
            }
            Split::Nothing => push(&mut done, part),
            Split::OnlyCommon => {
                for change in myers::compare(texts, part, patience)? {
                    push(&mut done, change);
                }
            }
        }
    }
    Ok(done)
}

fn split(
    index: &Index,
    texts: &Numbered,
    part: &Change,
    patience: &mut Patience<'_>,
) -> Result<Split, GaveUp> {
    let mut best: Option<Run> = None;
    let mut has_common = false;
    let mut at = part.new.start;
    while at < part.new.end {
        patience.spend(1)?;
        let mut next = at.saturating_add(1);
        if let Some(&id) = texts.new.get(at) {
            let often = index.often(id);
            has_common |= often > 0;
            // One that is more often than what there is cannot make a better run.
            if (1..=best.as_ref().map_or(MOST_OFTEN, |best| best.rarest)).contains(&often) {
                let mut passed = part.old.start;
                for place in index.places(id) {
                    // Within the run that was tried last.
                    if place < passed {
                        continue;
                    }
                    let run = run_at(index, texts, part, (place, at), patience)?;
                    (passed, next) = (run.old.end, next.max(run.new.end));
                    let is_better = best.as_ref().is_none_or(|best| {
                        let (length, most) = (run.old.len(), best.old.len());
                        let is_nearer = || {
                            part.new.len() > LONG
                                && from_middle(&run, part) < from_middle(best, part)
                        };
                        length > most
                            || run.rarest < best.rarest
                            || (length == most && run.rarest == best.rarest && is_nearer())
                    });
                    if is_better {
                        best = Some(run);
                    }
                }
            }
        }
        at = next;
    }
    Ok(match best {
        Some(run) => Split::At(run),
        None if has_common => Split::OnlyCommon,
        None => Split::Nothing,
    })
}

/// How far a run is from the middle of the new part.
fn from_middle(run: &Run, part: &Change) -> usize {
    let middle = part.new.start.saturating_add(part.new.len().div_euclid(2));
    run.new.start.abs_diff(middle)
}

/// The run of equal lines around a place in each, within the part.
fn run_at(
    index: &Index,
    texts: &Numbered,
    part: &Change,
    (old, new): (usize, usize),
    patience: &mut Patience<'_>,
) -> Result<Run, GaveUp> {
    let (olds, news) = (&texts.old, &texts.new);
    let back = olds
        .get(part.old.start..old)
        .unwrap_or_default()
        .iter()
        .rev()
        .zip(news.get(part.new.start..new).unwrap_or_default().iter().rev());
    let on = olds
        .get(old..part.old.end)
        .unwrap_or_default()
        .iter()
        .zip(news.get(new..part.new.end).unwrap_or_default());
    let (back, on) = (crate::same(back, patience)?, crate::same(on, patience)?);
    let old = old.saturating_sub(back)..old.saturating_add(on);
    let new = new.saturating_sub(back)..new.saturating_add(on);
    let ids = olds.get(old.clone()).unwrap_or_default();
    let rarest = ids.iter().map(|&id| index.often(id)).min().unwrap_or(usize::MAX);
    Ok(Run { old, new, rarest })
}
