//! Settings › Backup: back up to a folder now, and restore from a backup at the next open.

use std::path::PathBuf;

use bagel_core::{backup, lock, settings};
use gpui_kit::{
    Context, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::safety::{Safety, dir};
use super::{Opt, SettingsPage, opt};
use crate::root::PENDING;
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl SettingsPage {
    pub(super) fn backup(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let folder = settings::get(&conn, settings::BACKUP_FOLDER).ok().flatten();
        let last = settings::get(&conn, settings::LAST_BACKUP).ok().flatten();
        let about = match (&last, &folder) {
            (Some(l), Some(f)) => format!("Last backup {} to {}.", l.replace('T', ", "), short_path(std::path::Path::new(f))),
            (None, Some(f)) => format!("No backup yet. Backups go to {}.", short_path(std::path::Path::new(f))),
            _ => "Copies the data file into a folder you choose, such as a cloud folder. An encrypted backup stays encrypted.".into(),
        };
        vec![
            opt(
                "Back up to folder",
                about,
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::ghost("backup-folder", None, "Change folder", t).on_click(cx.listener(
                            |_, _, window, cx| Self::choose_backup_folder(false, window, cx),
                        )),
                    )
                    .child(
                        ui::button("backup-now", Some("sync"), "Back up now", t).on_click(
                            cx.listener(move |this, _, window, cx| {
                                let folder = settings::get(&db(cx), settings::BACKUP_FOLDER)
                                    .ok()
                                    .flatten();
                                match folder {
                                    Some(f) => this.back_up(&PathBuf::from(f), cx),
                                    None => Self::choose_backup_folder(true, window, cx),
                                }
                            }),
                        ),
                    ),
            ),
            opt(
                "Restore from a backup",
                "Replaces your data with a backup. The data you have now is kept beside it as bagel.db.before-restore.",
                ui::ghost("restore", None, "Choose backup", t).on_click(cx.listener(
                    |_, _, window, cx| {
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some("Restore".into()),
                        });
                        cx.spawn_in(window, async move |this, cx| {
                            let Ok(Ok(Some(p))) = paths.await else { return };
                            let Some(p) = p.into_iter().next() else {
                                return;
                            };
                            this.update(cx, |this, cx| {
                                this.safety = Safety {
                                    restore_from: Some(p),
                                    ..Safety::default()
                                };
                                cx.notify();
                            })
                            .ok();
                        })
                        .detach();
                    },
                )),
            ),
        ]
    }

    fn choose_backup_folder(then_back_up: bool, window: &mut Window, cx: &mut Context<Self>) {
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
            this.update(cx, |this, cx| {
                let r = settings::set(&db(cx), settings::BACKUP_FOLDER, Some(&p.to_string_lossy()));
                if then_back_up && r.is_ok() {
                    this.back_up(&p, cx);
                } else {
                    this.done(r, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn back_up(&mut self, folder: &std::path::Path, cx: &mut Context<Self>) {
        let db_path = dir(cx).join("bagel.db");
        let r = backup::backup(&db(cx), &db_path, folder);
        if let Ok(p) = &r {
            cx.emit(crate::shell::Nav::Say(
                format!("Backed up to {}.", short_path(p)).into(),
            ));
        }
        self.done(r.map(|_| ()), cx);
    }

    /// "Restore and close": the backup replaces the data at the next open.
    pub(super) fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.safety.restore_from.clone() else {
            return;
        };
        let d = dir(cx);
        // ponytail: an encrypted backup restored where the lock is off brings its own lock file,
        // so the next open asks for the password that was in use when the backup was made
        let beside = backup::lock_beside(&file);
        let r = (|| -> std::io::Result<()> {
            if !lock::lock_state(&d).unwrap_or_default().on && beside.is_file() {
                std::fs::copy(&beside, lock::lock_path(&d))?;
            }
            std::fs::write(d.join(PENDING), format!("restore {}", file.display()))
        })();
        match r {
            Ok(()) => cx.quit(),
            Err(e) => {
                self.safety.error = Some(format!(
                    "The restore could not be prepared: {e}. Nothing was changed."
                ));
                cx.notify();
            }
        }
    }
}
