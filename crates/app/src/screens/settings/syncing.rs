//! Settings › Sync: turn sync on (or join another computer's), add and remove devices, and see
//! what sync changed: conflicts, and rows another device removed, with Restore.

mod join;

use std::path::{Path, PathBuf};

use bagel_core::{files, sync};
use gpui_kit::component::input::{Enter, Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{BACKUP, FILES, Opt, SettingsPage, opt};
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
    /// A join waiting for the user's yes: it replaces this computer's data.
    joining: Option<Joining>,
    /// Turning on where a sync folder is already, waiting for the user's yes to a new one.
    starting: Option<(PathBuf, String)>,
    /// A copy in the sync folder that can't be joined, offered to restore, and when it was made
    /// (Unix milliseconds).
    left: Option<(Joining, u64)>,
    /// The folder a join was tried with won't do: another can be chosen.
    refused: bool,
    /// What is being done to this computer's data just now.
    busy: Option<&'static str>,
    /// The device whose Remove was clicked, waiting for a yes.
    removing: Option<String>,
}

#[derive(Clone)]
struct Joining {
    folder: PathBuf,
    code: String,
    name: String,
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
            .map_or_default(|h| h.trim().split('.').next().unwrap_or_default().to_owned());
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
            joining: None,
            starting: None,
            left: None,
            refused: false,
            busy: None,
            removing: None,
        }
    }

    /// Leaving the pane: no sync code stays on screen, and nothing half-asked waits there.
    pub fn leave(&mut self, window: &mut Window, cx: &mut Context<SettingsPage>) {
        (self.shown, self.joining, self.removing) = (None, None, None);
        (self.starting, self.left, self.refused) = (None, None, false);
        self.code.update(cx, |s, cx| s.set_value("", window, cx));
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
    fn join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.sync.code.read(cx).value().to_string();
        self.sync_start(Some(code), window, cx);
    }

    pub(super) fn syncing(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        if let Some(what) = self.sync.busy {
            return vec![opt(what, "Bagel may not answer for a moment.", div())];
        }
        let conn = db(cx);
        if !sync::is_on(&conn).unwrap_or(false) {
            return self.sync_off(t, cx);
        }
        let folder = sync::state_folder(&conn).ok().flatten().unwrap_or_default();
        let s = crate::sync::syncer(cx).read(cx);
        let stopped = sync::stopped(&conn).ok().flatten();
        let status = match (&s.error, s.last) {
            _ if stopped.is_some() => "Stopped: see below.".into(),
            (Some(e), _) => format!("The last sync failed: {e}"),
            (None, Some(t)) => format!("Last synced {}.", t.format("%H:%M")),
            (None, None) => "Syncing…".into(),
        };
        let again = stopped.or_else(|| crate::sync::join_again(s.report.as_ref()?));
        let problems = s.report.as_ref().map_or_default(crate::sync::problems);
        let mut out = vec![opt(
            "Sync",
            format!(
                "On, through {}. Syncs at launch, a few seconds after each change, every minute and on quit. {status}",
                short_path(&Path::new(&folder).join(sync::vault::DIR))
            ),
            div()
                .flex()
                .flex_wrap()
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
                    ui::ghost("sync-folder", Some("folder"), "Choose folder", t)
                        .on_click(cx.listener(|_, _, w, cx| Self::move_sync(w, cx))),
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
        if let Some(why) = again {
            out.push(self.confirm_join(t, cx).unwrap_or_else(|| {
                opt(
                    "Join again",
                    why,
                    ui::button("sync-rejoin", Some("sync"), "Join again", t)
                        .on_click(cx.listener(|this, _, _, cx| this.join_again(cx))),
                )
            }));
        }
        if files::unknown(&conn).unwrap_or(false) {
            out.push(opt(
                "Files from your other computer",
                "Your courses link to files in a University folder that isn't chosen on this computer yet. Choose the same one here, and they open.",
                ui::button("sync-files", Some("folder"), "Choose it in Files", t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.pane = FILES;
                        cx.notify();
                    }),
                ),
            ));
        }
        if !problems.is_empty() {
            out.push(opt("Needs attention", problems.join("\n"), div()));
        }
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
        out.push(stacked(
            "Devices",
            "Each device's sync files are deleted once every device here has read them. Remove a device you no longer use, so it stops holding them back; it can join again later.",
            self.devices(t, cx),
        ));
        out.push(opt(
            "Sync is not a backup",
            "What is deleted here is deleted on your other computers too, and without any of them the sync folder doesn't give your data back. Choose a backup folder as well, best in a cloud drive.",
            ui::ghost("sync-backup", None, "Backup settings", t).on_click(cx.listener(
                |this, _, _, cx| {
                    this.pane = BACKUP;
                    cx.notify();
                },
            )),
        ));
        out.extend(Self::history(t, cx));
        out
    }

    /// This computer, then each other one with when it last synced, when its changes last
    /// arrived here and whether it has this computer's.
    fn devices(&self, t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let conn = db(cx);
        let now = chrono::Local::now();
        let line = |name: String, detail: String| {
            div()
                .flex_grow(1.)
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(name),
                )
                .child(ui::muted(detail, t))
        };
        let mut list = div().w_full().flex().flex_col().gap(px(6.));
        if let Some(name) = sync::this_name(&conn).ok().flatten() {
            list = list.child(line(name, "This computer".into()));
        }
        for p in sync::peers_seen(&conn).unwrap_or_default() {
            let (id, name) = (p.device.id.clone(), p.device.name.clone());
            let number = id_number(&id);
            let row = div().w_full().flex().items_center().gap(px(8.));
            if self.sync.removing.as_ref() == Some(&id) {
                let ask = format!(
                    "Remove {name}? It stops syncing and has to join again. Its own data stays on it."
                );
                list =
                    list.child(
                        row.child(div().flex_grow(1.).min_w_0().child(ask))
                            .child(
                                ui::button(("remove-device-yes", number), None, "Remove", t)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.sync.removing = None;
                                        let r = sync::remove_device(&db(cx), &id);
                                        this.done(r, cx);
                                        crate::sync::now(cx);
                                    })),
                            )
                            .child(
                                ui::ghost(("remove-device-no", number), None, "Cancel", t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sync.removing = None;
                                        cx.notify();
                                    })),
                            ),
                    );
                continue;
            }
            let detail = format!(
                "Last synced {} · {} · {}",
                crate::sync::when(p.device.seen, now),
                p.got.map_or_else(
                    || "no changes received from it yet".to_owned(),
                    |g| format!("changes last received {}", crate::sync::when(g, now)),
                ),
                if p.up_to_date {
                    "has this computer's changes"
                } else {
                    "hasn't read this computer's latest changes yet"
                },
            );
            let days =
                (now.timestamp_millis() - i64::try_from(p.device.seen).unwrap_or(0)) / 86_400_000;
            list = list.child(
                row.child(line(name, detail))
                    .when(days >= 60, |r| {
                        r.child(ui::tag(
                            "Not seen for 60 days",
                            Some(crate::theme::Hue::Amber),
                            t,
                        ))
                    })
                    .child(
                        ui::ghost(("remove-device", number), None, "Remove", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.sync.removing = Some(id.clone());
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        list
    }

    fn history(t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let conflicts = sync::conflicts(&conn).unwrap_or_default();
        let removed = sync::removed(&conn).unwrap_or_default();
        let mut out = Vec::new();
        if !conflicts.is_empty() {
            let mut list = div().flex().flex_col().gap(px(4.));
            for c in conflicts.iter().take(8) {
                let at = c.at.replace('T', " ");
                let said = if let Some(name) = c.same_file() {
                    format!(
                        "{name} was added on two computers. If those are two files, your drive may have renamed one: link that one too. ({at})"
                    )
                } else {
                    format!(
                        "{} · {}: kept {}, replaced {} ({at})",
                        c.table.replace('_', " "),
                        c.column.replace('_', " "),
                        c.kept,
                        c.replaced,
                    )
                };
                list = list.child(ui::muted(said, t));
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
            self.confirm_new(t, cx).unwrap_or_else(|| opt(
                "Sync",
                about,
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(180.))
                            .on_action(cx.listener(|this, _: &Enter, w, cx| {
                                this.sync_start(None, w, cx);
                            }))
                            .child(Input::new(&self.sync.name)),
                    )
                    .child(
                        ui::button("sync-on", Some("sync"), "Turn on", t)
                            .on_click(cx.listener(|this, _, w, cx| this.sync_start(None, w, cx))),
                    ),
            )),
            self.confirm_join(t, cx).or_else(|| self.offer_copy(t, cx)).unwrap_or_else(|| opt(
                "Join another computer",
                "Already syncing Bagel elsewhere? Choose Add a device there, then type its sync code here and choose the same folder. This computer's Bagel data is backed up, then replaced by the other computer's.",
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(240.))
                            .on_action(cx.listener(|this, _: &Enter, w, cx| this.join(w, cx)))
                            .child(Input::new(&self.sync.code)),
                    )
                    .child(
                        ui::ghost("sync-join", Some("folder"), "Choose folder and join", t)
                            .on_click(cx.listener(|this, _, w, cx| this.join(w, cx))),
                    )
                    .when(self.sync.refused, |d| {
                        d.child(
                            ui::ghost("sync-join-other", Some("folder"), "Another folder", t)
                                .on_click(cx.listener(|this, _, w, cx| {
                                    let code = this.sync.code.read(cx).value().to_string();
                                    Self::choose_folder(Some(code), w, cx);
                                })),
                        )
                    }),
            )),
        ]
    }
}

/// A device id as a number, for element ids.
fn id_number(id: &str) -> usize {
    usize::from_str_radix(id, 16).unwrap_or(0)
}
