//! Security and Backup. Every change to the lock asks for the password first (Argon2id runs off
//! the UI thread). Switching encryption and restoring need the database closed, so they are
//! written as a pending change, Bagel closes, and the next open finishes them (see `root`).

use std::path::PathBuf;

use bagel_core::lock;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
    hsla, px,
};

use super::{Opt, SettingsPage, opt};
use crate::fingerprint;
use crate::root::{DataDir, PENDING, lock_state};
use crate::screens::files::short_path;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// What the password sheet is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    TurnOn,
    TurnOff,
    ChangePassword,
    TouchId(bool),
    Encrypt(bool),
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
            Self::NewRecovery => "Save a new recovery key",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::TurnOn => {
                "Choose a password of at least 8 characters. Bagel asks for it when it opens. A recovery key is shown next: keep it somewhere safe."
            }
            Self::TurnOff => {
                "Bagel will open straight to Today again. Type your password to confirm."
            }
            Self::ChangePassword => {
                "Your data is not re-encrypted; only the password that unlocks it changes."
            }
            Self::TouchId(true) => {
                "A copy of the key goes into this computer's keychain, guarded by your login. Your password always works too."
            }
            Self::TouchId(false) => {
                "The keychain copy is removed. Bagel asks for the password only."
            }
            Self::Encrypt(true) => {
                "Without your password or recovery key the data cannot be read, in backups and cloud folders too. A forgotten password and no recovery key means the data is gone. Bagel closes to finish; open it again and unlock."
            }
            Self::Encrypt(false) => {
                "The data file becomes ordinary SQLite again. The lock stays on. Bagel closes to finish; open it again and unlock."
            }
            Self::NewRecovery => "A new recovery key replaces the old one, which stops working.",
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::TurnOn => &["New password", "The same again"],
            Self::ChangePassword => &["Current password", "New password", "The same again"],
            _ => &["Password"],
        }
    }
}

/// What a finished sheet leads to.
enum Outcome {
    Done(String),
    Recovery(String),
    Quit,
}

#[derive(Default)]
pub struct Safety {
    pub(super) ask: Option<(Ask, Vec<Entity<InputState>>)>,
    pub(super) busy: bool,
    pub(super) error: Option<String>,
    /// A recovery key to show once.
    pub(super) shown_key: Option<String>,
    /// A backup chosen to restore, waiting for "Restore and close".
    pub(super) restore_from: Option<PathBuf>,
}

pub(super) fn dir(cx: &gpui_kit::App) -> PathBuf {
    cx.global::<DataDir>().0.clone()
}

fn run(ask: Ask, dir: &std::path::Path, v: &[String]) -> Result<Outcome, String> {
    let wrong = |_| "That password didn't work. Check Caps Lock and try again.".to_owned();
    let plain = |e: bagel_core::Error| e.to_string();
    let new_pw = |a: &str, b: &str| -> Result<(), String> {
        if a.chars().count() < 8 {
            return Err("Use at least 8 characters.".into());
        }
        if a != b {
            return Err("The two new passwords are different. Type them again.".into());
        }
        Ok(())
    };
    match ask {
        Ask::TurnOn => {
            new_pw(&v[0], &v[1])?;
            let rec = lock::turn_on_lock(dir, &v[0]).map_err(plain)?;
            Ok(Outcome::Recovery(rec.as_str().to_owned()))
        }
        Ask::ChangePassword => {
            let key = lock::unlock(dir, &v[0]).map_err(wrong)?;
            new_pw(&v[1], &v[2])?;
            lock::change_password(dir, &key, &v[1]).map_err(plain)?;
            Ok(Outcome::Done("Password changed.".into()))
        }
        _ => {
            let key = lock::unlock(dir, &v[0]).map_err(wrong)?;
            match ask {
                Ask::TurnOff => {
                    let _ = lock::forget_keychain();
                    lock::turn_off_lock(dir).map_err(plain)?;
                    Ok(Outcome::Done("The lock is off.".into()))
                }
                Ask::TouchId(on) => {
                    lock::set_touch_id(dir, on.then_some(&key)).map_err(plain)?;
                    Ok(Outcome::Done(format!(
                        "{} is {}.",
                        fingerprint::NAME,
                        if on { "on" } else { "off" }
                    )))
                }
                Ask::Encrypt(on) => {
                    std::fs::write(dir.join(PENDING), if on { "encrypt" } else { "decrypt" })
                        .map_err(|e| e.to_string())?;
                    Ok(Outcome::Quit)
                }
                _ => {
                    let rec = lock::new_recovery_key(dir, &key).map_err(plain)?;
                    Ok(Outcome::Recovery(rec.as_str().to_owned()))
                }
            }
        }
    }
}

