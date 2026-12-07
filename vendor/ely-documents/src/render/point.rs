use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Div, InteractiveElement, IntoElement as _, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Point, TextLayout, Window, div,
};

use super::{Draw, table::CellAt};
use crate::tree::Inline;

/// Where a press fell, as the drawing knows it.
pub(crate) enum Place {
    /// A drawn byte, read back through its text's sources.
    Text(Rc<Inline>, usize),
    /// A source byte.
    At(usize),
    /// Drawn byte `at` of `text`, its lines written from `from`.
    Lines {
        text: Rc<str>,
        from: usize,
        at: usize,
    },
    /// A table cell, pressed past its text.
    Cell(CellAt),
    /// Somewhere the block holds no byte for.
    Block,
}

/// A press on drawn content.
pub(crate) struct Pointed {
    pub place: Place,
    pub after_wrap: bool,
    pub link: Option<String>,
    pub image: Option<String>,
    /// The code's text, pressed in a code block.
    pub code: Option<Rc<str>>,
    pub table: bool,
}

impl Pointed {
    /// A press past any drawn text.
    pub(crate) fn block() -> Self {
        Self::at(Place::Block)
    }

    fn at(place: Place) -> Self {
        Self {
            place,
            after_wrap: false,
            link: None,
            image: None,
            code: None,
            table: false,
        }
    }
}

/// Takes a press's button and what it fell on.
pub(crate) type OnPoint = Rc<dyn Fn(Pointed, Point<Pixels>, MouseButton, &mut Window, &mut App)>;

type Locate = Rc<dyn Fn(Point<Pixels>, MouseButton) -> Pointed>;

struct TextTarget {
    bounds: Box<dyn Fn() -> Option<Bounds<Pixels>>>,
    locate: Locate,
    table: bool,
}

/// The painted text that can receive a click in a block's padding or gaps.
#[derive(Clone)]
pub(crate) struct BlockPointer {
    on_point: OnPoint,
    targets: Rc<RefCell<Vec<TextTarget>>>,
}

impl BlockPointer {
    pub(crate) fn new(on_point: OnPoint) -> Self {
        Self {
            on_point,
            targets: Rc::default(),
        }
    }

    fn nearest(&self, position: Point<Pixels>) -> Option<Pointed> {
        let targets = self.targets.borrow();
        let target = targets
            .iter()
            .filter_map(|target| {
                let bounds = (target.bounds)()?;
                (bounds.size.height > Pixels::ZERO)
                    .then_some((text_distance(bounds, position), target))
            })
            .min_by_key(|(distance, _)| *distance)?
            .1;
        let mut pointed = (target.locate)(position, MouseButton::Left);
        pointed.table = target.table;
        Some(pointed)
    }

    pub(crate) fn press_gap(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(pointed) = self.nearest(position) else {
            return false;
        };
        (self.on_point)(pointed, position, MouseButton::Left, window, cx);
        true
    }
}

/// The nearest row takes precedence over horizontal distance to text.
pub(crate) fn text_distance(
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
) -> (Pixels, bool, Pixels) {
    let vertical = (bounds.top() - position.y)
        .max(position.y - bounds.bottom())
        .max(Pixels::ZERO);
    let outside = position.y < bounds.top() || position.y >= bounds.bottom();
    let horizontal = (bounds.left() - position.x)
        .max(position.x - bounds.right())
        .max(Pixels::ZERO);
    (vertical, outside, horizontal)
}

#[derive(Default)]
pub(super) struct TextHit {
    pub at: usize,
    pub after_wrap: bool,
}

/// Editing uses the nearest insertion point. A context menu uses the glyph under the pointer.
pub(super) fn text_hit(
    layout: &TextLayout,
    position: Point<Pixels>,
    button: MouseButton,
) -> TextHit {
    let hit = match button {
        MouseButton::Left => layout.closest_index_for_position(position),
        _ => layout.index_for_position(position),
    };
    let at = hit.unwrap_or_else(|near| near);
    let after_wrap = button == MouseButton::Left
        && layout
            .position_for_index(at)
            .is_some_and(|caret| position.y >= caret.y + layout.line_height());
    TextHit { at, after_wrap }
}

/// `element` hands its left and right presses to `on_point`.
fn pointable(
    element: AnyElement,
    pointer: Option<&BlockPointer>,
    table: bool,
    point: impl Fn(&MouseDownEvent) -> Pointed + 'static,
) -> AnyElement {
    match pointer {
        Some(_) => pressed(div().child(element), pointer, table, point).into_any_element(),
        None => element,
    }
}

