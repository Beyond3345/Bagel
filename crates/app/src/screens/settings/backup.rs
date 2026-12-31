//! Settings › Backup: back up to a folder now or automatically, and restore from a backup.

use std::path::{Path, PathBuf};

use bagel_core::backup::auto::{self, Every};
use bagel_core::{backup, settings};
use chrono::NaiveDateTime;
use gpui_kit::{
    AppContext as _, Context, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::safety::{Safety, dir};
use super::{Opt, SettingsPage, opt};
use crate::restore::{Closed, RestoreSheet, when};
use crate::root;
use crate::screens::cv::size;
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

const EVERY: [Every; 3] = [Every::Off, Every::Daily, Every::Weekly];

impl SettingsPage {
    pub(super) fn backup(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let get = |key| settings::get(&conn, key).ok().flatten();
        let folder = get(settings::BACKUP_FOLDER);
        let last = get(settings::LAST_BACKUP).map_or_else(
            || "No backup yet.".to_owned(),
            |l| {
                let read = NaiveDateTime::parse_from_str(&l, "%Y-%m-%dT%H:%M");
                format!("Last backup {}.", read.map_or(l, when))
            },
        );
        let goes_to = folder.as_ref().map_or_else(
            || "Choose a folder, such as a cloud folder, so that a broken disk doesn't take the backups too.".to_owned(),
            |f| format!("Backups go to {}.", short_path(Path::new(f))),
        );
        let every = auto::every(&conn).unwrap_or(Every::Weekly);
        let to = folder
            .clone()
            .map_or_else(|| backup::default_folder(&dir(cx)), PathBuf::from);
        let about_auto = get(settings::AUTO_BACKUP_ERROR).map_or_else(
            || {
                format!(
                    "Made while Bagel is open, in {}. The last {} are kept, and the last one of each of the {} months before; the ones you make yourself are never deleted.",
                    short_path(&to),
                    auto::KEEP,
                    auto::MONTHS
                )
            },
            |e| format!("The last automatic backup failed. {e}"),
        );
        let mut out = vec![
            opt(
                "Back up now",
                format!(
                    "{last} {goes_to} An encrypted backup stays encrypted. Files you handed in are not in it: Bagel keeps those copies on this computer only.{}",
                    self.space()
                ),
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::ghost("backup-folder", None, "Change folder", t).on_click(cx.listener(
                            |_, _, window, cx| Self::choose_backup_folder(false, window, cx),
                        )),
                    )
                    .child(
                        ui::button(
                            "backup-now",
                            Some("sync"),
                            if self.working {
                                "Backing up…"
                            } else {
                                "Back up now"
                            },
                            t,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.back_up_now(window, cx))),
                    ),
            ),
            opt(
                "Automatic backups",
                about_auto,
                ui::seg(
                    "backup-auto",
                    &["Off", "Daily", "Weekly"],
                    EVERY.iter().position(|e| *e == every).unwrap_or(2),
                    t,
                    Self::pick(cx, |this, i, _, cx| {
                        let r = auto::set_every(&db(cx), EVERY[i]);
                        this.done(r, cx);
                    }),
                ),
            ),
            opt(
                "Restore from a backup",
                "Checks the backup and shows what is in it before anything changes. The data you have now is kept.",
                ui::ghost("restore", None, "Choose backup", t)
                    .on_click(cx.listener(|this, _, window, cx| this.open_restore(window, cx))),
            ),
        ];
        out.extend(Self::recently_removed(t, cx));
        out
    }

    /// " Your data takes 84 MB, and 5 backups 420 MB."
    fn space(&self) -> String {
        let (Some(data), Some((n, bytes))) = (self.sizes.data, self.sizes.backups) else {
            return String::new();
        };
        let backups = match n {
            0 => String::new(),
            1 => format!(", and one backup {}", size(bytes)),
            n => format!(", and {n} backups {}", size(bytes)),
        };
        format!(" Your data takes {}{backups}.", size(data))
    }

    fn open_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = cx.new(|cx| RestoreSheet::new(window, cx));
        let sub = cx.subscribe(&sheet, |this, _, _: &Closed, cx| {
            this.safety = Safety::default();
            cx.notify();
        });
        self.safety = Safety::restoring(sheet, sub);
        cx.notify();
    }

    /// Backs up to the chosen folder, asking for one the first time.
    pub fn back_up_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = settings::get(&db(cx), settings::BACKUP_FOLDER);
        match folder.ok().flatten() {
            Some(f) => self.back_up(f.into(), window, cx),
            None => Self::choose_backup_folder(true, window, cx),
        }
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
            this.update_in(cx, |this, window, cx| {
                let r = settings::set(&db(cx), settings::BACKUP_FOLDER, Some(&p.to_string_lossy()));
                if then_back_up && r.is_ok() {
                    this.back_up(p, window, cx);
                } else {
                    this.done(r, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn back_up(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.working, true) {
            return;
        }
        cx.notify();
        let me = cx.weak_entity();
        root::back_up(folder, window, cx, move |r, window, cx| {
            let said = match &r {
                Ok(p) => format!("Backed up to {}.", short_path(p)),
                Err(e) => format!("The backup failed. {e}"),
            };
            let good = r.is_ok();
            let here = me.update(cx, |this, cx| {
                this.working = false;
                this.done(r.map(drop), cx);
            });
            if good || here.is_err() {
                root::say(said, window, cx);
            }
        });
    }
}
