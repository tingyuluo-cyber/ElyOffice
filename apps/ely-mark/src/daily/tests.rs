use super::*;
use crate::desk::tests::start;
use ely_ui::commands;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

#[test]
fn replaces_header_dates_and_placeholders_without_rewriting_the_template() {
    let template = "\u{feff}---\r\ndate: '2026-12-03' # today\r\nother: 2026-12-03\r\n---\r\n\r\n# 2026-12-03 日志\r\n{{date}} and 2026-12-03";
    assert_eq!(
        fill_date(template, "2026-12-07"),
        "\u{feff}---\r\ndate: '2026-12-07' # today\r\nother: 2026-12-03\r\n---\r\n\r\n# 2026-12-07 日志\r\n2026-12-07 and 2026-12-03"
    );
    assert_eq!(
        fill_date("---\ndate:\n...\n# {{date}}", "2026-12-07"),
        "---\ndate: 2026-12-07\n...\n# 2026-12-07"
    );
}

#[test]
fn fills_non_iso_dates_and_keeps_other_metadata() {
    let template = "---  \r\n  # metadata\r\n  'date' : \"2025-09-01T21:44:03+08:00 # old\" # keep\r\n  meta:\r\n    date: 2020/01/01\r\n  title: Note\r\n... \r\n\r\ndate: 2000/01/01\r\n";
    assert_eq!(
        fill_date(template, "2026-12-07"),
        template.replace("2025-09-01T21:44:03+08:00 # old", "2026-12-07")
    );
    for (before, after) in [
        ("date: 2025/09/01 # comment", "date: 2026-12-07 # comment"),
        ("date: # comment", "date: 2026-12-07 # comment"),
        ("date: 'a ''quoted'' value'", "date: '2026-12-07'"),
        ("date: null", "date: 2026-12-07"),
        ("date: {{date:YYYY-MM-DD}}", "date: 2026-12-07"),
        ("title: An undated template", "title: An undated template"),
        (
            "date:\n  note: leave this mapping",
            "date:\n  note: leave this mapping",
        ),
    ] {
        assert_eq!(
            fill_date(&format!("---\n{before}\n---\n"), "2026-12-07"),
            format!("---\n{after}\n---\n")
        );
    }
}

#[gpui::test]
fn shortcut_chooses_a_template_then_reopens_today_without_overwriting(cx: &mut TestAppContext) {
    let data = tempfile::tempdir().unwrap();
    let notes = tempfile::tempdir().unwrap();
    let template = notes.path().join("模板.md");
    let fixture = std::env::var_os("ELY_DAILY_TEST_TEMPLATE");
    let original = fixture.map_or_else(
        || "---\ndate: 2026-12-03\n---\n\n# 2026-12-03 日志\n\n正文\n".into(),
        |path| fs::read_to_string(path).expect("read the supplied template"),
    );
    fs::write(&template, &original).unwrap();
    let (desk, cx) = start(cx, data.path());
    cx.simulate_keystrokes(commands::DAILY_NOTE.keys);
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![template.clone()])
    });
    cx.run_until_parked();

    let date = jiff::Zoned::now().date();
    let path = notes.path().join(format!("{date}.md"));
    let saved = fs::read_to_string(&path).unwrap();
    let expected = original
        .replacen("date: 2026-12-03", &format!("date: {date}"), 1)
        .replacen("# 2026-12-03 日志", &format!("# {date} 日志"), 1);
    assert!(
        saved == expected,
        "the generated note should differ only in its dates"
    );
    assert!(
        fs::read_to_string(&template).unwrap() == original,
        "the template should stay untouched"
    );
    assert_eq!(
        Store::of(data.path()).read().unwrap()[TEMPLATE],
        serde_json::to_value(&template).unwrap()
    );

    // An existing note remains available even if its template has disappeared.
    fs::remove_file(&template).unwrap();
    fs::write(&path, "My edits\n").unwrap();
    cx.simulate_keystrokes(commands::DAILY_NOTE.keys);
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    assert_eq!(fs::read_to_string(&path).unwrap(), "My edits\n");
    assert_eq!(desk.read_with(cx, |desk, _| desk.core.tabs.len()), 1);
}

#[gpui::test]
fn selecting_a_filename_format_keeps_a_note_created_under_the_previous_format(
    cx: &mut TestAppContext,
) {
    let data = tempfile::tempdir().unwrap();
    let notes = tempfile::tempdir().unwrap();
    let template = notes.path().join("template.md");
    fs::write(&template, "---\ndate: 2025/04/03\n---\n# {{date}}\n").unwrap();
    Store::of(data.path())
        .set(TEMPLATE, serde_json::to_value(&template).unwrap())
        .unwrap();
    let (desk, cx) = start(cx, data.path());
    let open_format = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(commands::ChooseDailyFormat), cx));
        cx.run_until_parked();
    };
    let click = |cx: &mut VisualTestContext, selector| {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    };

    open_format(cx);
    click(cx, "mark-daily-format-preset-1");
    let field = desk.read_with(cx, |desk, _| desk.daily_format.as_ref().unwrap().clone());
    assert_eq!(
        field.read_with(cx, |field, _| field.text().to_string()),
        "YYYY.MM.DD.md"
    );
    field.update(cx, |field, cx| {
        field.set_text("DD.MM.YYYY - 日记.markdown", cx)
    });
    cx.run_until_parked();
    click(cx, "mark-daily-format-save");
    cx.simulate_keystrokes(commands::DAILY_NOTE.keys);
    cx.run_until_parked();

    let date = jiff::Zoned::now().date();
    let path = notes.path().join(format!(
        "{:02}.{:02}.{:04} - 日记.markdown",
        date.day(),
        date.month(),
        date.year()
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("---\ndate: {date}\n---\n# {date}\n")
    );

    open_format(cx);
    click(cx, "mark-daily-format-preset-0");
    click(cx, "mark-daily-format-save");
    cx.simulate_keystrokes(commands::DAILY_NOTE.keys);
    cx.run_until_parked();
    assert!(!notes.path().join(format!("{date}.md")).exists());
    assert_eq!(desk.read_with(cx, |desk, _| desk.core.tabs.len()), 1);
}
