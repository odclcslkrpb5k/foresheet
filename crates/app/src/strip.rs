//! Narrow strips beside a text with marks for what has changed: one follows the lines that are in sight, the other shows the whole text. A bar is for
//! lines that are new, a hollow one for lines that are others, and a wedge for where some are gone: the shapes tell too, and not the colours alone.
//!
//! The toolkit's editor is to have such marks itself (docs/toolkit-needs.md, 8). Until then the first strip is right to the pixel where lines are not wrapped, and
//! near where they are.

use std::sync::Arc;

use foresheet_changes::Change;
use paranoid_ui::{
    Context, Family, LinePoint, Measure, MouseButton, Painter, Point, Pointer, Rect, Response,
    RichText, Size, TextFace, Theme, View, ViewEvent,
};

use crate::changed::at;
use crate::file::FileId;
use crate::pane::{Do, Which};
use crate::program::Message;

/// How wide a strip is, and the marks in it.
pub(crate) const WIDTH: i32 = 10;
const MARK: i32 = 6;

/// How high a mark is at least, to be seen and hit, and a wedge always.
const LEAST: i32 = 4;
const WEDGE: i32 = 9;

/// What the toolkit's editor leaves free above its first line.
const ABOVE: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    InSight,
    Whole,
}

pub(crate) struct Strip {
    file: FileId,
    shows: Shows,
    changes: Arc<[Change]>,
    lines: usize,
    in_sight: (LinePoint, LinePoint),
    wraps: bool,
    size: Size,
    line_height: i32,
}

/// Lines as a measure. No text has so many that an `f64` could not tell them apart.
fn number(lines: usize) -> f64 {
    u32::try_from(lines).unwrap_or(u32::MAX).into()
}

fn place(point: LinePoint) -> f64 {
    number(point.line) + f64::from(point.fraction)
}

/// The nearest pixel.
fn pixel(y: f64) -> i32 {
    // Far more than a screen has, and what is beyond is not drawn anyway.
    let y = y.clamp(-100_000.0, 100_000.0).round();
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "a whole number within bounds"
    )]
    let y = y as i32;
    y
}

impl Strip {
    pub(crate) fn new(file: FileId, shows: Shows) -> Self {
        let start = LinePoint { line: 0, fraction: 0.0 };
        Self {
            file,
            shows,
            changes: Arc::default(),
            lines: 1,
            in_sight: (start, start),
            wraps: false,
            size: Size::default(),
            line_height: 1,
        }
    }

    pub(crate) fn set(
        &mut self,
        changes: Arc<[Change]>,
        lines: usize,
        wraps: bool,
    ) -> Response<Message> {
        if self.changes == changes && self.lines == lines && self.wraps == wraps {
            return Response::none();
        }
        (self.changes, self.lines, self.wraps) = (changes, lines, wraps);
        Response::none().redraw()
    }

    /// Follows the text.
    pub(crate) fn look(&mut self, in_sight: (LinePoint, LinePoint)) -> Response<Message> {
        if self.shows == Shows::Whole || self.in_sight == in_sight {
            return Response::none();
        }
        self.in_sight = in_sight;
        Response::none().redraw()
    }

    /// Where a line begins.
    fn y(&self, line: usize) -> i32 {
        let height = f64::from(self.size.h());
        if self.shows == Shows::Whole {
            return pixel(number(line) / number(self.lines.max(1)) * height);
        }
        let (first, last) = (place(self.in_sight.0), place(self.in_sight.1));
        let is_end = self.in_sight.1.line.saturating_add(1) >= self.lines;
        if self.wraps && !is_end && last > first {
            return pixel((number(line) - first) / (last - first) * height);
        }
        let above = if first > 0.0 { 0.0 } else { ABOVE };
        pixel((number(line) - first) * f64::from(self.line_height) + above)
    }

    fn rect(&self, change: &Change) -> Rect {
        let lines = &change.new;
        let (top, bottom) = (self.y(lines.start), self.y(lines.end));
        let least = if lines.is_empty() { WEDGE } else { LEAST };
        let height = bottom.saturating_sub(top).max(least);
        // A wedge stands between two lines.
        let top = if lines.is_empty() { top.saturating_sub(height.div_euclid(2)) } else { top };
        // The last one of a whole text is seen whole.
        let most = self.size.h().saturating_sub(height).max(0);
        let top = if self.shows == Shows::Whole { top.clamp(0, most) } else { top };
        Rect::new(self.size.w().saturating_sub(MARK).div_euclid(2), top, MARK, height)
    }

