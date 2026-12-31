//! Checks for a new Bagel at launch and every 6 hours (a failed check retries after 30 minutes),
//! then downloads and opens the installer only when asked. The status bar and Settings › About
//! show the state.

use bagel_core::update::{self, Answer, Release};
use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::root::DataDir;

const EVERY: Duration = Duration::from_hours(6);
const RETRY: Duration = Duration::from_mins(30);

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// Nothing to install, and why.
    Nothing(String),
    Available(Release),
    /// Bytes so far, out of the release's size.
    Downloading(Release, u64),
    /// Downloaded and checked; the path of the installer.
    Ready(Release, PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    pub state: State,
    /// The release whose download failed: the status bar keeps offering it until a retry starts
    /// or a check succeeds.
    failed: Option<Release>,
    /// Settings › About shows the release notes.
    pub show_notes: bool,
    /// This version runs for the first time: the status bar says so until its notes are opened.
    pub updated: bool,
    /// Tells the download under way to stop.
    stop: Arc<AtomicBool>,
}

/// What's new in this version.
pub const NOTES: &str = include_str!("../../../docs/release-notes.md");

struct Shared(Entity<Updates>);
impl Global for Shared {}

/// The one updater; Root starts it.
pub fn updates(cx: &App) -> Entity<Updates> {
    cx.global::<Shared>().0.clone()
}

pub fn start(cx: &mut App) {
    let me = cx.new(|_| Updates::default());
    cx.set_global(Shared(me.clone()));
    let dir = cx.global::<DataDir>().0.clone();
    cx.background_executor()
        .spawn(async move { update::clean(&dir) })
        .detach();
    // a test opens the whole window, and must not reach the network
    if cfg!(test) || !update::available() {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let busy = me.update(cx, |u, cx| {
                let busy = !matches!(
                    u.state,
                    State::Idle | State::UpToDate | State::Nothing(_) | State::Failed(_)
                ) || !update::automatic(&cx.global::<DataDir>().0);
                if !busy {
                    u.state = State::Checking;
                    cx.notify();
                }
                busy
            });
            let failed = if busy {
                false
            } else {
                let r = cx
                    .background_executor()
                    .spawn(async { update::check() })
                    .await;
                let failed = r.is_err();
                me.update(cx, |u, cx| u.settle(r, cx));
                failed
            };
            cx.background_executor()
                .timer(if failed { RETRY } else { EVERY })
                .await;
        }
    })
    .detach();
}

/// Called once the data is open.
pub fn greet(cx: &mut App) {
    let first = update::just_updated(&crate::shell::db(cx));
    match first {
        Ok(true) => updates(cx).update(cx, |u, cx| {
            u.updated = true;
            cx.notify();
        }),
        Ok(false) => {}
        Err(e) => tracing::warn!(original = e.original(), "can't note this version"),
    }
}

impl Updates {
    /// One line for the status bar, when there is something to say.
    pub fn notice(&self) -> Option<SharedString> {
        match &self.state {
            State::Available(r) => {
                Some(format!("Bagel {} is available · Download", r.version).into())
            }
            State::Downloading(r, got) => Some(
                format!(
                    "Downloading Bagel {} · {}%",
                    r.version,
                    got * 100 / r.asset().map_or(1, |a| a.size.max(1))
                )
                .into(),
            ),
            State::Ready(..) => Some("The update is downloaded · Open the installer".into()),
            // A failed check stays quiet here (being offline is normal); a failed download doesn't.
            State::Failed(_) => self
                .failed
                .as_ref()
                .map(|r| format!("Bagel {} didn't download · Try again", r.version).into()),
            State::Idle | State::Checking | State::UpToDate | State::Nothing(_) => None,
        }
    }

    /// The newer release on offer, in whatever state its download is.
    pub fn release(&self) -> Option<&Release> {
        match &self.state {
            State::Available(r) | State::Downloading(r, _) | State::Ready(r, _) => Some(r),
            State::Failed(_) => self.failed.as_ref(),
            State::Idle | State::Checking | State::UpToDate | State::Nothing(_) => None,
        }
    }

