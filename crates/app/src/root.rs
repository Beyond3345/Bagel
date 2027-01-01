//! The window's root: the lock screen while locked, else the shell. It opens the database once
//! the key is known (an encrypted file needs it), and locks again after the idle time or on
//! "Lock now". The shell is kept while locked, so unlocking returns to the same screen.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bagel_core::lock;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PromptLevel, Render, ScrollEvent, Styled as _, Subscription, Window,
    canvas, div,
};

use crate::lock_screen::{LockScreen, Unlocked};
use crate::screens::{cv, library::keep};
use crate::shell::{Route, Shell};
use crate::ui::OpenSheet;

#[cfg(test)]
mod asked_tests;
#[cfg(test)]
mod click_tests;
mod data;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod lock_tests;
mod open_error;
#[cfg(test)]
pub(crate) mod place_tests;
#[cfg(test)]
pub(crate) mod quit_tests;
#[cfg(test)]
mod term_tests;
mod told;
#[cfg(test)]
mod view_tests;
pub use data::{Change, SYNC_JOIN, SYNC_KEEP, back_up, change, lock_words, reload, say, tell};
pub use told::Told;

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
    read_lock(&cx.global::<DataDir>().0, lock::LockState::default())
}

/// The same, or why the lock's file can't be read.
pub fn lock_file(cx: &gpui_kit::App) -> bagel_core::Result<lock::LockState> {
    lock::lock_state(&cx.global::<DataDir>().0)
}

