//! Sync while Bagel is open (docs/sync-plan.md): at launch, 5 seconds after the last change,
//! every 60 seconds, and on quit. Root starts it once the database is open; the status bar and
//! Settings › Sync show the state.

use std::time::Duration;

use bagel_core::sync::{self, Report};
use gpui_kit::{App, AppContext as _, Entity, Global, SharedString};

use crate::shell::db;

const EVERY: Duration = Duration::from_secs(60);
const AFTER_CHANGE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Syncer {
    /// When the last round finished, local time.
    pub last: Option<chrono::DateTime<chrono::Local>>,
    pub report: Option<Report>,
    pub error: Option<String>,
    /// Counts rounds that brought changes in, so screens know to reload.
    pub arrived: u64,
    /// Bumped by each change; a scheduled round runs only if no newer change came after it.
    change: u64,
}

struct Shared(Entity<Syncer>);
impl Global for Shared {}

pub fn syncer(cx: &App) -> Entity<Syncer> {
    cx.global::<Shared>().0.clone()
}

/// Starts the rounds: one now, then every 60 s, and a last one on quit.
pub fn start(cx: &mut App) {
    let me = cx.new(|_| Syncer::default());
    cx.set_global(Shared(me.clone()));
    cx.on_app_quit(|cx| {
        now(cx);
        async {}
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            cx.update(now);
            cx.background_executor().timer(EVERY).await;
        }
    })
    .detach();
}

/// A change was made here: sync 5 seconds after the last one.
pub fn soon(cx: &mut App) {
    let me = syncer(cx);
    let mine = me.update(cx, |s, _| {
        s.change += 1;
        s.change
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(AFTER_CHANGE).await;
        cx.update(|cx| {
            if me.read(cx).change == mine {
                now(cx);
            }
        });
    })
    .detach();
}

/// One round now (nothing when sync is off or Bagel is locked).
// ponytail: runs on the main thread, since the connection lives there; its files are small, but
// an online-only file on a slow drive could stall a moment. Move to a second connection if so.
pub fn now(cx: &mut App) {
    if !cx.has_global::<Shared>() || crate::root::is_locked(cx) {
        return;
    }
    let conn = db(cx);
    if !sync::is_on(&conn).unwrap_or(false) {
        return;
    }
    let r = sync::run(&conn);
    syncer(cx).update(cx, |s, cx| {
        match r {
            Ok(report) => {
                if report.received > 0 {
                    s.arrived += 1;
                }
                s.report = Some(report);
                s.error = None;
            }
            Err(e) => s.error = Some(e.to_string()),
        }
        s.last = Some(chrono::Local::now());
        cx.notify();
    });
}

/// The status bar's words, when sync is on.
pub fn notice(cx: &App) -> Option<SharedString> {
    if !cx.has_global::<Shared>() || !sync::is_on(&db(cx)).unwrap_or(false) {
        return None;
    }
    let s = syncer(cx).read(cx);
    if s.error.is_some() {
        return Some("Sync failed · see Settings › Sync".into());
    }
    let r = s.report.as_ref();
    if r.is_some_and(|r| r.update_needed) {
        return Some("Update Bagel to keep syncing".into());
    }
    let conflicts = sync::conflicts(&db(cx)).map_or(0, |c| c.len());
    let when = s.last.map_or_else(
        || "Syncing…".to_owned(),
        |t| format!("Synced {}", t.format("%H:%M")),
    );
    Some(match conflicts {
        0 => when.into(),
        1 => format!("{when} · 1 conflict").into(),
        n => format!("{when} · {n} conflicts").into(),
    })
}
