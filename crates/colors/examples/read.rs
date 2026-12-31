//! Reads all files that are named, one on each line of the input, and says how long that took and which could not be read.
//!
//!     git ls-files | cargo run --release -p foresheet-colors --example read
#![expect(
    clippy::print_stdout,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "it measures, and nobody is given it"
)]

use std::collections::BTreeMap;
use std::time::Instant;

use foresheet_colors::{Grammar, Lines, Reader};

struct Text(Vec<String>);

impl Lines for Text {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn line(&self, number: usize) -> String {
        self.0.get(number).cloned().unwrap_or_default()
    }
}

fn main() {
    // For each language: files, bytes, milliseconds, the longest line, and those that failed.
    let mut all: BTreeMap<&str, (u32, usize, f64, f64, u32)> = BTreeMap::new();
    let (mut plain, mut slowest) = (BTreeMap::<String, u32>::new(), (0.0, String::new()));
    for path in std::io::stdin().lines().map_while(Result::ok) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let name = path.rsplit('/').next().unwrap_or(&path);
        let Some(grammar) = Grammar::of(name, text.lines().next().unwrap_or_default()) else {
            let end = name.rsplit_once('.').map_or(name, |(_, end)| end);
            *plain.entry(end.into()).or_default() += 1;
            continue;
        };
        let lines = Text(text.lines().map(str::to_owned).collect());
        let row = all.entry(grammar.name()).or_default();
        let mut reader = Reader::new(grammar);
        (row.0, row.1) = (row.0 + 1, row.1 + text.len());
        while reader.at() < lines.count() {
            let (at, start) = (reader.at(), Instant::now());
            let read = reader.read(&lines, at + 1, || true);
            let took = start.elapsed().as_secs_f64() * 1000.0;
            row.2 += took;
            row.3 = row.3.max(took);
            if took > slowest.0 {
                slowest = (took, format!("{path}:{}", at + 1));
            }
            if read.is_err() {
                row.4 += 1;
                println!("cannot be read: {path}:{}", at + 1);
                break;
            }
        }
    }
    println!(
        "{:28} {:>6} {:>9} {:>8} {:>9} {:>6}",
        "", "files", "KiB", "ms/KiB", "worst ms", "failed"
    );
    for (name, (files, bytes, took, worst, failed)) in all {
        let size = bytes as f64 / 1024.0;
        println!(
            "{name:28} {files:6} {size:9.0} {:8.2} {worst:9.1} {failed:6}",
            took / size.max(0.01)
        );
    }
    println!("slowest line: {:.0} ms, {}", slowest.0, slowest.1);
    println!("plain: {plain:?}");
}
