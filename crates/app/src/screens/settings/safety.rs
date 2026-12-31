//! Security. Every change to the lock asks for the password or the recovery key first (Argon2id
//! runs off the UI thread); until that is confirmed nothing is changed and Cancel stops it.
//! Switching encryption needs the database closed, so Root does it (`root::change`).

use std::path::{Path, PathBuf};

use bagel_core::db::Key;
use bagel_core::{Error, backup, lock};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::fingerprint;
use crate::restore::RestoreSheet;
use crate::root::{self, Change, DataDir, Told, lock_state};
use crate::sheet;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// What the password sheet is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    TurnOn,
    TurnOff,
    ChangePassword,
    TouchId(bool),
    Encrypt(bool),
    Renew,
    NewRecovery,
}

impl Ask {
    fn title(self) -> &'static str {
        match self {
            Self::TurnOn => "Turn the lock on",
            Self::TurnOff => "Turn the lock off",
            Self::ChangePassword => "Change password",
            Self::TouchId(true) => "Unlock with the fingerprint",
            Self::TouchId(false) => "Stop unlocking with the fingerprint",
            Self::Encrypt(true) => "Encrypt the data file",
            Self::Encrypt(false) => "Stop encrypting the data file",
            Self::Renew => "Encrypt again with a new key",
            Self::NewRecovery => "Make a new recovery key",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::TurnOn => {
                "Choose a password of at least 8 characters. Bagel asks for it when it opens. A recovery key is shown next: keep it somewhere safe."
            }
            Self::TurnOff => {
                "Bagel will open without asking for a password. Your data stays as it is."
            }
            Self::ChangePassword => {
                "Only the password that unlocks your data changes. Older backups still open with the old one, and so does your data for someone who has one of them. If somebody may know the old password, choose Encrypt again in Settings › Security afterwards."
            }
            Self::TouchId(true) => {
                "A copy of the key goes into this computer's keychain, guarded by your login. Your password always works too."
            }
            Self::TouchId(false) => {
                "The keychain copy is removed. Bagel asks for the password only."
            }
            Self::Encrypt(true) => {
                "Without your password or recovery key the data cannot be read, in backups and cloud folders too. A forgotten password and no recovery key means the data is gone. Older backups stay readable: Bagel lists them when it is done."
            }
            Self::Encrypt(false) => {
                "The data file becomes ordinary SQLite again, so anyone who can open the file can read it. The lock stays on."
            }
            Self::Renew => {
                "Your data gets a new key, so an older backup and its password or recovery key can no longer open it. Your password stays the same. A new recovery key is shown next, and unlocking with a fingerprint has to be turned on again."
            }
            Self::NewRecovery => {
                "The new key is shown next, and Bagel no longer takes the old one. Older backups still open with the old one, and so does your data for someone who has one of them, until you choose Encrypt again in Settings › Security."
            }
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::TurnOn => &["New password", "The same again"],
            Self::ChangePassword => &[
                "Current password or recovery key",
                "New password",
                "The same again",
            ],
            Self::Renew => &["Password"],
            _ => &["Password or recovery key"],
        }
    }
}

/// What a finished sheet leads to.
enum Outcome {
    Done(String),
    Recovery(lock::Secret),
}

#[derive(Default)]
pub struct Safety {
    ask: Option<(Ask, Vec<Entity<InputState>>)>,
    /// The password is being checked; dropping this (Cancel, or leaving) stops it.
    checking: Option<Task<()>>,
    /// The password was right and the change is being made: too late to cancel.
    saving: bool,
    error: Option<String>,
    /// "Restore from a backup".
    restore: Option<(Entity<RestoreSheet>, Subscription)>,
    /// The sheet's own focus, so a click beside the fields keeps Escape working.
    focus: Option<FocusHandle>,
    /// Enter in the password fields.
    _subs: Vec<Subscription>,
}

pub(super) fn dir(cx: &gpui_kit::App) -> PathBuf {
    cx.global::<DataDir>().0.clone()
}

