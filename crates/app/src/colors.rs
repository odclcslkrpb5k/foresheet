//! The colours of a text while it is typed in. A thread reads the text by its grammar, as far as it was seen and somewhat further. What it has found is in a
//! table by line, which goes along with each change at once: the editor asks for a line's looks before the thread can have read it again.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use foresheet_colors::{Grammar, Line, Lines, Read, Reader, Token};
use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{Edit, EditorText, Edits, LinePart, Mark, Proxy, TextCopy};

use crate::file::{About, FileId};
use crate::look::Inks;
use crate::program::Message;

/// The longest text that has colours, in bytes. Reading 3 ms for a KiB, the end of a longer one would be right only after many seconds.
const LONGEST: usize = 4 << 20;

/// So many lines beyond those that are seen are read, so that colours are there before they are scrolled to.
const AHEAD: usize = 400;

/// If what is seen is so many lines beyond all that was read, it is first read as if the text began there.
const FAR: usize = 400;

/// How long the thread reads before it says what it has found: while what is seen has no colours, and later. Each time all that is seen is laid out again.
const QUICK: Duration = Duration::from_millis(15);
/// See `QUICK`.
const LATER: Duration = Duration::from_millis(80);

/// A grammar that needs more than this in all, and so many microseconds for each byte, is given up. Common ones take 3, and twice that on a machine
/// that is busy.
const PATIENCE: Duration = Duration::from_secs(2);
/// See `PATIENCE`.
const PATIENCE_PER_BYTE: u64 = 25;

/// Parts of a line that get a colour. More takes long to lay out, and is in no text that a person has written.
const MOST: usize = 512;

/// Some bytes that others are in the place of now, in the old text and in the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    old: Range<usize>,
    new: Range<usize>,
}

/// Lines that are others now, in the old text and in the new one. All between two of these are as they were.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Moved {
    old: Range<usize>,
    new: Range<usize>,
}

/// What some changes, one after the other, have made of a text. Each caret makes one, and between them nothing has changed.
struct Moves {
    /// In the order of the text.
    places: Vec<Place>,
    lines: Vec<Moved>,
}

/// The places of changes that were made one after the other, if those go down through the text, as when it is typed at several carets, or up, as when that is
/// undone. What each says is about the text as those before it have left it.
fn in_order(edits: &[Edit]) -> Option<Vec<Place>> {
    let mut places: Vec<Place> = Vec::with_capacity(edits.len());
    let (mut gone, mut come) = (0_usize, 0_usize);
    let mut add = |places: &mut Vec<Place>, old: Range<usize>, length: usize| {
        let start = old.start.saturating_add(come).saturating_sub(gone);
        gone = gone.saturating_add(old.len());
        come = come.saturating_add(length);
        places.push(Place { old, new: start..start.saturating_add(length) });
    };
    if edits.is_sorted_by(|one, next| {
        next.bytes.start >= one.bytes.start.saturating_add(one.text.len())
    }) {
        let (mut before, mut after) = (0_usize, 0_usize);
        for Edit { bytes, text } in edits {
            let start = bytes.start.saturating_add(before).saturating_sub(after);
            add(&mut places, start..start.saturating_add(bytes.len()), text.len());
            before = before.saturating_add(bytes.len());
            after = after.saturating_add(text.len());
        }
    } else if edits.is_sorted_by(|one, next| next.bytes.end <= one.bytes.start) {
        for Edit { bytes, text } in edits.iter().rev() {
            add(&mut places, bytes.clone(), text.len());
        }
    } else {
        return None;
    }
    Some(places)
}

/// The same as one place, from the first to the last.
fn as_one(old: &TextCopy, new: &TextCopy, edits: Option<&[Edit]>) -> Place {
    let (mut start, mut rest, mut length) = (old.len(), old.len(), old.len());
    for Edit { bytes, text } in edits.unwrap_or_default() {
        start = start.min(bytes.start);
        rest = rest.min(length.saturating_sub(bytes.end));
        length = length.saturating_sub(bytes.len()).saturating_add(text.len());
    }
    if edits.is_none() {
        (start, rest) = (0, 0);
    }
    // Where one text only repeats what is around it, the two could meet.
    start = start.min(old.len()).min(new.len());
    rest = rest.min(old.len().saturating_sub(start)).min(new.len().saturating_sub(start));
    let end = |text: &TextCopy| text.len().saturating_sub(rest);
    Place { old: start..end(old), new: start..end(new) }
}

