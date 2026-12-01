//! A fenced or indented code block, with a preview copy control.

use gpui::{
    AnyElement, App, ClipboardItem, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement, Styled, StyledText, div, prelude::*,
};

use super::Draw;
use crate::{
    buttons::{ButtonVariant, IconButton},
    diagram::Diagram,
    editor::{code_colors, code_colors_with},
    i18n,
    primitives::IconName,
    theme::{ActiveTheme, ControlSize, Radius, TextSize},
};

impl Draw<'_> {
    pub(super) fn code_block(
        &self,
        language: &Option<String>,
        text: &str,
        from: usize,
        cx: &App,
    ) -> AnyElement {
        if language.as_deref() == Some("mermaid") {
            let diagram = Diagram::new(self.key("diagram"), text.to_string());
            return self.point_code(diagram.into_any_element(), None, text, from);
        }
        if let Some(draw) = self.code {
            return draw(
                self.key("code"),
                language.clone().map(Into::into),
                text.to_string().into(),
            );
        }
        // A named fence reads as its language; prose stays plain.
        let styles = match language.as_deref() {
            Some(name) => crate::forms::syntax_fenced(name)
                .map_or_else(Vec::new, |syntax| code_colors_with(text, syntax, cx)),
            None => code_colors(text, cx),
        };
        let over = self
            .select
            .map_or_else(Vec::new, |select| select.over(text, cx));
        let styles = crate::editor::stack(styles.into_iter().chain(over).collect());
        let code = StyledText::new(text.to_string()).with_highlights(styles);
        let layout = code.layout().clone();
        if let Some(select) = self.select {
            select.push(text, layout.clone(), &[]);
        }
        let theme = cx.theme();
        let colors = &theme.colors;
        let label = |name: String| {
            div()
                .min_w_0()
                .text_size(theme.text_size(TextSize::Xs) * self.scale)
                .text_color(colors.fg_subtle)
                .child(name)
        };
        let copying = self.hooks.copy_code;
        let block = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded(theme.radius(Radius::Md))
            .bg(colors.sunken)
            .font_family(theme.mono_family.clone())
            .text_size(theme.text_size(TextSize::Sm) * self.scale)
            .text_color(colors.syntax.variable)
            .when(copying, |block| {
                block.child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .children(language.clone().map(|name| label(name).flex_1()))
                        .child(copy_control(self.key("code-copy"), from, text, cx)),
                )
            })
            .when(!copying, |block| {
                block.children(language.clone().map(label))
            })
            .child(code);
        self.point_code(block.into_any_element(), Some(layout), text, from)
    }
}

/// Copies `text`. The press stays on the control, so preview selection does not start.
fn copy_control(id: gpui::ElementId, from: usize, text: &str, cx: &App) -> gpui::Div {
    let text = text.to_string();
    let label = i18n::text(cx, "copy.button", &[]);
    div()
        .debug_selector(move || format!("markdown-code-copy-{from}"))
        .flex_none()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(
            IconButton::new(id, IconName::Copy)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Sm)
                .tooltip(label)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    log::info!("markdown: a code block copied");
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
        )
}
