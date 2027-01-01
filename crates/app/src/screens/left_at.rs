//! Where a page was left, so that coming back shows the same search and the same rows.

use std::rc::{Rc, Weak};

use bagel_core::rusqlite::Connection;
use gpui_kit::{App, Global};

use crate::shell::{Db, db};

/// What a page of one kind keeps, and the data it belongs to: a restore opens another, where the
/// ids mean nothing.
struct LeftAt<T>(Weak<Connection>, T);
impl<T: 'static> Global for LeftAt<T> {}

pub(super) fn keep<T: 'static>(at: T, cx: &mut App) {
    // closed already while the data file is being changed
    if cx.has_global::<Db>() {
        let conn = Rc::downgrade(&db(cx));
        cx.set_global(LeftAt(conn, at));
    }
}

pub(super) fn last<T: Clone + Default + 'static>(cx: &App) -> T {
    (cx.try_global::<LeftAt<T>>())
        .filter(|at| at.0.upgrade().is_some())
        .map_or_default(|at| at.1.clone())
}