impl Moves {
    fn new(old: &TextCopy, new: &TextCopy, edits: Option<&[Edit]>) -> Self {
        let places = edits.and_then(in_order).unwrap_or_else(|| vec![as_one(old, new, edits)]);
        let line = |text: &TextCopy, byte: usize| text.line_and_column(byte).0;
        let mut lines: Vec<Moved> = Vec::new();
        for place in &places {
            let all = |text: &TextCopy, bytes: &Range<usize>| {
                line(text, bytes.start)..line(text, bytes.end).saturating_add(1)
            };
            let (own, now) = (all(old, &place.old), all(new, &place.new));
            match lines.last_mut() {
                // Two carets on one line.
                Some(last) if own.start < last.old.end || now.start < last.new.end => {
                    last.old.end = last.old.end.max(own.end);
                    last.new.end = last.new.end.max(now.end);
                }
                _ => lines.push(Moved { old: own, new: now }),
            }
        }
        Self { places, lines }
    }

    /// Where a byte of the old text is now, and what was typed right at it is before it. In what is gone there is only the end that is asked for.
    fn byte(&self, byte: usize, is_start: bool) -> usize {
        let next = self.places.partition_point(|place| place.old.end <= byte);
        if let Some(place) = self.places.get(next).filter(|place| place.old.start < byte) {
            return if is_start { place.new.end } else { place.new.start };
        }
        if is_start
            && let Some(place) = self.places.get(next).filter(|place| place.old.start == byte)
        {
            return place.new.end;
        }
        let last = next.checked_sub(1).and_then(|last| self.places.get(last));
        last.map_or(byte, |last| last.new.end.saturating_add(byte.saturating_sub(last.old.end)))
    }

    /// Where a line of the old text is now, unless it is another.
    fn line(&self, line: usize) -> Option<usize> {
        let next = self.lines.partition_point(|moved| moved.old.end <= line);
        if self.lines.get(next).is_some_and(|moved| moved.old.start <= line) {
            return None;
        }
        let last = next.checked_sub(1).and_then(|last| self.lines.get(last));
        Some(
            last.map_or(line, |last| {
                last.new.end.saturating_add(line.saturating_sub(last.old.end))
            }),
        )
    }
}

struct Table {
    of: TextCopy,
    /// None at all where there are no colours.
    lines: Vec<Line>,
}

impl Table {
    /// Goes along with changes. What the thread will say of the lines that were typed in is mostly what they have here.
    fn follow(&mut self, moves: &Moves, new: TextCopy) {
        let own = |moved: &Moved| {
            let mut tokens: Vec<Token> = Vec::new();
            for line in moved.old.clone() {
                let start = line_of(&self.of, line).start;
                for token in self.lines.get(line).map(|line| &**line).unwrap_or_default() {
                    let from = moves.byte(start.saturating_add(token.start), true);
                    let to = moves.byte(start.saturating_add(token.end), false);
                    if from < to {
                        tokens.push(Token { start: from, end: to, ..*token });
                    }
                }
            }
            let line = |line: usize| -> Line {
                let bytes = line_of(&new, line);
                let within =
                    |byte: usize| byte.clamp(bytes.start, bytes.end).saturating_sub(bytes.start);
                let first = tokens.partition_point(|token| token.end <= bytes.start);
                let tokens = tokens.iter().skip(first);
                let tokens = tokens.take_while(|token| token.start < bytes.end);
                tokens
                    .map(|token| Token {
                        start: within(token.start),
                        end: within(token.end),
                        ..*token
                    })
                    .collect()
            };
            moved.new.clone().map(line).collect::<Vec<Line>>()
        };
        let made: Vec<Vec<Line>> = moves.lines.iter().map(own).collect();
        let mut lines = Vec::with_capacity(new.lines());
        let mut before = std::mem::take(&mut self.lines).into_iter();
        let mut at = 0_usize;
        for (moved, made) in moves.lines.iter().zip(made) {
            lines.extend(before.by_ref().take(moved.old.start.saturating_sub(at)));
            before.by_ref().take(moved.old.len()).for_each(drop);
            lines.extend(made);
            at = moved.old.end;
        }
        lines.extend(before);
        lines.resize(new.lines(), Line::default());
        (self.lines, self.of) = (lines, new);
    }
}

