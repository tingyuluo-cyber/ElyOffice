use gpui::{
    AnyElement, App, Axis, Context, Div, ExternalPaths, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, MouseButton, MouseDownEvent, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, StyledText, Window, actions, canvas, div, list,
    prelude::FluentBuilder as _, relative,
};

use super::MarkdownDocument;
use crate::{
    forms::{self, Down, SelectDown, SelectUp, Up},
    i18n,
    layout::{ScrollSource, Scrollbar},
    theme::{ActiveTheme, Radius, TextSize, Theme},
    {
        MarkdownMode, TargetBlock,
        render::{
            BlockPointer, HEAVY, Hooks, LINE, OpenCell, draw_nodes, heading_step, point_lines,
        },
    },
};

mod blocks;
mod pointer;

use pointer::{PaintedBlocks, Press};

actions!(
    markdown_document,
    [
        Undo, Redo, Indent, Outdent, Paste, LeaveNext, LeavePrev, SoftBreak
    ]
);

const CONTEXT: &str = "MarkdownDocument";

/// How far a faded block recedes.
const FADED: f32 = 0.35;

/// The open block's text box: its closed font and panel.
pub(super) fn open_text(kind: Option<(TargetBlock, bool)>, scale: f32, theme: &Theme) -> Div {
    let colors = &theme.colors;
    let body = theme.text_size(TextSize::Base) * scale;
    let mono = theme.text_size(TextSize::Sm) * scale;
    let text = div()
        .debug_selector(|| "markdown-open-text".to_string())
        .text_size(body)
        .line_height(body * LINE)
        .text_color(colors.fg);
    match kind {
        Some((TargetBlock::Heading(level), true)) => text
            .pt_2()
            .text_size(body * heading_step(level))
            .line_height(relative(1.3))
            .font_weight(HEAVY)
            .when(level == 6, |text| text.text_color(colors.fg_muted)),
        // Code, math and front matter keep their panel.
        Some((kind @ (TargetBlock::Code | TargetBlock::Math | TargetBlock::FrontMatter), true)) => {
            text.p_3()
                .rounded(theme.radius(Radius::Md))
                .bg(colors.sunken)
                .when(kind != TargetBlock::Math, |text| {
                    text.font_family(theme.mono_family.clone()).text_size(mono)
                })
                .when(kind == TargetBlock::FrontMatter, |text| {
                    text.text_color(colors.fg_muted)
                })
        }
        // Written as is: mono and muted.
        Some((_, false)) => text
            .font_family(theme.mono_family.clone())
            .line_height(gpui::phi())
            .text_color(colors.fg_muted),
        _ => text,
    }
}

/// Modes with a reader's block to keep.
fn editing_mode(mode: MarkdownMode) -> bool {
    mode == MarkdownMode::Visual
}

/// Undo and redo; Tab shifts an open block's lines.
pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    let block = Some("MarkdownDocument > ElyInput");
    let mut bindings = vec![
        KeyBinding::new(ely_core::secondary!("z"), Undo, context),
        KeyBinding::new(ely_core::secondary!("shift-z"), Redo, context),
        KeyBinding::new(ely_core::secondary!("v"), Paste, context),
        KeyBinding::new("tab", Indent, block),
        KeyBinding::new("shift-tab", Outdent, block),
        KeyBinding::new("tab", Indent, Some("MarkdownDocument > ElyEditor")),
        KeyBinding::new("shift-tab", Outdent, Some("MarkdownDocument > ElyEditor")),
        KeyBinding::new("shift-enter", SoftBreak, block),
        KeyBinding::new(
            "shift-enter",
            SoftBreak,
            Some("MarkdownDocument > ElyEditor"),
        ),
        // Out of the document, not to its next block.
        KeyBinding::new("f6", LeaveNext, context),
        KeyBinding::new("shift-f6", LeavePrev, context),
    ];
    if !cfg!(target_os = "macos") {
        bindings.push(KeyBinding::new("ctrl-y", Redo, context));
    }
    cx.bind_keys(bindings);
}

