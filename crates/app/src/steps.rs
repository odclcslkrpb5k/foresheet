//! When each step until the first frame was done, for `--until-shown`.

use std::io::{self, Write as _};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default)]
pub(crate) struct Steps(Vec<(&'static str, SystemTime)>);

impl Steps {
    pub(crate) fn done(&mut self, step: &'static str) {
        self.0.push((step, SystemTime::now()));
    }

    pub(crate) fn print(&self) {
        let mut out = io::stdout().lock();
        for (step, time) in &self.0 {
            let time = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
            // Whoever asked and does not listen has no use for a failure.
            drop(writeln!(out, "{time} {step}"));
        }
    }
}
