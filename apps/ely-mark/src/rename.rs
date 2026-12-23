//! Renaming the open file in its folder (MARK-01).

use std::{io, path::PathBuf};

use ely_files::SaveState;
use ely_gpui_component::{
    buttons::IconButton,
    forms::TextInput,
    overlays::PromptDialog,
    primitives::{IconName, Severity, Tooltip},
    theme::{ActiveTheme as _, ControlSize, TextSize},
};
use ely_office::{Host as _, Tab, files::file_name, prelude::*};
use ely_ui::{commands, i18n::text};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, FontWeight, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};

use crate::{desk::Desk, paths::valid_name};

/// The text key saying why `name` is refused.
fn refused(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if !valid_name(name) {
        return Some("mark.rename.bad");
    }
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_lowercase();
    (!Desk::KIND.kept.contains(&extension.as_str())).then_some("mark.rename.format")
}

impl Desk {
    pub(crate) fn document_title(
        &self,
        tab: &Tab<crate::outside::Extra, crate::engine::Mark>,
        cx: &App,
    ) -> Div {
        let name = tab.name.clone();
        let saved = tab.session.path().is_some();
        let (icon, label) = if saved {
            (IconName::Pencil, "command.file.rename")
        } else {
            (IconName::Save, "command.file.save_as")
        };
        let edit = IconButton::new("mark-document-name-edit", icon)
            .size(ControlSize::Sm)
            .tooltip(text(cx, label, &[]))
            .on_click(move |_, window, cx| {
                if saved {
                    window.dispatch_action(Box::new(commands::Rename), cx);
                } else {
                    window.dispatch_action(Box::new(commands::SaveAs), cx);
                }
            });
        let theme = cx.theme();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_4()
            .pt_2()
            .pb_1()
            .child(
                div()
                    .id("mark-document-title")
                    .debug_selector(|| "mark-document-title".into())
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(name.clone())
                    .min_w_0()
                    .truncate()
                    .text_size(theme.text_size(TextSize::Lg))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.colors.fg)
                    .tooltip(Tooltip::text(name.clone()))
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "mark-document-name-edit".into())
                    .child(edit),
            )
    }

    /// Asks a new name for the active file.
    pub fn on_rename(&mut self, _: &commands::Rename, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (id, name) = (tab.id, tab.name.clone());
        let field = cx.new(|cx| {
            let mut field = TextInput::new(window, cx);
            field.set_text(name, cx);
            field
        });
        self.naming = Some((id, field));
        cx.notify();
    }

    pub fn naming_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, field) = self.naming.as_ref()?;
        let (closed, sent, id) = (cx.entity(), cx.entity(), *id);
        let formats = Desk::KIND.kept.join(", .");
        let bad = text(cx, "mark.rename.bad", &[]);
        let format = text(cx, "mark.rename.format", &[("formats", &formats)]);
        let prompt = PromptDialog::new(
            "mark-rename",
            text(cx, "mark.rename", &[]),
            field,
            move |_, cx| {
                closed.update(cx, |desk, cx| {
                    desk.naming = None;
                    cx.notify();
                })
            },
        )
        .label(text(cx, "mark.rename.name", &[]))
        .submit(text(cx, "mark.rename.apply", &[]))
        .check(move |name| match refused(name) {
            None => Ok(()),
            Some("mark.rename.bad") => Err(bad.clone()),
            Some(_) => Err(format.clone()),
        })
        .on_submit(move |name, _, cx| {
            sent.update(cx, |desk, cx| {
                desk.naming = None;
                desk.rename(id, name, cx);
            })
        });
        Some(prompt.into_any_element())
    }

    /// Renames tab `id`'s file; an existing name is refused.
    fn rename(&mut self, id: u64, name: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let Some(from) = tab.session.path().map(|path| path.to_path_buf()) else {
            return self.toast(text(cx, "mark.rename.untitled", &[]), Severity::Warning, cx);
        };
        if tab.exporting || tab.session.state() == SaveState::Saving {
            return self.toast(text(cx, "mark.rename.saving", &[]), Severity::Warning, cx);
        }
        let to = from.with_file_name(name.trim());
        if to == from {
            cx.notify();
            return;
        }
        let (source, target) = (from.clone(), to.clone());
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move { ely_files::rename_new(&source, &target).map(|()| ely_files::Sessions::key(&target)) })
                .await;
            this.update(cx, |desk, cx| desk.renamed(id, from, to, done, cx))
                .ok();
        })
        .detach();
    }

    /// The tab follows only if it holds the old path.
    fn renamed(
        &mut self,
        id: u64,
        from: PathBuf,
        to: PathBuf,
        done: io::Result<io::Result<ely_files::Key>>,
        cx: &mut Context<Self>,
    ) {
        let key = match done {
            Ok(Ok(key)) => key,
            // Renamed but unread: the watcher follows it.
            Ok(Err(error)) => return log::warn!("mark: {} was renamed, then unread: {error}", to.display()),
            Err(error) => {
                log::error!("mark: {} did not rename: {error}", from.display());
                let (name, error) = (file_name(&from), error.to_string());
                let said = text(cx, "mark.rename.failed", &[("name", &name), ("error", &error)]);
                return self.toast(said, Severity::Danger, cx);
            }
        };
        log::info!("mark: renamed {} to {}", from.display(), to.display());
        match self.tab(id).and_then(|tab| tab.session.path()) {
            Some(path) if path == from => {
                self.follow(id, to, key, cx);
            }
            // The watcher saw the rename first.
            Some(path) if path == to => log::info!("mark: the tab already follows"),
            _ => log::info!("mark: the renamed file's tab is gone"),
        }
    }

    /// Follows `id` to `to`; a refusal marks it deleted.
    pub fn follow(&mut self, id: u64, to: PathBuf, key: ely_files::Key, cx: &mut Context<Self>) -> bool {
        let Some(registry) = self.tab(id).map(|tab| tab.registry) else {
            return false;
        };
        let lost = match self.claim(id, registry, key) {
            Ok(None) => None,
            Ok(Some(other)) => {
                log::warn!("mark: tab {id}'s file went onto {other}");
                Some(crate::outside::Outside::Deleted)
            }
            Err(error) => Some(crate::outside::Outside::Unread(ely_ui::i18n::error(cx, &error).to_string())),
        };
        if let Some(lost) = lost {
            self.set_outside(id, lost, cx);
            return false;
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.session.renamed(to.clone());
            tab.name = file_name(&to);
        }
        if let Some(view) = self.tab(id).map(|tab| tab.view.clone()) {
            self.observed(id, &view, cx);
        }
        // The tree and folder search see the new name.
        self.relist(cx);
        cx.notify();
        true
    }

    /// Who else holds `key`'s file; else tab `id` takes it.
    fn claim(&mut self, id: u64, registry: Option<usize>, key: ely_files::Key) -> io::Result<Option<String>> {
        for tab in self.core.tabs.iter().filter(|tab| tab.id != id) {
            if let Some(writing) = tab.session.writing()
                && ely_files::same_name(writing, key.path())?
            {
                return Ok(Some(format!("tab {}'s Save As", tab.id)));
            }
        }
        let Some(registry) = registry else {
            return Ok(None);
        };
        let taken = self.core_mut().sessions.track(registry, key)?;
        Ok(taken.err().map(|other| format!("session {other}'s file")))
    }
}

