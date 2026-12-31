//! Reads a text by a grammar, and after a change only as much of it as can be different.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use syntect::parsing::{ParseState, ScopeStack};

use crate::classes::{Classes, Token};
use crate::{Grammar, set};

/// The state is kept before every so many lines. Each takes 500 to 800 bytes (tried), and after a key as many lines are read again.
const EVERY: usize = 32;

/// The longest line that is read, in bytes. A longer one was made by a program and not by a person, and some patterns take very long for one.
const LONGEST: usize = 4096;

/// The tokens of a line.
pub type Line = Arc<[Token]>;

/// A text as lines, without their ends.
pub trait Lines {
    fn count(&self) -> usize;
    fn line(&self, number: usize) -> String;
}

/// A grammar has failed at a line: a pattern that needs too many tries, say. From there on nothing is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("its grammar cannot read it")
    }
}

impl std::error::Error for Unreadable {}

/// Some lines that were read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub start: usize,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    parse: ParseState,
    scopes: ScopeStack,
}

/// Reads a text line by line.
///
/// Two kinds of states are kept, and never together. What is in `right` was read in the text as it is now. What is in `before` was read before a change, and
/// this holds for each: **if the state before its line comes out the same again, all lines from there to `end` are as they were read then.**
#[derive(Debug)]
pub struct Reader {
    grammar: Grammar,
    classes: Classes,
    /// The state before some of the lines up to `at`.
    right: BTreeMap<usize, State>,
    /// The next line to read, and the state before it.
    at: usize,
    now: State,
    before: BTreeMap<usize, State>,
    /// Lines before this one have been read at some time, and the state after them, if they are as they were.
    end: usize,
    last: State,
}

impl Reader {
    #[must_use]
    pub fn new(grammar: Grammar) -> Self {
        let first = State { parse: ParseState::new(grammar.0), scopes: ScopeStack::new() };
        Self {
            grammar,
            classes: Classes::default(),
            right: BTreeMap::from([(0, first.clone())]),
            at: 0,
            now: first.clone(),
            before: BTreeMap::new(),
            end: 0,
            last: first,
        }
    }

    #[must_use]
    pub const fn grammar(&self) -> Grammar {
        self.grammar
    }

    /// The lines `from..old_end` are now `from..new_end`. Those after them are the same, with other numbers.
    pub fn changed(&mut self, from: usize, old_end: usize, new_end: usize) {
        if from >= self.end {
            // Nobody has read as far.
            return;
        }
        if from < self.at {
            let is_all_read = self.at == self.end;
            let after = self.right.split_off(&from.saturating_add(1));
            // While some lines are still as before an earlier change, those before them say nothing of them.
            if is_all_read {
                self.before = after;
            }
            if let Some((&line, state)) = self.right.last_key_value() {
                (self.at, self.now) = (line, state.clone());
            }
        }
        if old_end > self.end {
            self.before.clear();
            (self.end, self.last) = (self.at, self.now.clone());
            return;
        }
        // Only what stands after the change has the same lines after it.
        let moved = |line: usize| line.saturating_sub(old_end).saturating_add(new_end);
        let after = self.before.split_off(&old_end);
        self.before = after.into_iter().map(|(line, state)| (moved(line), state)).collect();
        self.end = moved(self.end);
    }

    /// How far it has been read. Lines before this one need not be asked for.
    #[must_use]
    pub const fn at(&self) -> usize {
        self.at
    }

    /// Reads on up to a line, or as long as `goes_on` says after each. What comes back is what was read now.
    ///
    /// # Errors
    /// When the grammar fails. It would do so again.
    pub fn read(
        &mut self,
        text: &impl Lines,
        until: usize,
        mut goes_on: impl FnMut() -> bool,
    ) -> Result<Read, Unreadable> {
        let mut read = Read { start: self.at, lines: Vec::new() };
        let until = until.min(text.count());
        while self.at < until {
            let before = self.before.remove(&self.at);
            if before.as_ref() == Some(&self.now) {
                // As before from here on, and that has been read.
                self.right.insert(self.at, self.now.clone());
                self.right.append(&mut self.before);
                (self.at, self.now) = (self.end, self.last.clone());
                break;
            }
            let last = self.right.last_key_value().map_or(0, |(line, _)| *line);
            if before.is_some() || self.at.saturating_sub(last) >= EVERY {
                self.right.insert(self.at, self.now.clone());
            }
            read.lines.push(line(&mut self.now, &mut self.classes, text.line(self.at))?);
            self.at = self.at.saturating_add(1);
            if self.at >= self.end {
                (self.end, self.last) = (self.at, self.now.clone());
            }
            if !goes_on() {
                break;
            }
        }
        Ok(read)
    }

    /// Reads some lines as if the text began there: for what is far below all that has been read, until that is.
    pub fn guess(&mut self, text: &impl Lines, lines: std::ops::Range<usize>) -> Read {
        let mut state = State { parse: ParseState::new(self.grammar.0), scopes: ScopeStack::new() };
        let mut read = Read { start: lines.start, lines: Vec::new() };
        for number in lines.start..lines.end.min(text.count()) {
            match line(&mut state, &mut self.classes, text.line(number)) {
                Ok(tokens) => read.lines.push(tokens),
                Err(Unreadable) => break,
            }
        }
        read
    }
}

/// Reads one line, and leaves the state as it is after it.
fn line(state: &mut State, classes: &mut Classes, mut text: String) -> Result<Line, Unreadable> {
    let Some(set) = set() else { return Err(Unreadable) };
    let length = text.len();
    if length > LONGEST {
        return Ok(Line::default());
    }
    text.push('\n');
    let State { parse, scopes } = state;
    let found = parse.parse_line(&text, set).map_err(|_why| Unreadable)?;
    let mut tokens: Vec<Token> = Vec::new();
    let mut start = 0;
    let mut add = |end: usize, scopes: &ScopeStack| {
        let end = end.min(length);
        if start < end {
            if let Some(class) = classes.of(scopes.as_slice()) {
                match tokens.last_mut() {
                    Some(last) if last.end == start && last.class == class => last.end = end,
                    _ => tokens.push(Token { start, end, class }),
                }
            }
            start = end;
        }
    };
    for (at, step) in found {
        add(at, scopes);
        scopes.apply(&step).map_err(|_why| Unreadable)?;
    }
    add(length, scopes);
    Ok(tokens.into())
}
