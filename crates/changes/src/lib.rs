//! What differs between two texts, line by line: the marks in the gutter (docs/plan.md, section 6), and what is changed when another
//! program wrote the file. No files, no git, no clock of its own.
//!
//! Lines that are the same are found as the *histogram* way does, which `JGit` described and git has too: the lines that occur the
//! least are the best to hold on to, as a closing brace is anywhere and a function's name in one place. Written from the
//! description, not from either's code. Where every line is a common one, Myers' way takes over ("An O(ND) Difference Algorithm and Its
//! Variations", 1986).

mod histogram;
mod lines;
mod myers;
mod slide;
mod words;

use std::ops::Range;

pub use lines::lines;
pub use words::words_gone;

/// Some lines in the place of others. Lines are counted from 0; one of the two ranges may be empty, and then says between which lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The caller's patience has ended, and there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GaveUp;

/// Asked now and then whether to go on.
struct Patience<'p> {
    goes_on: &'p mut dyn FnMut() -> bool,
    steps: usize,
}

/// Steps between two questions: some tens of microseconds, while the question may cost a look at the clock.
const STEPS: usize = 1 << 14;

impl Patience<'_> {
    /// Notes so many steps of work.
    fn spend(&mut self, steps: usize) -> Result<(), GaveUp> {
        self.steps = self.steps.saturating_add(steps);
        if self.steps < STEPS {
            return Ok(());
        }
        self.steps = 0;
        if (self.goes_on)() { Ok(()) } else { Err(GaveUp) }
    }
}

/// The changes that make the new text of the old one, from the first to the last. Between two there is at least one line that stayed.
///
/// `goes_on` is asked every some ten thousand steps.
///
/// # Errors
/// When `goes_on` says no.
pub fn changes(
    old: &str,
    new: &str,
    goes_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<Change>, GaveUp> {
    let mut patience = Patience { goes_on, steps: 0 };
    let (old_lines, new_lines) = (lines(old), lines(new));
    // Only what is between the first and the last difference is looked at closely. After a key that is a line or two of any file.
    let before = same(old_lines.iter().zip(&new_lines), &mut patience)?;
    let rest = |lines: &[&str]| lines.len().saturating_sub(before);
    let after = same(old_lines.iter().rev().zip(new_lines.iter().rev()), &mut patience)?;
    let after = after.min(rest(&old_lines)).min(rest(&new_lines));
    let whole = Change {
        old: before..old_lines.len().saturating_sub(after),
        new: before..new_lines.len().saturating_sub(after),
    };
    let numbered = lines::Numbered::new(&old_lines, &new_lines, &whole, &mut patience)?;
    let part = Change { old: 0..whole.old.len(), new: 0..whole.new.len() };
    let mut found = histogram::compare(&numbered, part, &mut patience)?;
    for side in found.iter_mut().flat_map(|change| [&mut change.old, &mut change.new]) {
        *side = side.start.saturating_add(before)..side.end.saturating_add(before);
    }
    slide::slide(found, &old_lines, &new_lines, &mut patience)
}

/// How many pairs are equal, from the first on.
fn same<'a, T: PartialEq + 'a>(
    pairs: impl Iterator<Item = (&'a T, &'a T)>,
    patience: &mut Patience<'_>,
) -> Result<usize, GaveUp> {
    let mut count = 0_usize;
    for (a, b) in pairs {
        if a != b {
            break;
        }
        patience.spend(1)?;
        count = count.saturating_add(1);
    }
    Ok(count)
}

/// Puts a change after others, or makes one of both if nothing is between them.
fn push(changes: &mut Vec<Change>, change: Change) {
    if change.old.is_empty() && change.new.is_empty() {
        return;
    }
    match changes.last_mut() {
        Some(last) if last.old.end == change.old.start && last.new.end == change.new.start => {
            last.old.end = change.old.end;
            last.new.end = change.new.end;
        }
        _ => changes.push(change),
    }
}
