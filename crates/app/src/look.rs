//! The colours of texts. The user chooses what is behind them, and all else is made to be read on that: letters, what is code, and marks.

use foresheet_changes::Change;
use foresheet_colors::Class;
use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{Color, LineMark, Theme};

/// What a menu offers to have behind a text, besides the toolkit's own and any other.
pub(crate) const BACKGROUNDS: [(&str, Color); 6] = [
    ("White", Color::rgb(0xff, 0xff, 0xff)),
    ("Paper", Color::rgb(0xf7, 0xf1, 0xe3)),
    ("Light Grey", Color::rgb(0xe4, 0xe4, 0xe4)),
    ("Slate", Color::rgb(0x2b, 0x30, 0x3b)),
    ("Dark", Color::rgb(0x1e, 0x1e, 0x1e)),
    ("Black", Color::rgb(0x00, 0x00, 0x00)),
];

/// The two ends of brightness, to which a colour is moved until it can be read.
const BLACK: Color = Color::rgb(0, 0, 0);
/// See `BLACK`.
const WHITE: Color = Color::rgb(0xff, 0xff, 0xff);
/// Letters on a dark ground. All white is hard on the eyes there.
const PALE: Color = Color::rgb(0xe6, 0xe6, 0xe6);

/// The contrast that small letters need to be read, and shapes to be seen: WCAG 2, level AA.
const FOR_LETTERS: f64 = 4.5;
/// See `FOR_LETTERS`.
const FOR_SHAPES: f64 = 3.0;

