//! Open or create today's Markdown note from the chosen template.

use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, bail};
use ely_gpui_component::primitives::Severity;
use ely_office::prelude::*;
use ely_platform::settings::Store;
use ely_ui::i18n::text;
use gpui::{AppContext as _, AsyncApp, Context, PathPromptOptions};
use jiff::{Timestamp, civil::Date, tz::TimeZone};

use crate::{desk::Desk, folder::markdown};

mod date;
mod format;

use date::fill_date;
use format::Formats;

const TEMPLATE: &str = "daily_note_template";

impl Desk {
    pub(crate) fn daily(&mut self, choose_template: bool, cx: &mut Context<Self>) {
        if self.daily_busy || self.daily_format.is_some() {
            return;
        }
        self.daily_busy = true;
        let store = self.daily_settings.clone();
        cx.spawn(async move |desk, cx| {
            let result = daily_request(store, choose_template, cx).await;
            desk.update(cx, |desk, cx| {
                desk.daily_busy = false;
                match result {
                    Ok(Some(path)) if choose_template => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let label = text(cx, "mark.daily.template_saved", &[("name", &name)]);
                        desk.toast(label, Severity::Success, cx);
                    }
                    Ok(Some(path)) => {
                        desk.open_path(path, cx);
                        desk.relist(cx);
                    }
                    Ok(None) => {}
                    Err(error) => desk.daily_error(error, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn daily_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        let label = text(cx, "mark.daily.failed", &[("error", &format!("{error:#}"))]);
        self.toast(label, Severity::Danger, cx);
    }
}

async fn daily_request(
    store: Store,
    choose_template: bool,
    cx: &AsyncApp,
) -> anyhow::Result<Option<PathBuf>> {
    let stored = if choose_template {
        None
    } else {
        let store = store.clone();
        cx.background_spawn(async move {
            store
                .read()?
                .remove(TEMPLATE)
                .map(serde_json::from_value::<PathBuf>)
                .transpose()
                .context("Read the daily note template setting")
        })
        .await?
    };
    let template = if let Some(path) = stored {
        path
    } else {
        let picked = cx.update(|cx| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(text(cx, "command.file.daily_template", &[])),
            })
        });
        let Some(path) = picked.await??.and_then(|paths| paths.into_iter().next()) else {
            return Ok(None);
        };
        if !markdown(&path) {
            bail!(
                "{}",
                cx.update(|cx| text(cx, "mark.daily.template_type", &[]))
            );
        }
        let settings = store.clone();
        cx.background_spawn(async move {
            // Keep the selected filename and its folder, including when it is a link.
            let _ = read_template(&path)?;
            settings.set(TEMPLATE, serde_json::to_value(&path)?)?;
            Ok::<_, anyhow::Error>(path)
        })
        .await?
    };
    if choose_template {
        return Ok(Some(template));
    }
    cx.background_spawn(async move {
        let date = Timestamp::now().to_zoned(TimeZone::try_system()?).date();
        open_or_create(&template, date, &Formats::read(&store)?).map(Some)
    })
    .await
}

fn read_template(path: &Path) -> anyhow::Result<String> {
    fs::read_to_string(path).with_context(|| format!("Read template {}", path.display()))
}

fn open_or_create(template: &Path, date: Date, formats: &Formats) -> anyhow::Result<PathBuf> {
    let dir = template.parent().context("The template has no folder")?;
    let path = dir.join(formats.current_name(date)?);
    for candidate in
        std::iter::once(path.clone()).chain(formats.previous_names(date).map(|name| dir.join(name)))
    {
        if !ely_files::same_name(template, &candidate)? && existing_note(&candidate)? {
            return Ok(candidate);
        }
    }
    if ely_files::same_name(template, &path)? {
        bail!("The daily note filename matches the template");
    }
    let body = fill_date(&read_template(template)?, &date.to_string());
    let save = || -> io::Result<()> {
        let mut note = tempfile::Builder::new()
            .prefix(".reimu-daily-")
            .tempfile_in(dir)?;
        note.write_all(body.as_bytes())?;
        note.as_file().sync_all()?;
        match note.persist_noclobber(&path) {
            Ok(_) => Ok(()),
            Err(error)
                if error.error.kind() == io::ErrorKind::AlreadyExists && existing_note(&path)? =>
            {
                Ok(())
            }
            Err(error) => Err(error.error),
        }
    };
    save().with_context(|| format!("Create {}", path.display()))?;
    Ok(path)
}

fn existing_note(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a file",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