/// The bytes of a line, without its end. After the last there is nothing.
fn line_of(text: &TextCopy, line: usize) -> Range<usize> {
    if line >= text.lines() {
        return text.len()..text.len();
    }
    text.line(line)
}

struct Text(TextCopy);

impl Lines for Text {
    fn count(&self) -> usize {
        self.0.lines()
    }

    fn line(&self, number: usize) -> String {
        self.0.part(line_of(&self.0, number))
    }
}

/// The language of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    /// By the file's name, or its first line.
    #[default]
    Found,
    Plain,
    Named(&'static str),
}

enum Work {
    Changed(TextCopy, Vec<Moved>),
    Seen(Range<usize>),
}

/// What the thread has to say.
pub(crate) struct News {
    /// Which thread: one that was given up may still say something.
    thread: u64,
    of: TextCopy,
    what: What,
}

enum What {
    Is(&'static str),
    Read(Read),
    Stopped(&'static str),
}

pub(crate) struct Colors {
    id: FileId,
    text: EditorText,
    table: RefCell<Table>,
    inks: Cell<Inks>,
    proxy: Proxy<Message>,
    /// How many there have been.
    thread: Cell<u64>,
    work: RefCell<Option<Sender<Work>>>,
    language: Cell<Language>,
    is: Cell<Option<&'static str>>,
    stopped: Cell<Option<&'static str>>,
}

impl Colors {
    pub(crate) fn new(id: FileId, text: &EditorText, proxy: Proxy<Message>) -> Self {
        let (of, lines) = (text.copy(), Vec::new());
        Self {
            id,
            text: text.clone(),
            table: RefCell::new(Table { of, lines }),
            inks: Cell::new(Inks::on(&CLASSIC)),
            proxy,
            thread: Cell::new(0),
            work: RefCell::default(),
            language: Cell::default(),
            is: Cell::default(),
            stopped: Cell::default(),
        }
    }

    pub(crate) fn set_inks(&self, inks: Inks) {
        self.inks.set(inks);
    }

    pub(crate) const fn language(&self) -> Language {
        self.language.get()
    }

    /// Which language it is in, if that is known.
    pub(crate) const fn is(&self) -> Option<&'static str> {
        self.is.get()
    }

    /// Why there are no colours, or none from some line on.
    pub(crate) const fn stopped(&self) -> Option<&'static str> {
        self.stopped.get()
    }

    /// Begins anew: with another language, or under another name.
    pub(crate) fn start(&self, language: Language, path: Option<&Path>) {
        self.language.set(language);
        self.thread.set(self.thread.get().saturating_add(1));
        (*self.work.borrow_mut(), _) = (None, self.is.take());
        self.stopped.set(None);
        let of = self.text.copy();
        let has_colors = language != Language::Plain && of.len() <= LONGEST;
        {
            let mut table = self.table.borrow_mut();
            table.lines = if has_colors { vec![Line::default(); of.lines()] } else { Vec::new() };
            table.of = of.clone();
        }
        if language == Language::Plain {
            return;
        }
        if !has_colors {
            self.stopped.set(Some("too large for colours"));
            return;
        }
        let name = path.and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        let (work, orders) = channel();
        let (name, tell) = (name.into_owned(), self.tell());
        let read = move || {
            let first = Text(of.clone()).line(0);
            let grammar = match language {
                Language::Named(name) => Grammar::named(name),
                Language::Found | Language::Plain => Grammar::of(&name, &first),
            };
            if let Some(grammar) = grammar {
                tell(&of, What::Is(grammar.name()));
                run(Reader::new(grammar), of, &orders, &tell);
            }
        };
        if thread::Builder::new().name("colours".into()).spawn(read).is_ok() {
            *self.work.borrow_mut() = Some(work);
        }
    }

