//! "Restore from a backup", from Settings and from the screen shown when the data can't be
//! opened. The backup is chosen, unlocked with its own password when it is encrypted, checked and
//! described, all before anything is closed or changed.

use std::path::{Path, PathBuf};

use bagel_core::backup::{self, Checked};
use bagel_core::db::{self, Key};
use bagel_core::lock;
use chrono::NaiveDateTime;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window, div, px,
};

use crate::root::{Change, DataDir, SYNC_JOIN, SYNC_KEEP, change, lock_words};
use crate::screens::files::short_path;
use crate::sheet;
use crate::shell::{Db, db};
use crate::theme::BagelTheme;
use crate::ui;

/// Backups offered before the file window is needed: on a Mac it hides Bagel's data folder.
const OFFERED: usize = 5;

pub struct Closed;

enum Step {
    Choose,
    /// The chosen backup is encrypted.
    Password(PathBuf),
    Ready(PathBuf, Option<Key>, Checked),
}

pub struct RestoreSheet {
    dir: PathBuf,
    step: Step,
    recent: Vec<(PathBuf, NaiveDateTime)>,
    secret: Entity<InputState>,
    /// The check that is running; dropping it cancels.
    task: Option<Task<()>>,
    error: Option<String>,
    focus: FocusHandle,
    _sub: Subscription,
}

impl EventEmitter<Closed> for RestoreSheet {}

/// "26 Dec 2026, 14:05".
pub fn when(t: NaiveDateTime) -> String {
    t.format("%-d %b %Y, %H:%M").to_string()
}

fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// The line a backup is recognised by.
fn describe(c: &Checked) -> String {
    let made = c.made.map_or_else(
        || "Date unknown".to_owned(),
        |t| format!("Made {}", when(t)),
    );
    let version = c
        .version
        .as_ref()
        .map_or_else(|| "an older Bagel".to_owned(), |v| format!("Bagel {v}"));
    format!(
        "{made} with {version}. It has {} and {}.",
        counted(c.terms, "term"),
        counted(c.courses, "course")
    )
}

