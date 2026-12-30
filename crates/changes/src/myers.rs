//! Myers' greedy way: the fewest lines that are changed, by going as far as possible with 0 changes, then 1, and so on.

use crate::lines::Numbered;
use crate::{Change, GaveUp, Patience, push};

/// After so many changed lines the part is taken as changed as a whole, which is right too, if coarse. What it remembers grows with the
/// square: this many take 4 MB.
const MOST: usize = 1000;

pub(crate) fn compare(
    texts: &Numbered,
    part: Change,
    patience: &mut Patience<'_>,
) -> Result<Vec<Change>, GaveUp> {
    let old = texts.old.get(part.old.clone()).unwrap_or_default();
    let new = texts.new.get(part.new.clone()).unwrap_or_default();
    // By diagonal, how far in the old text one gets with so many changes. Those of each count, from the lowest diagonal in steps of two.
    let mut reached: Vec<Vec<usize>> = Vec::new();
    for count in 0..=MOST {
        let last = reached.last().map_or(&[][..], Vec::as_slice);
        let mut row = Vec::with_capacity(count.saturating_add(1));
        for at in 0..=count {
            let (x, _) = step(last, at);
            // The diagonal is `2 * at - count`, and y is x without it.
            let Some(y) = y_of(x, at, count) else {
                row.push(x);
                continue;
            };
            let on = crate::same(
                old.get(x..).unwrap_or_default().iter().zip(new.get(y..).unwrap_or_default()),
                patience,
            )?;
            patience.spend(1)?;
            let (x, y) = (x.saturating_add(on), y.saturating_add(on));
            row.push(x);
            if x >= old.len() && y >= new.len() {
                reached.push(row);
                return Ok(walk_back(&reached, &part, (old.len(), new.len()), at));
            }
        }
        reached.push(row);
    }
    Ok(vec![part])
}

/// Where one gets on a diagonal by one more change, from what the last count reached, and whether that was a line removed.
fn step(last: &[usize], at: usize) -> (usize, bool) {
    // From the diagonal above by a line that is new, from the one below by one that is gone.
    let added = last.get(at).copied();
    let removed = at.checked_sub(1).and_then(|at| last.get(at)).map(|x| x.saturating_add(1));
    match (added, removed) {
        (Some(added), Some(removed)) if added >= removed => (added, false),
        (Some(added), None) => (added, false),
        (_, Some(removed)) => (removed, true),
        (None, None) => (0, false),
    }
}

fn y_of(x: usize, at: usize, count: usize) -> Option<usize> {
    x.saturating_add(count).checked_sub(at.saturating_mul(2))
}

/// The changes that led to the end, from the last to the first, turned round.
fn walk_back(reached: &[Vec<usize>], part: &Change, end: (usize, usize), at: usize) -> Vec<Change> {
    let ((mut x, mut y), mut at) = (end, at);
    let mut single = Vec::new();
    for count in (1..reached.len()).rev() {
        let last = count.checked_sub(1).and_then(|last| reached.get(last));
        let (start, is_removed) = step(last.map_or(&[][..], Vec::as_slice), at);
        let start_y = y_of(start, at, count).unwrap_or(0);
        // Those between here and there are the same in both.
        let (to_x, to_y) = (start.min(x), start_y.min(y));
        let (from_x, from_y) = if is_removed {
            (to_x.saturating_sub(1), to_y)
        } else {
            (to_x, to_y.saturating_sub(1))
        };
        single.push(Change { old: from_x..to_x, new: from_y..to_y });
        (x, y) = (from_x, from_y);
        if is_removed {
            at = at.saturating_sub(1);
        }
    }
    let mut changes = Vec::new();
    let from = |start: usize, own: usize| start.saturating_add(own);
    for Change { old, new } in single.into_iter().rev() {
        let old = from(part.old.start, old.start)..from(part.old.start, old.end);
        let new = from(part.new.start, new.start)..from(part.new.start, new.end);
        push(&mut changes, Change { old, new });
    }
    changes
}
