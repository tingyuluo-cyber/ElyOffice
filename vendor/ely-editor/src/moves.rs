use gpui::{Context, MouseDownEvent, Pixels, Point, ScrollStrategy, Window};

use super::{
    cursor::{Motion, Selection, merged, moved},
    layout::{Row, hidden, rows},
    state::CodeEditor,
    syntax::folds,
};

impl CodeEditor {
    /// Leaves half of the viewport scrollable beyond the last line.
    pub fn set_scroll_past_end(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.options.scroll_past_end != on {
            self.options.scroll_past_end = on;
            self.reveal_edit = false;
            cx.notify();
        }
    }

    /// Reveals an edited caret using the current wrapped rows, including its lower margin.
    pub(crate) fn reveal_after_edit(&mut self) {
        if !std::mem::take(&mut self.reveal_edit)
            || self.options.typewriter
            || self.frame.line <= Pixels::ZERO
        {
            return;
        }
        let row = self.primary_row();
        let line = self.frame.line;
        let top = self.scroll_handle().offset().y;
        if line * row + top < Pixels::ZERO {
            self.scroll.scroll_to_item(row, ScrollStrategy::Top);
        } else {
            let margin = 2.min((self.metrics.height / line / 4.0) as usize);
            self.scroll
                .scroll_to_item_with_offset(row, ScrollStrategy::Bottom, margin);
        }
    }

    /// The part of the source viewport below the last drawn row.
    pub(crate) fn end_space(&self, at: Point<Pixels>) -> bool {
        let handle = self.scroll_handle();
        if !self.options.scroll_past_end || !handle.bounds().contains(&at) {
            return false;
        }
        let end = self.frame.rows.len() - self.pad;
        self.painted_row_at(at.y).is_some_and(|row| row >= end)
    }

    pub(crate) fn press_end_space(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.end_space(event.position) {
            self.press(None, event, window, cx);
        }
    }

    /// Routes clicks in the writing view's margins to the row at that height.
    #[doc(hidden)]
    pub fn press_beside(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.scroll_handle().bounds();
        if view.contains(&event.position)
            || event.position.y < view.top()
            || event.position.y >= view.bottom()
        {
            return;
        }
        let Some(row) = self.painted_row_at(event.position.y) else {
            return;
        };
        if matches!(self.frame.rows.get(row), Some(Row::Line(_))) {
            self.press(Some(row), event, window, cx);
        } else if self.options.scroll_past_end && row >= self.frame.rows.len() - self.pad {
            self.press(None, event, window, cx);
        }
    }

