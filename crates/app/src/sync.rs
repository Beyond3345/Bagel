//! Sync while Bagel is open (docs/sync-plan.md): at launch, 5 seconds after the last change,
//! every 60 seconds, and on quit. Root starts it once the database is open; the status bar and
//! Settings › Sync show the state.

use std::time::Duration;

use bagel_core::sync::{self, Report};
use gpui_kit::{App, AppContext as _, AsyncApp, Entity, Global, SharedString};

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
    /// A round that may take a moment is about to start.
    busy: bool,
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
            say_first(cx).await;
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
        if cx.update(|cx| me.read(cx).change == mine) {
            say_first(cx).await;
            cx.update(now);
        }
    })
    .detach();
}

/// Before a round that holds the window for a moment, the status bar says so, and gets the time to
/// be drawn.
async fn say_first(cx: &mut AsyncApp) {
    let heavy = cx.update(|cx| {
        let heavy = !crate::root::is_locked(cx) && sync::heavy(&db(cx)).unwrap_or(false);
        if heavy {
            syncer(cx).update(cx, |s, cx| {
                s.busy = true;
                cx.notify();
            });
        }
        heavy
    });
    if heavy {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

/// One round now (nothing when sync is off or Bagel is locked).
// ponytail: runs on the main thread, since the connection lives there; its files are small, but
// an online-only file on a slow drive could stall a moment. Move to a second connection if so.
pub fn now(cx: &mut App) {
    if !cx.has_global::<Shared>() || crate::root::is_locked(cx) {
        return;
    }
    syncer(cx).update(cx, |s, _| s.busy = false);
    let conn = db(cx);
    let r = match sync::is_on(&conn) {
        Ok(false) => return,
        Ok(true) => arriving(cx, sync::run),
        // not the same as off: nothing syncs, and the user has to know
        Err(e) => Err(e),
    };
    syncer(cx).update(cx, |s, cx| {
        match r {
            Ok(report) => {
                s.report = Some(report);
                s.error = None;
            }
            Err(e) => {
                let e = crate::ui::plain(&e);
                s.error = Some(e);
            }
        }
        s.last = Some(chrono::Local::now());
        cx.notify();
    });
}

/// Runs `what`, a round or something with one in it, and counts the changes that came in with it,
/// also when it then failed.
pub fn arriving<R>(cx: &mut App, what: impl FnOnce(&bagel_core::rusqlite::Connection) -> R) -> R {
    let conn = db(cx);
    let read = || sync::read_so_far(&conn).unwrap_or(0);
    let before = read();
    let r = what(&conn);
    if read() != before {
        syncer(cx).update(cx, |s, cx| {
            s.arrived += 1;
            cx.notify();
        });
    }
    r
}

/// Ends a notice that needs a look at Settings › Sync, where a click on it goes.
pub const LOOK: &str = " · see Settings › Sync";
/// This version is too old for what another computer wrote; a click opens Settings › About.
pub const UPDATE: &str = "Update Bagel to keep syncing";

/// The status bar's words, when sync is on: the first thing that is wrong, or when it last synced.
pub fn notice(cx: &App) -> Option<SharedString> {
    let conn = db(cx);
    let see = |what: &str| Some(format!("{what}{LOOK}").into());
    if !cx.has_global::<Shared>() {
        return None;
    }
    match sync::is_on(&conn) {
        Ok(false) => return None,
        Ok(true) => {}
        Err(_) => return see("Sync failed"),
    }
    let s = syncer(cx).read(cx);
    if s.busy {
        return Some("Syncing…".into());
    }
    if s.error.is_some() {
        let stopped = sync::stopped(&conn).ok().flatten().is_some();
        return see(if stopped {
            "Sync stopped"
        } else {
            "Sync failed"
        });
    }
    if let Some(r) = &s.report {
        if !r.lost.is_empty() {
            return see("Changes are missing");
        }
        if r.update_needed {
            return Some(UPDATE.into());
        }
        if !r.late.is_empty() {
            return see("Some changes haven't arrived");
        }
        if r.unreadable {
            return see("A sync file can't be read");
        }
        if r.clock.is_some() {
            return see("The computers' clocks differ");
        }
        if r.waiting > 0 {
            return see("Some changes can't go in yet");
        }
    }
    let conflicts = sync::conflict_count(&conn).unwrap_or(0);
    let when = s.last.map_or_else(
        || "Syncing…".to_owned(),
        |t| format!("Synced {}", t.format("%H:%M")),
    );
    Some(match conflicts {
        0 => when.into(),
        1 => format!("{when} · 1 conflict{LOOK}").into(),
        n => format!("{when} · {n} conflicts{LOOK}").into(),
    })
}

/// Why this computer has to join again, or may have to, when a peer's changes are missing.
pub fn join_again(r: &Report) -> Option<String> {
    if !r.lost.is_empty() {
        let from = r.lost.join(", ");
        return Some(format!(
            "Changes from {from} were deleted before this computer read them, so it can't catch up. Choose Add a device on {from}, then join again here."
        ));
    }
    let from = r.late.first()?;
    Some(format!(
        "Changes from {from} haven't arrived for more than a day. First check that the sync drive is running and up to date on both computers. If it is, choose Add a device on {from}, then join again here."
    ))
}

/// What else Settings › Sync says is wrong, each with what to do.
pub fn problems(r: &Report) -> Vec<String> {
    let mut out = Vec::new();
    if r.update_needed {
        out.push("Another computer has a newer Bagel. Update Bagel here to receive its changes. Yours still go out.".into());
    }
    if r.unreadable {
        out.push("One computer's file in the sync folder can't be read. Open Bagel on your other computers so each writes its file again. If one still uses an older sync folder, turn sync off there. Until then no sync files are deleted, for up to 30 days.".into());
    }
    if r.waiting > 0 {
        let (n, wait) = match r.waiting {
            1 => ("1 change".to_owned(), "waits"),
            n => (format!("{n} changes"), "wait"),
        };
        out.push(format!("{n} from another computer {wait} for something that hasn't arrived for more than a day. If this stays, choose Add a device on that computer, then turn sync off here and join."));
    }
    if let Some((name, ahead)) = &r.clock {
        out.push(format!(
            "The clock of {name} is {} ahead of this computer's, so the wrong one of two edits may win. Check the date and time on both.",
            span(*ahead)
        ));
    }
    out
}

/// "25 minutes", "3 hours", "2 days".
fn span(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (n, unit) = match minutes {
        0..120 => (minutes, "minute"),
        120..2_880 => (minutes / 60, "hour"),
        _ => (minutes / 1_440, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// When something happened, in plain words, from Unix milliseconds: "today at 14:02",
/// "yesterday", "5 days ago". A time ahead of this clock counts as today.
pub fn when(ms: u64, now: chrono::DateTime<chrono::Local>) -> String {
    let at = i64::try_from(ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    match (now.date_naive() - at.date_naive()).num_days() {
        ..=0 => format!("today at {}", at.format("%H:%M")),
        1 => "yesterday".into(),
        n => format!("{n} days ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_problems_in_plain_words() {
        use chrono::TimeZone as _;
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 20, 14, 2, 0)
            .unwrap();
        let ago = |h| u64::try_from((now - chrono::Duration::hours(h)).timestamp_millis()).unwrap();
        assert_eq!(when(ago(0), now), "today at 14:02");
        assert_eq!(when(ago(15), now), "yesterday");
        assert_eq!(when(ago(24 * 5), now), "5 days ago");
        assert_eq!(span(25 * 60_000), "25 minutes");
        assert_eq!(span(3 * 3_600_000), "3 hours");
        assert_eq!(problems(&Report::default()).len(), 0);
        let late = Report {
            late: vec!["Desk".into()],
            clock: Some(("Laptop".into(), 7_200_000)),
            ..Report::default()
        };
        assert!(problems(&late)[0].contains("Laptop is 2 hours ahead"));
        assert!(join_again(&late).unwrap().contains("Add a device on Desk"));
        assert_eq!(join_again(&Report::default()), None);
        let waits = Report {
            waiting: 3,
            ..Report::default()
        };
        assert!(problems(&waits)[0].starts_with("3 changes from another computer wait"));
    }
}
