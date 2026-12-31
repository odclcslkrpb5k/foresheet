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

/// Lines from `from` to `old_end` that are now those from `from` to `new_end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Moved {
    from: usize,
    old_end: usize,
    new_end: usize,
    /// How much of the first line is as before, and how much at the end of the last, in bytes.
    head: usize,
    tail: usize,
}

impl Moved {
    /// What some changes, one after the other, have made of a text. All that lies between the first and the last counts as changed.
    fn new(old: &TextCopy, new: &TextCopy, edits: Option<&[Edit]>) -> Self {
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
        let line = |text: &TextCopy, byte: usize| text.line_and_column(byte).0;
        let from = line(old, start);
        let old_last = line(old, old.len().saturating_sub(rest));
        let new_last = line(new, new.len().saturating_sub(rest));
        let end_of_last = old.line(old_last).end;
        Self {
            from,
            old_end: old_last.saturating_add(1),
            new_end: new_last.saturating_add(1),
            head: start.saturating_sub(old.line(from).start),
            tail: rest.saturating_sub(old.len().saturating_sub(end_of_last)),
        }
    }
}

struct Table {
    of: TextCopy,
    lines: Vec<Line>,
}

impl Table {
    /// Goes along with a change. What the thread will say of the lines that were typed in is mostly what they have here.
    fn follow(&mut self, moved: &Moved, new: TextCopy) {
        let first = self.lines.get(moved.from).cloned().unwrap_or_default();
        let last = moved.old_end.saturating_sub(1);
        let last_length = length(&self.of, last);
        let last = self.lines.get(last).cloned().unwrap_or_default();
        let count = moved.new_end.saturating_sub(moved.from);
        let mut lines = vec![Line::default(); count];
        let before = first.iter().filter(|token| token.start < moved.head);
        let mut before: Vec<Token> =
            before.map(|token| Token { end: token.end.min(moved.head), ..*token }).collect();
        // The end of the last line stands where that line ends now.
        let new_length = length(&new, moved.new_end.saturating_sub(1));
        let kept = last_length.saturating_sub(moved.tail);
        let place =
            |byte: usize| new_length.saturating_sub(last_length.saturating_sub(byte.max(kept)));
        let after = last.iter().filter(|token| token.end > kept);
        let mut after: Vec<Token> = after
            .map(|token| Token { start: place(token.start), end: place(token.end), ..*token })
            .collect();
        if count == 1 {
            // Within a word or a comment what is typed belongs to it.
            if let (Some(left), Some(right)) = (before.last_mut(), after.first())
                && left.end == moved.head
                && left.class == right.class
                && right.start == place(kept)
            {
                left.end = right.end;
                after.remove(0);
            } else if let Some(left) = before.last_mut()
                && left.end == moved.head
                && moved.tail == 0
            {
                left.end = new_length;
            }
            before.extend(after);
            if let Some(line) = lines.first_mut() {
                *line = before.into();
            }
        } else {
            if let Some(line) = lines.first_mut() {
                *line = before.into();
            }
            if let Some(line) = lines.last_mut() {
                *line = after.into();
            }
        }
        let end = moved.old_end.min(self.lines.len());
        self.lines.splice(moved.from.min(end)..end, lines);
        self.lines.resize(new.lines(), Line::default());
        self.of = new;
    }
}

fn length(text: &TextCopy, line: usize) -> usize {
    line_of(text, line).len()
}

