//! A document as it is seen: its text, what it has to say, its search, and the line at the bottom with the menu. All that belongs to it and nothing
//! that belongs to the window around it, so that it can be shown in another program's window and be the same there (docs/plan.md, section 9).

use std::cell::{Cell, RefCell};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use foresheet_changes::{Change, words_gone};
use foresheet_colors::Grammar;
use foresheet_instance::Place;
use paranoid_ui::{
    Button, Color, Container, Editor, EditorPlace, Family, FindBar, Finding, Icon, Id, Indent, Key,
    Label, LineEnds, MOST_CARETS, Mark, Menu, MenuItem, Modifiers, Panel, Response, Row, Selected,
    Size, TextBlock, TextSize, Ui, UiError,
};
use paranoid_ui_document::Encoding;

use crate::carets::{Carets, Made, Past};
use crate::colors::Language;
use crate::file::{Act, File, FileId};
use crate::indent::{describe as describe_indent, spaces};
use crate::look::{BACKGROUNDS, Inks, gone, mark};
use crate::program::Message;
use crate::remembered::Remembered;

/// The old text stands below the lines that are in its place now. Below more lines than this nobody would see it, and it stands above them.
const NEAR: usize = 15;

/// So many lines and bytes of an old text are shown. All of it is laid out at once, and a file that was written anew would take seconds.
const MOST_LINES: usize = 200;
const MOST_BYTES: usize = 1 << 15;

/// How long the words of a change may be compared, at each key in it.
const TO_COMPARE: Duration = Duration::from_millis(5);

/// The buttons at the old text of a change, and what they do.
const BESIDE_OLD: [(&str, Do); 4] = [
    ("Put Back", Do::PutBack),
    ("Previous", Do::Change(Which::Last)),
    ("Next", Do::Change(Which::Next)),
    ("Close", Do::HideChange),
];

/// Which of the changes since the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    /// After the caret, and before it.
    Next,
    Last,
    /// The one at the caret, or the next, with its old text.
    Here,
    /// The one whose mark was pressed, with its old text.
    Number(usize),
}

/// How all texts are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Wrap,
    Numbers,
    Larger,
    Smaller,
    AsLargeAsOthers,
    /// What is behind them; without one it is the toolkit's.
    Background(Option<Color>),
    AskForBackground,
    /// How wide a tab is shown.
    Tab(u8),
}

/// What the line at the bottom tells of a text, and its menu changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    Language,
    Indent,
    Encoding,
    Ends,
}

/// What can be done with a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Do {
    /// The user has typed.
    Edited,
    /// The caret has gone elsewhere.
    Moved,
    /// A button of the notice, from the left.
    Act(usize),
    Menu,
    Save,
    SaveAs,
    Reload,
    OpenFind,
    Find(Finding),
    GoToLine,
    Carets(Carets),
    /// While something is looked for, all that is found; else the old text of a change.
    AltEnter,
    /// Other lines are seen.
    Scrolled,
    Look(Look),
    /// Opens the menu of something that the line at the bottom tells.
    Fact(Fact),
    Language(Language),
    /// What the Tab key puts lines in with.
    Indent(Indent),
    /// Reads the file again as if it were in this encoding.
    ReadAs(Encoding),
    SaveAsEncoding(Encoding),
    Ends(LineEnds),
    /// Goes to a change.
    Change(Which),
    PutBack,
    HideChange,
}

/// What can be done with the window that documents are in. An other program that shows one has its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Around {
    New,
    NewWindow,
    Open,
    /// One of those that were open last, by its number.
    Recent(usize),
    SaveAll,
    /// The tab that is seen.
    CloseTab,
    ToNewWindow,
    CloseWindow,
}

pub(crate) struct Pane {
    pub(crate) file: FileId,
    pub(crate) editor: Id<Editor<Message>>,
    notice: Id<Panel>,
    said: Id<Label>,
    buttons: [Id<Button<Message>>; 2],
    find: FindBar<Message>,
    menu: Id<Button<Message>>,
    place: Id<Label>,
    git: Id<Label>,
    /// The language, what lines are put in with, the encoding and how lines end, each with a menu.
    facts: [Id<Button<Message>>; 4],
    pub(crate) shown: Option<Shown>,
    /// The bar for finding is open.
    is_finding: Cell<bool>,
    past: RefCell<Past>,
}

