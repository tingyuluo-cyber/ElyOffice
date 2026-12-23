//! The filename pattern and previous patterns used to find existing notes.

use std::path::Path;

use anyhow::Context as _;
use ely_gpui_component::{
    buttons::{Button, ButtonVariant},
    forms::{FormField, Input, TextInput},
    overlays::Dialog,
    theme::ControlSize,
};
use ely_platform::settings::Store;
use ely_ui::{commands, i18n::text};
use gpui::{
    AppContext as _, Context, InteractiveElement as _, ParentElement as _, Styled as _, Window, div,
};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::{desk::Desk, folder::markdown, paths::valid_name};

const SETTING: &str = "daily_note_formats";
const DEFAULT: &str = "YYYY-MM-DD.md";

#[derive(Deserialize, Serialize)]
pub(super) struct Formats {
    current: String,
    previous: Vec<String>,
}

impl Default for Formats {
    fn default() -> Self {
        Self {
            current: DEFAULT.into(),
            previous: Vec::new(),
        }
    }
}

impl Formats {
    pub(super) fn read(store: &Store) -> anyhow::Result<Self> {
        store
            .read()?
            .remove(SETTING)
            .map(serde_json::from_value)
            .transpose()
            .context("Read the daily note filename setting")
            .map(Option::unwrap_or_default)
    }

    pub(super) fn current_name(&self, date: Date) -> anyhow::Result<String> {
        filename(&self.current, date).context("Invalid daily note filename format")
    }

    pub(super) fn previous_names(&self, date: Date) -> impl Iterator<Item = String> + '_ {
        self.previous
            .iter()
            .rev()
            .map(String::as_str)
            .chain([DEFAULT])
            .filter(|pattern| *pattern != self.current)
            .filter_map(move |pattern| filename(pattern, date))
    }

    fn save(store: &Store, pattern: String) -> anyhow::Result<()> {
        let mut formats = Self::read(store)?;
        if formats.current != pattern {
            formats.previous.retain(|previous| *previous != pattern);
            let previous = std::mem::replace(&mut formats.current, pattern);
            if previous != DEFAULT {
                formats.previous.push(previous);
            }
            store.set(SETTING, serde_json::to_value(formats)?)?;
        }
        Ok(())
    }
}

fn filename(pattern: &str, date: Date) -> Option<String> {
    let pattern = pattern.trim();
    if !["YYYY", "MM", "DD"]
        .iter()
        .all(|part| pattern.contains(part))
        || !valid_name(pattern)
    {
        return None;
    }
    let mut name = pattern
        .replace("YYYY", &format!("{:04}", date.year()))
        .replace("MM", &format!("{:02}", date.month()))
        .replace("DD", &format!("{:02}", date.day()));
    if !markdown(Path::new(&name)) {
        name.push_str(".md");
    }
    valid_name(&name).then_some(name)
}

#[cfg(test)]
#[test]
fn validates_one_filename_and_appends_a_default_extension() {
    let date = Date::constant(2026, 12, 8);
    for (pattern, expected) in [
        ("YYYY-MM-DD", "2026-12-08.md"),
        ("YYYY.MM.DD - 日记.markdown", "2026.12.08 - 日记.markdown"),
    ] {
        assert_eq!(filename(pattern, date).as_deref(), Some(expected));
    }
    for invalid in [
        "YYYY-MM",
        "../YYYY-MM-DD",
        "YYYY/MM/DD",
        "YYYY-MM-DD*",
        "NUL.YYYY-MM-DD",
    ] {
        assert!(filename(invalid, date).is_none(), "{invalid:?}");
    }
}

impl Desk {
    pub(crate) fn on_daily_format(
        &mut self,
        _: &commands::ChooseDailyFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.daily_busy || self.daily_format.is_some() {
            return;
        }
        self.daily_busy = true;
        let store = self.daily_settings.clone();
        cx.spawn_in(window, async move |desk, cx| {
            let read = cx
                .background_spawn(async move { Formats::read(&store) })
                .await;
            desk.update_in(cx, |desk, window, cx| {
                desk.daily_busy = false;
                match read {
                    Ok(formats) => {
                        let field = cx.new(|cx| {
                            let mut field = TextInput::new(window, cx);
                            field.set_text(formats.current, cx);
                            field
                        });
                        desk.daily_format = Some(field);
                        cx.notify();
                    }
                    Err(error) => desk.daily_error(error, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn daily_format_dialog(&self, cx: &mut Context<Self>) -> Option<Dialog> {
        let field = self.daily_format.as_ref()?;
        let preview = filename(field.read(cx).text(), jiff::Zoned::now().date());
        let valid = preview.is_some();
        let input = FormField::new(
            "mark-daily-format-field",
            text(cx, "mark.daily.format_label", &[]),
        )
        .help(text(cx, "mark.daily.format_help", &[]));
        let input = match preview {
            Some(name) => input.description(name),
            None => input.error(text(cx, "mark.daily.format_invalid", &[])),
        }
        .child(Input::new(field).invalid(!valid));
        let presets = [
            DEFAULT.into(),
            "YYYY.MM.DD.md".into(),
            text(cx, "mark.daily.format_example", &[]),
        ];
        let presets =
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(presets.into_iter().enumerate().map(|(index, pattern)| {
                    let field = field.clone();
                    div()
                        .debug_selector(move || format!("mark-daily-format-preset-{index}"))
                        .child(
                            Button::new(("mark-daily-format-preset", index), pattern.clone())
                                .size(ControlSize::Sm)
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, _, cx| {
                                    field
                                        .update(cx, |field, cx| field.set_text(pattern.clone(), cx))
                                }),
                        )
                }));
        let (closing, saving, field) = (cx.entity(), cx.entity(), field.clone());
        let title = text(cx, "mark.daily.format_title", &[]);
        let cancel = ely_gpui_component::i18n::text(cx, "dialog.cancel", &[]);
        let save = text(cx, "command.file.save", &[]);
        Some(
            Dialog::new("mark-daily-format", title, move |_, cx| {
                closing.update(cx, |desk, cx| {
                    desk.daily_format = None;
                    cx.notify();
                });
            })
            .focus_first(field.read(cx).focus().clone())
            .child(div().flex().flex_col().gap_2().child(input).child(presets))
            .action(move |close| {
                Button::new("mark-daily-format-cancel", cancel)
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, window, cx| close(window, cx))
            })
            .action(move |close| {
                div()
                    .debug_selector(|| "mark-daily-format-save".into())
                    .child(
                        Button::new("mark-daily-format-save", save)
                            .primary()
                            .disabled(!valid)
                            .on_click(move |_, window, cx| {
                                let pattern = field.read(cx).text().trim().to_owned();
                                if filename(&pattern, jiff::Zoned::now().date()).is_some() {
                                    close(window, cx);
                                    saving
                                        .update(cx, |desk, cx| desk.save_daily_format(pattern, cx));
                                }
                            }),
                    )
            }),
        )
    }

    fn save_daily_format(&mut self, pattern: String, cx: &mut Context<Self>) {
        self.daily_busy = true;
        let store = self.daily_settings.clone();
        cx.spawn(async move |desk, cx| {
            let saved = cx
                .background_spawn(async move { Formats::save(&store, pattern) })
                .await;
            desk.update(cx, |desk, cx| {
                desk.daily_busy = false;
                if let Err(error) = saved {
                    desk.daily_error(error, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
