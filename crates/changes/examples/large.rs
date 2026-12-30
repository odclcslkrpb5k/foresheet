//! How long large texts take: `large MEGABYTES`, with a changed line in the middle, then with a tenth of all lines changed, then two that have
//! nothing to do with each other but their few kinds of lines, which has a second.

use std::error::Error;
use std::io::Write as _;
use std::time::{Duration, Instant};
use std::{env, io};

use foresheet_changes::changes;

fn text(lines: u32, line: impl Fn(u32) -> String) -> String {
    (0..lines).map(line).collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let megabytes: u32 = env::args().nth(1).ok_or("how many megabytes?")?.parse()?;
    // Of some 50 bytes each.
    let lines = megabytes.saturating_mul(20_000);
    let usual = |n: u32| format!("{n:09} the quick brown fox jumps over the dog\n");
    // In no order.
    let kinds = |seed: u32| {
        let next = |n: &u32| Some(n.wrapping_mul(1_103_515_245).wrapping_add(12_345));
        let numbers: Vec<u32> = std::iter::successors(Some(seed), next)
            .take(usize::try_from(lines).unwrap_or_default())
            .collect();
        text(lines, |n| {
            let at = usize::try_from(n).unwrap_or_default();
            format!("{}\n", (numbers.get(at).copied().unwrap_or_default() >> 16) % 200)
        })
    };
    let old = text(lines, usual);
    let middle = lines.div_euclid(2);
    let one = text(lines, |n| if n == middle { "other\n".into() } else { usual(n) });
    let tenth = text(lines, |n| if n % 10 == 3 { format!("other {n}\n") } else { usual(n) });
    let pairs =
        [("one line", &old, &one), ("a tenth", &old, &tenth), ("few kinds", &kinds(1), &kinds(2))];
    for (name, old, new) in pairs {
        let start = Instant::now();
        let found = changes(old, new, &mut || start.elapsed() < Duration::from_secs(1));
        let (spent, found) = (start.elapsed(), found.map(|changes| changes.len()));
        writeln!(io::stdout(), "{name}: {spent:?}, {found:?}")?;
    }
    Ok(())
}
