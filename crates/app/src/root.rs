//! The window's root: the lock screen while locked, else the shell. It opens the database once
//! the key is known (an encrypted file needs it), and locks again after the idle time or on
//! "Lock now". The shell is kept while locked, so unlocking returns to the same screen.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use bagel_core::db::Key;
use bagel_core::lock;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PromptLevel, Render, ScrollEvent, Styled as _, Subscription, Window,
    canvas, div,
};

use crate::lock_screen::{LockScreen, Unlocked};
use crate::shell::{Db, Shell};

/// The folder of `bagel.db` and the lock file, for screens that read the lock's state.
pub struct DataDir(pub PathBuf);

/// Set while the lock screen shows: nothing syncs then (it catches up after unlocking).
struct Locked(bool);
impl gpui_kit::Global for Locked {}

pub fn is_locked(cx: &gpui_kit::App) -> bool {
    cx.try_global::<Locked>().is_some_and(|l| l.0)
}

impl gpui_kit::Global for DataDir {}

/// A change that needs the database closed, written by Settings before Bagel quits and done at
/// the next open, once the key is known: `encrypt`, `decrypt` or `restore <backup file>`.
pub const PENDING: &str = "bagel-pending.txt";

/// Does the pending change, if any; the message says what happened.
fn finish_pending(dir: &std::path::Path, key: Option<&Key>) -> Option<String> {
    let file = dir.join(PENDING);
    let what = std::fs::read_to_string(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    let db = dir.join("bagel.db");
    let what = what.trim();
    let r = match (what, key) {
        ("encrypt", Some(k)) => {
            lock::encrypt_db(&db, k).map(|()| "The data file is now encrypted.".to_owned())
        }
        ("decrypt", Some(k)) => {
            lock::decrypt_db(&db, k).map(|()| "The data file is no longer encrypted.".to_owned())
        }
        (w, k) if w.starts_with("restore ") => {
            bagel_core::backup::restore(std::path::Path::new(&w[8..]), &db, k).map(|()| {
                "Restored from the backup. The data before it is kept as bagel.db.before-restore."
                    .to_owned()
            })
        }
        _ => {
            return Some(
                "A pending change needed the password and was skipped. Make it again in Settings."
                    .into(),
            );
        }
    };
    Some(r.unwrap_or_else(|e| format!("{e} Nothing was changed.")))
}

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
    /// The question about the open hand-in window is showing.
    asking: bool,
}

