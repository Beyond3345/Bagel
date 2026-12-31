//! The course page with the keyboard and the mouse, in a whole headless window.

use gpui_kit::{ClipboardItem, TestAppContext, VisualTestContext};

use crate::root::quit_tests::{bagel, click, go};
use crate::shell::{Route, db};

fn titles(window: &mut VisualTestContext) -> Vec<(String, String)> {
    window.update(|_, cx| {
        let conn = db(cx);
        let mut st = (conn.prepare("SELECT title, due FROM assessments ORDER BY due")).unwrap();
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.map(Result::unwrap).collect()
    })
}

/// Lets a panel's opening motion end: what it hasn't revealed yet takes no click.
fn opened(window: &mut VisualTestContext) {
    window.run_until_parked();
    window.executor().advance_clock(crate::motion::BASE);
    window.update(|window, _| window.refresh());
    window.run_until_parked();
}

#[gpui_kit::test]
fn a_pasted_table_is_shown_added_and_undone(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "paste-table");
    let window = &mut window;
    let course = window.update(|_, cx| {
        let a = bagel_core::courses::assessment(&db(cx), id).unwrap();
        a.course_id
    });
    go(&root, Route::Course(course), window);
    click("Paste a table", window);
    opened(window);
    window.update(|_, cx| {
        let text = "Task | Weight | Released | Due\n\
                    Quiz | 10% | 2 Oct 2026 | 9 Oct 2026\n\
                    Exam | 60% (hurdle) | 1 Dec 2026 | 14 Dec at 2 p.m.";
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    });
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    });
    window.run_until_parked();
    let had = titles(window);
    assert_eq!(had.len(), 1, "only shown so far");
    // Due is chosen already; the other column by hand, and back
    click("Released", window);
    window.run_until_parked();
    click("Due", window);
    window.run_until_parked();
    click("Add these", window);
    window.run_until_parked();
    let row = |t: &str, d: &str| (t.to_owned(), d.to_owned());
    assert_eq!(
        titles(window),
        [
            row("Quiz", "2026-10-09T23:59"),
            row("Lab report", "2026-12-01T23:59"),
            row("Exam", "2026-12-14T14:00"),
        ]
    );
    click("Added 2 assessments · Undo", window);
    window.run_until_parked();
    assert_eq!(titles(window), had);
}