/// `element` itself takes the presses `pointable` hands on.
fn pressed<E: InteractiveElement>(
    element: E,
    pointer: Option<&BlockPointer>,
    table: bool,
    point: impl Fn(&MouseDownEvent) -> Pointed + 'static,
) -> E {
    let Some(on_point) = pointer.map(|pointer| pointer.on_point.clone()) else {
        return element;
    };
    let point = Rc::new(point);
    let press = move |button: MouseButton| {
        let (on_point, point) = (on_point.clone(), point.clone());
        move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            // Cmd or Ctrl leaves the press to a link.
            if button == MouseButton::Left && event.modifiers.secondary(cx) {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            let mut pointed = point(event);
            pointed.table |= table;
            on_point(pointed, event.position, button, window, cx);
        }
    };
    element
        .on_mouse_down(MouseButton::Left, press(MouseButton::Left))
        .on_mouse_down(MouseButton::Right, press(MouseButton::Right))
}

fn point_text_target(
    element: AnyElement,
    pointer: Option<&BlockPointer>,
    table: bool,
    bounds: impl Fn() -> Option<Bounds<Pixels>> + 'static,
    locate: impl Fn(Point<Pixels>, MouseButton) -> Pointed + 'static,
) -> AnyElement {
    let Some(pointer) = pointer else {
        return element;
    };
    let locate: Locate = Rc::new(locate);
    pointer.targets.borrow_mut().push(TextTarget {
        bounds: Box::new(bounds),
        locate: locate.clone(),
        table,
    });
    pointable(element, Some(pointer), table, move |event| {
        locate(event.position, event.button)
    })
}

/// Drawn `text`, its lines written from source byte `from`.
pub(crate) fn point_lines(
    element: AnyElement,
    layout: TextLayout,
    text: &str,
    from: usize,
    pointer: Option<&BlockPointer>,
    (table, code): (bool, bool),
) -> AnyElement {
    let text: Rc<str> = Rc::from(text);
    let bounds = layout.clone();
    point_text_target(
        element,
        pointer,
        table,
        move || bounds.laid_out_bounds(),
        move |position, button| {
            let TextHit { at, after_wrap } = text_hit(&layout, position, button);
            Pointed {
                after_wrap,
                code: code.then(|| text.clone()),
                ..Pointed::at(Place::Lines {
                    text: text.clone(),
                    from,
                    at,
                })
            }
        },
    )
}

impl Draw<'_> {
    fn pointable(
        &self,
        element: AnyElement,
        point: impl Fn(&MouseDownEvent) -> Pointed + 'static,
    ) -> AnyElement {
        pointable(element, self.hooks.pointer, self.table.get(), point)
    }

    /// A table cell taking its presses, past its text too.
    pub(super) fn pressed_cell(&self, cell: Div, at: CellAt) -> Div {
        pressed(cell, self.hooks.pointer, true, move |_| {
            Pointed::at(Place::Cell(at))
        })
    }

    /// Drawn `inline`; a press finds its byte through `at`.
    pub(super) fn point_text(
        &self,
        element: AnyElement,
        bounds: impl Fn() -> Option<Bounds<Pixels>> + 'static,
        hit: impl Fn(Point<Pixels>, MouseButton) -> TextHit + 'static,
        inline: &Inline,
    ) -> AnyElement {
        if self.hooks.pointer.is_none() {
            return element;
        }
        let inline = Rc::new(inline.clone());
        point_text_target(
            element,
            self.hooks.pointer,
            self.table.get(),
            bounds,
            move |position, button| {
                let TextHit { at, after_wrap } = hit(position, button);
                let link = inline.links.iter().find(|(range, _)| range.contains(&at));
                Pointed {
                    after_wrap,
                    link: link.map(|(_, url)| url.clone()),
                    ..Pointed::at(Place::Text(inline.clone(), at))
                }
            },
        )
    }

    /// A code block; its lines start at source byte `from`.
    pub(crate) fn point_code(
        &self,
        element: AnyElement,
        layout: Option<TextLayout>,
        text: &str,
        from: usize,
    ) -> AnyElement {
        let table = self.table.get();
        match layout {
            Some(layout) => point_lines(
                element,
                layout,
                text,
                from,
                self.hooks.pointer,
                (table, true),
            ),
            None => {
                let text: Rc<str> = Rc::from(text);
                self.pointable(element, move |_| Pointed {
                    code: Some(text.clone()),
                    ..Pointed::block()
                })
            }
        }
    }

    /// A picture written at source byte `at`.
    pub(super) fn point_image(
        &self,
        element: AnyElement,
        at: usize,
        url: &str,
        link: &Option<String>,
    ) -> AnyElement {
        let (url, link) = (url.to_string(), link.clone());
        self.pointable(element, move |_| Pointed {
            image: Some(url.clone()),
            link: link.clone(),
            ..Pointed::at(Place::At(at))
        })
    }
}