/// How bright a colour is to the eye, from 0 to 1, as WCAG has it.
fn brightness(color: Color) -> f64 {
    let (r, g, b) = color.parts();
    let linear = |part: u8| {
        let part = f64::from(part) / 255.0;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// From 1, for the same, to 21.
fn contrast(one: Color, other: Color) -> f64 {
    let (one, other) = (brightness(one), brightness(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn is_dark(color: Color) -> bool {
    contrast(color, WHITE) > contrast(color, BLACK)
}

/// The nearest to a colour that has this contrast to what is behind it, or as much as there can be.
fn readable(color: Color, behind: Color, least: f64) -> Color {
    let end = if is_dark(behind) { WHITE } else { BLACK };
    let mut steps = (0..=u8::MAX).step_by(15).map(|alpha| end.over(color, alpha));
    steps.find(|color| contrast(*color, behind) >= least).unwrap_or(end)
}

/// The look of a window whose texts have this behind them. The rest of the window is as in all programs.
pub(crate) fn theme(background: Option<Color>) -> Theme {
    let Some(view) = background else { return CLASSIC };
    let text = if is_dark(view) { PALE } else { BLACK };
    let text = readable(text, view, FOR_LETTERS);
    let mut own = CLASSIC;
    (own.view, own.text_on_view) = (view, text);
    // What is selected has a ground of its own, which has to be seen on this one.
    if contrast(own.selected, view) < 1.5 {
        (own.selected, own.text_on_selected) = (text, view);
    }
    // The toolkit has so much of this behind a text that is shown between two lines.
    let behind = |trough: Color| trough.over(view, 0x60);
    let mut shades = (0..=u8::MAX).step_by(15).map(|alpha| view.over(CLASSIC.trough, alpha));
    own.trough = shades.find(|shade| contrast(behind(*shade), text) >= FOR_LETTERS).unwrap_or(view);
    own
}

/// The colour of each kind of thing in a program's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inks {
    comment: Color,
    keyword: Color,
    string: Color,
    escape: Color,
    constant: Color,
    function: Color,
    kind: Color,
    tag: Color,
    inserted: Color,
    deleted: Color,
}

/// On a light ground, and on a dark one.
const LIGHT: Inks = Inks {
    comment: Color::rgb(0x5f, 0x65, 0x6d),
    keyword: Color::rgb(0xb0, 0x00, 0x4b),
    string: Color::rgb(0x1a, 0x66, 0x1f),
    escape: Color::rgb(0x8a, 0x4b, 0x00),
    constant: Color::rgb(0x00, 0x4f, 0xb0),
    function: Color::rgb(0x5e, 0x2c, 0xb0),
    kind: Color::rgb(0x8f, 0x33, 0x00),
    tag: Color::rgb(0x00, 0x60, 0x6b),
    inserted: Color::rgb(0x1a, 0x66, 0x1f),
    deleted: Color::rgb(0xb0, 0x00, 0x20),
};
/// See `LIGHT`.
const DARK: Inks = Inks {
    comment: Color::rgb(0x8f, 0x98, 0xa3),
    keyword: Color::rgb(0xff, 0x7f, 0xa8),
    string: Color::rgb(0x9a, 0xdb, 0x8a),
    escape: Color::rgb(0xe8, 0xc0, 0x68),
    constant: Color::rgb(0x7c, 0xbc, 0xff),
    function: Color::rgb(0xca, 0xaa, 0xff),
    kind: Color::rgb(0xff, 0xb5, 0x78),
    tag: Color::rgb(0x6c, 0xd6, 0xdc),
    inserted: Color::rgb(0x9a, 0xdb, 0x8a),
    deleted: Color::rgb(0xff, 0x8a, 0x8a),
};

impl Inks {
    pub(crate) fn on(theme: &Theme) -> Self {
        let own = if is_dark(theme.view) { DARK } else { LIGHT };
        let ink = |color| readable(color, theme.view, FOR_LETTERS);
        Self {
            comment: ink(own.comment),
            keyword: ink(own.keyword),
            string: ink(own.string),
            escape: ink(own.escape),
            constant: ink(own.constant),
            function: ink(own.function),
            kind: ink(own.kind),
            tag: ink(own.tag),
            inserted: ink(own.inserted),
            deleted: ink(own.deleted),
        }
    }

    pub(crate) const fn of(&self, class: Class) -> Color {
        match class {
            Class::Comment => self.comment,
            Class::Keyword => self.keyword,
            Class::String => self.string,
            Class::Escape => self.escape,
            Class::Constant => self.constant,
            Class::Function => self.function,
            Class::Type => self.kind,
            Class::Tag => self.tag,
            Class::Inserted => self.inserted,
            Class::Deleted => self.deleted,
        }
    }
}

/// What is behind the words of an old text that are others now. As much red as leaves them to be read.
pub(crate) fn gone(theme: &Theme) -> Color {
    let red = if is_dark(theme.view) { DARK.deleted } else { LIGHT.deleted };
    let mut shades = (0x18..=0x70).rev().step_by(8).map(|alpha| red.over(theme.view, alpha));
    let is_readable = |color: &Color| contrast(theme.text_on_view, *color) >= FOR_LETTERS;
    shades.find(is_readable).unwrap_or(theme.view)
}

/// The mark of a change: a bar for lines that are new, a hollow one for others in the place of old ones, a wedge where some are gone.
pub(crate) fn mark(change: &Change, theme: &Theme) -> LineMark {
    // The theme's blue, red and green, which are far enough apart for a chart.
    let [blue, red, green, ..] = theme.series;
    let is_changed = !change.old.is_empty() && !change.new.is_empty();
    let color = if is_changed {
        blue
    } else if change.old.is_empty() {
        green
    } else {
        red
    };
    let color = readable(color, theme.view, FOR_SHAPES);
    LineMark { lines: change.new.clone(), color, is_hollow: is_changed }
}

/// A colour as people write it: `#1e1e1e`, `1e1e1e` or `#fff`.
pub(crate) fn read_color(text: &str) -> Option<Color> {
    let text = text.trim();
    let digits: Option<Vec<u8>> = text
        .strip_prefix('#')
        .unwrap_or(text)
        .chars()
        .map(|sign| u8::try_from(sign.to_digit(16)?).ok())
        .collect();
    let digits = digits?;
    let two = |high: usize, low: usize| {
        let (high, low) = (digits.get(high)?, digits.get(low)?);
        Some(high.saturating_mul(16).saturating_add(*low))
    };
    match digits.len() {
        3 => Some(Color::rgb(two(0, 0)?, two(1, 1)?, two(2, 2)?)),
        6 => Some(Color::rgb(two(0, 1)?, two(2, 3)?, two(4, 5)?)),
        _ => None,
    }
}

pub(crate) fn write_color(color: Color) -> String {
    let (r, g, b) = color.parts();
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_any_ground_all_can_be_read() {
        let grounds = (0..=255_u8).step_by(17).flat_map(|r| {
            let blues = move |g| (0..=255).step_by(51).map(move |b| Color::rgb(r, g, b));
            (0..=255).step_by(17).flat_map(blues)
        });
        for ground in grounds.map(Some).chain([None]) {
            let theme = theme(ground);
            let inks = Inks::on(&theme);
            // WCAG's numbers, and not our constants: those could be wrong.
            assert!(contrast(theme.text_on_view, theme.view) >= 4.5, "{ground:?}");
            assert!(contrast(gone(&theme), theme.text_on_view) >= 4.5);
            // The toolkit's own shade behind such a text.
            let block = theme.trough.over(theme.view, 0x60);
            assert!(contrast(block, theme.text_on_view) >= 4.5, "{ground:?}");
            for class in [
                Class::Comment,
                Class::Keyword,
                Class::String,
                Class::Escape,
                Class::Constant,
                Class::Function,
                Class::Type,
                Class::Tag,
                Class::Inserted,
                Class::Deleted,
            ] {
                assert!(contrast(inks.of(class), theme.view) >= 4.5, "{class:?} {ground:?}");
            }
            for change in [
                Change { old: 0..1, new: 0..1 },
                Change { old: 0..0, new: 0..1 },
                Change { old: 0..1, new: 0..0 },
            ] {
                assert!(contrast(mark(&change, &theme).color, theme.view) >= 3.0);
            }
            assert!(contrast(theme.selected, theme.view) >= 1.5, "{ground:?}");
            assert!(contrast(theme.selected, theme.text_on_selected) >= 4.5, "{ground:?}");
        }
    }

    #[test]
    fn colours_are_read_as_people_write_them() {
        let dark = Color::rgb(0x1e, 0x2f, 0x30);
        for text in ["#1e2f30", "1E2F30", " #1e2f30 "] {
            assert_eq!(read_color(text), Some(dark));
        }
        assert_eq!(read_color("#fa0"), Some(Color::rgb(0xff, 0xaa, 0)));
        assert_eq!(read_color(&write_color(dark)), Some(dark));
        for text in ["", "#", "#12", "#12345", "red", "#12345\u{e9}"] {
            assert_eq!(read_color(text), None, "{text}");
        }
    }
}
