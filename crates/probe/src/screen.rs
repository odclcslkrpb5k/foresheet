//! The screen as the X server has it, and a key pressed as by a user.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    ImageFormat, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MapState, PropMode, WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::{Failure, wait_for};

/// The part of a window that is compared, from its top left: menus and the first lines, which every editor has there. A larger one
/// takes longer to fetch, and the clock is as coarse as that.
const PART: (u16, u16) = (700, 400);

/// How deep a window that has the keyboard may be within another: those of toolkits, and what a window manager puts around.
const DEPTH: usize = 4;

/// Of a thousand pixels, how many may differ and it is still the same: a caret that blinks is some 40 of 280,000.
const PER_THOUSAND: usize = 2;

/// `x`, as X11 numbers the signs on keys.
const X_KEY: u32 = 0x78;

/// A part of the screen, four bytes for a pixel.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Picture(Vec<u8>);

impl Picture {
    /// Whether it is the same but for a caret.
    pub(crate) fn is_like(&self, other: &Self) -> bool {
        if self.0.len() != other.0.len() {
            return false;
        }
        let (own, others) = (self.0.as_chunks::<4>().0, other.0.as_chunks::<4>().0);
        let differ = own.iter().zip(others).filter(|(a, b)| a != b).count();
        differ.saturating_mul(1000) <= own.len().saturating_mul(PER_THOUSAND)
    }
}

/// What a request gives, or nothing where its window went meanwhile.
macro_rules! asked {
    ($request:expr) => {
        match $request?.reply() {
            Ok(reply) => reply,
            Err(x11rb::errors::ReplyError::X11Error(_)) => return Ok(None),
            Err(why) => return Err(why.into()),
        }
    };
}

pub(crate) struct Screen {
    x: RustConnection,
    root: u32,
    size: (u16, u16),
    x_code: u8,
    title_atom: u32,
    /// Those that were made since it was last asked to forget them.
    new: RefCell<Vec<u32>>,
}

impl Screen {
    pub(crate) fn new() -> Result<Self, Failure> {
        let (x, number) = x11rb::connect(None)?;
        let setup = x.setup();
        let screen = setup.roots.get(number).ok_or("the display has no such screen")?;
        let (root, size) = (screen.root, (screen.width_in_pixels, screen.height_in_pixels));
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = x.get_keyboard_mapping(first, last.saturating_sub(first))?.reply()?;
        let mut rows = map.keysyms.chunks(usize::from(map.keysyms_per_keycode).max(1));
        let at = rows.position(|row| row.first() == Some(&X_KEY)).ok_or("no key types an x")?;
        let x_code = first.saturating_add(u8::try_from(at)?);
        // The server tells of each window that is made. Looking for a new one among all of a desktop took longer than what is measured: with
        // 300 others there, 60 ms more.
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        x.change_window_attributes(root, &hears)?.check()?;
        let title_atom = x.intern_atom(false, b"_NET_WM_NAME")?.reply()?.atom;
        Ok(Self { x, root, size, x_code, title_atom, new: RefCell::default() })
    }

    /// Hears what windows were made.
    fn listen(&self) -> Result<(), Failure> {
        while let Some(event) = self.x.poll_for_event()? {
            if let Event::CreateNotify(made) = event {
                self.new.borrow_mut().push(made.window);
            }
        }
        Ok(())
    }

    /// What is there by now is no window of the program that is started next.
    pub(crate) fn forget_windows(&self) -> Result<(), Failure> {
        self.x.sync_now()?;
        self.listen()?;
        self.new.borrow_mut().clear();
        Ok(())
    }

    /// The new window on the screen that has this in its title.
    pub(crate) fn window(&self, title: &str) -> Result<Option<u32>, Failure> {
        self.listen()?;
        for &window in self.new.borrow().iter() {
            if self.has_title(window, self.title_atom, title)? == Some(true) {
                return Ok(Some(window));
            }
        }
        Ok(None)
    }

