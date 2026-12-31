//! The system's dialogs for choosing files and folders. On macOS one doesn't hold the window, so
//! by the time something is chosen another page may be open: the choice is used all the same, or
//! the status bar says that it wasn't.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, Context, PathPromptOptions, WeakEntity, Window};

use crate::shell::{Db, db};

/// Asks for files (else folders), then hands them to `then`, whichever page is open by then.
pub fn many(
    files: bool,
    verb: &'static str,
    window: &Window,
    cx: &mut App,
    then: impl FnOnce(Vec<PathBuf>, &mut Window, &mut App) + 'static,
) {
    ask(files, true, verb, window, cx, then);
}

/// The same for one file or folder.
pub fn one(
    files: bool,
    verb: &'static str,
    window: &Window,
    cx: &mut App,
    then: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    ask(files, false, verb, window, cx, move |paths, window, cx| {
        if let Some(path) = paths.into_iter().next() {
            then(path, window, cx);
        }
    });
}

/// `one`, for what only the page or sheet that asked can use.
pub fn here<V: 'static>(
    files: bool,
    verb: &'static str,
    window: &Window,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
) {
    let me = cx.weak_entity();
    one(files, verb, window, cx, move |path, window, cx| {
        if me.update(cx, |me, cx| then(me, path, window, cx)).is_err() {
            unused(window, cx);
        }
    });
}

/// Tells the page that asked how it went; if it is gone, the status bar and the page showing now.
pub fn done<V: 'static>(
    me: &WeakEntity<V>,
    r: bagel_core::Result<()>,
    window: &mut Window,
    cx: &mut App,
    page: impl FnOnce(&mut V, bagel_core::Result<()>, &mut Window, &mut Context<V>),
) {
    if let Some(me) = me.upgrade() {
        return me.update(cx, |me, cx| page(me, r, window, cx));
    }
    let said = r.map_or_else(|e| e.to_string(), |()| "Added what you chose.".into());
    crate::root::say(said, window, cx);
    crate::sync::soon(cx);
    crate::root::reload(window, cx);
}

/// Asks where to save a new file called `name`, then hands the place to `then`.
pub fn save<V: 'static>(
    name: &str,
    window: &mut Window,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
) {
    let home = std::env::home_dir().unwrap_or_default();
    let path = cx.prompt_for_new_path(&home.join("Downloads"), Some(name));
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(path))) = path.await else {
            return;
        };
        if (this.update_in(cx, |this, window, cx| then(this, path, window, cx))).is_err() {
            cx.update(unused).ok();
        }
    })
    .detach();
}

/// What asked for the choice is closed.
pub fn unused(window: &mut Window, cx: &mut App) {
    let what = "What you chose wasn't used, because its page or window was closed. Open it again and choose once more.";
    crate::root::say(what.into(), window, cx);
}

fn ask(
    files: bool,
    multiple: bool,
    verb: &'static str,
    window: &Window,
    cx: &mut App,
    then: impl FnOnce(Vec<PathBuf>, &mut Window, &mut App) + 'static,
) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files,
        directories: !files,
        multiple,
        prompt: Some(verb.into()),
    });
    // a restore or encrypting meanwhile closes this data; an id means nothing in the next one
    let open = cx.has_global::<Db>().then(|| Rc::downgrade(&db(cx)));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            cx.update(|window, cx| {
                let same = open.is_none_or(|conn| conn.upgrade().is_some());
                if same && !paths.is_empty() {
                    then(paths, window, cx);
                }
            })
            .ok();
        })
        .detach();
}
