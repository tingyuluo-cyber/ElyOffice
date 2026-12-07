use super::*;
use crate::desk::tests::start;
use ely_ui::commands;
use gpui::TestAppContext;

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
