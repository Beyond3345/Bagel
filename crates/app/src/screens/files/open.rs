//! Opening a file that may have gone since the page was read.

use std::path::Path;

use gpui_kit::{App, Entity, EventEmitter};

use crate::shell::Nav;

/// Opens a file or folder, or says that it has gone: the system itself says nothing. Returns whether
/// it was there.
pub fn open_path(path: &Path, say: impl FnOnce(String, &mut App), cx: &mut App) -> bool {
    there(path, say, cx, |path, cx| cx.open_with_system(path))
}

/// `open_path` for "Show in its folder".
pub fn show_path(path: &Path, say: impl FnOnce(String, &mut App), cx: &mut App) -> bool {
    there(path, say, cx, |path, cx| cx.reveal_path(path))
}

fn there(
    path: &Path,
    say: impl FnOnce(String, &mut App),
    cx: &mut App,
    then: impl FnOnce(&Path, &mut App),
) -> bool {
    let is = path.exists();
    if is {
        then(path, cx);
    } else {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        say(format!("{name} isn't there any more."), cx);
    }
    is
}

/// For `open_path`: a page's own line in the status bar.
pub fn say_on<V: EventEmitter<Nav>>(
    page: &Entity<V>,
) -> impl Fn(String, &mut App) + Clone + 'static {
    let page = page.downgrade();
    move |text, cx| {
        let _ = page.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
    }
}