/// Checks what was typed, changing nothing. Gives the lock's key, except when the lock is new.
fn confirm(ask: Ask, dir: &Path, v: &[lock::Secret]) -> Result<Option<Key>, String> {
    let new = match ask {
        Ask::TurnOn => Some((&v[0], &v[1])),
        Ask::ChangePassword => Some((&v[1], &v[2])),
        _ => None,
    };
    // the quick checks first
    if let Some((a, b)) = new {
        if a.chars().count() < 8 {
            return Err("Use at least 8 characters for the new password.".into());
        }
        if a != b {
            return Err("The two new passwords are different. Type them again.".into());
        }
    }
    if ask == Ask::TurnOn {
        return Ok(None);
    }
    let key = if ask == Ask::Renew {
        // the new key is wrapped by the password
        lock::unlock(dir, &v[0]).map_err(|_| {
            Error::Rule("That password is not right. The recovery key doesn't work here.".into())
        })
    } else {
        lock::unlock_any(dir, &v[0])
    };
    key.map(Some).map_err(|e| e.to_string())
}

/// Makes the change, once `confirm` passed.
fn apply(
    ask: Ask,
    dir: &Path,
    key: Option<&Key>,
    v: &[lock::Secret],
) -> bagel_core::Result<Outcome> {
    let Some(key) = key else {
        return lock::turn_on_lock(dir, &v[0]).map(Outcome::Recovery);
    };
    Ok(match ask {
        Ask::ChangePassword => {
            lock::change_password(dir, key, &v[1])?;
            Outcome::Done("Password changed.".into())
        }
        Ask::TurnOff => {
            let _ = lock::forget_keychain();
            lock::turn_off_lock(dir)?;
            Outcome::Done("The lock is off.".into())
        }
        Ask::TouchId(on) => {
            lock::set_touch_id(dir, on.then_some(key))?;
            Outcome::Done(format!(
                "{} is {}.",
                fingerprint::NAME,
                if on { "on" } else { "off" }
            ))
        }
        // encrypting is Root's (see `commit`)
        Ask::TurnOn | Ask::Encrypt(_) | Ask::Renew | Ask::NewRecovery => {
            Outcome::Recovery(lock::new_recovery_key(dir, key)?)
        }
    })
}

impl Safety {
    pub(super) fn restoring(sheet: Entity<RestoreSheet>, closed: Subscription) -> Self {
        Self {
            restore: Some((sheet, closed)),
            ..Self::default()
        }
    }
}

