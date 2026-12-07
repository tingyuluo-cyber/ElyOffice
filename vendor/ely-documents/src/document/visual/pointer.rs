use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Focusable as _, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div,
};

use super::{MarkdownDocument, open_text};
use crate::{
    document::{Open, edit::Landing, parse::Block},
    i18n,
    primitives::FocusRing as _,
    render::{BlockPointer, Pointed, text_distance},
    theme::ActiveTheme as _,
};

pub(super) type Press = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// Blocks from the same frame as the viewport's mouse listeners.
#[derive(Clone, Default)]
pub(super) struct PaintedBlocks(Rc<RefCell<Vec<PaintedBlock>>>);

struct PaintedBlock {
    bounds: Bounds<Pixels>,
    press: Press,
}

impl PaintedBlocks {
    pub(super) fn before_list(&self) -> impl IntoElement + use<> {
        let blocks = self.clone();
        canvas(
            move |_, _, _| blocks.0.borrow_mut().clear(),
            |_, _, _, _| {},
        )
        .absolute()
    }

    pub(super) fn track<E: ParentElement + Styled>(&self, element: E, press: Press) -> E {
        let blocks = self.clone();
        element.relative().child(
            canvas(
                move |bounds, _, _| {
                    blocks.0.borrow_mut().push(PaintedBlock {
                        bounds,
                        press: press.clone(),
                    })
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    pub(super) fn press_nearest(&self, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        let press = self
            .0
            .borrow()
            .iter()
            .filter(|block| block.bounds.size.height > Pixels::ZERO)
            .min_by_key(|block| text_distance(block.bounds, event.position))
            .map(|block| block.press.clone());
        if let Some(press) = press {
            press(event, window, cx);
        }
    }
}

impl MarkdownDocument {
    pub(super) fn press_end_space(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.modifiers.secondary(cx) {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        if let Some(open) = self.open.as_ref().filter(|open| open.append) {
            open.input.update(cx, |input, cx| {
                let end = input.text().len();
                input.select(end..end, cx);
                window.focus(&input.focus_handle(cx), cx);
            });
        } else {
            self.open(None, Landing::End, true, window, cx);
        }
    }

    /// The open block in its closed frame, size and weight.
    pub(super) fn field(
        &self,
        open: &Open,
        block: Option<&Block>,
        painted: &PaintedBlocks,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let point = Self::point_in_open(cx);
        // A field over several blocks takes no block's look.
        let kind = (block.filter(|block| block.range == open.range))
            .map(|block| (block.kind, block.nodes.is_some()));
        let text = open_text(kind, self.look.scale, cx.theme());
        let input = open.input.clone();
        let press: Press = Rc::new(cx.listener(
            move |document, event: &MouseDownEvent, window, cx| {
                if input
                    .read(cx)
                    .bounds()
                    .is_some_and(|bounds| !bounds.contains(&event.position))
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    input.update(cx, |input, cx| input.press_at(event, window, cx));
                }
                document.pressed_open(event.position);
            },
        ));
        let click = press.clone();
        let field = div()
            .debug_selector(|| "markdown-open".to_string())
            .on_mouse_down(MouseButton::Right, point)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                click(event, window, cx)
            })
            .px_3()
            .py_1()
            .border_1()
            .border_color(gpui::transparent_black())
            .child(text.child(open.input.clone()));
        painted.track(field, press).into_any_element()
    }

    /// A right press in the open field points there.
    pub(super) fn point_in_open(
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(|document, event: &MouseDownEvent, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            document.point_open(Some(event.position), cx);
        })
    }

    /// `element` opens block `ix`; a right press points.
    pub(super) fn pressable(
        &self,
        element: Stateful<Div>,
        ix: Option<usize>,
        pointer: Option<BlockPointer>,
        painted: &PaintedBlocks,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = cx.theme().colors.hover.opacity(0.5);
        let name: SharedString = match ix.and_then(|ix| self.parsed.blocks.get(ix)) {
            Some(block) => self.parsed.text[block.range.clone()]
                .trim()
                .to_string()
                .into(),
            None => i18n::text(cx, "documents.append", &[]),
        };
        let end = cx.listener(move |document, event: &MouseDownEvent, window, cx| {
            document.open(ix, Landing::End, true, window, cx);
            document.pressed_open(event.position);
        });
        let press: Press = Rc::new(move |event, window, cx| {
            if event.modifiers.secondary(cx) {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            if !pointer
                .as_ref()
                .is_some_and(|pointer| pointer.press_gap(event.position, window, cx))
            {
                end(event, window, cx);
            }
        });
        let click = press.clone();
        painted
            .track(element, press)
            .role(Role::Button)
            .aria_label(name)
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_ring(cx)
            .cursor_text()
            .hover(move |element| element.bg(hover))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                click(event, window, cx)
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |document, _: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    document.point(ix, None, Pointed::block(), window, cx);
                }),
            )
            .on_click(
                cx.listener(move |document, event: &ClickEvent, window, cx| {
                    if event.is_keyboard() {
                        document.open(ix, Landing::End, true, window, cx);
                    }
                }),
            )
    }
}