/// The change whose old text is shown in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// And of how many.
    pub(crate) number: usize,
    many: usize,
    old: String,
    /// The words of it that are others now.
    gone: Vec<Range<usize>>,
}

impl Shown {
    fn new(file: &File, change: &Change, (number, many): (usize, usize)) -> Self {
        let old = file.changed.old(change);
        let now = file.changed.now(change);
        let start = Instant::now();
        // Nobody looks for words in more, and without them nothing is marked.
        let is_short = old.len().max(now.len()) <= MOST_BYTES;
        let gone = is_short
            .then(|| words_gone(&old, &now, &mut || start.elapsed() < TO_COMPARE).ok())
            .flatten();
        Self { number, many, gone: gone.unwrap_or_default(), old }
    }
}

/// As much of an old text as is shown, in whole lines, and how many lines there are after that.
fn start_of(old: &str) -> (&str, usize) {
    let (mut end, mut shown) = (0_usize, 0_usize);
    for line in old.split('\n').take(MOST_LINES) {
        let next = end.saturating_add(line.len()).saturating_add(usize::from(shown > 0));
        if next > MOST_BYTES {
            break;
        }
        (end, shown) = (next, shown.saturating_add(1));
    }
    (old.get(..end).unwrap_or_default(), old.split('\n').skip(shown).count())
}

/// The line that the old text of a change stands before.
fn place_of_old(change: &Change) -> usize {
    if change.new.len() > NEAR { change.new.start } else { change.new.end }
}

impl Pane {
    /// Builds it in a container of whatever window.
    pub(crate) fn new(
        ui: &mut Ui<Message>,
        parent: Id<impl Container>,
        file: &File,
        look: &Remembered,
        at: Option<EditorPlace>,
    ) -> Result<Self, UiError> {
        let id = file.id;
        let does = |what| Message::Do(id, what);
        let notice = ui.add(parent, Panel::notice())?;
        let row = ui.add(notice, Row::new())?;
        let said = ui.add_expanding(row, Label::new("").shortened(200))?;
        let first = ui.add(row, Button::new("", does(Do::Act(0))).compact())?;
        let second = ui.add(row, Button::new("", does(Do::Act(1))).compact())?;
        ui.set_visible(notice, false)?;
        let editor = add_editor(ui, parent, file, look, at)?;
        let find = FindBar::add(ui, parent, |what| does(Do::Find(what)))?;
        let row = ui.add(parent, Row::new())?;
        let menu = ui.add(row, Button::new("", does(Do::Menu)).icon(Icon::Menu).compact())?;
        ui.set_tip(menu, "Menu (F10)")?;
        let place = ui.add_expanding(row, Label::new(""))?;
        let git = ui.add(row, Label::new("").dim())?;
        let mut fact = |tip: &str, what| {
            let button = ui.add(row, Button::new("", does(what)).compact())?;
            ui.set_tip(button, tip)?;
            Ok(button)
        };
        let facts = [
            fact("Language", Do::Fact(Fact::Language))?,
            fact("What the Tab key types", Do::Fact(Fact::Indent))?,
            fact("Encoding", Do::Fact(Fact::Encoding))?,
            fact("How lines end", Do::Fact(Fact::Ends))?,
        ];
        let buttons = [first, second];
        let shown = None;
        Ok(Self {
            file: id,
            editor,
            notice,
            said,
            buttons,
            find,
            menu,
            place,
            git,
            facts,
            shown,
            is_finding: Cell::new(false),
            past: RefCell::default(),
        })
    }