    /// Moves every cursor. Up and down step over folded lines.
    pub(crate) fn motion(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let hide = hidden(self.buffer.lines(), &folds(&self.buffer), &self.folded);
        let vertical = matches!(motion, Motion::Up | Motion::Down | Motion::Page(_));
        let mut upstream = std::collections::BTreeSet::new();
        let moved: Vec<Selection> = self
            .selections
            .iter()
            .map(|selection| {
                if let Some((next, end)) = self.wrapped_motion(*selection, motion, extend) {
                    if end {
                        upstream.insert((self.buffer.stamp(), next.head));
                    }
                    return next;
                }
                let mut next = moved(&self.buffer, *selection, motion, extend);
                while vertical && hide[self.buffer.line_of(next.head)] {
                    let again = moved(&self.buffer, next, motion, extend);
                    if again.head == next.head {
                        break;
                    }
                    next = again;
                }
                next
            })
            .collect();
        let up = matches!(
            motion,
            Motion::Up | Motion::Start | Motion::LineStart | Motion::WordLeft | Motion::Left
        ) || matches!(motion, Motion::Page(lines) if lines < 0);
        self.set_selections(moved, cx);
        self.upstream = upstream;
        self.reveal(!up, cx);
    }

    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        let all = 0..self.buffer.len();
        self.select([all], cx);
    }

    /// A new cursor a line above or below the primary one, at its column.
    pub(crate) fn add_cursor(&mut self, below: bool, cx: &mut Context<Self>) {
        let primary = self.primary();
        let motion = if below { Motion::Down } else { Motion::Up };
        let next = moved(&self.buffer, Selection::caret(primary.head), motion, false);
        if next.head == primary.head {
            return;
        }
        let mut all = self.selections.clone();
        all.push(Selection { goal: None, ..next });
        self.set_selections(all, cx);
        self.reveal(below, cx);
    }

    /// Selects the word at the primary cursor, then each next place its text appears.
    pub(crate) fn select_next(&mut self, cx: &mut Context<Self>) {
        let primary = self.primary();
        if primary.is_empty() {
            let word = self.buffer.word_at(primary.head);
            let mut all = self.selections.clone();
            all.pop();
            all.push(Selection {
                anchor: word.start,
                head: word.end,
                goal: None,
            });
            return self.set_selections(all, cx);
        }
        let needle = self.buffer.text()[primary.range()].to_string();
        let text = self.buffer.text();
        let found = text[primary.range().end..]
            .find(&needle)
            .map(|at| primary.range().end + at)
            .or_else(|| text.find(&needle));
        let Some(start) = found else {
            return;
        };
        let range = start..start + needle.len();
        if self
            .selections
            .iter()
            .any(|selection| selection.range() == range)
        {
            return;
        }
        let mut all = self.selections.clone();
        all.push(Selection {
            anchor: range.start,
            head: range.end,
            goal: None,
        });
        self.set_selections(all, cx);
        self.reveal(true, cx);
    }

    /// Escape: one cursor again, where the primary one was, and no ghost text.
    pub(crate) fn single_cursor(&mut self, cx: &mut Context<Self>) {
        let primary = self.primary();
        self.marks.ghost = None;
        self.set_selections(vec![Selection::caret(primary.head)], cx);
    }

    /// Folds the block that opens on a line, or opens it again; cursors inside move to its header.
    pub(crate) fn toggle_fold(&mut self, line: usize, cx: &mut Context<Self>) {
        if !self.folded.remove(&line) {
            let Some((_, end)) = folds(&self.buffer)
                .into_iter()
                .find(|(header, _)| *header == line)
            else {
                return;
            };
            let header_end = self.buffer.line_range(line).end;
            let kept: Vec<Selection> = self
                .selections
                .iter()
                .map(|selection| {
                    if (line + 1..=end).contains(&self.buffer.line_of(selection.head)) {
                        Selection::caret(header_end)
                    } else {
                        *selection
                    }
                })
                .collect();
            self.selections = merged(kept);
            self.folded.insert(line);
        }
        log::info!("code editor: folded {:?}", self.folded);
        cx.notify();
    }

    /// Opens every fold that hides a cursor.
    pub(crate) fn unfold_cursors(&mut self) {
        if self.folded.is_empty() {
            return;
        }
        let folds = folds(&self.buffer);
        let lines: Vec<usize> = self
            .selections
            .iter()
            .map(|selection| self.buffer.line_of(selection.head))
            .collect();
        self.folded.retain(|header| {
            let end = folds
                .iter()
                .find(|(start, _)| start == header)
                .map(|(_, end)| *end);
            end.is_some_and(|end| !lines.iter().any(|line| (header + 1..=end).contains(line)))
        });
    }

    /// The row the primary cursor draws on, or the fold header above it when a fold hides it.
    pub(crate) fn primary_row(&self) -> usize {
        if self.frame.stamp == self.buffer.stamp()
            && let Some(row) = self.caret_row(self.primary().head)
        {
            return row;
        }
        let line = self.buffer.line_of(self.primary().head);
        let hide = hidden(self.buffer.lines(), &folds(&self.buffer), &self.folded);
        rows(&self.buffer, &hide, &self.marks)
            .iter()
            .rposition(|row| matches!(row, Row::Line(shown) if *shown <= line))
            .unwrap_or(0)
            + self.pad
    }

    /// Scrolls the primary cursor into view: from below when moving down, from above when moving up.
    pub(crate) fn reveal(&mut self, down: bool, cx: &mut Context<Self>) {
        let strategy = if down {
            ScrollStrategy::Bottom
        } else {
            ScrollStrategy::Top
        };
        self.scroll.scroll_to_item(self.primary_row(), strategy);
        cx.notify();
    }
}