    fn tell(&self) -> impl Fn(&TextCopy, What) + Send + use<> {
        let (id, thread, proxy) = (self.id, self.thread.get(), self.proxy.clone());
        move |of, what| {
            let news = News { thread, of: of.clone(), what };
            drop(proxy.send(Message::File(id, About::Colors(Arc::new(news)))));
        }
    }

    fn order(&self, work: Work) {
        if let Some(sender) = &*self.work.borrow() {
            // One that has ended has said why.
            drop(sender.send(work));
        }
    }

    /// These lines are seen.
    pub(crate) fn see(&self, lines: Range<usize>) {
        self.order(Work::Seen(lines));
    }

    /// Goes along with what was typed since the last time.
    pub(crate) fn follow(&self) {
        let mut table = self.table.borrow_mut();
        if table.of.number() == self.text.number() {
            return;
        }
        let new = self.text.copy();
        if table.lines.is_empty() {
            // A text without colours, and perhaps one of millions of lines.
            table.of = new;
            return;
        }
        let moves = moves(&self.text, &table.of, &new);
        table.follow(&moves, new.clone());
        self.order(Work::Changed(new, moves.lines));
    }

    /// Takes in what the thread has found. Says whether anything looks different now.
    pub(crate) fn hear(&self, news: &News) -> bool {
        if news.thread != self.thread.get() {
            return false;
        }
        self.follow();
        match &news.what {
            What::Is(name) => self.is.set(Some(name)),
            What::Stopped(why) => self.stopped.set(Some(why)),
            What::Read(read) => {
                let mut table = self.table.borrow_mut();
                let moves = (news.of.number() != table.of.number())
                    .then(|| moves(&self.text, &news.of, &table.of));
                let mut is_other = false;
                for (line, tokens) in (read.start..).zip(&read.lines) {
                    // The thread will hear of what was typed meanwhile, and read that again.
                    let now = moves.as_ref().map_or(Some(line), |moves| moves.line(line));
                    let Some(line) = now else { continue };
                    if let Some(known) = table.lines.get_mut(line).filter(|known| *known != tokens)
                    {
                        *known = Arc::clone(tokens);
                        is_other = true;
                    }
                }
                return is_other;
            }
        }
        false
    }

    /// What the editor is to make of a part of a line.
    pub(crate) fn style(&self, part: LinePart<'_>) -> Vec<(Range<usize>, Mark)> {
        self.follow();
        let table = self.table.borrow();
        let inks = self.inks.get();
        let end = part.start.saturating_add(part.text.len());
        let tokens = table.lines.get(part.line).map(|line| &**line).unwrap_or_default();
        let own = tokens.iter().filter(|token| token.start < end && token.end > part.start);
        own.take(MOST)
            .map(|token| {
                let own = |byte: usize| byte.clamp(part.start, end).saturating_sub(part.start);
                (own(token.start)..own(token.end), Mark::Color(inks.of(token.class)))
            })
            .filter(|(bytes, _)| part.text.get(bytes.clone()).is_some())
            .collect()
    }
}

/// What has happened between two copies of a text, of which the second is the text now.
fn moves(text: &EditorText, old: &TextCopy, new: &TextCopy) -> Moves {
    let Edits { edits, .. } = text.edits_since(old.number());
    Moves::new(old, new, edits.as_deref())
}

