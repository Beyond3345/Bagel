//! The window's root: the lock screen while locked, else the shell. It opens the database once
//! the key is known (an encrypted file needs it), and locks again after the idle time or on
//! "Lock now". The shell is kept while locked, so unlocking returns to the same screen.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use bagel_core::db::Key;
use bagel_core::lock;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div,
};

use crate::lock_screen::{LockScreen, Unlocked};
use crate::shell::{Db, Shell};

gpui_kit::actions!(bagel, [LockNow]);

/// The folder of `bagel.db` and the lock file, for screens that read the lock's state.
pub struct DataDir(pub PathBuf);

impl gpui_kit::Global for DataDir {}

/// The lock's current state (off when there is no lock file).
pub fn lock_state(cx: &gpui_kit::App) -> lock::LockState {
    lock::lock_state(&cx.global::<DataDir>().0).unwrap_or_default()
}

pub struct Root {
    dir: PathBuf,
    shell: Option<Entity<Shell>>,
    lock: Option<(Entity<LockScreen>, Subscription)>,
    last_input: Instant,
}

impl Root {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(DataDir(dir.clone()));
        let mut me = Self {
            dir,
            shell: None,
            lock: None,
            last_input: Instant::now(),
        };
        if lock::lock_state(&me.dir).unwrap_or_default().on {
            me.show_lock(window, cx);
        } else {
            me.open(None, window, cx);
        }
        // ponytail: polls every 30 s; sleep is caught on wake, when the idle time has passed
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this.update_in(cx, Root::check_idle).is_err() {
                    break;
                }
            }
        })
        .detach();
        me
    }

    /// Opens the database (first unlock only) and shows the shell.
    fn open(&mut self, key: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        self.lock = None;
        self.last_input = Instant::now();
        if self.shell.is_none() {
            let state = lock::lock_state(&self.dir).unwrap_or_default();
            let key = key.filter(|_| state.encrypted);
            match bagel_core::db::open(&self.dir.join("bagel.db"), key.as_ref()) {
                Ok(conn) => {
                    cx.set_global(Db(Rc::new(conn)));
                    self.shell = Some(cx.new(|cx| Shell::new(window, cx)));
                }
                Err(e) => {
                    tracing::error!(%e, "can't open the database");
                    self.show_lock(window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    fn show_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.dir.clone();
        let screen = cx.new(|cx| LockScreen::new(dir, window, cx));
        let sub = cx.subscribe_in(&screen, window, |this, _, Unlocked(key), window, cx| {
            this.open(Some(key.clone()), window, cx);
        });
        self.lock = Some((screen, sub));
        cx.notify();
    }

    fn lock_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.is_none() && lock::lock_state(&self.dir).unwrap_or_default().on {
            self.show_lock(window, cx);
        }
    }

    fn check_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = lock::lock_state(&self.dir).unwrap_or_default();
        let limit = state
            .idle_minutes
            .filter(|m| *m > 0)
            .map(|m| Duration::from_secs(u64::from(m) * 60));
        if state.on && limit.is_some_and(|l| self.last_input.elapsed() >= l) {
            self.lock_now(window, cx);
        }
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.lock.as_ref().map(|(s, _)| s.clone());
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &LockNow, window, cx| this.lock_now(window, cx)))
            // any click or key counts as activity for the idle lock
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.last_input = Instant::now()))
            .capture_key_down(cx.listener(|this, _, _, _| this.last_input = Instant::now()))
            .when_some(locked, gpui_kit::ParentElement::child)
            .when(self.lock.is_none(), |d| d.children(self.shell.clone()))
    }
}