impl RestoreSheet {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dir = cx.global::<DataDir>().0.clone();
        let secret = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password or recovery key")
        });
        let sub = cx.subscribe_in(&secret, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.unlock(window, cx);
            }
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let folders = if cx.has_global::<Db>() {
            backup::folders(Some(&db(cx)), &dir)
        } else {
            backup::folders(None, &dir)
        };
        // a cloud folder may be slow to list
        let recent = cx.background_spawn(async move { backup::recent(&folders, OFFERED) });
        cx.spawn(async move |this, cx| {
            let recent = recent.await;
            this.update(cx, |this, cx| {
                this.recent = recent;
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            dir,
            step: Step::Choose,
            recent: Vec::new(),
            secret,
            task: None,
            error: None,
            focus,
            _sub: sub,
        }
    }

    fn browse(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            let Some(p) = p.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.pick(p, window, cx))
                .ok();
        })
        .detach();
    }

    fn pick(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.step = Step::Choose;
        self.secret.update(cx, |s, cx| s.set_value("", window, cx));
        self.look(file, None, window, cx);
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Password(file) = &self.step else {
            return;
        };
        let secret = lock::Secret::new(self.secret.read(cx).value().to_string());
        if self.task.is_none() && !secret.is_empty() {
            self.look(file.clone(), Some(secret), window, cx);
        }
    }

    /// Checks the backup, or finds that it needs its password first.
    fn look(
        &mut self,
        file: PathBuf,
        secret: Option<lock::Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let dir = self.dir.clone();
        let look = cx.background_spawn(async move {
            let r = look(&file, &dir, secret.as_ref());
            (file, r)
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (file, r) = look.await;
            this.update_in(cx, |this, window, cx| {
                this.task = None;
                match r {
                    Ok(Some((key, checked))) => {
                        this.step = Step::Ready(file, key, checked);
                        window.focus(&this.focus, cx);
                    }
                    Ok(None) => {
                        this.step = Step::Password(file);
                        this.secret.update(cx, |s, cx| s.focus(window, cx));
                    }
                    Err(e) => {
                        this.error = Some(ui::plain(&e));
                        // a refused password: the next try replaces it
                        this.secret.update(cx, |s, cx| s.select_all(window, cx));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Step::Ready(file, key, _) = std::mem::replace(&mut self.step, Step::Choose) {
            change(Change::Restore { file, key }, window, cx);
            cx.emit(Closed);
        }
    }

    fn choices(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        sheet::body()
            .child(ui::muted(
                "Choose the backup to go back to. It is checked first, and nothing changes until you confirm.",
                t,
            ))
            .children(self.recent.iter().enumerate().map(|(i, (path, made))| {
                let file = path.clone();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let why = if name.contains("before-restore") {
                    "Kept before a restore"
                } else if name.starts_with("Bagel-auto-") {
                    "Automatic backup"
                } else {
                    "Backup"
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(when(*made))
                            .child(ui::muted(why, t)),
                    )
                    .child(
                        ui::ghost(("pick-backup", i), None, "Choose", t).on_click(cx.listener(
                            move |this, _, window, cx| this.pick(file.clone(), window, cx),
                        )),
                    )
            }))
    }
}

/// `None` when the backup is encrypted and there is no `secret` yet.
fn look(
    file: &Path,
    dir: &Path,
    secret: Option<&lock::Secret>,
) -> bagel_core::Result<Option<(Option<Key>, Checked)>> {
    let encrypted = file.is_file() && db::is_encrypted(file)?;
    let key = match secret {
        None if encrypted => return Ok(None),
        Some(secret) if encrypted => Some(lock::unlock_backup(file, dir, secret)?),
        _ => None,
    };
    let checked = backup::check(file, dir, key.as_ref())?;
    Ok(Some((key, checked)))
}

impl Render for RestoreSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let mut buttons = sheet::buttons().child(
            ui::ghost("restore-cancel", None, "Cancel", &t)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
        );
        let browse = if matches!(self.step, Step::Choose) {
            "Choose a file"
        } else {
            "Choose another"
        };
        buttons = buttons.child(
            ui::ghost("restore-file", Some("file"), browse, &t)
                .on_click(cx.listener(|_, _, window, cx| Self::browse(window, cx))),
        );
        let mut body = match &self.step {
            Step::Choose => self.choices(&t, cx),
            Step::Password(file) => {
                buttons = buttons.child(
                    ui::button("restore-unlock", None, "Check backup", &t)
                        .on_click(cx.listener(|this, _, window, cx| this.unlock(window, cx))),
                );
                sheet::body()
                    .child(ui::muted(short_path(file), &t))
                    .child("This backup is encrypted. Type the password from when it was made, or its recovery key.")
                    .child(Input::new(&self.secret))
            }
            Step::Ready(file, _, checked) => {
                buttons = buttons.child(
                    ui::button("restore-ok", None, "Restore", &t)
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                );
                sheet::body()
                    .child(ui::muted(short_path(file), &t))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(describe(checked)),
                    )
                    .child("It replaces everything in Bagel now. The data you have now is kept as a file beside it.")
                    .child(ui::muted(lock_words(checked.lock), &t))
                    .child(ui::muted(format!("If you use sync, it is turned off on this computer. {SYNC_JOIN} {SYNC_KEEP}"), &t))
            }
        };
        if self.task.is_some() {
            body = body.child(ui::muted("Checking the backup…", &t));
        }
        if let Some(e) = &self.error {
            body = body.child(sheet::error(e.clone(), &t));
        }
        let me = cx.entity();
        sheet::sheet(
            "Restore from a backup",
            body.child(buttons),
            &self.focus,
            Some(move |_: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |_, cx| cx.emit(Closed));
            }),
            &t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_described_in_one_line() {
        let made =
            chrono::NaiveDate::from_ymd_opt(2026, 12, 6).and_then(|d| d.and_hms_opt(9, 5, 0));
        let c = Checked {
            made,
            version: Some("1.2.0".into()),
            terms: 1,
            courses: 4,
            lock: backup::LockAfter::Off,
        };
        assert_eq!(
            describe(&c),
            "Made 6 Dec 2026, 09:05 with Bagel 1.2.0. It has 1 term and 4 courses."
        );
    }
}
