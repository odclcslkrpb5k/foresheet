//! A document as it is seen: its text, what it has to say, its search, and the line at the bottom with the menu. All that belongs to it and nothing
//! that belongs to the window around it, so that it can be shown in another program's window and be the same there (docs/plan.md, section 9).

use std::sync::Arc;

use foresheet_changes::Change;
use foresheet_instance::Place;
use paranoid_ui::{
    Button, Column, Container, Editor, EditorPlace, EditorText, Family, FindBar, Finding, Icon, Id,
    Key, Label, LineEnds, Menu, MenuItem, Modifiers, Panel, Row, Size, Ui, UiError,
};

use crate::changed::describe;
use crate::file::{Act, File, FileId};
use crate::program::Message;
use crate::remembered::Remembered;
use crate::strip::{self, Shows, Strip};

/// The least room for the old text of a change: some six lines.
const OLD: Size = Size::new(200, 110);

/// Which of the changes since the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    /// After the caret, and before it.
    Next,
    Last,
    /// The one at the caret, or the next, with its old text.
    Here,
    /// By its number, with its old text.
    Number(usize),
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
    Wrap,
    Numbers,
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
    /// Holds the editor alone, so that another can take its place.
    room: Id<Column>,
    wraps: bool,
    notice: Id<Panel>,
    said: Id<Label>,
    buttons: [Id<Button<Message>>; 2],
    find: FindBar<Message>,
    menu: Id<Button<Message>>,
    place: Id<Label>,
    git: Id<Label>,
    encoding: Id<Label>,
    /// What has changed, beside what is in sight and for the whole text.
    strips: [Id<Strip>; 2],
    old: Old,
    /// The change whose old text is shown, by its number.
    pub(crate) shown: Option<usize>,
}

/// The old text of a change, below the text.
struct Old {
    panel: Id<Column>,
    about: Id<Label>,
    text: EditorText,
    view: Id<Editor<Message>>,
}

