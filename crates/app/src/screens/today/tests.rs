//! Today in a whole headless window.

use bagel_core::courses::{self, AssessmentInput};
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, Window, point, px, size};

use crate::root::quit_tests::{bagel, click, go, opened};
use crate::shell::{Route, db};

fn work(window: &mut VisualTestContext, course: i64) -> Vec<(String, String)> {
    window.update(|_, cx| {
        let list = courses::assessments(&db(cx), course).unwrap();
        list.into_iter().map(|a| (a.title, a.status)).collect()
    })
}

fn add(window: &mut VisualTestContext, course: i64, kind: &str, title: &str, due: &str) -> i64 {
    let input = AssessmentInput {
        kind: kind.into(),
        title: title.into(),
        weight: 1.0,
        due: due.into(),
        max_score: None,
    };
    window.update(|_, cx| courses::add_assessment(&db(cx), course, &input).unwrap())
}

#[gpui_kit::test]
fn an_assessment_is_added_from_today(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "today-add");
    let window = &mut window;
    let course = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().course_id);
    go(&root, Route::Today, window);
    click("Add assessment", window);
    opened(window);
    // the only course is chosen, and two go in without the mouse
    for title in ["Quiz 1", "Quiz 2"] {
        window.simulate_input(title);
        window.update(Window::focus_next);
        window.simulate_input("5");
        window.update(Window::focus_next);
        window.simulate_input("5 Jan 2099");
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert!(window.debug_bounds(title).is_some(), "{title} in Do next");
    }
    let titles: Vec<_> = work(window, course).into_iter().map(|w| w.0).collect();
    assert_eq!(titles, ["Lab report", "Quiz 1", "Quiz 2"]);
    // Escape asks first
    window.simulate_input("Quiz 3");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(window.debug_bounds("Discard changes").is_some());
}

#[gpui_kit::test]
fn an_exam_sat_is_done_and_a_long_list_is_folded(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "today-exam");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1200.)));
    let course = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().course_id);
    let exam = add(window, course, "exam", "Exam", "2026-12-02 14:00");
    for n in 1..=9 {
        add(window, course, "quiz", &format!("Quiz {n}"), "2099-01-05");
    }
    go(&root, Route::Today, window);
    let bounds = |window: &mut VisualTestContext, name| window.debug_bounds(name);
    assert!(bounds(window, "Quiz 8").is_some() && bounds(window, "Quiz 9").is_none());
    click("Show all 9", window);
    window.run_until_parked();
    assert!(bounds(window, "Quiz 9").is_some() && bounds(window, "Show fewer").is_some());
    // the lab report is late, the exam only over
    assert!(bounds(window, "Mark submitted").is_some());
    let at = bounds(window, "Mark done").unwrap().center();
    window.simulate_click(at, Modifiers::default());
    window.run_until_parked();
    let status = window.update(|_, cx| courses::assessment(&db(cx), exam).unwrap().status);
    assert_eq!(status, "submitted");
    assert!(work(window, course).contains(&("Lab report".into(), "pending".into())));

    // Undo reads the page again and leaves what is open open; the keyboard is out of the row
    click("Add assessment", window);
    opened(window);
    window.update(Window::blur);
    window.run_until_parked();
    window.dispatch_action(gpui_kit::component::input::Undo);
    window.run_until_parked();
    let status = window.update(|_, cx| courses::assessment(&db(cx), exam).unwrap().status);
    assert_eq!(status, "pending");
    assert!(bounds(window, "Mark done").is_some(), "read again");
    assert!(bounds(window, "Quiz 9").is_some() && bounds(window, "Add").is_some());
}

#[gpui_kit::test]
fn a_due_date_is_picked_with_the_arrow_keys(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "today-calendar");
    let window = &mut window;
    let course = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().course_id);
    go(&root, Route::Today, window);
    click("Add assessment", window);
    opened(window);
    for text in ["Quiz 1", "5", "2099-01-05"] {
        window.simulate_input(text);
        window.update(Window::focus_next);
    }
    // the calendar button, by its place: the time's field is between it and Add
    let add = window.debug_bounds("Add").unwrap();
    let button = add.origin + point(px(-98.), add.size.height / 2.);
    window.simulate_click(button, Modifiers::default());
    window.run_until_parked();
    // the days have the keyboard, in one Tab stop
    window.simulate_keystrokes("pagedown down right");
    window.run_until_parked();
    let on = window.debug_bounds("13 February 2099, arrow keys move");
    assert!(on.is_some());
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    // the keyboard is back in the field, so Return adds it
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    let due = window.update(|_, cx| {
        let list = courses::assessments(&db(cx), course).unwrap();
        list.into_iter().find(|a| a.title == "Quiz 1").unwrap().due
    });
    assert_eq!(due, "2099-02-13T23:59");
}

fn shown(window: &mut gpui_kit::VisualTestContext, name: &'static str) -> Option<()> {
    window.debug_bounds(name).map(|_| ())
}

#[gpui_kit::test]
fn a_week_of_classes_and_the_line_about_backups(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "today-week");
    let window = &mut window;
    window.update(|_, cx| {
        let day = chrono::Local::now().date_naive() + chrono::Duration::days(2);
        let sql = "INSERT INTO classes (title, starts, ends) VALUES ('Lecture', ?1, ?2)";
        let at = |h| format!("{day}T{h}:00");
        db(cx).execute(sql, [at("09"), at("10")]).unwrap();
    });
    go(&root, Route::Today, window);
    click("Next 7 days", window);
    assert!(shown(window, "Only today").is_some());
    click("Not now", window);
    go(&root, Route::Today, window);
    assert!(shown(window, "Not now").is_none());
    assert!(shown(window, "Next 7 days").is_some());
}
