use gpui::{
    InputEvent, Modifiers, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, TestAppContext,
    point, px, size,
};

use super::editor;

#[gpui::test]
fn clicks_follow_the_drawn_rows_after_scrolling_and_zoom(cx: &mut TestAppContext) {
    let source = (0..200)
        .map(|ix| format!("Line {ix} 中文\n"))
        .collect::<String>();
    let (editor, cx) = editor(&source, cx);
    editor.update(cx, |editor, cx| {
        editor.options.soft_wrap = true;
        editor.set_scale(1.37, cx);
    });
    cx.simulate_resize(size(px(480.), px(500.)));
    cx.run_until_parked();
    editor.update(cx, |editor, cx| {
        editor
            .scroll_handle()
            .set_offset(point(px(0.), px(-1013.5)));
        cx.notify();
    });
    cx.run_until_parked();
    let mut checked = 0;
    for line in 40..55 {
        let Some(bounds) =
            cx.debug_bounds(Box::leak(format!("editor-line-{line}").into_boxed_str()))
        else {
            continue;
        };
        for fraction in [0.1, 0.5, 0.9] {
            let x = editor.read_with(cx, |editor, _| editor.metrics.left + editor.metrics.advance);
            let position = point(x, bounds.top() + bounds.size.height * fraction);
            cx.simulate_click(position, Modifiers::none());
            assert_eq!(
                editor.read_with(cx, |editor, _| editor.buffer.line_of(editor.primary().head)),
                line
            );
            checked += 1;
        }
    }
    assert!(checked >= 9, "several visible rows were clicked");
}

#[gpui::test]
fn a_click_between_a_wheel_event_and_the_next_frame_uses_the_drawn_row(cx: &mut TestAppContext) {
    let source = "中文 sample\n".repeat(100);
    let (editor, cx) = editor(&source, cx);
    editor.update(cx, |editor, cx| {
        editor.options.soft_wrap = true;
        editor.set_scale(1.37, cx);
    });
    cx.simulate_scale_factor_change(1.25);
    cx.run_until_parked();
    let row = cx.debug_bounds("editor-line-3").expect("a painted row");
    let (left, line) = editor.read_with(cx, |editor, _| (editor.metrics.left, editor.metrics.line));
    let position = point(left + px(1.), row.center().y);
    cx.update(|window, cx| {
        window.dispatch_event(
            ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), -line * 5)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(editor.read(cx).scroll_handle().offset().y, -line * 5);
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        let editor = editor.read(cx);
        assert_eq!(editor.buffer.line_of(editor.primary().head), 3);
    });
}

#[gpui::test]
fn right_side_whitespace_stays_at_the_end_of_each_wrapped_source_row(cx: &mut TestAppContext) {
    let source = "第一行 mixed words ".repeat(10);
    let (editor, cx) = editor(&source, cx);
    editor.update(cx, |editor, cx| {
        editor.options.soft_wrap = true;
        editor.set_scale(1.17, cx);
    });
    cx.simulate_scale_factor_change(1.25);
    cx.simulate_resize(size(px(320.), px(420.)));
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.refresh();
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
    }
    let (top, line, left, right, first, second) = editor.read_with(cx, |editor, _| {
        (
            editor.metrics.top,
            editor.metrics.line,
            editor.metrics.left,
            editor.scroll_handle().bounds().right() - px(2.),
            editor.frame.segments[0].end,
            editor.frame.segments[1].end,
        )
    });
    assert!(first < second && second < source.len());
    for (x, row, at, click_count) in [
        (right, 0, first, 1),
        (left, 1, first, 1),
        (right, 1, second, 2),
        (right, 1, second, 3),
    ] {
        let position = point(x, top + line * (row as f32 + 0.5));
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..Default::default()
        });
        cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.primary().head, at);
            assert!(editor.primary().is_empty());
            assert_eq!(editor.caret_row(at), Some(row));
        });
    }
    cx.simulate_input("X");
    let mut expected = source;
    expected.insert(second, 'X');
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.text().to_string()),
        expected
    );
}