    /// Shows the text in another way, at the same place.
    pub(crate) fn set_look(
        &self,
        ui: &mut Ui<Message>,
        file: &File,
        look: &Remembered,
    ) -> Result<(), UiError> {
        file.colors.set_inks(Inks::on(ui.theme()));
        let size = size(ui, look);
        ui.update_view(self.editor, |editor| editor.set_wrapping(look.wraps))?;
        ui.update_view(self.editor, |editor| editor.set_line_numbers(look.numbers))?;
        ui.update_view(self.editor, |editor| editor.set_text_size(size))?;
        ui.update_view(self.editor, |editor| editor.set_tab_width(look.tab))?;
        self.set_marks(ui, file)?;
        if self.shown.is_some() {
            // Its colours are others with another ground.
            self.set_block(ui, file)?;
        }
        self.restyle(ui)
    }

    /// Draws the colours anew.
    pub(crate) fn restyle(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        ui.update_view(self.editor, Editor::restyle)
    }

    /// Shows beside the text what is not in the last commit.
    pub(crate) fn set_marks(&self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        let theme = *ui.theme();
        let none = file.text.copy();
        let (of, changes) = file.changed.found().unwrap_or((&none, &[]));
        let marks = changes.iter().map(|change| mark(change, &theme)).collect();
        ui.update_view(self.editor, |editor| editor.set_marks(of, marks))
    }

    /// Says which lines are seen, so that they get their colours first.
    pub(crate) fn see(&self, ui: &Ui<Message>, file: &File) -> Result<(), UiError> {
        let (first, last) = ui.view(self.editor)?.in_sight();
        file.colors.see(first.line..last.line.saturating_add(1));
        Ok(())
    }

    /// Says what there is to say of the file.
    pub(crate) fn tell(&self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        let notice = file.notice();
        ui.set_visible(self.notice, notice.is_some())?;
        if let Some(notice) = notice {
            let (text, buttons) = notice.show();
            ui.set_text(self.said, &text)?;
            for (button, (label, _)) in self.buttons.iter().zip(buttons) {
                ui.set_text(*button, label)?;
            }
        }
        let ends = match file.text.line_ends() {
            LineEnds::Unix => "LF",
            LineEnds::Dos => "CRLF",
        };
        let language = file.colors.is().unwrap_or("Plain Text");
        let indent = file.indent();
        ui.update_view(self.editor, |editor| editor.set_indent(indent))?;
        let facts = [language, &describe_indent(indent), &file.encoding_name(), ends];
        for (button, text) in self.facts.iter().zip(facts) {
            ui.set_text(*button, text)?;
        }
        let [language, ..] = self.facts;
        ui.set_tip(language, file.colors.stopped().unwrap_or("Language"))?;
        ui.set_text(self.git, &file.changed.say())?;
        self.tell_place(ui)
    }

    /// Goes to a change, and shows its old text if that is wanted or shown already.
    pub(crate) fn show_change(
        &mut self,
        ui: &mut Ui<Message>,
        file: &File,
        number: usize,
        is_wanted: bool,
    ) -> Result<(), UiError> {
        let changes = file.changed.changes();
        let Some(change) = changes.get(number) else { return self.hide_change(ui) };
        let copy = file.text.copy();
        let byte = copy.line(change.new.start).start;
        ui.update_view(self.editor, |editor| editor.select(byte..byte))?;
        if !is_wanted && self.shown.is_none() {
            return Ok(());
        }
        self.shown = Some(Shown::new(file, change, (number, changes.len())));
        self.set_block(ui, file)?;
        self.tell_place(ui)
    }

    /// The changes were worked out again: the old text goes on with its own, without going there.
    pub(crate) fn tell_old(&mut self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        let Some(shown) = &self.shown else { return Ok(()) };
        let changes = file.changed.changes();
        // Others may have come before it.
        let is_it = |change: &Change| file.changed.old(change) == shown.old;
        let same = changes.get(shown.number).is_some_and(is_it).then_some(shown.number);
        let number = same.or_else(|| changes.iter().position(is_it));
        let Some((number, change)) = number.and_then(|at| Some((at, changes.get(at)?))) else {
            return self.hide_change(ui);
        };
        let now = Shown::new(file, change, (number, changes.len()));
        let line = ui.view(self.editor)?.block().map(|(_, line)| line);
        // Set again it is brought in sight, and nothing is selected in it: only if it looks different.
        let is_same = now.gone == shown.gone && line == Some(place_of_old(change));
        self.shown = Some(now);
        if !is_same {
            self.set_block(ui, file)?;
        }
        self.tell_place(ui)
    }

