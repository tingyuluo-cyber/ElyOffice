use gpui::{Modifiers, MouseButton, MouseDownEvent, TestAppContext, point, px, rems, size};

use super::{
    frames, open,
    point::{opened_caret, press_at, sizes},
    text,
};
use crate::{MarkdownMode, render::LINE};

#[gpui::test]
fn a_click_does_not_select_the_blocks_that_move_under_the_pointer(cx: &mut TestAppContext) {
    let source = format!("{}\nnext\n\nlast", "- short item\n".repeat(18));
    let (document, cx) = open(&source, MarkdownMode::Visual, cx);
    cx.simulate_resize(size(px(700.), px(900.)));
    frames(cx);
    let listed = cx.debug_bounds("markdown-block-0").expect("painted list");
    let at = point(listed.right() - px(28.), listed.bottom() - px(10.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frames(cx);
    let field = cx
        .debug_bounds("markdown-open")
        .expect("list opened for editing");
    assert!(
        at.y >= field.bottom(),
        "opening the list moved the blocks below it"
    );
    let last_item = source.find("\n\nnext").unwrap();
    assert_eq!(opened_caret(&document, cx), last_item);
    let lifted = point(at.x - px(1.), at.y);
    cx.simulate_mouse_move(lifted, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(lifted, MouseButton::Left, Modifiers::none());
    frames(cx);
    document.read_with(cx, |document, cx| {
        let open = document.open.as_ref().expect("list still open");
        assert_eq!(open.range, 0..last_item);
        assert_eq!(open.input.read(cx).selection(), last_item..last_item);
    });
    cx.simulate_input("X");
    let mut expected = source;
    expected.insert(last_item, 'X');
    assert_eq!(text(&document, cx), expected);
}

#[gpui::test]
fn visual_padding_uses_the_adjacent_row_for_the_first_and_later_clicks(cx: &mut TestAppContext) {
    let (document, cx) = open("alpha\nbeta\nomega", MarkdownMode::Visual, cx);
    let block = cx
        .debug_bounds("markdown-block-0")
        .expect("painted paragraph");
    let (font, _) = sizes(cx);
    let (inset, line) = cx.update(|window, _| {
        (
            rems(0.25).to_pixels(window.rem_size()) + px(1.),
            window.pixel_snap(font * LINE),
        )
    });
    let x = block.right() - px(2.);
    let first_y = block.top() + inset + line / 2.;
    press_at(x, first_y, MouseButton::Left, cx);
    assert_eq!(opened_caret(&document, cx), "alpha".len());

    press_at(x, first_y + line, MouseButton::Left, cx);
    assert_eq!(opened_caret(&document, cx), "alpha\nbeta".len());
    let at = point(x, first_y + line);
    for click_count in [2, 3] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count,
            ..Default::default()
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert!(document.read_with(cx, |document, cx| {
            document
                .open
                .as_ref()
                .unwrap()
                .input
                .read(cx)
                .selection()
                .is_empty()
        }));
    }
    cx.simulate_input("X");
    assert_eq!(text(&document, cx), "alpha\nbetaX\nomega");
}

#[gpui::test]
fn visual_margin_clicks_use_the_visible_paragraph_and_the_clicked_side(cx: &mut TestAppContext) {
    let (document, cx) = open(
        "intro\n\nalpha\nbeta\nomega\n\nend",
        MarkdownMode::Visual,
        cx,
    );
    cx.simulate_resize(size(px(740.), px(430.)));
    document.update(cx, |document, cx| {
        let mut look = document.look().clone();
        look.measure = Some(rems(24.));
        document.set_look(look, cx);
    });
    frames(cx);
    let block = cx
        .debug_bounds("markdown-block-1")
        .expect("painted paragraph");
    press_at(
        block.left() - px(20.),
        block.center().y,
        MouseButton::Left,
        cx,
    );
    assert_eq!(opened_caret(&document, cx), "alpha\n".len());
    press_at(
        block.right() + px(20.),
        block.center().y,
        MouseButton::Left,
        cx,
    );
    assert_eq!(opened_caret(&document, cx), "alpha\nbeta".len());
    cx.simulate_input("X");
    assert_eq!(text(&document, cx), "intro\n\nalpha\nbetaX\nomega\n\nend");
}

#[gpui::test]
fn visual_gaps_in_a_list_choose_the_closest_item_edge(cx: &mut TestAppContext) {
    let source = "- first\n- second\n- third";
    let (document, cx) = open(source, MarkdownMode::Visual, cx);
    let (font, _) = sizes(cx);
    let (inset, line, gap) = cx.update(|window, _| {
        let rem = window.rem_size();
        (
            rems(0.25).to_pixels(rem) + px(1.),
            window.pixel_snap(font * LINE),
            rems(0.25).to_pixels(rem),
        )
    });
    for (fraction, expected) in [(0.25, "- first".len()), (0.75, "- first\n- ".len())] {
        let block = cx.debug_bounds("markdown-block-0").expect("painted list");
        press_at(
            block.right() - px(2.),
            block.top() + inset + line + gap * fraction,
            MouseButton::Left,
            cx,
        );
        assert_eq!(opened_caret(&document, cx), expected);
        cx.simulate_keystrokes("escape");
        frames(cx);
    }
    assert_eq!(text(&document, cx), source);
}

#[gpui::test]
fn source_margin_clicks_place_text_on_the_visible_row_including_empty_rows(
    cx: &mut TestAppContext,
) {
    let (document, cx) = open("alpha\n\nomega", MarkdownMode::Source, cx);
    cx.simulate_resize(size(px(720.), px(350.)));
    document.update(cx, |document, cx| {
        let mut look = document.look().clone();
        look.measure = Some(rems(24.));
        document.set_look(look, cx);
    });
    frames(cx);

    let first = cx.debug_bounds("editor-line-0").expect("painted first row");
    press_at(
        first.right() + px(20.),
        first.center().y,
        MouseButton::Left,
        cx,
    );
    cx.simulate_input("X");
    assert_eq!(text(&document, cx), "alphaX\n\nomega");

    let empty = cx.debug_bounds("editor-line-1").expect("painted empty row");
    press_at(
        empty.right() + px(20.),
        empty.center().y,
        MouseButton::Left,
        cx,
    );
    cx.simulate_input("Y");
    assert_eq!(text(&document, cx), "alphaX\nY\nomega");
}