impl SettingsPage {
    fn open_ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        if self.safety.saving {
            return;
        }
        let fields: Vec<_> = ask
            .fields()
            .iter()
            .map(|ph| cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(*ph)))
            .collect();
        if let Some(f) = fields.first() {
            f.update(cx, |s, cx| s.focus(window, cx));
        }
        let subs = fields
            .iter()
            .map(|f| {
                cx.subscribe_in(f, window, |this, _, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.submit(window, cx);
                    }
                })
            })
            .collect();
        self.safety = Safety {
            ask: Some((ask, fields)),
            focus: Some(cx.focus_handle()),
            _subs: subs,
            ..Safety::default()
        };
        cx.notify();
    }

    fn close_ask(&mut self, cx: &mut Context<Self>) {
        if !self.safety.saving {
            self.safety = Safety::default();
            cx.notify();
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ask, fields)) = &self.safety.ask else {
            return;
        };
        if self.safety.checking.is_some() || self.safety.saving {
            return;
        }
        let ask = *ask;
        let values: Vec<_> = fields
            .iter()
            .map(|f| lock::Secret::new(f.read(cx).value().to_string()))
            .collect();
        let d = dir(cx);
        self.safety.error = None;
        let check = cx.background_spawn(async move {
            let key = confirm(ask, &d, &values)?;
            Ok::<_, String>((key, values))
        });
        self.safety.checking = Some(cx.spawn_in(window, async move |this, cx| {
            let r = check.await;
            this.update_in(cx, |this, window, cx| {
                this.safety.checking = None;
                match r {
                    Ok((key, values)) => this.commit(ask, key, values, window, cx),
                    Err(e) => {
                        this.safety.error = Some(e);
                        // a refused password: the next try replaces it
                        if let Some((_, fields)) = &this.safety.ask {
                            fields[0].update(cx, |s, cx| s.select_all(window, cx));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The change itself. It finishes even if the page is left meanwhile, and Root shows a new
    /// recovery key, so the key can't be lost on the way.
    fn commit(
        &mut self,
        ask: Ask,
        key: Option<Key>,
        values: Vec<lock::Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Ask::Encrypt(on), Some(key)) = (ask, &key) {
            self.safety = Safety::default();
            return root::change(Change::Encrypt(on, key.clone()), window, cx);
        }
        if let (Ask::Renew, Some(key), Some(password)) = (ask, &key, values.first()) {
            self.safety = Safety::default();
            return root::change(Change::Renew(key.clone(), password.clone()), window, cx);
        }
        self.safety.saving = true;
        let d = dir(cx);
        let work = cx.background_spawn(async move { apply(ask, &d, key.as_ref(), &values) });
        cx.spawn_in(window, async move |this, cx| {
            let r = work.await;
            let failed = r.as_ref().err().map(ui::plain);
            let here = this.update(cx, |this, cx| {
                this.safety.saving = false;
                if failed.is_none() {
                    this.safety = Safety::default();
                }
                this.safety.error.clone_from(&failed);
                cx.emit(crate::shell::Nav::Changed);
                cx.notify();
            });
            cx.update(|window, cx| match r {
                Ok(Outcome::Recovery(key)) => root::tell(Told::recovery_key(key), window, cx),
                Ok(Outcome::Done(msg)) => root::say(msg, window, cx),
                Err(e) if here.is_err() => root::say(e.to_string(), window, cx),
                Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Lists the copies that encryption didn't reach.
    fn look_for_copies(window: &mut Window, cx: &mut Context<Self>) {
        let d = dir(cx);
        let folders = backup::folders(Some(&db(cx)), &d);
        let look = cx.background_spawn(async move { backup::readable_copies(&d, &folders) });
        cx.spawn_in(window, async move |_, cx| {
            let copies = look.await;
            cx.update(|window, cx| root::tell(Told::readable(copies), window, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn security(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let s = lock_state(cx);
        let ask = |a: Ask| {
            cx.listener(
                move |this: &mut Self, _: &gpui_kit::ClickEvent, window, cx| {
                    this.open_ask(a, window, cx);
                },
            )
        };
        let on_off =
            |id: &'static str, on: bool, enabled: bool, turn: fn(bool) -> Ask| -> AnyElement {
                let me = cx.entity();
                ui::seg(
                    id,
                    &["On", "Off"],
                    usize::from(!on),
                    t,
                    move |i, window, cx| {
                        let want = i == 0;
                        if enabled && want != on {
                            me.update(cx, |this, cx| this.open_ask(turn(want), window, cx));
                        }
                    },
                )
                .when(!enabled, |d| d.opacity(0.5))
                .into_any_element()
            };
        let mut out = vec![opt(
            "Lock when the app opens",
            if s.encrypted {
                "Asks for your password before anything is shown. Stays on while encryption is on."
            } else {
                "Asks for your password before anything is shown."
            },
            div()
                .flex()
                .gap(px(8.))
                .items_center()
                .when(s.on, |d| {
                    d.child(
                        ui::ghost("change-pw", None, "Change password", t)
                            .on_click(ask(Ask::ChangePassword)),
                    )
                })
                .child(on_off("lock", s.on, !s.encrypted, |on| {
                    if on { Ask::TurnOn } else { Ask::TurnOff }
                })),
        )];
        if s.on && fingerprint::AVAILABLE {
            out.push(opt(
                "Unlock with Touch ID",
                "A shortcut. Your password always works too.",
                on_off("touch", s.touch_id, true, Ask::TouchId),
            ));
        }
        if s.on {
            let minutes = [None, Some(5), Some(15), Some(30), Some(60)];
            let i = minutes
                .iter()
                .position(|m| *m == s.idle_minutes.filter(|m| *m > 0))
                .unwrap_or(0);
            out.push(opt(
                "Lock again when idle",
                "Locks after this long without a click or key. Also locks after the computer sleeps that long.",
                ui::seg("idle", &["Never", "5 min", "15 min", "30 min", "1 hour"], i, t, Self::pick(cx, move |this, i, _, cx| {
                    let r = lock::set_idle_minutes(&dir(cx), minutes[i]);
                    this.done(r, cx);
                })),
            ));
        }
        out.push(opt(
            "Encrypt the data file",
            if s.on {
                "The file cannot be read without your password, in backups and cloud folders too."
            } else {
                "Needs the lock. Turn the lock on first."
            },
            on_off("encrypt", s.encrypted, s.on, Ask::Encrypt),
        ));
        if s.on {
            out.push(opt(
                "Recovery key",
                "Opens Bagel if you forget your password. A new one replaces the one you have.",
                ui::ghost("recovery", None, "Make a new key", t).on_click(ask(Ask::NewRecovery)),
            ));
        }
        if s.encrypted {
            out.push(opt(
                "New encryption key",
                "For when somebody may know an old password or recovery key and have an older backup.",
                ui::ghost("renew", None, "Encrypt again", t).on_click(ask(Ask::Renew)),
            ));
            out.push(opt(
                "Readable copies",
                "Backups made before encryption, and files you handed in, can still be read without a password.",
                ui::ghost("copies", None, "Look for copies", t)
                    .on_click(cx.listener(|_, _, window, cx| Self::look_for_copies(window, cx))),
            ));
        }
        out
    }

    pub(super) fn safety_sheet(
        &mut self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some((restore, _)) = &self.safety.restore {
            return Some(restore.clone().into_any_element());
        }
        let (ask, fields) = self.safety.ask.as_ref()?;
        let label = if self.safety.saving {
            "Saving…"
        } else if self.safety.checking.is_some() {
            "Checking…"
        } else {
            "Continue"
        };
        let body = sheet::body()
            .child(ui::muted(ask.about(), t))
            .children(fields.iter().map(Input::new))
            .children(self.safety.error.clone().map(|e| sheet::error(e, t)))
            .child(
                sheet::buttons()
                    .when(!self.safety.saving, |d| {
                        d.child(
                            ui::ghost("ask-cancel", None, "Cancel", t)
                                .on_click(cx.listener(|this, _, _, cx| this.close_ask(cx))),
                        )
                    })
                    .child(
                        ui::button("ask-ok", None, label, t)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            );
        let focus = self.safety.focus.clone()?;
        let me = cx.entity();
        let escape = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, Self::close_ask);
        };
        Some(sheet::sheet(ask.title(), body, &focus, Some(escape), t, cx).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recovery_key_sets_a_new_password_and_checking_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("bagel-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let typed = |v: &[&str]| -> Vec<lock::Secret> {
            v.iter()
                .map(|s| lock::Secret::new((*s).to_owned()))
                .collect()
        };
        let first = typed(&["first password", "first password"]);
        assert!(confirm(Ask::TurnOn, &dir, &first).unwrap().is_none());
        assert!(!lock::lock_state(&dir).unwrap().on, "only checked");
        let Ok(Outcome::Recovery(recovery)) = apply(Ask::TurnOn, &dir, None, &first) else {
            panic!("no recovery key");
        };
        let new = typed(&[&recovery, "second password", "second password"]);
        let key = confirm(Ask::ChangePassword, &dir, &new).unwrap();
        assert!(lock::unlock(&dir, "first password").is_ok(), "only checked");
        apply(Ask::ChangePassword, &dir, key.as_ref(), &new).unwrap();
        assert!(lock::unlock(&dir, "second password").is_ok());
        let short = typed(&[&recovery, "short", "short"]);
        assert!(confirm(Ask::ChangePassword, &dir, &short).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