impl SettingsPage {
    fn open_ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let fields: Vec<_> = ask
            .fields()
            .iter()
            .map(|ph| cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(*ph)))
            .collect();
        if let Some(f) = fields.first() {
            f.update(cx, |s, cx| s.focus(window, cx));
        }
        self.safety = Safety {
            ask: Some((ask, fields)),
            ..Safety::default()
        };
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some((ask, fields)) = &self.safety.ask else {
            return;
        };
        if self.safety.busy {
            return;
        }
        let (ask, values) = (
            *ask,
            fields
                .iter()
                .map(|f| f.read(cx).value().to_string())
                .collect::<Vec<_>>(),
        );
        let d = dir(cx);
        self.safety.busy = true;
        self.safety.error = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { run(ask, &d, &values) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                this.safety.busy = false;
                match r {
                    Ok(Outcome::Done(msg)) => {
                        this.safety = Safety::default();
                        cx.emit(crate::shell::Nav::Say(msg.into()));
                    }
                    Ok(Outcome::Recovery(key)) => {
                        this.safety = Safety {
                            shown_key: Some(key),
                            ..Safety::default()
                        }
                    }
                    Ok(Outcome::Quit) => cx.quit(),
                    Err(e) => this.safety.error = Some(e),
                }
                cx.emit(crate::shell::Nav::Changed);
                cx.notify();
            })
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
                if cfg!(windows) {
                    "Unlock with Windows Hello"
                } else {
                    "Unlock with Touch ID"
                },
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
            div()
                .flex()
                .gap(px(8.))
                .items_center()
                .when(s.encrypted, |d| {
                    d.child(
                        ui::ghost("recovery", None, "Save recovery key", t)
                            .on_click(ask(Ask::NewRecovery)),
                    )
                })
                .child(on_off("encrypt", s.encrypted, s.on, Ask::Encrypt)),
        ));
        out
    }

    #[allow(clippy::too_many_lines)] // the three sheets, read top to bottom
    pub(super) fn safety_sheet(
        &mut self,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        let (red, _) = t.hue(Hue::Red);
        let (title, body): (&str, Div) = if let Some((ask, fields)) = &self.safety.ask {
            let ask = *ask;
            (
                ask.title(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(ui::muted(ask.about(), t))
                    .children(fields.iter().map(Input::new))
                    .when_some(self.safety.error.clone(), |d, e| {
                        d.child(div().text_size(px(12.)).text_color(red).child(e))
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(ui::ghost("ask-cancel", None, "Cancel", t).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.safety = Safety::default();
                                    cx.notify();
                                }),
                            ))
                            .child(
                                ui::button(
                                    "ask-ok",
                                    None,
                                    if self.safety.busy {
                                        "Checking…"
                                    } else {
                                        "Continue"
                                    },
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                            ),
                    ),
            )
        } else if let Some(key) = self.safety.shown_key.clone() {
            let saved = key.clone();
            ("Your recovery key", div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(ui::muted("This recovery key opens Bagel if you forget your password. It is shown once. Save it to a file you keep elsewhere, or write it down.", t))
                .child(div().p(px(10.)).rounded(px(8.)).bg(t.subtle).font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(key))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(ui::ghost("key-save", Some("file"), "Save to file", t).on_click(cx.listener(move |_, _, window, cx| {
                            let home = std::env::var_os("HOME").map_or_default(PathBuf::from);
                            let path = cx.prompt_for_new_path(&home, Some("Bagel recovery key.txt"));
                            let text = format!("Bagel recovery key\n{saved}\n");
                            cx.spawn_in(window, async move |_, _| {
                                if let Ok(Ok(Some(p))) = path.await {
                                    let _ = std::fs::write(p, text);
                                }
                            })
                            .detach();
                        })))
                        .child(ui::button("key-done", None, "Done", t).on_click(cx.listener(|this, _, _, cx| {
                            this.safety = Safety::default();
                            cx.notify();
                        }))),
                )
            )
        } else {
            let file = self.safety.restore_from.clone()?;
            ("Restore from a backup", div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(ui::muted(format!("Bagel closes now. When you open it again, {} replaces your data. The data you have now is kept as bagel.db.before-restore.", short_path(&file)), t))
                .when_some(self.safety.error.clone(), |d, e| d.child(div().text_size(px(12.)).text_color(red).child(e)))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(ui::ghost("restore-cancel", None, "Cancel", t).on_click(cx.listener(|this, _, _, cx| {
                            this.safety = Safety::default();
                            cx.notify();
                        })))
                        .child(ui::button("restore-ok", None, "Restore and close", t).on_click(cx.listener(|this, _, _, cx| this.restore(cx)))),
                )
            )
        };
        Some(
            div()
                .id("safety-scrim")
                .occlude()
                .absolute()
                .inset_0()
                .bg(hsla(0., 0., 0., 0.18))
                .flex()
                .justify_center()
                .pt(px(60.))
                .px(px(16.))
                .child(
                    ui::sheet_card("safety-card", window, cx).child(
                        ui::panel(t)
                            .w(px(440.))
                            .max_w_full()
                            .rounded(px(12.))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(36.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(t.line)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title.to_owned()),
                            )
                            .child(div().px(px(16.)).py(px(14.)).child(body)),
                    ),
                ),
        )
    }
}
