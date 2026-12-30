//! A window: its tabs, what it has to say, and the line at the bottom.

use std::ffi::OsStr;
use std::path::Path;

use foresheet_instance::Place;
use paranoid_ui::{
    Button, Column, Editor, Family, FindBar, Finding, Id, Key, Label, LineEnds, Panel, Program,
    Size, TabBar, TabId, Ui, UiError, Window, WindowId,
};

use crate::file::{Act, File, FileId};
use crate::program::Message;

/// How large a window is when it opens.
const SIZE: Size = Size::new(900, 650);

/// The widgets of a window that stay while tabs come and go.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) bar: Id<TabBar<Message>>,
    pages: Id<Column>,
    notice: Id<Panel>,
    said: Id<Label>,
    buttons: [Id<Button<Message>>; 2],
    pub(crate) find: FindBar<Message>,
    place: Id<Label>,
    encoding: Id<Label>,
}

/// Where a file is shown.
#[derive(Clone, Copy)]
pub(crate) struct Tab {
    pub(crate) file: FileId,
    pub(crate) window: WindowId,
    pub(crate) id: TabId,
    page: Id<Column>,
    pub(crate) editor: Id<Editor<Message>>,
}

impl Frame {
    pub(crate) fn open(program: &mut Program<Message>) -> Result<(WindowId, Self), UiError> {
        let window = Window::new("Foresheet").size(SIZE);
        let window = window.on_close(Message::CloseWindow).on_closed(Message::WindowClosed);
        let opened = program.open(window, |ui| {
            ui.on_key(|key, held| match key {
                Key::Escape => Some(Message::Find(Finding::Close)),
                Key::F(3) if held.shift => Some(Message::Find(Finding::Previous)),
                Key::F(3) => Some(Message::Find(Finding::Next)),
                Key::Char(sign) if held.ctrl && !held.alt && !held.logo => match sign {
                    's' => Some(Message::Save),
                    'w' => Some(Message::CloseSelected),
                    'f' | 'h' => Some(Message::OpenFind),
                    _ => None,
                },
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
            });
            let root = ui.root();
            let bar = TabBar::new().hides_single().on_select(Message::Selected);
            let bar = bar.on_close(Message::CloseTab).on_move(|tab, _| Message::Selected(tab));
            let bar = ui.add(root, bar)?;
            let notice = ui.add(root, Panel::notice())?;
            let row = ui.add(notice, paranoid_ui::Row::new())?;
            let said = ui.add_expanding(row, Label::new("").shortened(200))?;
            let first = ui.add(row, Button::new("", Message::Act(0)).compact())?;
            let second = ui.add(row, Button::new("", Message::Act(1)).compact())?;
            ui.set_visible(notice, false)?;
            let pages = ui.add_expanding(root, Column::new())?;
            let find = FindBar::add(ui, root, Message::Find)?;
            let row = ui.add(root, paranoid_ui::Row::new())?;
            let place = ui.add_expanding(row, Label::new(""))?;
            let encoding = ui.add(row, Label::new(""))?;
            let buttons = [first, second];
            Ok(Self { bar, pages, notice, said, buttons, find, place, encoding })
        })?;
        // Only a window that follows a closed one does not open.
        opened.ok_or(UiError::Gone)
    }

    /// Adds a tab for a file.
    pub(crate) fn add(
        &self,
        ui: &mut Ui<Message>,
        window: WindowId,
        file: &File,
    ) -> Result<Tab, UiError> {
        let tab = ui.add_tab(self.bar, "")?;
        ui.set_tab_tip(self.bar, tab, file.path().display().to_string())?;
        let page = ui.add_expanding(self.pages, Column::new())?;
        ui.set_tab_page(self.bar, tab, page)?;
        let id = file.id;
        let editor = Editor::showing(&file.text)
            .family(Family::Mono)
            .line_numbers()
            .without_wrapping()
            .keeps_indent()
            .max_bytes(crate::file::MOST)
            .on_change(move || Message::Edited(id))
            .on_move(|| Message::Moved);
        let editor = ui.add_view(page, editor, Size::new(200, 100))?;
        Ok(Tab { file: id, window, id: tab, page, editor })
    }

    pub(crate) fn remove(&self, ui: &mut Ui<Message>, tab: &Tab) -> Result<(), UiError> {
        ui.remove_tab(self.bar, tab.id)?;
        ui.remove(tab.page)
    }

    /// Says what there is to say of a file: in its tab, and if that is the selected one in the title, the notice and the line at the bottom.
    pub(crate) fn tell(&self, ui: &mut Ui<Message>, tab: &Tab, file: &File) -> Result<(), UiError> {
        let mark = if file.is_unsaved() { "*" } else { "" };
        ui.set_tab_title(self.bar, tab.id, format!("{mark}{}", name(file.path())))?;
        if ui.selected_tab(self.bar)? != Some(tab.id) {
            return Ok(());
        }
        ui.set_title(format!("{mark}{}", file.path().display()));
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
        self.tell_place(ui, tab, file)
    }

    pub(crate) fn tell_place(
        &self,
        ui: &mut Ui<Message>,
        tab: &Tab,
        file: &File,
    ) -> Result<(), UiError> {
        if file.has_long_line {
            return ui.set_text(self.place, "");
        }
        let (line, column) = ui.view(tab.editor)?.line_and_column();
        let (line, column) = (line.saturating_add(1), column.saturating_add(1));
        ui.set_text(self.place, &format!("Line {line}, column {column}"))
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

/// What a tab is called.
pub(crate) fn name(path: &Path) -> String {
    path.file_name().unwrap_or(OsStr::new("?")).display().to_string()
}