/// The lock's state; while its file can't be read, `known`, and on: a damaged file doesn't mean
/// that there is no lock.
fn read_lock(dir: &Path, known: lock::LockState) -> lock::LockState {
    lock::lock_state(dir).unwrap_or(lock::LockState { on: true, ..known })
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

fn quit_now(cx: &mut App) {
    #[cfg(test)]
    cx.set_global(quit_tests::Quitting); // a test's platform does nothing when told to quit
    cx.quit();
}

pub struct Root {
    dir: PathBuf,
    shell: Option<Entity<Shell>>,
    lock: Option<(Entity<LockScreen>, Subscription)>,
    last_input: Moment,
    /// Whether the hand-in window was open at the last idle check.
    handing_in: bool,
    data: data::Data,
    /// The lock as it last could be read: its idle time counts on when the file is damaged.
    known: lock::LockState,
    /// The question about the open hand-in window is showing.
    asking: bool,
}

impl Root {
    pub fn new(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(DataDir(dir.clone()));
        crate::window::set_main(cx.weak_entity(), window, cx);
        cv::keep_opened_private(cx);
        crate::update::start(cx);
        let mut me = Self {
            dir,
            shell: None,
            lock: None,
            last_input: now(),
            handing_in: false,
            data: data::Data::default(),
            known: lock::LockState::default(),
            asking: false,
        };
        me.start(window, cx);
        // the focused element went away (the lock screen's field, a page's button): without a
        // new one the keyboard reaches nothing
        cx.on_focus_lost(window, Self::take_focus).detach();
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

    /// The shell, unless Bagel is locked or shows a message that has to be read first.
    pub fn with_shell(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Shell, &mut Context<Shell>),
    ) {
        if self.lock.is_none()
            && self.data.told.is_none()
            && let Some(shell) = &self.shell
        {
            shell.update(cx, f);
        }
    }

    /// Gives the keyboard to a sheet of Root's own (a message, or the restore on the error
    /// screen), else to the shell.
    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.told.is_some() || self.shell.is_none() {
            if let Some(sheet) = cx.default_global::<OpenSheet>().0.clone() {
                window.focus(&sheet, cx);
            }
        } else {
            self.with_shell(cx, |shell, cx| shell.take_focus(window, cx));
        }
    }

    /// Quits, after a question when that would lose something. What is being typed is saved on the
    /// way out (`window::set_main`).
    pub fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.working.is_some() {
            return self.ask(
                "Quit",
                "Bagel is still changing your data file",
                "This takes a moment. If you quit now, the change isn't made. Your data stays whole.",
                window,
                cx,
                |this, quit, window, cx| match (quit, this.data.working) {
                    (true, Some(_)) => quit_now(cx),
                    // done meanwhile, and there may be a new recovery key to read
                    (true, None) => this.quit(window, cx),
                    (false, _) => {}
                },
            );
        }
        let locked = self.lock.is_some();
        if !locked {
            self.with_shell(cx, |shell, cx| shell.close_palette(window, cx));
        }
        // a CV form that can't be saved stays and says why
        if !locked {
            let me = cx.weak_entity();
            let left = crate::form::may_leave_then(window, cx, move |window, cx| {
                let _ = me.update(cx, |this, cx| this.quit(window, cx));
            });
            if left == cv::Left::Stay {
                return;
            }
        }
        if self.told_key(cx) {
            let detail = if locked {
                "It can't be shown again. Choose Cancel and unlock Bagel, then save it to a file or write it down."
            } else {
                "It can't be shown again. Save it to a file or write it down first."
            };
            return self.ask(
                "Quit",
                "Your recovery key is still showing",
                detail,
                window,
                cx,
                |this, quit, window, cx| {
                    if quit {
                        this.quit_unsaved(window, cx);
                    }
                },
            );
        }
        self.quit_unsaved(window, cx);
    }

    fn quit_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the lock must not keep Bagel open, and behind it nothing can be saved
        if self.lock.is_some() {
            self.quit_hand_in(window, cx);
        } else {
            self.quit_form(window, cx);
        }
    }

    /// A recovery key that isn't saved is showing, or waits behind another message.
    fn told_key(&self, cx: &App) -> bool {
        (self.data.told.as_ref()).is_some_and(|(told, _)| told.read(cx).holds_key())
            || self.data.waiting.iter().any(Told::holds_key)
    }

    /// The Library keeps a form for its next visit, but not past quitting.
    fn quit_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = keep::form_open(cx);
        if !open && !keep::form_waiting(cx) {
            return self.quit_hand_in(window, cx);
        }
        self.ask(
            "Quit",
            "A form in the Library isn't saved",
            "Quitting loses what you typed in it. Choose Cancel to see the form.",
            window,
            cx,
            move |this, quit, window, cx| {
                if quit {
                    this.quit_hand_in(window, cx);
                } else if !open {
                    this.with_shell(cx, |s, cx| s.jump(Route::Library(None), window, cx));
                }
            },
        );
    }

    fn quit_hand_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::hand_browser::is_open() {
            return quit_now(cx);
        }
        self.ask_hand_in("Quit", window, cx, quit_now);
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
        then: fn(&mut App),
    ) {
        self.ask(
            verb,
            "The hand-in window is still open",
            "If a file is still uploading, it stops. Wait for the page's receipt first.",
            window,
            cx,
            move |_, yes, _, cx| {
                if yes {
                    then(cx);
                }
            },
        );
    }

    /// Asks `verb` or Cancel; `then` hears whether it was `verb`.
    fn ask(
        &mut self,
        verb: &'static str,
        title: &'static str,
        detail: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) {
        // one question at a time: the shortcut can be pressed again while it shows
        if std::mem::replace(&mut self.asking, true) {
            return;
        }
        window.activate_window();
        let level = PromptLevel::Warning;
        let answer = window.prompt(level, title, Some(detail), &[verb, "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.asking = false;
                then(this, answer == Ok(0), window, cx);
            });
        })
        .detach();
    }

    /// `offer`: the fingerprint prompt may show by itself.
    fn show_lock(&mut self, offer: bool, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.dir.clone();
        let screen = cx.new(|cx| LockScreen::new(dir, offer, window, cx));
        let sub = cx.subscribe_in(&screen, window, |this, _, Unlocked(key, recovery), window, cx| {
            this.open(Some(key.clone()), window, cx);
            if *recovery && this.shell.is_some() {
                let lines = vec!["If you have forgotten your password, choose a new one now: Settings › Security › Change password. The recovery key works there as the current password.".into()];
                this.tell(Told::new("Unlocked with your recovery key", lines), window, cx);
            }
        });
        self.lock = Some((screen, sub));
        cx.set_global(Locked(true));
        crate::undo::forget(cx);
        crate::screens::assessment::handin::close_window(cx);
        cv::clear_opened(cx);
        cx.notify();
    }

    /// "Lock now"; with the lock off, the place to turn it on.
    pub fn lock_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.is_some() || self.data.working.is_some() {
            return;
        }
        if read_lock(&self.dir, self.known).on {
            self.show_lock(false, window, cx);
        } else {
            self.with_shell(cx, |shell, cx| shell.open_settings("Security", window, cx));
        }
    }

    /// Whether the lock is on and its idle time has passed since the last input.
    fn idle(&mut self) -> bool {
        self.known = read_lock(&self.dir, self.known);
        let limit = self.known.idle_minutes.filter(|m| *m > 0);
        let limit = limit.map(|m| Duration::from_secs(u64::from(m) * 60));
        self.known.on && limit.is_some_and(|l| since(self.last_input, now()) >= l)
    }

    /// Locks if the idle time has passed; `true` if this call locked. Not while the data file is
    /// being changed, which ends by opening it: it is asked again right after that.
    fn check_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.data.working.is_some() {
            return false;
        }
        let now = now();
        // time awake with the hand-in window open doesn't count, so an upload isn't cut off; nor
        // does it at the first check after it closed. Sleep does count: the person walked away.
        let open = crate::hand_browser::is_open();
        if std::mem::replace(&mut self.handing_in, open) || open {
            self.last_input = skip_awake(self.last_input, now);
        }
        let was_open = self.lock.is_none();
        if was_open && self.idle() {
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
        if since(self.last_input, now()) >= Duration::from_secs(60) {
            if self.data.working.is_some() && self.idle() {
                // the lock comes once the work is done; this must not put it off
                return;
            }
            if self.check_idle(window, cx) {
                cx.stop_propagation();
            }
        }
        self.last_input = now();
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // what is drawn after this says so again
        cx.default_global::<OpenSheet>().0 = None;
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
            .relative()
            .child(scrolls)
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| this.input(window, cx)))
            // an input method (Chinese typing) keeps the key press to itself; the release comes
            // through
            .capture_key_up(cx.listener(|this, _, window, cx| this.input(window, cx)))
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