impl Root {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(DataDir(dir.clone()));
        crate::window::set_main(cx.weak_entity(), window, cx);
        crate::update::start(cx);
        let mut me = Self {
            dir,
            shell: None,
            lock: None,
            last_input: now(),
            handing_in: false,
            asking: false,
        };
        if lock::lock_state(&me.dir).unwrap_or_default().on {
            me.show_lock(true, window, cx);
        } else {
            me.open(None, window, cx);
        }
        // the focused element went away (the lock screen's field, a page's button): without a
        // new one the keyboard reaches nothing
        cx.on_focus_lost(window, |this, window, cx| {
            this.with_shell(cx, |shell, cx| shell.take_focus(window, cx));
        })
        .detach();
        // every key press, shortcuts included, before anything acts on it
        let root = cx.weak_entity();
        cx.intercept_keystrokes(move |_, window, cx| {
            let _ = root.update(cx, |this, cx| this.input(window, cx));
        })
        .detach();
        // the close button: quit, as ⌘Q does
        let root = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            root.update(cx, |this, cx| this.quit(window, cx)).is_err()
        });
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

    /// Opens the database (first unlock only) and shows the shell.
    fn open(&mut self, key: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        self.lock = None;
        cx.set_global(Locked(false));
        self.last_input = now();
        if self.shell.is_none() {
            let note = finish_pending(&self.dir, key.as_ref());
            let state = lock::lock_state(&self.dir).unwrap_or_default();
            let key = key.filter(|_| state.encrypted);
            match bagel_core::db::open(&self.dir.join("bagel.db"), key.as_ref()) {
                Ok(conn) => {
                    crate::theme::BagelTheme::apply_saved(&conn, cx);
                    cx.set_global(Db(Rc::new(conn)));
                    crate::sync::start(cx);
                    let shell = cx.new(|cx| Shell::new(window, cx));
                    if let Some(note) = note {
                        shell.update(cx, |s, cx| s.say(note, cx));
                    }
                    // the status bar shows the updater's notice
                    let s = shell.clone();
                    cx.observe(&crate::update::updates(cx), move |_, _, cx| {
                        s.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                    self.shell = Some(shell.clone());
                    // changes from another device: reload the sidebar and the open screen
                    let seen = std::cell::Cell::new(0);
                    cx.observe_in(
                        &crate::sync::syncer(cx),
                        window,
                        move |_, syncer, window, cx| {
                            let arrived = syncer.read(cx).arrived;
                            shell.update(cx, |s, cx| {
                                if arrived != seen.replace(arrived) {
                                    s.refresh(window, cx);
                                }
                                cx.notify();
                            });
                        },
                    )
                    .detach();
                }
                Err(e) => {
                    tracing::error!(%e, "can't open the database");
                    self.show_lock(false, window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    /// The shell, unless Bagel is locked.
    pub fn with_shell(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Shell, &mut Context<Shell>),
    ) {
        if self.lock.is_none()
            && let Some(shell) = &self.shell
        {
            shell.update(cx, f);
        }
    }

    /// Quits, after a question while the hand-in window is open: an upload would stop. What is
    /// being typed is saved on the way out (`window::set_main`).
    pub fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::hand_browser::is_open() {
            return cx.quit();
        }
        self.ask_hand_in("Quit", window, cx, |cx| cx.quit());
    }

    /// Closes the window in front: the hand-in window if it is that one, else Bagel's, which quits.
    pub fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() || !crate::hand_browser::is_open() {
            return self.quit(window, cx);
        }
        self.ask_hand_in(
            "Close",
            window,
            cx,
            crate::screens::assessment::handin::close_window,
        );
    }

    fn ask_hand_in(
        &mut self,
        verb: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut App) + 'static,
    ) {
        // one question at a time: the shortcut can be pressed again while it shows
        if std::mem::replace(&mut self.asking, true) {
            return;
        }
        window.activate_window();
        let answer = window.prompt(
            PromptLevel::Warning,
            "The hand-in window is still open",
            Some("If a file is still uploading, it stops. Wait for the page's receipt first."),
            &[verb, "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, _| this.asking = false);
            if answer == Ok(0) {
                cx.update(then);
            }
        })
        .detach();
    }

    /// `offer`: the fingerprint prompt may show by itself.
    fn show_lock(&mut self, offer: bool, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.dir.clone();
        let screen = cx.new(|cx| LockScreen::new(dir, offer, window, cx));
        let sub = cx.subscribe_in(&screen, window, |this, _, Unlocked(key), window, cx| {
            this.open(Some(key.clone()), window, cx);
        });
        self.lock = Some((screen, sub));
        cx.set_global(Locked(true));
        crate::screens::assessment::handin::close_window(cx);
        cx.notify();
    }

    /// "Lock now"; with the lock off, the place to turn it on.
    pub fn lock_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.is_some() {
            return;
        }
        if lock::lock_state(&self.dir).unwrap_or_default().on {
            self.show_lock(false, window, cx);
        } else {
            self.with_shell(cx, |shell, cx| shell.open_settings("Security", window, cx));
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
        if was_open && state.on && limit.is_some_and(|l| since(self.last_input, now) >= l) {
            self.show_lock(true, window, cx);
        }
        was_open && self.lock.is_some()
    }

    fn woke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // back in time for the hand-in: short sleeps don't add up
        if !self.check_idle(window, cx) && crate::hand_browser::is_open() {
            self.last_input = now();
        }
    }

    /// Any click, key or scroll counts as activity, unless the idle time had already passed: then it
    /// locks, and the click, key or scroll does nothing else.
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
        let me = cx.weak_entity();
        // a div hears a scroll only if no list inside it took it, so this listens one step earlier
        let scrolls = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                    if phase.capture() {
                        let _ = me.update(cx, |this, cx| this.input(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0();
        div()
            .size_full()
            .child(scrolls)
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| this.input(window, cx)))
            // an input method (Chinese typing) keeps the key press to itself; the release comes
            // through
            .capture_key_up(cx.listener(|this, _, window, cx| this.input(window, cx)))
            .when_some(locked, gpui_kit::ParentElement::child)
            .when(self.lock.is_none(), |d| d.children(self.shell.clone()))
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