    fn set_block(&self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        let changes = file.changed.found();
        let shown = self.shown.as_ref();
        let own = shown
            .zip(changes)
            .and_then(|(shown, (of, changes))| Some((shown, of, changes.get(shown.number)?)));
        let Some((shown, of, change)) = own else { return Ok(()) };
        let behind = Mark::Behind(gone(ui.theme()));
        // The end of its last line would be a line more.
        let old = shown.old.strip_suffix('\n').unwrap_or(&shown.old);
        let (old, more) = start_of(old);
        let text = match more {
            0 => old.to_owned(),
            1 => format!("{old}\n\u{2026} and 1 more line"),
            more => format!("{old}\n\u{2026} and {more} more lines"),
        };
        let mut block = TextBlock::new(place_of_old(change), text);
        for part in shown.gone.iter().filter(|part| part.start < old.len()) {
            block = block.mark(part.start..part.end.min(old.len()), behind);
        }
        block = BESIDE_OLD.iter().fold(block, |block, (words, _)| block.button(*words));
        ui.update_view(self.editor, |editor| editor.set_block(of, Some(block)))
    }

    pub(crate) fn hide_change(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        if self.shown.take().is_some() {
            let none = ui.view(self.editor)?.shared().copy();
            ui.update_view(self.editor, |editor| editor.set_block(&none, None))?;
            self.tell_place(ui)?;
        }
        Ok(())
    }

    pub(crate) fn tell_place(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let editor = ui.view(self.editor)?;
        let (line, column) = editor.line_and_column();
        let (line, column) = (line.saturating_add(1), column.saturating_add(1));
        let all = editor.selections();
        let many = if all.len() > 1 { format!("   {} carets", all.len()) } else { String::new() };
        self.past.borrow_mut().note(editor.shared().number(), all);
        let shown = self
            .shown
            .as_ref()
            .map(|shown| format!("   change {} of {}", shown.number.saturating_add(1), shown.many));
        let shown = shown.unwrap_or_default();
        ui.set_text(self.place, &format!("Line {line}, column {column}{many}{shown}"))
    }

    /// Makes several carets of one, or others of several. Says whether that would be too many.
    pub(crate) fn make_carets(&self, ui: &mut Ui<Message>, what: Carets) -> Result<bool, UiError> {
        let editor = ui.view(self.editor)?;
        let (all, last) = (editor.selections(), editor.selection());
        let text = editor.shared().copy();
        let made = self.past.borrow_mut().make(what, &text, &all, &last);
        if let Made::These(all) = &made {
            ui.update_view(self.editor, |editor| editor.select_many(all))?;
            ui.focus(self.editor)?;
            self.tell_place(ui)?;
        }
        Ok(made == Made::TooMany)
    }

    /// Whether something is being looked for.
    pub(crate) const fn is_finding(&self) -> bool {
        self.is_finding.get()
    }

    /// Selects all that is found, and closes the bar. Says whether that would be too many.
    pub(crate) fn select_found(&self, ui: &mut Ui<Message>) -> Result<bool, UiError> {
        let count = ui.view(self.editor)?.found().1;
        if count >= MOST_CARETS {
            return Ok(true);
        }
        let start = ui.view(self.editor)?.selection();
        let mut all: Vec<Selected> = Vec::with_capacity(count);
        // The editor goes from one to the next, and after the last comes the first.
        ui.update_view(self.editor, |editor| {
            for _ in 0..count {
                // Only the last step is to be seen.
                drop(editor.find_next(true));
                let found = editor.selection();
                all.push(Selected { anchor: found.start, caret: found.end });
            }
            Response::none()
        })?;
        if count == 0 {
            return Ok(false);
        }
        // Where the user was stays in sight.
        let own = all.iter().position(|one| one.bytes() == start).unwrap_or(0);
        all.rotate_left(own.saturating_add(1).checked_rem(count).unwrap_or(0));
        self.find(ui, Finding::Close)?;
        ui.update_view(self.editor, |editor| editor.select_many(&all))?;
        self.tell_place(ui)?;
        Ok(false)
    }