/// The thread: reads as long as there is something to read, and ends when nobody wants it any more.
fn run(mut reader: Reader, of: TextCopy, orders: &Receiver<Work>, tell: &impl Fn(&TextCopy, What)) {
    let mut text = Text(of);
    // About what a window shows, until it is known.
    let mut seen: Range<usize> = 0..60;
    let mut guessed: Range<usize> = 0..0;
    let (mut spent, mut patience) = (Duration::ZERO, PATIENCE);
    loop {
        let until = seen.end.saturating_add(AHEAD).min(text.count());
        let order = if reader.at() >= until { orders.recv().ok() } else { orders.try_recv().ok() };
        match order {
            Some(Work::Changed(new, moved)) => {
                // One after the other, each in the text as those before it have left it.
                for Moved { old, new } in moved {
                    let old_end = new.start.saturating_add(old.len());
                    reader.changed(new.start, old_end, new.end);
                }
                (text, guessed) = (Text(new), 0..0);
                continue;
            }
            Some(Work::Seen(lines)) => {
                seen = lines;
                continue;
            }
            // It had to wait, and nobody is left to ask for anything.
            None if reader.at() >= until => return,
            None => {}
        }
        let start = Instant::now();
        let is_far = seen.start > reader.at().saturating_add(FAR);
        let read = if is_far && !(guessed.contains(&seen.start) && seen.end <= guessed.end) {
            guessed = seen.start.saturating_sub(40)..seen.end.saturating_add(40);
            Ok(reader.guess(&text, guessed.clone()))
        } else {
            let is_seen = reader.at() < seen.end;
            let (most, until) = if is_seen { (QUICK, seen.end) } else { (LATER, until) };
            reader.read(&text, until, || start.elapsed() < most)
        };
        let Ok(read) = read else {
            tell(&text.0, What::Stopped("its grammar fails here, so no colours"));
            return;
        };
        spent = spent.saturating_add(start.elapsed());
        let lines = read.start..read.start.saturating_add(read.lines.len());
        let bytes: usize = lines.map(|line| line_of(&text.0, line).len()).sum();
        // In microseconds, or most reads would be less than one of the unit.
        let own = u64::try_from(bytes).unwrap_or(u64::MAX).saturating_mul(PATIENCE_PER_BYTE);
        let own = Duration::from_micros(own);
        patience = patience.saturating_add(own);
        if !read.lines.is_empty() {
            tell(&text.0, What::Read(read));
        }
        if spent > patience {
            tell(&text.0, What::Stopped("too slow to colour"));
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use foresheet_colors::Class;
    use proptest::prelude::*;

    use super::*;

    fn token(start: usize, end: usize) -> Token {
        Token { start, end, class: Class::Comment }
    }

    /// Makes changes in a text whose lines have these tokens, and gives back what they have then.
    fn after(old: &str, lines: &[&[(usize, usize)]], edits: Vec<Edit>) -> Vec<Vec<(usize, usize)>> {
        let text = EditorText::new(old);
        let of = text.copy();
        let own = |line: &&[(usize, usize)]| line.iter().map(|&(a, b)| token(a, b)).collect();
        let mut table = Table { of: of.clone(), lines: lines.iter().map(own).collect() };
        text.change(edits, None, None).unwrap();
        table.follow(&moves(&text, &of, &text.copy()), text.copy());
        assert_eq!(table.lines.len(), text.copy().lines());
        let plain = |line: &Line| line.iter().map(|token| (token.start, token.end)).collect();
        table.lines.iter().map(plain).collect()
    }

    fn edit(bytes: Range<usize>, text: &str) -> Edit {
        Edit { bytes, text: text.into() }
    }

    #[test]
    fn colours_stay_at_their_words_when_something_is_typed() {
        // "ab cd ef", with "cd" and "ef" in colour.
        let line: &[(usize, usize)] = &[(3, 5), (6, 8)];
        let typed =
            |at: usize, text: &str| after("ab cd ef\nx", &[line, &[]], vec![edit(at..at, text)]);
        assert_eq!(typed(0, "_")[0], [(4, 6), (7, 9)]);
        assert_eq!(typed(4, "_")[0], [(3, 6), (7, 9)], "within a word");
        assert_eq!(typed(8, "_")[0], [(3, 5), (6, 9)], "at its end");
        assert_eq!(typed(3, "_")[0], [(4, 6), (7, 9)], "before it");
        assert_eq!(typed(5, "\n"), [vec![(3, 5)], vec![(1, 3)], vec![]]);
        assert_eq!(typed(4, "\n"), [vec![(3, 4)], vec![(0, 1), (2, 4)], vec![]]);
        let two: &[&[(usize, usize)]] = &[&[(3, 5)], &[(3, 5)], &[(0, 1)]];
        assert_eq!(
            after("ab cd\nef gh\nx", two, vec![edit(5..6, "")]),
            [vec![(3, 5), (8, 10)], vec![(0, 1)]]
        );
        // The end of the text, and all of it.
        assert_eq!(after("ab", &[&[(0, 2)]], vec![edit(0..2, "")]), [vec![]]);
        assert_eq!(after("ab\n", &[&[(0, 2)], &[]], vec![edit(3..3, "c")]), [vec![(0, 2)], vec![]]);
    }

    #[test]
    fn between_two_carets_all_colours_stay() {
        let old = "ab cd\nef gh\nij kl\nmn op\n";
        let lines: &[&[(usize, usize)]] = &[&[(3, 5)], &[(3, 5)], &[(3, 5)], &[(3, 5)], &[]];
        // At the first and the last, and two on one line.
        let typed = after(old, lines, vec![edit(0..0, "xy"), edit(18..18, "x"), edit(21..21, "x")]);
        assert_eq!(typed, [vec![(5, 7)], vec![(3, 5)], vec![(3, 5)], vec![(5, 7)], vec![]]);
        let split = after(old, lines, vec![edit(0..0, "\n"), edit(12..12, "\n")]);
        assert_eq!(
            split,
            [vec![], vec![(3, 5)], vec![(3, 5)], vec![], vec![(3, 5)], vec![(3, 5)], vec![]]
        );
    }

    proptest! {
        /// Words that nobody has touched keep their colours, wherever several carets type, and when that is undone.
        #[test]
        fn colours_go_with_their_words(
            words in prop::collection::vec("[a-z]{1,4}[ \n]", 1..40),
            typed in prop::collection::btree_map(0_usize..40, "[A-Z\n]{0,3}", 1..8),
        ) {
            let old: String = words.concat();
            let text = EditorText::new(&old);
            let of = text.copy();
            // All words are in colour.
            let own = |line: &str| -> Line {
                let words = line.split(' ').filter(|word| !word.is_empty());
                words.map(|word| {
                    let start = word.as_ptr().addr().saturating_sub(line.as_ptr().addr());
                    token(start, start.saturating_add(word.len()))
                }).collect()
            };
            let mut table = Table { of: of.clone(), lines: old.split('\n').map(own).collect() };
            let before = table.lines.clone();
            // Behind the space after a word, so that no word is another.
            let mut at = 0_usize;
            let mut edits = Vec::new();
            for (number, word) in words.iter().enumerate() {
                at = at.saturating_add(word.len());
                if let Some(new) = typed.get(&number) {
                    edits.push(edit(at..at, &format!("{new} ")));
                }
            }
            text.change(edits, None, None).unwrap();
            let new = text.copy();
            table.follow(&moves(&text, &of, &new), new.clone());
            let colored = |table: &Table| -> Vec<String> {
                let lines = table.lines.iter().enumerate();
                let word = |(line, tokens): (usize, &Line)| {
                    let start = line_of(&table.of, line).start;
                    let part = |token: &Token| {
                        table.of.part(start.saturating_add(token.start)..start.saturating_add(token.end))
                    };
                    tokens.iter().map(part).collect::<Vec<_>>()
                };
                lines.flat_map(word).collect()
            };
            let wanted: Vec<String> = words.iter().map(|word| word.trim_end().to_owned()).collect();
            prop_assert_eq!(colored(&table), wanted);
            let mut editor = paranoid_ui::Editor::<()>::showing(&text);
            drop(editor.undo());
            table.follow(&moves(&text, &new, &text.copy()), text.copy());
            prop_assert_eq!(&table.lines, &before);
        }
    }
}