#[cfg(test)]
mod tests {
    use ely_office::prelude::*;
    use gpui::{Modifiers, TestAppContext};

    #[test]
    fn names_need_no_slashes_and_a_markdown_end() {
        for bad in ["", " ", "..", "a/b.md", "a\\b.md", "a:b.md", "NUL.md"] {
            assert_eq!(super::refused(bad), Some("mark.rename.bad"), "{bad:?}");
        }
        assert_eq!(super::refused("notes.txt"), Some("mark.rename.format"));
        assert_eq!(super::refused("Notes.MD"), None);
        assert_eq!(super::refused("a.markdown"), None);
    }

    #[gpui::test]
    fn the_document_title_renames_the_file_in_preview(cx: &mut TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        let original = data.path().join("original.md");
        let renamed = data.path().join("renamed.md");
        let body = "# Heading\n\nText\n";
        std::fs::write(&original, body).unwrap();
        let (desk, cx) = crate::desk::tests::start(cx, data.path());
        crate::desk::tests::open(&desk, &original, cx);
        desk.update_in(cx, |desk, window, cx| {
            desk.switch(crate::view::Mode::Preview, window, cx)
        });
        cx.run_until_parked();

        assert!(cx.debug_bounds("mark-document-title").is_some());
        let edit = cx
            .debug_bounds("mark-document-name-edit")
            .expect("title edit button");
        cx.simulate_click(edit.center(), Modifiers::none());
        cx.run_until_parked();
        let field = desk.read_with(cx, |desk, _| desk.naming.as_ref().unwrap().1.clone());
        field.update(cx, |field, cx| field.set_text("renamed.md", cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        assert!(!original.exists());
        assert_eq!(std::fs::read_to_string(renamed).unwrap(), body);
        assert_eq!(
            desk.read_with(cx, |desk, _| desk.active_tab().unwrap().name.to_string()),
            "renamed.md"
        );
    }
}
