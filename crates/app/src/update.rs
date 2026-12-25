//! Checks for a new Bagel at launch and every 6 hours (a failed check retries after 30 minutes),
//! then downloads and opens the installer only when asked. The status bar and Settings › About
//! show the state.

use bagel_core::update::{self, Release};
use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

const EVERY: Duration = Duration::from_hours(6);
const RETRY: Duration = Duration::from_mins(30);

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Bytes so far, out of the release's size.
    Downloading(Release, u64),
    Ready(PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct Updates {
    pub state: State,
    /// The release whose download failed: the status bar keeps offering it until a retry starts
    /// or a check succeeds.
    failed: Option<Release>,
}

struct Shared(Entity<Updates>);
impl Global for Shared {}

/// The one updater; Root starts it.
pub fn updates(cx: &App) -> Entity<Updates> {
    cx.global::<Shared>().0.clone()
}

pub fn start(cx: &mut App) {
    let me = cx.new(|_| Updates::default());
    cx.set_global(Shared(me.clone()));
    if !update::available() {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let busy = me.update(cx, |u, cx| {
                let busy = !matches!(u.state, State::Idle | State::UpToDate | State::Failed(_));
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
            State::Ready(_) => Some("The update is downloaded · Open the installer".into()),
            // A failed check stays quiet here (being offline is normal); a failed download doesn't.
            State::Failed(_) => self
                .failed
                .as_ref()
                .map(|r| format!("Bagel {} didn't download · Try again", r.version).into()),
            State::Idle | State::Checking | State::UpToDate => None,
        }
    }

    fn settle(&mut self, r: bagel_core::Result<Option<Release>>, cx: &mut Context<Self>) {
        if r.is_ok() {
            self.failed = None;
        }
        self.state = match r {
            Ok(Some(release)) => State::Available(release),
            Ok(None) => State::UpToDate,
            Err(e) => State::Failed(e.to_string()),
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
            State::Ready(path) => cx.open_with_system(&path),
            State::Downloading(..) | State::Checking => {}
            State::Failed(_) => match self.failed.clone() {
                Some(r) => self.download(&r, cx),
                None => self.check(cx),
            },
            State::Idle | State::UpToDate => self.check(cx),
        }
    }

    fn download(&mut self, release: &Release, cx: &mut Context<Self>) {
        let Some(asset) = release.asset().cloned() else {
            cx.open_url(update::RELEASES);
            return;
        };
        self.failed = None;
        self.state = State::Downloading(release.clone(), 0);
        cx.notify();
        let got = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let seen = got.clone();
        let release = release.clone();
        let dir = std::env::temp_dir().join("bagel-update");
        let task = cx.background_executor().spawn(async move {
            update::download(&asset, &dir, |n| seen.store(n, Ordering::Relaxed))
        });
        // ponytail: progress is polled twice a second; fine for one download
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let going = this.update(cx, |this, cx| {
                    let State::Downloading(_, n) = &mut this.state else {
                        return false;
                    };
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
                this.state = match r {
                    Ok(path) => {
                        cx.open_with_system(&path);
                        State::Ready(path)
                    }
                    Err(e) => {
                        this.failed = Some(release);
                        State::Failed(e.to_string())
                    }
                };
                cx.notify();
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
            failed: None,
        };
        assert!(u.notice().is_none());
        u.failed = Some(Release::default());
        assert!(u.notice().is_some_and(|n| n.contains("Try again")));
    }
}
