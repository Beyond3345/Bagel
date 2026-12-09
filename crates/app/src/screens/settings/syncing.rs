//! Settings › Sync: turn sync on (or join another computer's), add and remove devices, and see
//! what sync changed: conflicts, and rows another device removed, with Restore.

use std::path::{Path, PathBuf};

use bagel_core::{backup, files, settings, sync};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// The fields Settings › Sync keeps between frames.
pub struct SyncFields {
    pub name: Entity<InputState>,
    pub code: Entity<InputState>,
    /// The sync code just made (shown until the pane is left).
    pub shown: Option<String>,
}

impl SyncFields {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsPage>) -> Self {
        // Windows names the computer in an environment variable (no `hostname` console flash)
        let host = std::env::var("COMPUTERNAME")
            .ok()
            .or_else(|| {
                std::process::Command::new("hostname")
                    .output()
                    .ok()
                    .and_then(|o| String::from_utf8(o.stdout).ok())
            })
            .map(|h| h.trim().split('.').next().unwrap_or_default().to_owned())
            .unwrap_or_default();
        Self {
            name: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("This computer's name")
                    .default_value(host)
            }),
            code: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Sync code from the other computer")
            }),
            shown: None,
        }
    }
}

fn stacked(
    title: &'static str,
    about: impl Into<String>,
    control: impl gpui_kit::IntoElement,
) -> Opt {
    Opt {
        stack: true,
        ..opt(title, about, control)
    }
}

