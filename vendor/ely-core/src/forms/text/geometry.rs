use std::ops::Range;

use gpui::{Bounds, Pixels, Point, point};

use super::{TextInput, element::selection_rects};

impl TextInput {
    /// The field's box in the window, from the last layout.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.layout.as_ref().map(|layout| layout.bounds)
    }

    /// The caret's box in window coordinates, once laid out.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds_for(self.cursor())
    }

    /// An offset's box in the window, from the last layout; later offsets clamp to its end.
    pub fn bounds_for(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let laid = layout
            .lines
            .last()
            .map_or(0, |(start, line)| start + line.len());
        let at = self.position_for(self.display_offset(offset).min(laid))?;
        Some(Bounds::new(
            layout.bounds.origin + at - self.scroll,
            gpui::size(Pixels::ZERO, layout.line_height),
        ))
    }

    /// A range's boxes in the window, a line each, from the last layout; later offsets clamp to its end.
    pub fn bounds_for_range(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let Some(layout) = self.layout.as_ref() else {
            return Vec::new();
        };
        if layout.placeholder {
            return Vec::new();
        }
        let laid = layout
            .lines
            .last()
            .map_or(0, |(start, line)| start + line.len());
        let (start, end) = (
            self.display_offset(range.start).min(laid),
            self.display_offset(range.end).min(laid),
        );
        selection_rects(
            &layout.lines,
            start,
            end,
            layout.line_height,
            layout.bounds.size.width,
        )
        .into_iter()
        .map(|rect| Bounds::new(rect.origin + layout.bounds.origin - self.scroll, rect.size))
        .collect()
    }

    /// Top-left of a display offset, relative to the text's origin.
    pub(crate) fn position_for(&self, display: usize) -> Option<Point<Pixels>> {
        if self.caret_after_wrap
            && display == self.display_offset(self.cursor())
            && let Some(position) = self.wrapped_start(display)
        {
            return Some(position);
        }
        let layout = self.layout.as_ref()?;
        if layout.placeholder {
            return Some(Point::default());
        }
        let mut top = Pixels::ZERO;
        for (start, line) in layout.lines.iter() {
            if display <= start + line.len() {
                let at = line.position_for_index(display - start, layout.line_height)?;
                return Some(gpui::point(at.x, at.y + top));
            }
            top += line.size(layout.line_height).height;
        }
        None
    }

    /// Keeps a newly placed caret on the continuation row at a soft-wrap boundary.
    #[doc(hidden)]
    pub fn prefer_caret_after_wrap(&mut self) {
        self.caret_after_wrap = true;
    }

    /// A wrap shares one byte between two rows, so remember which row was pressed.
    pub(super) fn follow_pointer_row(&mut self, position: Point<Pixels>) {
        let display = self.display_offset(self.cursor());
        self.caret_after_wrap = self.layout.as_ref().is_some_and(|layout| {
            self.wrapped_start(display)
                .is_some_and(|start| position.y >= layout.bounds.top() + start.y - self.scroll.y)
        });
    }

    fn wrapped_start(&self, display: usize) -> Option<Point<Pixels>> {
        let layout = self.layout.as_ref().filter(|layout| !layout.placeholder)?;
        let mut top = Pixels::ZERO;
        for (start, line) in layout.lines.iter() {
            if display <= start + line.len() {
                let at = display.checked_sub(*start)?;
                let row = line.wrap_boundaries().iter().position(|boundary| {
                    line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index == at
                })?;
                return Some(point(Pixels::ZERO, top + layout.line_height * (row + 1)));
            }
            top += line.size(layout.line_height).height;
        }
        None
    }

    /// The content offset nearest a window position.
    #[doc(hidden)]
    pub fn offset_for_point(&self, point: Point<Pixels>) -> usize {
        self.hit_for_point(point).0
    }

    /// The nearest byte and whether the pointer was inside the row's text.
    pub(super) fn hit_for_point(&self, point: Point<Pixels>) -> (usize, bool) {
        let Some(layout) = self.layout.as_ref() else {
            return (0, false);
        };
        if layout.placeholder {
            return (0, false);
        }
        let local = point - layout.bounds.origin + self.scroll;
        if local.y < Pixels::ZERO {
            return (0, false);
        }
        let mut top = Pixels::ZERO;
        for (start, line) in layout.lines.iter() {
            let height = line.size(layout.line_height).height;
            if local.y < top + height {
                let inside = gpui::point(local.x, local.y - top);
                let hit = line.closest_index_for_position(inside, layout.line_height);
                let (Ok(index) | Err(index)) = hit;
                return (
                    self.content_offset(start + index.min(line.len())),
                    hit.is_ok(),
                );
            }
            top += height;
        }
        (self.text.len(), false)
    }
}
