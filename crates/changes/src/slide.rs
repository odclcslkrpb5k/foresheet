//! Lines that were only added or only removed can often be taken as others just as well: of two equal blocks, which is the new one? Any
//! answer is right, and one reads best: that which begins and ends where the text itself is parted, at a line that is
//! less indented than what is around, or after an empty one.

use std::ops::Range;

use crate::{Change, GaveUp, Patience, push};

/// How far a change is moved to look for a better place, in lines. Beyond that, one place in a long row of equal lines is as good as another.
const FARTHEST: usize = 100;

/// What a place costs for each column that the line after it is indented; that counts for more than both below.
const COLUMN: i64 = 60;

/// What it costs if the line before it is not empty, and if the one after it is: an empty line belongs to what is above it. Set by eye, and
/// then found to agree with git in 99.5% of 4,018 files (`examples/agree.rs`). With the second above the first it was 96.2%.
const NOT_AFTER_EMPTY: i64 = 20;
const BEFORE_EMPTY: i64 = 10;

pub(crate) fn slide(
    found: Vec<Change>,
    old_lines: &[&str],
    new_lines: &[&str],
    patience: &mut Patience<'_>,
) -> Result<Vec<Change>, GaveUp> {
    let mut done: Vec<Change> = Vec::new();
    let mut rest = found.into_iter().peekable();
    while let Some(change) = rest.next() {
        let next = rest.peek().map(|next| (next.old.start, next.new.start));
        let (next_old, next_new) = next.unwrap_or((old_lines.len(), new_lines.len()));
        let last = done.last().map_or((0, 0), |last| (last.old.end, last.new.end));
        let moved = if change.old.is_empty() {
            let room = last.1..next_new;
            let new = best(&change.new, &room, new_lines, patience)?;
            let old = moved_with(change.old.start, change.new.start, new.start);
            Change { old: old..old, new }
        } else if change.new.is_empty() {
            let room = last.0..next_old;
            let old = best(&change.old, &room, old_lines, patience)?;
            let new = moved_with(change.new.start, change.old.start, old.start);
            Change { old, new: new..new }
        } else {
            change
        };
        push(&mut done, moved);
    }
    Ok(done)
}

/// Where a place in one text comes to be when that in the other moves from here to there.
fn moved_with(place: usize, from: usize, to: usize) -> usize {
    if to >= from {
        place.saturating_add(to.saturating_sub(from))
    } else {
        place.saturating_sub(from.saturating_sub(to))
    }
}

/// The lines of the same number, up or down within the room, which could be the changed ones as well and read best.
fn best(
    lines: &Range<usize>,
    room: &Range<usize>,
    text: &[&str],
    patience: &mut Patience<'_>,
) -> Result<Range<usize>, GaveUp> {
    let same = |a: usize, b: usize| text.get(a).is_some_and(|a| Some(a) == text.get(b));
    let up = (1..=FARTHEST).take_while(|&by| {
        let (start, end) = (lines.start.checked_sub(by), lines.end.checked_sub(by));
        start.zip(end).is_some_and(|(start, end)| start >= room.start && same(start, end))
    });
    let down = (0..FARTHEST).take_while(|&by| {
        let (start, end) = (lines.start.saturating_add(by), lines.end.saturating_add(by));
        end < room.end && same(start, end)
    });
    let (up, down) = (up.count(), down.count());
    patience.spend(up.saturating_add(down))?;
    let first = lines.start.saturating_sub(up);
    let last = lines.start.saturating_add(down);
    let length = lines.len();
    // Of those that are as good, the lowest.
    let start = (first..=last).rev().min_by_key(|&start| {
        parting(text, start).saturating_add(parting(text, start.saturating_add(length)))
    });
    let start = start.unwrap_or(lines.start);
    Ok(start..start.saturating_add(length))
}

/// How badly the text is parted before this line.
fn parting(text: &[&str], at: usize) -> i64 {
    let Some(rest) = text.get(at..) else { return 0 };
    let Some(after) = rest.iter().take(FARTHEST).find_map(|line| indentation(line)) else {
        // At the end of all.
        return 0;
    };
    let is_after_empty = at
        .checked_sub(1)
        .and_then(|before| text.get(before))
        .is_none_or(|line| indentation(line).is_none());
    let is_before_empty = rest.first().is_some_and(|line| indentation(line).is_none());
    let mut cost = after.saturating_mul(COLUMN);
    if !is_after_empty {
        cost = cost.saturating_add(NOT_AFTER_EMPTY);
    }
    if is_before_empty {
        cost = cost.saturating_add(BEFORE_EMPTY);
    }
    cost
}

/// The columns before the first sign of a line, or nothing if it has none.
fn indentation(line: &str) -> Option<i64> {
    let mut columns = 0_i64;
    for c in line.chars() {
        match c {
            ' ' => columns = columns.saturating_add(1),
            // To the next eighth.
            '\t' => columns = (columns | 7).saturating_add(1),
            c if c.is_whitespace() => {}
            _ => return Some(columns),
        }
    }
    None
}