    /// Those that can be in sight.
    fn seen(&self) -> impl Iterator<Item = (usize, &Change)> {
        let (first, last) = match self.shows {
            Shows::Whole => (0, usize::MAX),
            Shows::InSight => (self.in_sight.0.line, self.in_sight.1.line.saturating_add(1)),
        };
        let from = self.changes.partition_point(|change| at(change).end < first);
        let seen = self.changes.iter().enumerate().skip(from);
        seen.take_while(move |(_, change)| change.new.start <= last)
    }

    /// The change that is meant by a point: in the whole text the nearest.
    fn hit(&self, at: Point) -> Option<usize> {
        let far = |rect: Rect| {
            rect.y().saturating_sub(at.y).max(at.y.saturating_sub(rect.bottom())).max(0)
        };
        let near = self.seen().map(|(number, change)| (far(self.rect(change)), number)).min()?;
        (near.0 <= LEAST || self.shows == Shows::Whole).then_some(near.1)
    }
}

impl View<Message> for Strip {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        self.size = cx.size;
        let face = TextFace {
            family: Family::Mono,
            bold: false,
            italic: false,
            size: text.typefaces().size(),
        };
        let line = text.lay_out(&RichText::new("0", face, cx.theme.text), None);
        self.line_height = line.size().h().max(1);
        Response::none()
    }

    fn width(&mut self, _theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        WIDTH
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        let ViewEvent::Pressed { at, button: MouseButton::Left, .. } = event else {
            // The keyboard is the text's, and the strip never has it.
            return Response::unused();
        };
        self.hit(at).map_or_else(Response::none, |change| {
            Response::none().message(Message::Do(self.file, Do::Change(Which::Number(change))))
        })
    }

    fn pointer(&self, at: Point) -> Pointer {
        if self.hit(at).is_some() { Pointer::Link } else { Pointer::Arrow }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        // The theme's blue, red and green, which are far enough apart for a chart.
        let [blue, red, green, ..] = cx.theme.series;
        for (_, change) in self.seen() {
            let rect = self.rect(change);
            if change.old.is_empty() {
                painter.fill(rect, green);
            } else if change.new.is_empty() {
                for row in 0..rect.h() {
                    // Widest in the middle, its point to the text.
                    let from_edge = row.min(rect.h().saturating_sub(row).saturating_sub(1));
                    let width = from_edge.saturating_add(2).min(rect.w());
                    painter.fill(Rect::new(rect.x(), rect.y().saturating_add(row), width, 1), red);
                }
            } else {
                painter.fill(rect, blue);
                let inside =
                    |from: i32, room: i32| (from.saturating_add(2), room.saturating_sub(4));
                let ((x, w), (y, h)) = (inside(rect.x(), rect.w()), inside(rect.y(), rect.h()));
                if h > 0 {
                    painter.fill(Rect::new(x, y, w, h), cx.theme.view);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(shows: Shows, height: i32, lines: usize, changes: Vec<Change>) -> Strip {
        let size = Size::new(WIDTH, height);
        Strip {
            size,
            line_height: 10,
            lines,
            changes: changes.into(),
            ..Strip::new(FileId::new(), shows)
        }
    }

    #[test]
    fn marks_are_at_their_lines() {
        let changes = vec![Change { old: 0..0, new: 2..4 }, Change { old: 3..5, new: 8..8 }];
        let mut own = strip(Shows::InSight, 100, 50, changes.clone());
        let rect = |own: &Strip, at: usize| own.rect(&own.changes[at]);
        // Four pixels are free above the first line.
        assert_eq!((rect(&own, 0).y(), rect(&own, 0).h()), (24, 20));
        assert_eq!((rect(&own, 1).y(), rect(&own, 1).h()), (80, 9), "between two lines");
        own.in_sight =
            (LinePoint { line: 3, fraction: 0.5 }, LinePoint { line: 13, fraction: 0.5 });
        assert_eq!((rect(&own, 0).y(), rect(&own, 0).h()), (-15, 20));
        assert_eq!(own.seen().count(), 2);
        assert_eq!(own.hit(Point::new(5, 2)), Some(0));
        assert_eq!(own.hit(Point::new(5, 25)), None);
        own.in_sight =
            (LinePoint { line: 20, fraction: 0.0 }, LinePoint { line: 30, fraction: 0.0 });
        assert_eq!(own.seen().count(), 0);

        let whole = strip(Shows::Whole, 100, 50, changes);
        assert_eq!((rect(&whole, 0).y(), rect(&whole, 0).h()), (4, 4));
        assert_eq!(whole.hit(Point::new(5, 99)), Some(1), "the nearest");
        // A change at the very end is seen.
        let end = strip(Shows::Whole, 100, 50, vec![Change { old: 1..2, new: 50..50 }]);
        assert_eq!(rect(&end, 0).bottom(), 100);
    }
}