    fn has_title(&self, window: u32, name: u32, title: &str) -> Result<Option<bool>, Failure> {
        for name in [name, u32::from(AtomEnum::WM_NAME)] {
            // In units of four bytes: far longer than a title.
            let found = asked!(self.x.get_property(false, window, name, AtomEnum::ANY, 0, 1024));
            if String::from_utf8_lossy(&found.value).contains(title) {
                let shown = asked!(self.x.get_window_attributes(window)).map_state;
                // A window manager's frame can have the title too. The application's own is that which says its class.
                let class = AtomEnum::WM_CLASS;
                let class = asked!(self.x.get_property(false, window, class, AtomEnum::ANY, 0, 1));
                return Ok(Some(shown == MapState::VIEWABLE && !class.value.is_empty()));
            }
        }
        Ok(Some(false))
    }

    /// What is seen where the window is, after a compositor too.
    pub(crate) fn picture(&self, window: u32) -> Result<Option<Picture>, Failure> {
        let size = asked!(self.x.get_geometry(window));
        let at = asked!(self.x.translate_coordinates(window, self.root, 0, 0));
        let (left, top) = (at.dst_x.max(0), at.dst_y.max(0));
        let room = |all: u16, from: i16| all.saturating_sub(from.unsigned_abs());
        let width = size.width.min(PART.0).min(room(self.size.0, left));
        let height = size.height.min(PART.1).min(room(self.size.1, top));
        let format = ImageFormat::Z_PIXMAP;
        let image = asked!(self.x.get_image(format, self.root, left, top, width, height, u32::MAX));
        Ok(Some(Picture(image.data)))
    }

    /// Whether what is typed goes to the window, or to one within it.
    pub(crate) fn has_keyboard(&self, window: u32) -> Result<bool, Failure> {
        let mut at = self.x.get_input_focus()?.reply()?.focus;
        for _ in 0..DEPTH {
            if at == window {
                return Ok(true);
            }
            // 0 and 1 are X11's for no window, and for whichever the pointer is in.
            if at <= 1 || at == self.root {
                return Ok(false);
            }
            at = self.x.query_tree(at)?.reply()?.parent;
        }
        Ok(false)
    }

    pub(crate) fn type_x(&self) -> Result<(), Failure> {
        for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
            self.x.xtest_fake_input(kind, self.x_code, 0, self.root, 0, 0, 0)?;
        }
        Ok(self.x.sync_now()?)
    }

    /// Puts up a window with nothing in it, waits until it is on the screen, and takes it away.
    pub(crate) fn bare_window(&self) -> Result<Duration, Failure> {
        // As large as Foresheet's.
        const SIZE: (u16, u16) = (900, 650);
        let (x, window) = (&self.x, self.x.generate_id()?);
        let look = CreateWindowAux::new().background_pixel(0);
        let start = Instant::now();
        let class = WindowClass::INPUT_OUTPUT;
        x.create_window(0, window, self.root, 0, 0, SIZE.0, SIZE.1, 0, class, 0, &look)?;
        for (name, value) in [(AtomEnum::WM_NAME, "bare"), (AtomEnum::WM_CLASS, "bare\0bare\0")] {
            x.change_property8(
                PropMode::REPLACE,
                window,
                name,
                AtomEnum::STRING,
                value.as_bytes(),
            )?;
        }
        x.map_window(window)?;
        let there = wait_for("a bare window", || {
            let state = x.get_window_attributes(window)?.reply()?.map_state;
            Ok((state == MapState::VIEWABLE).then(|| start.elapsed()))
        })?;
        x.destroy_window(window)?;
        self.x.sync_now()?;
        Ok(there)
    }

    /// Ends whichever program has the window.
    pub(crate) fn end_owner(&self, window: u32) -> Result<(), Failure> {
        self.x.kill_client(window)?;
        Ok(self.x.sync_now()?)
    }
}

/// Waits until the server has done what it was asked.
trait SyncNow {
    fn sync_now(&self) -> Result<(), x11rb::errors::ReplyError>;
}

impl SyncNow for RustConnection {
    fn sync_now(&self) -> Result<(), x11rb::errors::ReplyError> {
        self.get_input_focus()?.reply().map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_makes_no_other_picture_and_a_line_does() {
        let picture = |changed: usize| {
            let mut bytes = vec![0_u8; 400_000];
            bytes[..changed * 4].fill(255);
            Picture(bytes)
        };
        assert!(picture(0).is_like(&picture(0)));
        assert!(picture(200).is_like(&picture(0)));
        assert!(!picture(201).is_like(&picture(0)));
        assert!(!picture(0).is_like(&Picture(vec![0; 4])));
    }
}
