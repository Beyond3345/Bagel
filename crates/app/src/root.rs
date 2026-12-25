//! The window's root: the lock screen while locked, else the shell. It opens the database once
//! the key is known (an encrypted file needs it), and locks again after the idle time or on
//! "Lock now". The shell is kept while locked, so unlocking returns to the same screen.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use bagel_core::lock;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div,
};

use crate::lock_screen::{LockScreen, Unlocked};
use crate::shell::Shell;

mod data;
mod open_error;
mod told;
pub use data::{Change, SYNC_JOIN, SYNC_KEEP, change, lock_words, say, tell};
pub use told::Told;

gpui_kit::actions!(bagel, [LockNow]);

/// The folder of `bagel.db` and the lock file, for screens that read the lock's state.
pub struct DataDir(pub PathBuf);

/// Set while the lock screen shows: nothing syncs then (it catches up after unlocking).
struct Locked(bool);
impl gpui_kit::Global for Locked {}

pub fn is_locked(cx: &gpui_kit::App) -> bool {
    cx.try_global::<Locked>().is_some_and(|l| l.0)
}

impl gpui_kit::Global for DataDir {}

/// The lock's current state (off when there is no lock file).
pub fn lock_state(cx: &gpui_kit::App) -> lock::LockState {
    lock::lock_state(&cx.global::<DataDir>().0).unwrap_or_default()
}

/// One moment on both clocks: `Instant` stops while a Mac sleeps, the wall clock doesn't.
type Moment = (Instant, SystemTime);

fn now() -> Moment {
    (Instant::now(), SystemTime::now())
}

/// The time between two moments, sleep included. A wall clock set back leaves the time awake; one
/// set forward counts as time passed, so at worst Bagel locks early.
fn since(from: Moment, to: Moment) -> Duration {
    let awake = to.0.saturating_duration_since(from.0);
    to.1.duration_since(from.1).map_or(awake, |w| w.max(awake))
}

/// `from` moved on by the time awake since then, so that only sleep still counts.
fn skip_awake(from: Moment, to: Moment) -> Moment {
    (to.0, from.1 + to.0.saturating_duration_since(from.0))
}

pub struct Root {
    dir: PathBuf,
    shell: Option<Entity<Shell>>,
    lock: Option<(Entity<LockScreen>, Subscription)>,
    last_input: Moment,
    /// Whether the hand-in window was open at the last idle check.
    handing_in: bool,
    data: data::Data,
}

impl Root {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(DataDir(dir.clone()));
        crate::update::start(cx);
        let mut me = Self {
            dir,
            shell: None,
            lock: None,
            last_input: now(),
            handing_in: false,
            data: data::Data::default(),
        };
        me.start(window, cx);
        // on wake, lock at once if the idle time passed asleep
        let (root, handle) = (cx.weak_entity(), window.window_handle());
        cx.on_system_wake(move |cx| {
            let root = root.clone();
            cx.spawn(async move |cx| {
                handle.update(cx, |_, window, cx| {
                    root.update(cx, |this, cx| this.woke(window, cx))
                })
            })
            .detach();
        })
        .detach();
        // ponytail: polls every 30 s, so an awake Bagel locks up to 30 s late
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

    fn show_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.dir.clone();
        let screen = cx.new(|cx| LockScreen::new(dir, window, cx));
        let sub = cx.subscribe_in(&screen, window, |this, _, Unlocked(key), window, cx| {
            this.open(Some(key.clone()), window, cx);
        });
        self.lock = Some((screen, sub));
        cx.set_global(Locked(true));
        crate::screens::assessment::handin::close_window(cx);
        cx.notify();
    }

    fn lock_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.is_none()
            && self.data.working.is_none()
            && lock::lock_state(&self.dir).unwrap_or_default().on
        {
            self.show_lock(window, cx);
        }
    }

    /// Locks if the idle time has passed; `true` if this call locked.
    fn check_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = now();
        // time awake with the hand-in window open doesn't count, so an upload isn't cut off; nor
        // does it at the first check after it closed. Sleep does count: the person walked away.
        let open = crate::hand_browser::is_open();
        if std::mem::replace(&mut self.handing_in, open) || open {
            self.last_input = skip_awake(self.last_input, now);
        }
        let state = lock::lock_state(&self.dir).unwrap_or_default();
        let limit = state
            .idle_minutes
            .filter(|m| *m > 0)
            .map(|m| Duration::from_secs(u64::from(m) * 60));
        let was_open = self.lock.is_none();
        if state.on && limit.is_some_and(|l| since(self.last_input, now) >= l) {
            self.lock_now(window, cx);
        }
        was_open && self.lock.is_some()
    }

    fn woke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // back in time for the hand-in: short sleeps don't add up
        if !self.check_idle(window, cx) && crate::hand_browser::is_open() {
            self.last_input = now();
        }
    }

    /// Any click or key counts as activity, unless the idle time had already passed: then it
    /// locks, and the click or key does nothing else.
    fn input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the shortest idle time is a minute, so ordinary typing never reads the lock file
        if since(self.last_input, now()) >= Duration::from_secs(60) && self.check_idle(window, cx) {
            cx.stop_propagation();
        }
        self.last_input = now();
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.lock.as_ref().map(|(s, _)| s.clone());
        div()
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &LockNow, window, cx| this.lock_now(window, cx)))
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| this.input(window, cx)))
            .capture_key_down(cx.listener(|this, _, window, cx| this.input(window, cx)))
            .when_some(locked, gpui_kit::ParentElement::child)
            .when(self.lock.is_none(), |d| {
                d.children(self.shell.clone())
                    .children(self.waiting(cx))
                    .children(self.data.told.as_ref().map(|(told, _)| told.clone()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_counts_as_idle() {
        let min = |m: u64| Duration::from_secs(m * 60);
        let start = now();
        // awake 2 min, asleep 58: only the wall clock saw the hour
        let woke = (start.0 + min(2), start.1 + min(60));
        assert_eq!(since(start, woke), min(60));
        // the clock set back: the time awake still counts
        let set_back = (start.0 + min(20), start.1 - min(60));
        assert_eq!(since(start, set_back), min(20));
        // a hand-in: the time awake is let off, the sleep isn't
        assert_eq!(since(skip_awake(start, woke), woke), min(58));
    }
}