impl Old {
    fn new(ui: &mut Ui<Message>, parent: Id<impl Container>, id: FileId) -> Result<Self, UiError> {
        let does = |what| Message::Do(id, what);
        let panel = ui.add(parent, Column::new())?;
        let row = ui.add(panel, Row::new())?;
        let about = ui.add_expanding(row, Label::new(""))?;
        let button = ui.add(row, Button::new("Put Back", does(Do::PutBack)).compact())?;
        ui.set_tip(button, "The old text in the place of the new (Alt+Backspace)")?;
        for (icon, tip, what) in [
            (Icon::Back, "The change before (Alt+Up)", Do::Change(Which::Last)),
            (Icon::Forward, "The next change (Alt+Down)", Do::Change(Which::Next)),
            (Icon::Cross, "Close (Escape)", Do::HideChange),
        ] {
            let button = ui.add(row, Button::new("", does(what)).icon(icon).compact())?;
            ui.set_tip(button, tip)?;
        }
        let text = EditorText::default();
        let view = Editor::showing(&text).family(Family::Mono).without_wrapping().read_only();
        let view = ui.add_view(panel, view, OLD)?;
        ui.set_visible(panel, false)?;
        Ok(Self { panel, about, text, view })
    }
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
        let beside = ui.add_expanding(parent, Row::new().spacing(0))?;
        let strip = |ui: &mut Ui<Message>, shows| {
            let strip = ui.add_view(beside, Strip::new(id, shows), Size::new(strip::WIDTH, 0))?;
            ui.limit_width(strip, strip::WIDTH)?;
            Ok(strip)
        };
        let in_sight = strip(ui, Shows::InSight)?;
        let room = ui.add_expanding(beside, Column::new())?;
        let editor = add_editor(ui, room, file, look, at)?;
        let strips = [in_sight, strip(ui, Shows::Whole)?];
        let old = Old::new(ui, parent, id)?;
        let find = FindBar::add(ui, parent, |what| does(Do::Find(what)))?;
        let row = ui.add(parent, Row::new())?;
        let menu = ui.add(row, Button::new("", does(Do::Menu)).icon(Icon::Menu).compact())?;
        ui.set_tip(menu, "Menu (F10)")?;
        let place = ui.add_expanding(row, Label::new(""))?;
        let git = ui.add(row, Label::new("").dim())?;
        let encoding = ui.add(row, Label::new(""))?;
        let buttons = [first, second];
        let shown = None;
        Ok(Self {
            file: id,
            editor,
            room,
            wraps: look.wraps,
            notice,
            said,
            buttons,
            find,
            menu,
            place,
            git,
            encoding,
            strips,
            old,
            shown,
        })
    }

    /// Shows the text in another way, at the same place.
    pub(crate) fn set_look(
        &mut self,
        ui: &mut Ui<Message>,
        file: &File,
        look: &Remembered,
    ) -> Result<(), UiError> {
        let at = ui.view(self.editor)?.place();
        ui.remove(self.editor)?;
        self.editor = add_editor(ui, self.room, file, look, Some(at))?;
        self.wraps = look.wraps;
        self.tell(ui, file)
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
        ui.set_text(self.encoding, &format!("{}   {ends}", file.encoding()))?;
        ui.set_text(self.git, &file.changed.say())?;
        let (changes, lines) = (file.changed.changes(), file.text.copy().lines());
        for strip in self.strips {
            ui.update_view(strip, |strip| strip.set(Arc::clone(&changes), lines, self.wraps))?;
        }
        self.follow(ui)?;
        self.tell_place(ui, file)
    }

    /// The strip beside the text goes where that is. To be asked after each frame, as there are many ways to scroll, and it costs nothing.
    pub(crate) fn follow(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let in_sight = ui.view(self.editor)?.in_sight();
        let [strip, _] = self.strips;
        ui.update_view(strip, |strip| strip.look(in_sight))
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
        self.shown = Some(number);
        let many = changes.len();
        let about = format!("{} of {many}: {}", number.saturating_add(1), describe(change));
        ui.set_text(self.old.about, &about)?;
        self.old.text.set(&file.changed.old(change));
        ui.set_visible(self.old.view, !change.old.is_empty())?;
        ui.set_visible(self.old.panel, true)
    }

    /// The changes were worked out again: says which one is shown, without going there.
    pub(crate) fn tell_old(&mut self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        let Some(number) = self.shown else { return Ok(()) };
        let changes = file.changed.changes();
        let old = self.old.text.copy().to_string();
        // Others may have come before it.
        let is_it = |change: &Change| file.changed.old(change) == old;
        let same = changes.get(number).is_some_and(is_it).then_some(number);
        let Some(number) = same.or_else(|| changes.iter().position(is_it)) else {
            return self.hide_change(ui);
        };
        self.shown = Some(number);
        let about = changes.get(number).map(describe).unwrap_or_default();
        let about = format!("{} of {}: {about}", number.saturating_add(1), changes.len());
        ui.set_text(self.old.about, &about)
    }

    pub(crate) fn hide_change(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        self.shown = None;
        ui.set_visible(self.old.panel, false)
    }

    pub(crate) fn tell_place(&self, ui: &mut Ui<Message>, file: &File) -> Result<(), UiError> {
        if file.has_long_line {
            return ui.set_text(self.place, "");
        }
        let (line, column) = ui.view(self.editor)?.line_and_column();
        let (line, column) = (line.saturating_add(1), column.saturating_add(1));
        ui.set_text(self.place, &format!("Line {line}, column {column}"))
    }

    pub(crate) fn open_find(&self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        self.find.open(ui, self.editor)
    }

    pub(crate) fn find(&self, ui: &mut Ui<Message>, what: Finding) -> Result<(), UiError> {
        match what {
            Finding::Close => {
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

    /// Opens the menu above its button. `around` says what the window can do, or nothing if it is another program's.
    pub(crate) fn open_menu(
        &self,
        ui: &mut Ui<Message>,
        file: &File,
        look: &Remembered,
        around: Option<Window>,
    ) -> Result<(), UiError> {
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

fn add_editor(
    ui: &mut Ui<Message>,
    room: Id<Column>,
    file: &File,
    look: &Remembered,
    at: Option<EditorPlace>,
) -> Result<Id<Editor<Message>>, UiError> {
    let id = file.id;
    let mut editor = Editor::showing(&file.text)
        .family(Family::Mono)
        .keeps_indent()
        .max_bytes(crate::file::MOST)
        .on_change(move || Message::Do(id, Do::Edited))
        .on_move(move || Message::Do(id, Do::Moved));
    if look.numbers {
        editor = editor.line_numbers();
    }
    if !look.wraps {
        editor = editor.without_wrapping();
    }
    if let Some(at) = at {
        editor = editor.at(at);
    }
    ui.add_view(room, editor, Size::new(200, 100))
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
        .separator()
        .item(own("Next Change", "Alt+Down", Do::Change(Which::Next)).enabled(has_changes))
        .item(own("Previous Change", "Alt+Up", Do::Change(Which::Last)).enabled(has_changes))
        .item(own("Show Old Text", "Alt+Enter", Do::Change(Which::Here)).enabled(has_changes))
        .separator()
        .item(own("Wrap Lines", "", Do::Wrap).check(look.wraps))
        .item(own("Line Numbers", "", Do::Numbers).check(look.numbers));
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
        Key::F(3) if held.shift => Some(Do::Find(Finding::Previous)),
        Key::F(3) => Some(Do::Find(Finding::Next)),
        Key::F(10) => Some(Do::Menu),
        Key::Down if held.alt => Some(Do::Change(Which::Next)),
        Key::Up if held.alt => Some(Do::Change(Which::Last)),
        Key::Backspace if held.alt => Some(Do::PutBack),
        Key::Enter if held.alt => Some(Do::Change(Which::Here)),
        Key::Char(sign) if held.ctrl && !held.alt && !held.logo => {
            match (sign.to_ascii_lowercase(), held.shift) {
                ('s', false) => Some(Do::Save),
                ('s', true) => Some(Do::SaveAs),
                ('f' | 'h', false) => Some(Do::OpenFind),
                ('g', false) => Some(Do::GoToLine),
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
    let byte = place.byte_in(&ui.view(editor)?.text());
    ui.update_view(editor, |editor| editor.select(byte..byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alone_the_menu_is_the_documents_and_has_nothing_of_a_window() {
        let look = Remembered::default();
        let labels = |around| format!("{:?}", menu(FileId::new(), (true, true), &look, around));
        let alone = labels(None);
        let own = Window { has_several_tabs: true, has_unsaved: true };
        let whole = labels(Some(own));
        for label in ["Save", "Save As", "Reload", "Find", "Go to Line", "Wrap", "Line Numbers"] {
            assert!(alone.contains(label) && whole.contains(label), "{label}");
        }
        for label in ["New", "Open", "Save All", "Tab", "Window"] {
            assert!(!alone.contains(label) && whole.contains(label), "{label}: {alone}");
        }
    }
}