/// The bytes of a line, without its end.
fn line_of(text: &TextCopy, line: usize) -> Range<usize> {
    if line >= text.lines() {
        return text.len()..text.len();
    }
    let bytes = text.line(line);
    let has_end = text.part(bytes.end.saturating_sub(1)..bytes.end) == "\n" && !bytes.is_empty();
    bytes.start..bytes.end.saturating_sub(usize::from(has_end))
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
    Changed(TextCopy, Moved),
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
        let of = text.copy();
        let lines = vec![Line::default(); of.lines()];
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
        {
            let mut table = self.table.borrow_mut();
            table.lines = vec![Line::default(); of.lines()];
            table.of = of.clone();
        }
        if language == Language::Plain {
            return;
        }
        if of.len() > LONGEST {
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
        let moved = moved(&self.text, &table.of, &new);
        table.follow(&moved, new.clone());
        self.order(Work::Changed(new, moved));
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
                let moved = (news.of.number() != table.of.number())
                    .then(|| moved(&self.text, &news.of, &table.of));
                let mut is_other = false;
                for (line, tokens) in (read.start..).zip(&read.lines) {
                    // The thread will hear of what was typed meanwhile, and read that again.
                    let line = match moved {
                        Some(moved) if line >= moved.old_end => {
                            line.saturating_sub(moved.old_end).saturating_add(moved.new_end)
                        }
                        Some(moved) if line >= moved.from => continue,
                        Some(_) | None => line,
                    };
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
fn moved(text: &EditorText, old: &TextCopy, new: &TextCopy) -> Moved {
    let Edits { edits, .. } = text.edits_since(old.number());
    Moved::new(old, new, edits.as_deref())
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
                reader.changed(moved.from, moved.old_end, moved.new_end);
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

    use super::*;

    fn token(start: usize, end: usize) -> Token {
        Token { start, end, class: Class::Comment }
    }

    /// Makes a change in a text whose lines have these tokens, and gives back what they have then.
    fn after(
        old: &str,
        lines: &[&[(usize, usize)]],
        edits: Vec<Edit>,
    ) -> (Vec<Vec<(usize, usize)>>, Moved) {
        let text = EditorText::new(old);
        let of = text.copy();
        let own = |line: &&[(usize, usize)]| line.iter().map(|&(a, b)| token(a, b)).collect();
        let mut table = Table { of: of.clone(), lines: lines.iter().map(own).collect() };
        text.change(edits, None, None).unwrap();
        let moved = moved(&text, &of, &text.copy());
        table.follow(&moved, text.copy());
        assert_eq!(table.lines.len(), text.copy().lines());
        let plain = |line: &Line| line.iter().map(|token| (token.start, token.end)).collect();
        (table.lines.iter().map(plain).collect(), moved)
    }

    fn edit(bytes: Range<usize>, text: &str) -> Edit {
        Edit { bytes, text: text.into() }
    }

    #[test]
    fn colours_stay_at_their_words_when_something_is_typed() {
        // "ab cd ef", with "cd" and "ef" in colour.
        let line: &[(usize, usize)] = &[(3, 5), (6, 8)];
        let typed =
            |at: usize, text: &str| after("ab cd ef\nx", &[line, &[]], vec![edit(at..at, text)]).0;
        assert_eq!(typed(0, "_")[0], [(4, 6), (7, 9)]);
        assert_eq!(typed(4, "_")[0], [(3, 6), (7, 9)], "within a word");
        assert_eq!(typed(8, "_")[0], [(3, 5), (6, 9)], "at its end");
        let split = typed(5, "\n");
        assert_eq!((&split[0][..], &split[1][..], split.len()), (&[(3, 5)][..], &[(1, 3)][..], 3));
        let joined =
            after("ab cd\nef gh\nx", &[&[(3, 5)], &[(3, 5)], &[(0, 1)]], vec![edit(5..6, "")]).0;
        assert_eq!(joined, [vec![(3, 5), (8, 10)], vec![(0, 1)]]);
        // The end of the text, and all of it.
        assert_eq!(after("ab", &[&[(0, 2)]], vec![edit(0..2, "")]).0, [vec![]]);
        assert_eq!(
            after("ab\n", &[&[(0, 2)], &[]], vec![edit(3..3, "c")]).0,
            [vec![(0, 2)], vec![]]
        );
    }

    #[test]
    fn of_several_changes_all_between_is_changed() {
        let old = "0\n1\n2\n3\n4\n5\n";
        let (_, moved) = after(old, &[&[][..]; 7], vec![edit(2..2, "x\n"), edit(6..8, "")]);
        assert_eq!((moved.from, moved.old_end, moved.new_end), (1, 5, 5));
    }
}
