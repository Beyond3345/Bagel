//! Data that can't be read is said, not shown as empty lists.

use gpui_kit::TestAppContext;

use super::{Route, db};
use crate::root::quit_tests::{bagel, go};

#[gpui_kit::test]
fn a_list_that_cannot_be_read_says_so(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "unread");
    let window = &mut window;
    go(&root, Route::Today, window);
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| {
                assert!(shell.unread.is_none() && shell.courses.len() == 1);
                db(cx)
                    .execute_batch(
                        "PRAGMA foreign_keys = OFF; DROP TABLE courses; DROP TABLE search_index;",
                    )
                    .unwrap();
                shell.reload(cx);
                assert!(shell.unread.is_some());
                assert_eq!(shell.courses.len(), 1, "what it had is still there");
                shell.open_palette(window, cx);
                let (palette, _) = shell.palette.as_ref().unwrap();
                assert!(palette.read(cx).unread());
            });
        });
    });
}