    pub(crate) fn open_find(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        self.is_finding.set(true);
        self.find.open(ui, self.editor)
    }

    pub(crate) fn find(&self, ui: &mut Ui<Message>, what: Finding) -> Result<(), UiError> {
        match what {
            Finding::Close => {
                self.is_finding.set(false);
                self.find.close(ui, self.editor)?;
                ui.focus(self.editor)
            }
            Finding::Changed
            | Finding::Previous
            | Finding::Next
            | Finding::Replace
            | Finding::ReplaceAll => self.find.act(ui, self.editor, what),
        }
    }

    /// Opens the menu of something that the line at the bottom tells.
    pub(crate) fn open_fact(
        &self,
        ui: &mut Ui<Message>,
        file: &File,
        look: &Remembered,
        fact: Fact,
    ) -> Result<(), UiError> {
        let [language, indent, encoding, ends] = self.facts;
        let (button, menu) = match fact {
            Fact::Language => (language, language_menu(file)),
            Fact::Indent => (indent, indent_menu(file, look)),
            Fact::Encoding => (encoding, encoding_menu(file)),
            Fact::Ends => (ends, ends_menu(file)),
        };
        // Afterwards the keyboard is the text's, and not the button's.
        ui.focus(self.editor)?;
        ui.open_menu_by(button, None, menu)
    }

    /// Opens the menu above its button. `around` says what the window can do, or nothing if it is another program's.
    pub(crate) fn open_menu(
        &self,
        ui: &mut Ui<Message>,
        file: &File,
        look: &Remembered,
        around: Option<Window>,
    ) -> Result<(), UiError> {
        ui.focus(self.editor)?;
        ui.open_menu_by(
            self.menu,
            None,
            menu(
                file.id,
                (file.path().is_some(), !file.changed.changes().is_empty()),
                look,
                around,
            ),
        )
    }
}

/// How large the text is, or nothing if it is as large as all other.
fn size(ui: &Ui<Message>, look: &Remembered) -> Option<TextSize> {
    (look.size != 100).then(|| ui.typefaces().size().scaled(look.size))
}

fn add_editor(
    ui: &mut Ui<Message>,
    parent: Id<impl Container>,
    file: &File,
    look: &Remembered,
    at: Option<EditorPlace>,
) -> Result<Id<Editor<Message>>, UiError> {
    let id = file.id;
    let does = move |what| Message::Do(id, what);
    let colors = Rc::clone(&file.colors);
    colors.set_inks(Inks::on(ui.theme()));
    let mut editor = Editor::showing(&file.text)
        .family(Family::Mono)
        .keeps_indent()
        .many_carets()
        .indents_with(file.indent())
        .tab_width(look.tab)
        .max_bytes(crate::file::MOST)
        .style(move |part| colors.style(part))
        .with_marks(move |number| does(Do::Change(Which::Number(number))))
        .with_block(move |button| {
            does(BESIDE_OLD.get(button).map_or(Do::HideChange, |(_, what)| *what))
        })
        .on_change(move || does(Do::Edited))
        .on_move(move || does(Do::Moved))
        .on_sight(move || does(Do::Scrolled));
    if let Some(size) = size(ui, look) {
        editor = editor.text_size(size);
    }
    if look.numbers {
        editor = editor.line_numbers();
    }
    if !look.wraps {
        editor = editor.without_wrapping();
    }
    if let Some(at) = at {
        editor = editor.at(at);
    }
    let editor = ui.add_view(parent, editor, Size::new(200, 100))?;
    Ok(editor)
}

fn encoding_menu(file: &File) -> Menu<Message> {
    let id = file.id;
    let (own, _) = file.encoding();
    let all = |what: fn(Encoding) -> Do| {
        let item = move |encoding: Encoding| {
            MenuItem::new(encoding.name(), Message::Do(id, what(encoding))).radio(encoding == own)
        };
        Encoding::ALL.into_iter().map(item).fold(Menu::new(), Menu::item)
    };
    // Reading again throws away what is not saved. That can be undone, but nobody expects it here.
    let can_read = file.path().is_some() && !file.is_unsaved();
    Menu::new()
        .item(MenuItem::submenu("Save as", all(Do::SaveAsEncoding)))
        .item(MenuItem::submenu("Read again as", all(Do::ReadAs)).enabled(can_read))
}

