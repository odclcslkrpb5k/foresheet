//! Whether there is memory for a large file. If it runs out, the system ends the program with all that is open in it, so a file that is too large is refused
//! before that.

use std::fs;

/// What a file needs while it is opened, which is the most: so many times its size, and so many bytes for each line. Measured with 50 million empty lines, with 980 MB in 20
/// million and with 500 MB in one: twice the size, and 95 to 98 for a line (2027-01-01). Here is some more, as what another program writes to it has to have room too.
const FOR_EACH_BYTE: usize = 3;
const FOR_EACH_LINE: usize = 110;

/// What the system could give without taking it from another program, in bytes. None if it does not say.
pub(crate) fn free() -> Option<usize> {
    parse(&fs::read_to_string("/proc/meminfo").ok()?)
}

fn parse(text: &str) -> Option<usize> {
    let line = text.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kilobytes: usize = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kilobytes.checked_mul(1024)
}

/// Why a file of this size is not opened, if there is too little for it.
pub(crate) fn refuse(bytes: usize, lines: usize, free: Option<usize>) -> Option<String> {
    let need =
        bytes.saturating_mul(FOR_EACH_BYTE).saturating_add(lines.saturating_mul(FOR_EACH_LINE));
    let free = free.filter(|free| need > *free)?;
    Some(format!("to open it takes {} of memory, and {} are free", in_words(need), in_words(free)))
}

/// A size as people say it.
pub(crate) fn in_words(bytes: usize) -> String {
    /// Of what a unit has so many, the smaller one is said.
    const FEW: usize = 10;
    let units = [(1_000_000_000, "GB"), (1_000_000, "MB"), (1000, "kB")];
    for (unit, name) in units {
        let tenths = bytes.div_euclid(unit / 10);
        if tenths >= FEW {
            let (whole, rest) = (tenths.div_euclid(10), tenths.rem_euclid(10));
            return if whole < FEW {
                format!("{whole}.{rest} {name}")
            } else {
                format!("{whole} {name}")
            };
        }
    }
    format!("{bytes} bytes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_would_take_all_memory_is_refused() {
        let gigabytes = |count: usize| count.saturating_mul(1_000_000_000);
        let (bytes, lines) = (gigabytes(1), 20_000_000);
        assert_eq!(refuse(bytes, lines, Some(gigabytes(6))), None);
        let why = refuse(bytes, lines, Some(gigabytes(5))).unwrap();
        assert_eq!(why, "to open it takes 5.2 GB of memory, and 5.0 GB are free");
        // No large file, but nothing except ends of lines: 50 MB of them took 4.9 GB.
        assert!(refuse(50_000_000, 50_000_000, Some(gigabytes(5))).is_some());
        // If the system does not say what is free, all is opened.
        assert_eq!(refuse(bytes, lines, None), None);
    }

    #[test]
    fn what_is_free_is_read() {
        assert_eq!(parse("MemTotal: 9 kB\nMemAvailable:   12 kB\n"), Some(12 * 1024));
        assert_eq!((parse(""), parse("MemAvailable: x kB")), (None, None));
        assert!(free().is_some_and(|free| free > 1 << 20));
        let words = [12, 1500, 98_000_000, 1_000_000_000].map(in_words);
        assert_eq!(words, ["12 bytes", "1.5 kB", "98 MB", "1.0 GB"]);
    }
}
