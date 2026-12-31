//! The lock screen (render 12). Nothing from the database is drawn behind it: no sidebar, no
//! title, no counts. The password (or the recovery key) unwraps the key off the UI thread, since
//! Argon2id is slow on purpose; with the fingerprint shortcut on, the system prompt shows first.

use std::path::PathBuf;

use bagel_core::db::Key;
use bagel_core::lock::{self, LockState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, img, px,
};

use crate::fingerprint::{self, Refused};
use crate::theme::Hue;
use crate::ui;

/// Emitted with the unwrapped key, and whether the recovery key gave it.
pub struct Unlocked(pub Key, pub bool);

pub struct LockScreen {
    dir: PathBuf,
    state: LockState,
    secret: Entity<InputState>,
    /// Typing the recovery key instead of the password.
    recovery: bool,
    busy: bool,
    problem: Option<String>,
    /// The fingerprint prompt has shown by itself, or shouldn't.
    offered: bool,
    _subs: [Subscription; 2],
}

impl EventEmitter<Unlocked> for LockScreen {}

impl LockScreen {
    /// `offer` lets the fingerprint prompt show by itself, once Bagel's window is in front.
    pub fn new(dir: PathBuf, offer: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let secret = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password")
        });
        secret.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&secret, window, |this, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.try_secret(window, cx);
            }
        });
        let state = lock::lock_state(&dir).unwrap_or_default();
        // over another app, or straight after "Lock now", the prompt would only be in the way
        let front = cx.observe_window_activation(window, Self::offer_fingerprint);
        let mut me = Self {
            dir,
            secret,
            recovery: false,
            busy: false,
            problem: None,
            offered: !(offer && state.touch_id && fingerprint::AVAILABLE),
            state,
            _subs: [sub, front],
        };
        me.offer_fingerprint(window, cx);
        me
    }

    fn offer_fingerprint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() && !std::mem::replace(&mut self.offered, true) {
            Self::ask_fingerprint(cx);
        }
    }

    fn done(&mut self, r: Result<(Key, bool), String>, cx: &mut Context<Self>) {
        self.busy = false;
        match r {
            Ok((key, recovery)) => cx.emit(Unlocked(key, recovery)),
            Err(e) => {
                self.problem = Some(e);
                cx.notify();
            }
        }
    }

    fn try_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                lock::unlock_with_recovery(&dir, &text).map(|key| (key, true))
            } else {
                // the recovery key works here too
                lock::unlock_any(&dir, &text).map(|key| (key, lock::is_recovery_key(&dir, &text)))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await.map_err(|e| ui::plain(&e));
            this.update_in(cx, |this, window, cx| {
                if r.is_err() {
                    // the next try replaces this one, and an arrow key still puts one slip right
                    (this.secret).update(cx, |s, cx| s.select_all(window, cx));
                }
                this.done(r, cx);
            })
            .ok();
        })
        .detach();
    }

    /// A pressed button takes the keyboard; the field gets it back, ready to type.
    fn to_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.secret.update(cx, |s, cx| s.focus(window, cx));
    }

    fn ask_fingerprint(cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            fingerprint::ask("unlock Bagel")?;
            lock::key_from_keychain().map_err(|e| Refused::Because(e.to_string()))
        });
        cx.spawn(async move |this, cx| {
            let r = match task.await {
                Ok(key) => Ok((key, false)),
                Err(Refused::Because(why)) => Err(why),
                Err(Refused::Cancelled) => return,
            };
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
        let logo = img(crate::assets::LOGO).size(px(56.));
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.to_field(window, cx);
                        Self::ask_fingerprint(cx);
                    })),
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
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.to_field(window, cx);
                            this.try_secret(window, cx);
                        })),
                    ),
            )
            .when_some(self.problem.clone(), |c, p| {
                c.child(div().text_size(px(12.)).text_color(red).child(p))
            })
            .child(
                ui::text_action("switch-secret", other, &t)
                    .text_size(px(12.))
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
                        this.to_field(window, cx);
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
            .child(crate::menu::title_bar().h(px(36.)).bg(t.bg))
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