fn indent_menu(file: &File, look: &Remembered) -> Menu<Message> {
    let id = file.id;
    let own = file.indent();
    let item = |indent| {
        let label = describe_indent(indent);
        MenuItem::new(label, Message::Do(id, Do::Indent(indent))).radio(indent == own)
    };
    let all = [Indent::Tab, spaces(2), spaces(3), spaces(4), spaces(8)];
    let widths = [2, 3, 4, 8].map(|letters| {
        let what = Do::Look(Look::Tab(letters));
        MenuItem::new(format!("{letters} Letters Wide"), Message::Do(id, what))
            .radio(letters == look.tab)
    });
    let widths = widths.into_iter().fold(Menu::new(), Menu::item);
    all.map(item)
        .into_iter()
        .fold(Menu::new(), Menu::item)
        .separator()
        .item(MenuItem::submenu("Tabs Are Shown", widths))
}

fn ends_menu(file: &File) -> Menu<Message> {
    let id = file.id;
    let own = file.text.line_ends();
    let item = |label: &str, ends: LineEnds| {
        MenuItem::new(label, Message::Do(id, Do::Ends(ends))).radio(ends == own)
    };
    Menu::new()
        .item(item("LF (Linux and all others)", LineEnds::Unix))
        .item(item("CRLF (Windows)", LineEnds::Dos))
}

fn language_menu(file: &File) -> Menu<Message> {
    let id = file.id;
    let own = file.colors.language();
    let item = |label: &str, language| {
        MenuItem::new(label, Message::Do(id, Do::Language(language))).radio(language == own)
    };
    // Some hundred are too many for one menu.
    let names = Grammar::names();
    let mut menu = Menu::new()
        .item(item("By the File's Name", Language::Found))
        .item(item("Plain Text", Language::Plain))
        .separator();
    for (label, letters) in [
        ("A to C", 'a'..='c'),
        ("D to G", 'd'..='g'),
        ("H to L", 'h'..='l'),
        ("M to P", 'm'..='p'),
        ("Q to S", 'q'..='s'),
        ("T to Z", 't'..='z'),
    ] {
        let is_own = |name: &&&str| {
            // One that begins with no letter is with the first.
            let first = name.chars().next().map_or('a', |sign| sign.to_ascii_lowercase());
            let first = if first.is_ascii_lowercase() { first } else { 'a' };
            letters.contains(&first)
        };
        let items = names.iter().filter(is_own).map(|name| item(name, Language::Named(name)));
        menu = menu.item(MenuItem::submenu(label, items.fold(Menu::new(), Menu::item)));
    }
    menu
}

fn carets_menu(id: FileId) -> Menu<Message> {
    let own = |label: &str, keys: &str, what| {
        MenuItem::new(label, Message::Do(id, Do::Carets(what))).shortcut(keys)
    };
    Menu::new()
        .item(own("Word, Then the Next Same", "Ctrl+D", Carets::Next))
        .item(own("Leave This Out, Next Same", "Ctrl+K, Ctrl+D", Carets::Skip))
        .item(own("All That Are the Same", "Ctrl+Shift+D", Carets::All))
        .item(own("One for Each Selected Line", "Ctrl+Shift+L", Carets::Lines))
        .item(own("Take Back the Last", "Ctrl+U", Carets::Back))
}