    fn settle(&mut self, r: bagel_core::Result<Answer>, cx: &mut Context<Self>) {
        if r.is_ok() {
            self.failed = None;
        }
        self.state = match r {
            Ok(Answer::Newer(release)) => State::Available(release),
            Ok(Answer::UpToDate) => State::UpToDate,
            Ok(Answer::Nothing(why)) => State::Nothing(why),
            Err(e) => State::Failed(crate::ui::plain(&e)),
        };
        cx.notify();
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        self.state = State::Checking;
        cx.notify();
        let task = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| this.settle(r, cx))
        })
        .detach();
    }

    /// The status bar's and Settings' one action: download (again), open the installer,
    /// or check again.
    pub fn act(&mut self, cx: &mut Context<Self>) {
        match self.state.clone() {
            State::Available(r) => self.download(&r, cx),
            State::Ready(r, path) => Self::open(r, path, cx),
            State::Downloading(..) | State::Checking => {}
            State::Failed(_) => match self.failed.clone() {
                Some(r) => self.download(&r, cx),
                None => self.check(cx),
            },
            State::Idle | State::UpToDate | State::Nothing(_) => self.check(cx),
        }
    }

    /// Stops the download. Bagel is back at once, even while the network doesn't answer.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let State::Downloading(r, _) = &self.state {
            self.stop.store(true, Ordering::Relaxed);
            self.state = State::Available(r.clone());
            cx.notify();
        }
    }

    /// Opens the installer, once it still is the file that was checked after the download.
    fn open(release: Release, path: PathBuf, cx: &mut Context<Self>) {
        let Some(asset) = release.asset().cloned() else {
            return;
        };
        let file = path.clone();
        let task = cx
            .background_executor()
            .spawn(async move { update::recheck(&asset, &file) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| match r {
                Ok(()) => cx.open_with_system(&path),
                Err(e) => this.fail(release, &e, cx),
            })
        })
        .detach();
    }

    fn fail(&mut self, release: Release, e: &bagel_core::Error, cx: &mut Context<Self>) {
        self.failed = Some(release);
        self.state = State::Failed(crate::ui::plain(e));
        cx.notify();
    }

    fn download(&mut self, release: &Release, cx: &mut Context<Self>) {
        let Some(asset) = release.asset().filter(|_| update::installs_here()).cloned() else {
            cx.open_url(update::RELEASES);
            return;
        };
        self.failed = None;
        self.state = State::Downloading(release.clone(), 0);
        cx.notify();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        let got = Arc::new(AtomicU64::new(0));
        let release = release.clone();
        let dir = cx.global::<DataDir>().0.clone();
        let task = cx.background_executor().spawn({
            let (stop, got) = (stop.clone(), got.clone());
            async move {
                update::download(&asset, &dir, |n| {
                    got.store(n, Ordering::Relaxed);
                    !stop.load(Ordering::Relaxed)
                })
            }
        });
        // ponytail: progress is polled twice a second; fine for one download
        let stopped = stop.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let going = this.update(cx, |this, cx| {
                    let State::Downloading(_, n) = &mut this.state else {
                        return false;
                    };
                    // cancelled: a download seen here is the next one
                    if stopped.load(Ordering::Relaxed) {
                        return false;
                    }
                    *n = got.load(Ordering::Relaxed);
                    cx.notify();
                    true
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| {
                // cancelled: `cancel` already said so, and another download may be under way
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                match r {
                    Ok(path) => {
                        this.state = State::Ready(release.clone(), path.clone());
                        cx.notify();
                        Self::open(release, path, cx);
                    }
                    Err(e) => this.fail(release, &e, cx),
                }
            })
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_download_stays_in_the_status_bar_and_a_failed_check_does_not() {
        let mut u = Updates {
            state: State::Failed("No connection.".into()),
            ..Updates::default()
        };
        assert!(u.notice().is_none());
        u.failed = Some(Release::default());
        assert!(u.notice().is_some_and(|n| n.contains("Try again")));
        assert!(u.release().is_some(), "its notes can still be read");
    }
}
