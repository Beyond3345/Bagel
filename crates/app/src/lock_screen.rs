//! The lock screen (render 12). Nothing from the database is drawn behind it: no sidebar, no
//! title, no counts. The password (or the recovery key) unwraps the key off the UI thread, since
//! Argon2id is slow on purpose; with the fingerprint shortcut on, the system prompt shows first.

use std::path::PathBuf;

use bagel_core::db::Key;
use bagel_core::lock::{self, LockState};
use gpui_kit::component::TitleBar;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};

use crate::fingerprint;
use crate::theme::Hue;
use crate::ui;

/// Emitted with the unwrapped key.
pub struct Unlocked(pub Key);

pub struct LockScreen {
    dir: PathBuf,
    state: LockState,
    secret: Entity<InputState>,
    /// Typing the recovery key instead of the password.
    recovery: bool,
    busy: bool,
    problem: Option<String>,
    _sub: Subscription,
}

impl EventEmitter<Unlocked> for LockScreen {}

impl LockScreen {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let secret = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password")
        });
        secret.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&secret, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.try_secret(cx);
            }
        });
        let state = lock::lock_state(&dir).unwrap_or_default();
        let me = Self {
            dir,
            state,
            secret,
            recovery: false,
            busy: false,
            problem: None,
            _sub: sub,
        };
        if me.state.touch_id && fingerprint::AVAILABLE {
            Self::ask_fingerprint(cx);
        }
        me
    }

    fn done(&mut self, r: Result<Key, String>, cx: &mut Context<Self>) {
        self.busy = false;
        match r {
            Ok(key) => cx.emit(Unlocked(key)),
            Err(e) => {
                self.problem = Some(e);
                cx.notify();
            }
        }
    }

    fn try_secret(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let text = self.secret.read(cx).value().to_string();
        if text.is_empty() {
            return;
        }
        let (dir, recovery) = (self.dir.clone(), self.recovery);
        self.busy = true;
        self.problem = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            if recovery {
                lock::unlock_with_recovery(&dir, &text)
            } else {
                lock::unlock(&dir, &text)
            }
        });
        cx.spawn(async move |this, cx| {
            let r = task.await.map_err(|_| {
                if recovery {
                    "That recovery key didn't work. Check each group of four and try again. Your data is unchanged.".to_owned()
                } else {
                    "That password didn't work. Check Caps Lock and try again. Your data is unchanged.".to_owned()
                }
            });
            this.update(cx, |this, cx| this.done(r, cx)).ok();
        })
        .detach();
    }

    fn ask_fingerprint(cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            fingerprint::ask("unlock Bagel")?;
            lock::key_from_keychain().map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| this.done(r, cx)).ok();
        })
        .detach();
    }
}

impl Render for LockScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let (red, _) = t.hue(Hue::Red);
        let (label, other) = if self.recovery {
            ("or type your recovery key", "Use the password instead")
        } else {
            ("or type your password", "Forgot it? Use the recovery key")
        };
        let logo = div().flex().gap(px(4.)).children(
            [Hue::Blue, Hue::Emerald, Hue::Amber, Hue::Purple].map(|h| {
                let (stroke, _) = t.hue(h);
                div().size(px(14.)).rounded(px(4.)).bg(stroke)
            }),
        );
        let card = div()
            .w(px(340.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(12.))
            .child(logo)
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Bagel is locked"),
            )
            .when(self.state.touch_id && fingerprint::AVAILABLE, |c| {
                c.child(
                    ui::button(
                        "finger",
                        Some("finger"),
                        &format!("Unlock with {}", fingerprint::NAME),
                        &t,
                    )
                    .on_click(cx.listener(|_, _, _, cx| Self::ask_fingerprint(cx))),
                )
                .child(ui::muted(label, &t))
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).child(Input::new(&self.secret)))
                    .child(
                        ui::button(
                            "unlock",
                            None,
                            if self.busy { "Checking…" } else { "Unlock" },
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.try_secret(cx))),
                    ),
            )
            .when_some(self.problem.clone(), |c, p| {
                c.child(div().text_size(px(12.)).text_color(red).child(p))
            })
            .child(
                div()
                    .id("switch-secret")
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(t.faint)
                    .child(other)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.recovery = !this.recovery;
                        this.problem = None;
                        let ph = if this.recovery {
                            "XXXX-XXXX-…"
                        } else {
                            "Password"
                        };
                        this.secret.update(cx, |s, cx| {
                            s.set_value("", window, cx);
                            s.set_placeholder(ph, window, cx);
                            s.set_masked(!this.recovery, window, cx);
                        });
                        cx.notify();
                    })),
            );
        let _ = window;
        div()
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .flex()
            .flex_col()
            .child(TitleBar::new().h(px(36.)).bg(t.bg))
            .child(
                div()
                    .flex_grow(1.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .pb(px(36.))
                    .child(card),
            )
    }
}
