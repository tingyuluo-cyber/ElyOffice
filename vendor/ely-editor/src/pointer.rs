use gpui::{Context, MouseDownEvent, MouseMoveEvent, Pixels, Window};

use super::{cursor::Selection, layout::Row, measure::Measured, state::CodeEditor};
use crate::theme::ActiveTheme as _;

pub(crate) struct RowHit {
    pub at: usize,
    line: usize,
    on_text: bool,
}

impl CodeEditor {
    /// Resolves a horizontal position on the row that received the event.
    pub(crate) fn hit_on_row(
        &self,
        row: usize,
        x: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<RowHit> {
        let Row::Line(line) = *self.frame.rows.get(row)? else {
            return None;
        };
        if self.metrics.advance <= Pixels::ZERO || line >= self.buffer.lines() {
            return None;
        }
        let (range, shown) = self.segment_shown(row, line, cx);
        let measured = Measured::new(
            &shown,
            cx.theme().mono_family.clone(),
            self.metrics.size,
            self.metrics.advance,
            window,
        );
        let x = x - self.metrics.left;
        let on_text = x >= Pixels::ZERO && x < measured.width();
        let at = if x < Pixels::ZERO {
            range.start
        } else if !on_text {
            range.end
        } else {
            let text = &self.buffer.text()[range.clone()];
            let column = shown.back(text, measured.column(x));
            range.start
                + text
                    .char_indices()
                    .nth(column)
                    .map_or(text.len(), |(at, _)| at)
        };
        Some(RowHit { at, line, on_text })
    }

    /// A press on a line: one caret, a word on a double press, the line on a triple; Shift extends, Alt adds a caret.
    pub(crate) fn press(
        &mut self,
        row: Option<usize>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let RowHit { line, at, on_text } = match row {
            Some(row) => {
                let Some(hit) = self.hit_on_row(row, event.position.x, window, cx) else {
                    return;
                };
                hit
            }
            None => RowHit {
                line: self.buffer.lines() - 1,
                at: self.buffer.len(),
                on_text: false,
            },
        };
        let chosen = match (event.click_count, on_text) {
            (2, true) => {
                let word = self.buffer.word_at(at);
                vec![Selection {
                    anchor: word.start,
                    head: word.end,
                    goal: None,
                }]
            }
            (3.., true) => {
                let range = self.buffer.line_range(line);
                vec![Selection {
                    anchor: range.start,
                    head: self.buffer.next(range.end),
                    goal: None,
                }]
            }
            _ if event.modifiers.shift => {
                let mut all = self.selections.clone();
                let primary = all.last_mut().expect("an editor keeps a cursor");
                primary.head = at;
                primary.goal = None;
                all
            }
            _ if event.modifiers.alt => {
                let mut all = self.selections.clone();
                all.push(Selection::caret(at));
                all
            }
            _ => {
                self.dragging = true;
                vec![Selection::caret(at)]
            }
        };
        self.set_selections(chosen, cx);
        if self.primary().head == at {
            self.set_upstream_at(at, row);
        }
    }

    /// A right press keeps a selection it lands in.
    pub(crate) fn secondary_press(
        &mut self,
        row: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let Some(RowHit { at, .. }) = self.hit_on_row(row, event.position.x, window, cx) else {
            return;
        };
        let held = (self.selections.iter()).any(|selection| {
            let range = selection.range();
            !range.is_empty() && (range.start..=range.end).contains(&at)
        });
        if !held {
            self.set_selections(vec![Selection::caret(at)], cx);
            self.set_upstream_at(at, Some(row));
        }
    }

    /// A drag over a line stretches the primary selection to where the pointer is.
    pub(crate) fn drag(
        &mut self,
        row: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging || !event.dragging() {
            return;
        }
        let Some(RowHit { at, .. }) = self.hit_on_row(row, event.position.x, window, cx) else {
            return;
        };
        let mut all = self.selections.clone();
        let primary = all.last_mut().expect("an editor keeps a cursor");
        if primary.head == at {
            let upstream = self.upstream_at(at, row);
            if self.upstream.contains(&(self.buffer.stamp(), at)) != upstream.is_some() {
                self.set_upstream_at(at, Some(row));
                cx.notify();
            }
            return;
        }
        primary.head = at;
        primary.goal = None;
        self.set_selections(all, cx);
        self.set_upstream_at(at, Some(row));
    }
}
