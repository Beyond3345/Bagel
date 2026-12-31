//! The Courses page in a whole headless window.

use bagel_core::courses;
use gpui_kit::{TestAppContext, Window};

use crate::root::quit_tests::{bagel, click, go, opened};
use crate::shell::{Route, db};

#[gpui_kit::test]
fn courses_go_in_one_after_another(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "courses-add");
    let window = &mut window;
    go(&root, Route::Courses, window);
    click("Add course", window);
    for code in ["COMP1080", "MATH1010"] {
        for text in [code, "Name", "3"] {
            window.simulate_input(text);
            window.update(Window::focus_next);
        }
        window.simulate_keystrokes("enter");
        window.run_until_parked();
    }
    let n = window.update(|_, cx| {
        let term = courses::terms(&db(cx)).unwrap()[0].id;
        courses::courses(&db(cx), term).unwrap().len()
    });
    assert_eq!(n, 3);
    click("Paste its assessments", window);
    opened(window);
    assert!(window.debug_bounds("Paste its assessments").is_none());
    // the panel is open with the keyboard in it
    window.simulate_input("Quiz 9 | 10% | 2027-01-05");
    window.run_until_parked();
    assert!(window.debug_bounds("Add these").is_some());
}

/// The harness's term ended in December 2026, so its course waits for a final grade.
#[gpui_kit::test]
fn final_grades_of_a_term_and_a_second_attempt(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "courses-finals");
    let window = &mut window;
    let (course, next) = window.update(|_, cx| {
        let conn = db(cx);
        let next = courses::add_term(&conn, "Year 9", "Later", None, None).unwrap();
        (courses::assessment(&conn, id).unwrap().course_id, next)
    });
    let grade = |window: &mut gpui_kit::VisualTestContext| {
        window.update(|_, cx| courses::course(&db(cx), course).unwrap().grade)
    };
    go(&root, Route::Courses, window);
    if window.debug_bounds("Enter final grades").is_none() {
        // its year is folded: another term is the current one
        click("Year 1 Semester 1", window);
        window.run_until_parked();
    }
    click("Enter final grades", window);
    window.run_until_parked();
    window.simulate_input("Z");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(grade(window), None);
    window.simulate_keystrokes("backspace");
    window.simulate_input("D");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(grade(window).as_deref(), Some("D"));
    assert!(window.debug_bounds("Enter final grades").is_none());

    go(&root, Route::Course(course), window);
    click("Edit", window);
    opened(window);
    click("Take it again", window);
    window.run_until_parked();
    click("Year 9 · Later", window);
    window.run_until_parked();
    let new = window.update(|_, cx| courses::courses(&db(cx), next).unwrap()[0].id);
    assert_ne!(new, course);
    // the new one is open and leads back
    assert!(window.debug_bounds("Edit").is_some());
    window.update(|_, cx| {
        let c = courses::course(&db(cx), new).unwrap();
        assert_eq!(courses::attempts(&db(cx), &c).unwrap()[0].0.id, course);
    });
}
