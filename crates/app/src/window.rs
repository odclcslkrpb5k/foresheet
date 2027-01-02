//! A window of our own: tabs, and a document in each. Another program's window has none of this, only documents.

use std::sync::Arc;

use paranoid_ui::{
    Accept, Column, EditorPlace, FrameNews, Id, Key, Label, Modifiers, Program, Size, TabBar,
    TabId, Ui, UiError, ViewAsked, Window, WindowId,
};

use crate::dropped;
use crate::file::File;
use crate::look::theme;
use crate::pane::{self, Around, Pane};
use crate::program::{Message, There};
use crate::remembered::Remembered;

/// How large a window is when it opens.
const SIZE: Size = Size::new(900, 650);

/// The widgets of a window that stay while tabs come and go.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) bar: Id<TabBar<Message>>,
    /// Says which large file is being read.
    /// The bar is in it alone. A bar shows itself again at each change of a tab, and this stays hidden.
    top: Id<Column>,
    reads: Id<Label>,
    pages: Id<Column>,
}

/// A document in a window.
pub(crate) struct Tab {
    pub(crate) window: WindowId,
    pub(crate) id: TabId,
    page: Id<Column>,
    pub(crate) pane: Pane,
}

impl Frame {
    /// Opens a window, or a view in that of the program that has asked for it.
    pub(crate) fn open(
        program: &mut Program<Message>,
        look: &Remembered,
        asked: Option<&ViewAsked>,
    ) -> Result<(WindowId, Self), UiError> {
        let window = Window::new("Foresheet").size(SIZE);
        let window = match asked {
            Some(asked) => window.in_host(asked),
            None => window,
        };
        let window =
            window.on_close(Message::Around(Around::CloseWindow)).on_closed(Message::WindowClosed);
        let window = window.on_focused(Message::Focused).on_moved(Message::There(There::Moved));
        let opened = program.open(window, |ui| {
            ui.set_theme(theme(look.background));
            ui.accept_drops_anywhere(Accept::first_of(&[dropped::FORMAT]), |got| {
                Message::Dropped(Arc::new(got))
            });
            ui.on_frame(|news| match news {
                FrameNews::Sent { .. } => Some(Message::Sent),
                FrameNews::Read { .. } => Some(Message::Shown),
            });
            ui.on_key(|pressed, held| {
                around(pressed, held)
                    .map(Message::Around)
                    .or_else(|| pane::key(pressed, held).map(Message::Key))
            });
            // There with one tab too, or none could be dropped on it.
            let bar = TabBar::new()
                .on_select(Message::Selected)
                .on_close(Message::CloseTab)
                .on_move(|tab, _| Message::Selected(tab))
                .on_leave(Message::TabOut)
                .on_arrive(Message::TabCame);
            let top = ui.add(ui.root(), Column::new())?;
            let bar = ui.add(top, bar)?;
            let reads = ui.add(ui.root(), Label::new(""))?;
            ui.set_visible(reads, false)?;
            let pages = ui.add_expanding(ui.root(), Column::new())?;
            let frame = Self { bar, top, reads, pages };
            frame.set_bare(ui, asked.is_some())?;
            Ok(frame)
        })?;
        // Only a window that follows a closed one does not open.
        opened.ok_or(UiError::Gone)
    }

    /// In another program's window there is a document and nothing around it. When that program is gone, this is a window like all others.
    pub(crate) fn set_bare(&self, ui: &mut Ui<Message>, is_bare: bool) -> Result<(), UiError> {
        ui.set_margin(if is_bare { 0 } else { ui.theme().panel_padding });
        ui.set_visible(self.top, !is_bare)
    }

    /// Adds a tab for a file, before the one of that number or at the end.
    pub(crate) fn add(
        &self,
        ui: &mut Ui<Message>,
        window: WindowId,
        file: &File,
        look: &Remembered,
        at: (usize, Option<EditorPlace>),
    ) -> Result<Tab, UiError> {
        let id = ui.insert_tab(self.bar, at.0, "")?;
        let room = ui.add_expanding(self.pages, Column::new())?;
        ui.set_tab_page(self.bar, id, room)?;
        let pane = Pane::new(ui, room, file, look, at.1)?;
        Ok(Tab { window, id, page: room, pane })
    }

    /// Says that something is being read, or no longer.
    pub(crate) fn reads(&self, ui: &mut Ui<Message>, what: Option<&str>) -> Result<(), UiError> {
        ui.set_text(self.reads, what.unwrap_or_default())?;
        ui.set_visible(self.reads, what.is_some())
    }

    pub(crate) fn remove(&self, ui: &mut Ui<Message>, tab: &Tab) -> Result<(), UiError> {
        ui.remove_tab(self.bar, tab.id)?;
        ui.remove(tab.page)
    }

    /// Says what there is to say of a file: in its tab, its pane, and if it is the one that is seen in the title.
    pub(crate) fn tell(&self, ui: &mut Ui<Message>, tab: &Tab, file: &File) -> Result<(), UiError> {
        let mark = if file.is_unsaved() { "*" } else { "" };
        ui.set_tab_title(self.bar, tab.id, format!("{mark}{}", file.name()))?;
        ui.set_tab_tip(self.bar, tab.id, file.whole_name())?;
        if ui.selected_tab(self.bar)? == Some(tab.id) {
            ui.set_title(format!("{mark}{}", file.whole_name()));
        }
        tab.pane.tell(ui, file)
    }
}

/// What a key means for the window.
fn around(key: Key, held: Modifiers) -> Option<Around> {
    let Key::Char(sign) = key else { return None };
    if !held.ctrl || held.alt || held.logo {
        return None;
    }
    match (sign.to_ascii_lowercase(), held.shift) {
        ('n', false) => Some(Around::New),
        ('n', true) => Some(Around::NewWindow),
        ('o', false) => Some(Around::Open),
        ('w', false) => Some(Around::CloseTab),
        ('w', true) => Some(Around::CloseWindow),
        _ => None,
    }
}