fn looks_menu(id: FileId, look: &Remembered) -> (Menu<Message>, Menu<Message>) {
    let own =
        |label: &str, keys: &str, what| MenuItem::new(label, Message::Do(id, what)).shortcut(keys);
    let sizes = Menu::new()
        .item(own("Larger", "Ctrl++", Do::Look(Look::Larger)))
        .item(own("Smaller", "Ctrl+-", Do::Look(Look::Smaller)))
        .item(
            own("As the Desktop's", "Ctrl+0", Do::Look(Look::AsLargeAsOthers))
                .enabled(look.size != 100),
        );
    let ground = |label, color| {
        own(label, "", Do::Look(Look::Background(color))).radio(look.background == color)
    };
    let all = BACKGROUNDS.iter().map(|(label, color)| ground(label, Some(*color)));
    let is_other =
        look.background.is_some_and(|own| !BACKGROUNDS.iter().any(|(_, one)| *one == own));
    let grounds = all
        .fold(Menu::new().item(ground("As the Window", None)), Menu::item)
        .separator()
        .item(own("Other\u{2026}", "", Do::Look(Look::AskForBackground)).radio(is_other));
    (sizes, grounds)
}

/// What the window can do just now.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub(crate) has_several_tabs: bool,
    pub(crate) has_unsaved: bool,
}

/// What is the window's stands above and below, and what is the document's between: alone it is a menu too.
fn menu(
    id: FileId,
    (has_name, has_changes): (bool, bool),
    look: &Remembered,
    around: Option<Window>,
) -> Menu<Message> {
    let own =
        |label: &str, keys: &str, what| MenuItem::new(label, Message::Do(id, what)).shortcut(keys);
    let outer =
        |label: &str, keys: &str, what| MenuItem::new(label, Message::Around(what)).shortcut(keys);
    let (sizes, grounds) = looks_menu(id, look);
    let mut menu = Menu::new();
    if around.is_some() {
        let name = |path: &std::path::PathBuf| path.display().to_string();
        let recent = look.recent.iter().enumerate();
        let recent =
            recent.map(|(at, path)| MenuItem::new(name(path), Message::Around(Around::Recent(at))));
        let recent = recent.fold(Menu::new(), Menu::item);
        menu = menu
            .item(outer("New", "Ctrl+N", Around::New))
            .item(outer("New Window", "Ctrl+Shift+N", Around::NewWindow))
            .item(outer("Open\u{2026}", "Ctrl+O", Around::Open))
            .item(MenuItem::submenu("Open Recent", recent).enabled(!look.recent.is_empty()))
            .separator();
    }
    menu = menu.item(own("Save", "Ctrl+S", Do::Save)).item(own(
        "Save As\u{2026}",
        "Ctrl+Shift+S",
        Do::SaveAs,
    ));
    if let Some(window) = around {
        menu = menu.item(outer("Save All", "", Around::SaveAll).enabled(window.has_unsaved));
    }
    menu = menu
        .item(own("Reload from Disk", "", Do::Reload).enabled(has_name))
        .separator()
        .item(own("Find and Replace\u{2026}", "Ctrl+F", Do::OpenFind))
        .item(own("Go to Line\u{2026}", "Ctrl+G", Do::GoToLine))
        .item(MenuItem::submenu("Carets", carets_menu(id)))
        .separator()
        .item(own("Next Change", "Alt+Down", Do::Change(Which::Next)).enabled(has_changes))
        .item(own("Previous Change", "Alt+Up", Do::Change(Which::Last)).enabled(has_changes))
        .item(own("Show Old Text", "Alt+Enter", Do::Change(Which::Here)).enabled(has_changes))
        .separator()
        .item(own("Wrap Lines", "", Do::Look(Look::Wrap)).check(look.wraps))
        .item(own("Line Numbers", "", Do::Look(Look::Numbers)).check(look.numbers))
        .item(MenuItem::submenu("Text Size", sizes))
        .item(MenuItem::submenu("Background", grounds));
    if let Some(window) = around {
        menu = menu
            .separator()
            .item(
                outer("Move Tab to New Window", "", Around::ToNewWindow)
                    .enabled(window.has_several_tabs),
            )
            .item(outer("Close Tab", "Ctrl+W", Around::CloseTab))
            .item(outer("Close Window", "Ctrl+Shift+W", Around::CloseWindow));
    }
    menu
}

