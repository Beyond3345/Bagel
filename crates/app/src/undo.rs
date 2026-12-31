//! Undo for the last removal or status change: offered in the status bar for ten seconds, and by
//! ⌘Z (Ctrl+Z elsewhere) while no text field is being typed in.

use std::rc::{Rc, Weak};
use std::time::Duration;

use bagel_core::Result;
use bagel_core::rusqlite::Connection;
use gpui_kit::{App, Global, SharedString};

use crate::shell::db;

const OFFERED: Duration = Duration::from_secs(10);

/// Puts it back; a note when there is something to say about it.
type Back = Box<dyn FnOnce(&Connection) -> Result<Option<String>>>;
type Then = Box<dyn FnOnce(&mut App)>;

#[derive(Default)]
struct Last {
    offer: Option<Offer>,
    /// Counts the offers, so an old one's timer leaves a newer one alone.
    count: usize,
}
impl Global for Last {}

struct Offer {
    what: SharedString,
    undo: Back,
    /// What the app itself takes back with it.
    then: Option<Then>,
    /// The data it belongs to: a restore opens another, where the ids mean nothing.
    conn: Weak<Connection>,
}

/// Runs an action on the data and offers to undo it. `what` says what was done ("Step removed").
pub fn record<T>(
    what: &'static str,
    cx: &mut App,
    action: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    let conn = db(cx);
    let (done, undo) = bagel_core::undo::record(&conn, || action(&conn))?;
    if !undo.is_empty() {
        offer(what, cx, move |conn| undo.run(conn));
    }
    Ok(done)
}

/// Offers to undo something already done that `record` can't note, such as a file moved.
pub fn offer(
    what: impl Into<SharedString>,
    cx: &mut App,
    back: impl FnOnce(&Connection) -> Result<Option<String>> + 'static,
) {
    let conn = db(cx);
    let last = cx.default_global::<Last>();
    last.count += 1;
    let mine = last.count;
    last.offer = Some(Offer {
        what: what.into(),
        undo: Box::new(back),
        then: None,
        conn: Rc::downgrade(&conn),
    });
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(OFFERED).await;
        cx.update(|cx| {
            if cx.default_global::<Last>().count == mine {
                forget(cx);
            }
        });
    })
    .detach();
}

/// Something for the app to take back when what was just offered is undone.
pub fn also(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    if let Some(offer) = &mut cx.default_global::<Last>().offer {
        offer.then = Some(Box::new(then));
    }
}

/// What can be undone now, and which offer it is.
pub fn offered(cx: &App) -> Option<(SharedString, usize)> {
    let last = cx.try_global::<Last>()?;
    last.offer.as_ref().map(|o| (o.what.clone(), last.count))
}

/// Undoes it, once. `None` when there is nothing to undo; else a note, if there is one.
pub fn run(cx: &mut App) -> Option<Result<Option<String>>> {
    let offer = cx.default_global::<Last>().offer.take()?;
    let conn = offer.conn.upgrade()?;
    if !Rc::ptr_eq(&conn, &db(cx)) {
        return None;
    }
    let done = (offer.undo)(&conn);
    if let (Ok(_), Some(then)) = (&done, offer.then) {
        then(cx);
    }
    Some(done)
}

/// Drops the offer: its time is over, or Bagel is locking and must not keep what was removed.
pub fn forget(cx: &mut App) {
    if cx.default_global::<Last>().offer.take().is_some() {
        cx.refresh_windows();
    }
}