impl SettingsPage {
    pub(super) fn syncing(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        if !sync::is_on(&conn).unwrap_or(false) {
            return self.sync_off(t, cx);
        }
        let folder = sync::state_folder(&conn).ok().flatten().unwrap_or_default();
        let me = sync::this_device(&conn).ok().flatten().unwrap_or_default();
        let s = crate::sync::syncer(cx).read(cx);
        let status = match (&s.error, s.last) {
            (Some(e), _) => format!("The last sync failed: {e}"),
            (None, Some(t)) => format!("Last synced {}.", t.format("%H:%M")),
            (None, None) => "Syncing…".into(),
        };
        let mut out = vec![opt(
            "Sync",
            format!(
                "On, through {}. Syncs at launch, a few seconds after each change, every minute and on quit. {status}",
                short_path(&Path::new(&folder).join(sync::vault::DIR))
            ),
            div()
                .flex()
                .gap(px(8.))
                .child(
                    ui::button("sync-now", Some("sync"), "Sync now", t).on_click(cx.listener(
                        |_, _, _, cx| {
                            crate::sync::now(cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::ghost("sync-off", None, "Turn off", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            let r = sync::turn_off(&db(cx));
                            this.done(r, cx);
                        },
                    )),
                ),
        )];
        let code = self.sync.shown.clone();
        out.push(opt(
            "Add a device",
            code.as_ref().map_or_else(
                || "Writes a fresh copy of everything to the sync folder and shows the sync code. On the other computer choose Join and type it.".to_owned(),
                |c| format!("Sync code: {c}. Type it on the other computer within 7 days. Keep it private: it unlocks your synced data."),
            ),
            div()
                .flex()
                .gap(px(8.))
                .child(ui::button("add-device", Some("plus"), "Add a device", t).on_click(cx.listener(|this, _, _, cx| {
                    match sync::add_device(&db(cx)) {
                        Ok(code) => this.sync.shown = Some(code.to_string()),
                        Err(e) => this.problem = Some(e.into()),
                    }
                    cx.notify();
                })))
                .when_some(code, |d, c| {
                    d.child(ui::ghost("copy-code", None, "Copy", t).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(c.clone()));
                    }))
                }),
        ));
        let now = chrono::Utc::now().timestamp_millis();
        let mut list = div().w_full().flex().flex_col().gap(px(6.));
        for d in sync::devices(&conn).unwrap_or_default() {
            let days = (now - i64::try_from(d.seen).unwrap_or(0)) / 86_400_000;
            let seen = if d.id == me {
                "this computer".to_owned()
            } else if days == 0 {
                "seen today".to_owned()
            } else {
                format!("last seen {days} days ago")
            };
            let id = d.id.clone();
            let mut row = div().w_full().flex().items_center().gap(px(8.)).child(
                div()
                    .flex_grow(1.)
                    .min_w_0()
                    .child(ui::title_detail(d.name.clone(), seen, t)),
            );
            if days >= 60 && d.id != me {
                row = row.child(ui::tag(
                    "Not seen for 60 days",
                    Some(crate::theme::Hue::Amber),
                    t,
                ));
            }
            if d.id != me {
                row = row.child(
                    ui::ghost(("remove-device", id_number(&d.id)), None, "Remove", t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let r = sync::remove_device(&db(cx), &id);
                            this.done(r, cx);
                        }),
                    ),
                );
            }
            list = list.child(row);
        }
        out.push(stacked(
            "Devices",
            "Each device's sync files are deleted once every device here has read them. Remove a device you no longer use, so it stops holding them back; it can join again later.",
            list,
        ));
        out.extend(Self::history(t, cx));
        out
    }

    fn history(t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let conflicts = sync::conflicts(&conn).unwrap_or_default();
        let removed = sync::removed(&conn).unwrap_or_default();
        let mut out = Vec::new();
        if !conflicts.is_empty() {
            let mut list = div().flex().flex_col().gap(px(4.));
            for c in conflicts.iter().take(8) {
                list = list.child(ui::muted(
                    format!(
                        "{} · {}: kept {}, replaced {} ({})",
                        c.table.replace('_', " "),
                        c.column.replace('_', " "),
                        c.kept,
                        c.replaced,
                        c.at.replace('T', " ")
                    ),
                    t,
                ));
            }
            list = list.child(div().flex().child(
                ui::ghost("clear-conflicts", None, "Clear the list", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        let r = sync::clear_conflicts(&db(cx));
                        this.done(r, cx);
                    },
                )),
            ));
            out.push(stacked(
                "Conflicts",
                "The same field was changed on two computers before they synced. The later change was kept on both; the other is listed here.",
                list,
            ));
        }
        if !removed.is_empty() {
            let mut list = div().w_full().flex().flex_col().gap(px(6.));
            for (i, (id, table, what, at)) in removed.into_iter().take(8).enumerate() {
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_grow(1.).min_w_0().child(ui::title_detail(
                            what,
                            format!("{} · {}", table.replace('_', " "), at.replace('T', " ")),
                            t,
                        )))
                        .child(ui::ghost(("restore", i), None, "Restore", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let r = sync::restore(&db(cx), id);
                                this.done(r, cx);
                            }),
                        )),
                );
            }
            out.push(stacked("Changed by sync", "Removed on another computer in the last 30 days. Restore puts one back here and on the others.", list));
        }
        out
    }

    fn sync_off(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let organised = files::root(&conn).ok().flatten();
        let about = organised.as_ref().map_or_else(
            || "Keeps courses, grades, the Library and the CV the same on your other computers, through a folder your sync drive already carries (OneDrive, Dropbox, Synology Drive). Everything Bagel writes there is encrypted.".to_owned(),
            |r| format!("Keeps courses, grades, the Library and the CV the same on your other computers, through {} (encrypted).", short_path(&r.join(sync::vault::DIR))),
        );
        vec![
            opt(
                "Sync",
                about,
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().w(px(180.)).child(Input::new(&self.sync.name)))
                    .child(
                        ui::button("sync-on", Some("sync"), "Turn on", t)
                            .on_click(cx.listener(|this, _, w, cx| this.sync_start(None, w, cx))),
                    ),
            ),
            opt(
                "Join another computer",
                "Already syncing Bagel elsewhere? Type its sync code and choose the same folder. This computer's Bagel data is backed up, then replaced by the other computer's.",
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().w(px(240.)).child(Input::new(&self.sync.code)))
                    .child(
                        ui::ghost("sync-join", Some("folder"), "Choose folder and join", t)
                            .on_click(cx.listener(|this, _, w, cx| {
                                let code = this.sync.code.read(cx).value().to_string();
                                this.sync_start(Some(code), w, cx);
                            })),
                    ),
            ),
        ]
    }

    /// Turn on (`code` None) or join: in the organised University folder when there is one,
    /// otherwise in a folder the user picks.
    fn sync_start(&mut self, code: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.sync.name.read(cx).value().trim().to_string();
        if let Some(root) = files::root(&db(cx)).ok().flatten() {
            return self.sync_in(&root, &name, code.as_deref(), cx);
        }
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
            this.update(cx, |this, cx| this.sync_in(&p, &name, code.as_deref(), cx))
                .ok();
        })
        .detach();
    }

    fn sync_in(&mut self, folder: &Path, name: &str, code: Option<&str>, cx: &mut Context<Self>) {
        let conn = db(cx);
        let name = if name.is_empty() { "Computer" } else { name };
        let r = match code {
            None => sync::turn_on(&conn, folder, name).map(drop),
            Some(code) => {
                // the data here is replaced, so it is backed up first
                let dir = cx.global::<crate::root::DataDir>().0.clone();
                let to = settings::get(&conn, settings::BACKUP_FOLDER)
                    .ok()
                    .flatten()
                    .map_or_else(|| dir.join("Backups"), PathBuf::from);
                backup::backup(&conn, &dir.join("bagel.db"), &to)
                    .and_then(|_| sync::join(&conn, folder, code, name))
            }
        };
        self.done(r, cx);
        crate::sync::now(cx);
    }
}

/// A device id as a number, for element ids.
/// A device id as a number, for element ids.
fn id_number(id: &str) -> usize {
    usize::from_str_radix(id, 16).unwrap_or(0)
}