impl MarkdownDocument {
    /// Focus to the nearest stop outside the document, either way.
    fn leave(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let start = window.focused(cx);
        loop {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            // Out, or around to the start: nothing lies outside.
            if !self.focus.contains_focused(window, cx) || window.focused(cx) == start {
                return;
            }
        }
    }

    /// List item `ix`, with room at the ends of the document.
    fn item(
        &mut self,
        ix: usize,
        painted: &PaintedBlocks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (first, last) = (ix == 0, ix == self.parsed.blocks.len());
        div()
            .when(first, |item| item.pt(self.top_room))
            .child(self.block_item(ix, painted, window, cx))
            .when(last && self.bottom_room > gpui::Pixels::ZERO, |item| {
                let room = div().h(self.bottom_room);
                let room = room.when(
                    self.look.scroll_past_end && self.mode == MarkdownMode::Visual,
                    |room| {
                        let press: Press = std::rc::Rc::new(cx.listener(Self::press_end_space));
                        let click = press.clone();
                        painted
                            .track(room.cursor_text(), press)
                            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                click(event, window, cx)
                            })
                    },
                );
                item.child(room)
            })
            .into_any_element()
    }
}

impl Render for MarkdownDocument {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_orphan(window, cx);
        // A top line asked before its text was read.
        self.place_top(window, cx);
        self.show_waiting(window, cx);
        self.open_waiting(window, cx);
        self.aim_waiting(window, cx);
        self.prepare_preview(window, cx);
        let colors = cx.theme().colors.clone();
        let root = div()
            .size_full()
            .capture_key_down(cx.listener(Self::surround_selection))
            .capture_any_mouse_down(cx.listener(|document, _, _, _| document.backticks = None))
            .bg(colors.surface)
            .font_weight(FontWeight::NORMAL)
            .on_drop(cx.listener(|_, dropped: &ExternalPaths, _, cx| {
                log::info!("markdown document: {} files dropped", dropped.paths().len());
                cx.emit(super::Attachment::Files(dropped.paths().to_vec()));
            }));
        self.center_current(cx);
        self.make_room();
        self.follow_edit(window, cx);
        let painted = PaintedBlocks::default();
        let items = painted.clone();
        let blocks = list(
            self.list.clone(),
            cx.processor(move |document, ix, window, cx| document.item(ix, &items, window, cx)),
        )
        .size_full();
        let height = self.list.viewport_bounds().size.height;
        let blocks = div()
            .relative()
            .size_full()
            .when(self.mode == MarkdownMode::Visual, |column| {
                column.child(painted.before_list())
            })
            .child(blocks)
            .when(
                self.look.scroll_past_end || self.look.typewriter,
                |blocks| {
                    blocks.child(
                        canvas(
                            move |bounds, window, _| {
                                if bounds.size.height != height {
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                },
            );
        // The text column: its measure, font, centered.
        let column = |content: gpui::AnyElement, look: &super::DocumentLook| {
            div().size_full().flex().justify_center().child(
                div()
                    .h_full()
                    .w_full()
                    .when_some(look.measure, |column, measure| column.max_w(measure))
                    .when_some(look.font.clone(), |column, font| column.font_family(font))
                    .child(content),
            )
        };
        let blocks = column(blocks.into_any_element(), &self.look);
        let source = column(self.editor.clone().into_any_element(), &self.look);
        // One bar at the right edge, whichever view scrolls.
        let scrolled = match self.mode {
            MarkdownMode::Source => {
                let scroll = self.editor.read(cx).scroll_handle();
                ScrollSource::Handle(scroll)
            }
            _ => ScrollSource::List(self.list.clone()),
        };
        let bar = Scrollbar::new(
            ("markdown-scrollbar", cx.entity_id().as_u64()),
            scrolled,
            Axis::Vertical,
        )
        .auto();
        let list = self.list.clone();
        let press_beside_visual =
            move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                let view = list.viewport_bounds();
                if !view.contains(&event.position)
                    && event.position.y >= view.top()
                    && event.position.y < view.bottom()
                {
                    painted.press_nearest(event, window, cx);
                }
            };
        let body = match self.mode {
            MarkdownMode::Source => Self::source_actions(root, cx)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|document, event, window, cx| {
                        document
                            .editor
                            .update(cx, |editor, cx| editor.press_beside(event, window, cx));
                    }),
                )
                .capture_action(cx.listener(|document, _: &crate::editor::Paste, _, cx| {
                    if document.paste_picture(cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(source)
                .into_any_element(),
            MarkdownMode::Split => Self::source_actions(root, cx)
                .flex()
                .child(div().flex_1().min_w_0().h_full().child(self.editor.clone()))
                .child(div().flex_1().min_w_0().h_full().child(blocks))
                .into_any_element(),
            MarkdownMode::Preview => self
                .preview_body(root, cx)
                .id(("markdown-document", cx.entity_id().as_u64()))
                .role(Role::Document)
                .aria_label(i18n::text(cx, "documents.document", &[]))
                .track_focus(&self.focus)
                .px_2()
                .py_3()
                .child(blocks)
                .into_any_element(),
            MarkdownMode::Visual => root
                .id(("markdown-document", cx.entity_id().as_u64()))
                .role(Role::Document)
                .aria_label(i18n::text(cx, "documents.document", &[]))
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_mouse_down(MouseButton::Left, press_beside_visual)
                .on_action(cx.listener(|document, _: &Undo, window, cx| {
                    document.history(false, window, cx);
                }))
                .on_action(cx.listener(|document, _: &LeaveNext, window, cx| {
                    document.leave(true, window, cx)
                }))
                .on_action(cx.listener(|document, _: &LeavePrev, window, cx| {
                    document.leave(false, window, cx)
                }))
                .on_action(cx.listener(|document, _: &Redo, window, cx| {
                    document.history(true, window, cx);
                }))
                // One history: a block's own never runs.
                .capture_action(cx.listener(|document, _: &forms::Undo, window, cx| {
                    cx.stop_propagation();
                    document.history(false, window, cx);
                }))
                .capture_action(cx.listener(|document, _: &forms::Redo, window, cx| {
                    cx.stop_propagation();
                    document.history(true, window, cx);
                }))
                .capture_action(cx.listener(|document, _: &forms::Paste, _, cx| {
                    if document.paste_picture(cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_action(cx.listener(|document, _: &Paste, _, cx| {
                    if document.paste_picture(cx) {
                        return;
                    }
                    match cx.read_from_clipboard().and_then(|item| item.text()) {
                        Some(text) => _ = document.insert(&text, cx),
                        None => log::info!("markdown document: nothing to paste"),
                    }
                }))
                .capture_action(cx.listener(|document, _: &forms::Enter, _, cx| {
                    if document.block_newline(false, cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_action(cx.listener(|document, _: &SoftBreak, _, cx| {
                    if !document.block_newline(true, cx)
                        && let Some(open) = &document.open
                    {
                        open.input.update(cx, |input, cx| input.insert("\n", cx));
                    }
                }))
                .on_action(cx.listener(|document, _: &Indent, window, cx| {
                    document.block_shift(true, window, cx);
                }))
                .on_action(cx.listener(|document, _: &Outdent, window, cx| {
                    document.block_shift(false, window, cx);
                }))
                .capture_action(cx.listener(|document, _: &Up, window, cx| {
                    if document.step(false, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|document, _: &Down, window, cx| {
                    if document.step(true, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|document, _: &SelectUp, window, cx| {
                    if document.extend(false, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|document, _: &SelectDown, window, cx| {
                    if document.extend(true, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_key_down(
                    cx.listener(|document, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && document.open.is_some() {
                            cx.stop_propagation();
                            document.commit(cx);
                            window.focus(&document.focus, cx);
                        }
                    }),
                )
                .px_2()
                .py_3()
                .child(blocks)
                .when(self.drag.is_some(), |root| {
                    root.child(self.drag_listener(cx))
                })
                .into_any_element(),
        };
        div()
            .relative()
            .size_full()
            .on_scroll(cx.listener(Self::wheel_aside))
            .child(body)
            .child(bar)
    }
}
