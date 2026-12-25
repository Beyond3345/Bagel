//! Turning sync on and joining: which folder, the question before this computer's data is
//! replaced, and the backup made first.

use std::path::{Path, PathBuf};

use bagel_core::{backup, files, settings, sync};
use gpui_kit::{
    App, Context, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::super::{Opt, SettingsPage};
use super::{Joining, stacked};
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl SettingsPage {
    /// The question before a join, once the code and folder are known to work.
    pub(super) fn confirm_join(&self, t: &BagelTheme, cx: &Context<Self>) -> Option<Opt> {
        let j = self.sync.joining.clone()?;
        let code = j.code.clone();
        // after a round just before asking: what is left can't go out
        let lost = if sync::unsent(&db(cx)).unwrap_or(false) {
            " Changes made here since the last sync haven't reached your other computers. They will be only in that backup."
        } else {
            ""
        };
        Some(stacked(
            "Replace this computer's Bagel data?",
            format!(
                "Joining puts the data from {} in place of what Bagel has here. A backup of this computer's data is made first, in {}.{lost}",
                short_path(&j.folder.join(sync::vault::DIR)),
                short_path(&backup_folder(cx)),
            ),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    ui::button("join-yes", Some("sync"), "Back up and join", t).on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.sync.joining = None;
                            let (code, name) = (Some(j.code.as_str()), j.name.as_str());
                            if this.sync_in(&j.folder, name, code, cx) {
                                this.sync.leave(w, cx);
                                this.load_bands(w, cx);
                            }
                        }),
                    ),
                )
                .child(
                    ui::ghost("join-folder", Some("folder"), "Another folder", t).on_click(
                        cx.listener(move |_, _, w, cx| {
                            Self::choose_folder(Some(code.clone()), w, cx);
                        }),
                    ),
                )
                .child(
                    ui::ghost("join-no", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.sync.joining = None;
                            cx.notify();
                        },
                    )),
                ),
        ))
    }

    /// The question before a new sync folder takes the place of one that is already there.
    pub(super) fn confirm_new(&self, t: &BagelTheme, cx: &Context<Self>) -> Option<Opt> {
        let (folder, name) = self.sync.starting.clone()?;
        Some(stacked(
            "Start a new sync folder?",
            format!(
                "{} is there already, from before or from another computer. To get the data from it, cancel and join with its sync code. To sync this computer's data instead, start a new one: the old one is kept beside it, renamed. Computers that still use the old one stop syncing until you turn sync off there and join them with the new code, which replaces their data with this computer's.",
                short_path(&folder.join(sync::vault::DIR)),
            ),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    ui::button("new-yes", Some("sync"), "Start a new sync folder", t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.sync.starting = None;
                            let r = sync::start_over(&db(cx), &folder, &name).map(drop);
                            this.done(r, cx);
                            crate::sync::now(cx);
                        }),
                    ),
                )
                .child(
                    ui::ghost("new-folder", Some("folder"), "Another folder", t)
                        .on_click(cx.listener(|_, _, w, cx| Self::choose_folder(None, w, cx))),
                )
                .child(ui::ghost("new-no", None, "Cancel", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.sync.starting = None;
                        cx.notify();
                    },
                ))),
        ))
    }

    /// Asks before joining, or says why it can't be done.
    fn ask_join(&mut self, folder: PathBuf, code: String, name: String, cx: &mut Context<Self>) {
        self.sync.starting = None;
        match sync::can_join(&db(cx), &folder, &code) {
            Ok(()) => {
                // joining again: what waits here goes out now, if it still can
                crate::sync::now(cx);
                self.problem = None;
                self.sync.joining = Some(Joining { folder, code, name });
            }
            Err(e) => {
                self.sync.joining = None;
                self.problem = Some(e.into());
            }
        }
        cx.notify();
    }

    /// Join again with the folder and code this computer already has.
    pub(super) fn join_again(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let (Ok(Some(folder)), Ok(Some(code))) = (sync::state_folder(&conn), sync::code(&conn))
        else {
            return;
        };
        let name = sync::this_name(&conn).ok().flatten().unwrap_or_default();
        self.ask_join(folder.into(), code.to_string(), name, cx);
    }

    /// Turn on (`code` None) or join: in the organised University folder when there is one,
    /// otherwise in a folder the user picks.
    pub(super) fn sync_start(
        &mut self,
        code: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match files::root(&db(cx)).ok().flatten() {
            Some(root) => self.sync_with(root, code, cx),
            None => Self::choose_folder(code, window, cx),
        }
    }

    fn sync_with(&mut self, folder: PathBuf, code: Option<String>, cx: &mut Context<Self>) {
        let name = self.sync.name.read(cx).value().trim().to_string();
        match code {
            Some(code) => self.ask_join(folder, code, name, cx),
            None if sync::has_folder(&folder) => {
                let name = if name.is_empty() {
                    "Computer".into()
                } else {
                    name
                };
                self.problem = None;
                (self.sync.joining, self.sync.starting) = (None, Some((folder, name)));
                cx.notify();
            }
            None => {
                self.sync.starting = None;
                self.sync_in(&folder, &name, None, cx);
            }
        }
    }

    fn choose_folder(code: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            let Some(p) = p.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| this.sync_with(p, code, cx)).ok();
        })
        .detach();
    }

    /// Returns whether it worked; the page shows why when it didn't.
    fn sync_in(
        &mut self,
        folder: &Path,
        name: &str,
        code: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let conn = db(cx);
        let name = if name.is_empty() { "Computer" } else { name };
        let r = match code {
            None => sync::turn_on(&conn, folder, name).map(drop),
            Some(code) => {
                // the data here is replaced, so it is backed up first
                let file = cx.global::<crate::root::DataDir>().0.join("bagel.db");
                backup::backup(&conn, &file, &backup_folder(cx))
                    .and_then(|_| sync::join(&conn, folder, code, name))
            }
        };
        let ok = r.is_ok();
        self.done(r, cx);
        crate::sync::now(cx);
        ok
    }
}

/// Where the backup before a join goes: the user's backup folder, or one beside the data.
fn backup_folder(cx: &App) -> PathBuf {
    settings::get(&db(cx), settings::BACKUP_FOLDER)
        .ok()
        .flatten()
        .map_or_else(
            || cx.global::<crate::root::DataDir>().0.join("Backups"),
            PathBuf::from,
        )
}