/// What a key means for the document that is seen.
pub(crate) fn key(key: Key, held: Modifiers) -> Option<Do> {
    match key {
        Key::Escape => Some(Do::Find(Finding::Close)),
        Key::F(3) if held.alt => Some(Do::Carets(Carets::All)),
        Key::F(3) if held.shift => Some(Do::Find(Finding::Previous)),
        Key::F(3) => Some(Do::Find(Finding::Next)),
        Key::F(10) => Some(Do::Menu),
        Key::Down if held.alt => Some(Do::Change(Which::Next)),
        Key::Up if held.alt => Some(Do::Change(Which::Last)),
        Key::Backspace if held.alt => Some(Do::PutBack),
        Key::Enter if held.alt => Some(Do::AltEnter),

        Key::Char(sign) if held.ctrl && !held.alt && !held.logo => {
            match (sign.to_ascii_lowercase(), held.shift) {
                ('s', false) => Some(Do::Save),
                ('s', true) => Some(Do::SaveAs),
                ('f' | 'h', false) => Some(Do::OpenFind),
                ('g', false) => Some(Do::GoToLine),
                ('d', false) => Some(Do::Carets(Carets::Next)),
                // Xfce opens its application finder with Alt+F3.
                ('d', true) => Some(Do::Carets(Carets::All)),
                ('k', false) => Some(Do::Carets(Carets::Chord)),
                ('l', true) => Some(Do::Carets(Carets::Lines)),
                ('u', false) => Some(Do::Carets(Carets::Back)),
                ('+' | '=', _) => Some(Do::Look(Look::Larger)),
                ('-' | '_', _) => Some(Do::Look(Look::Smaller)),
                ('0', false) => Some(Do::Look(Look::AsLargeAsOthers)),
                _ => None,
            }
        }
        Key::Char(_)
        | Key::Tab
        | Key::Enter
        | Key::Backspace
        | Key::Delete
        | Key::Left
        | Key::Right
        | Key::Up
        | Key::Down
        | Key::Home
        | Key::End
        | Key::PageUp
        | Key::PageDown
        | Key::Menu
        | Key::F(_) => None,
    }
}

/// What the notice's button does.
pub(crate) fn act(file: &File, button: usize) -> Option<Act> {
    file.notice()?.show().1.get(button).map(|(_, act)| *act)
}

pub(crate) fn go_to(
    ui: &mut Ui<Message>,
    editor: Id<Editor<Message>>,
    place: Place,
) -> Result<(), UiError> {
    let text = ui.view(editor)?.shared().copy();
    // Of the last line, if there are fewer.
    let line = text.line(place.line.get().saturating_sub(1));
    let within = Place { line: NonZeroUsize::MIN, ..place };
    let byte = line.start.saturating_add(within.byte_in(&text.part(line)));
    ui.update_view(editor, |editor| editor.select(byte..byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_a_long_old_text_the_start_is_shown() {
        assert_eq!(start_of("a\n\nb"), ("a\n\nb", 0));
        assert_eq!(start_of(""), ("", 0));
        let long = "ab\n".repeat(MOST_LINES + 10);
        let (start, more) = start_of(long.trim_end());
        assert_eq!((start.lines().count(), more), (MOST_LINES, 10));
        // Not even one line.
        let wide = "x".repeat(MOST_BYTES + 1);
        assert_eq!(start_of(&format!("a\n{wide}\nb")), ("a", 2));
        assert_eq!(start_of(&wide), ("", 1));
    }

    #[test]
    fn alone_the_menu_is_the_documents_and_has_nothing_of_a_window() {
        let look = Remembered::default();
        let labels = |around| format!("{:?}", menu(FileId::new(), (true, true), &look, around));
        let alone = labels(None);
        let own = Window { has_several_tabs: true, has_unsaved: true };
        let whole = labels(Some(own));
        for label in [
            "Save",
            "Save As",
            "Reload",
            "Find",
            "Go to Line",
            "Wrap",
            "Line Numbers",
            "Background",
        ] {
            assert!(alone.contains(label) && whole.contains(label), "{label}");
        }
        for label in ["New", "Open", "Save All", "Tab", "Window"] {
            assert!(!alone.contains(label) && whole.contains(label), "{label}: {alone}");
        }
    }
}
