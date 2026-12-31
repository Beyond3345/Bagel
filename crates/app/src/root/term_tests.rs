//! Which term Bagel shows, and what Today offers in one without work.

use bagel_core::courses;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use super::Root;
use super::quit_tests::{bagel, click, go};
use crate::shell::{Route, db};

fn shown(root: &Entity<Root>, window: &mut VisualTestContext) -> String {
    let mut name = String::new();
    window.update(|_, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, _| name = shell.term().unwrap().name.clone());
        });
    });
    name
}

/// Adds a term that began today.
fn new_term(window: &mut VisualTestContext) -> i64 {
    let today = chrono::Local::now().date_naive();
    let end = Some(today + chrono::Days::new(100));
    window.update(|_, cx| {
        courses::add_term(&db(cx), "Year 1", "Semester 2", Some(today), end).unwrap()
    })
}

#[gpui_kit::test]
fn a_term_that_starts_is_shown(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "new-term");
    let window = &mut window;
    go(&root, Route::Today, window);
    assert_eq!(shown(&root, window), "Semester 1");
    let new = new_term(window);
    go(&root, Route::Today, window);
    assert_eq!(shown(&root, window), "Semester 2");
    // and the one before it when it is taken out again
    window.update(|_, cx| courses::remove_term(&db(cx), new).unwrap());
    go(&root, Route::Courses, window);
    assert_eq!(shown(&root, window), "Semester 1");
}

#[gpui_kit::test]
fn a_term_picked_by_hand_stays(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "picked-term");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    new_term(window);
    go(&root, Route::Today, window);
    click("Term: Year 1 · Semester 2", window);
    window.run_until_parked();
    click("Year 1 · Semester 1", window);
    window.run_until_parked();
    assert_eq!(shown(&root, window), "Semester 1");
    go(&root, Route::Courses, window);
    go(&root, Route::Today, window);
    assert_eq!(shown(&root, window), "Semester 1");
}

#[gpui_kit::test]
fn today_opens_the_forms_it_names(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "first-course");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let term = new_term(window);
    // a project is no course
    window.update(|_, cx| courses::add_project(&db(cx), "project", "Robocon", None, None).unwrap());
    go(&root, Route::Today, window);
    click("Add a course", window);
    window.run_until_parked();
    window.simulate_input("CIVL2101");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    // the form asks before it closes
    click("Discard changes", window);
    window.run_until_parked();

    // with two courses, the palette asks which
    window.update(|_, cx| {
        for code in ["AA100", "BB200"] {
            let input = courses::CourseInput {
                code: code.into(),
                name: code.into(),
                credits: 3.0,
                ..Default::default()
            };
            courses::add_course(&db(cx), term, &input).unwrap();
        }
    });
    go(&root, Route::Today, window);
    click("Add assessment", window);
    window.run_until_parked();
    // "Add assessment to AA100" is the first
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    window.simulate_input("Quiz 7");
    // it was typed in the add row, which asks before the page goes
    go(&root, Route::Courses, window);
    assert!(window.debug_bounds("Discard changes").is_some());
}
