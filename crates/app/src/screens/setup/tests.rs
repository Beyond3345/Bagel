//! The setup page and the import with the keyboard, and another year typed in setup.

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use crate::root::Root;
use crate::root::quit_tests::{bagel, click, go};
use crate::shell::{Route, Start, db};

/// Year, name, start, end and exam start of every term.
fn terms(window: &mut VisualTestContext) -> Vec<[String; 5]> {
    window.update(|_, cx| {
        let day = |d: Option<chrono::NaiveDate>| d.map_or_default(|d| d.to_string());
        (bagel_core::courses::terms(&db(cx)).unwrap().into_iter())
            .map(|t| {
                let exams = day(t.exams.map(|e| e.0));
                [t.year, t.name, day(t.starts), day(t.ends), exams]
            })
            .collect()
    })
}

fn at(root: &Entity<Root>, window: &mut VisualTestContext) -> Option<Route> {
    window.run_until_parked();
    let mut at = None;
    window.update(|_, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, _| at = shell.route());
        });
    });
    at
}

#[gpui_kit::test]
fn another_year_gets_its_own_dates(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "next-year");
    let window = &mut window;
    let had = [
        "Year 1",
        "Semester 1",
        "2026-09-01",
        "2026-12-22",
        "2026-12-08",
    ];
    // typed and typed back: the same terms
    go(&root, Route::Setup, window);
    window.simulate_keystrokes("end backspace");
    window.simulate_input("2");
    window.simulate_keystrokes("backspace");
    window.simulate_input("1");
    window.simulate_keystrokes("enter");
    assert_eq!(at(&root, window), Some(Route::Settings));
    assert_eq!(terms(window), [had]);

    go(&root, Route::Setup, window);
    window.simulate_keystrokes("end backspace");
    window.simulate_input("2");
    window.simulate_keystrokes("enter");
    assert_eq!(at(&root, window), Some(Route::Settings));
    let next = ["Year 2", "Semester 1", "2027-08-31", "2027-12-21", ""];
    assert_eq!(terms(window), [had, next]);
}

#[gpui_kit::test]
fn escape_asks_before_it_drops_answers(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "setup-escape");
    let window = &mut window;
    for page in [Route::Setup, Route::ImportFolder] {
        go(&root, page, window);
        window.simulate_keystrokes("escape");
        assert_eq!(at(&root, window), Some(Route::Settings));
    }
    go(&root, Route::Setup, window);
    window.simulate_input("x");
    window.simulate_keystrokes("escape");
    assert_eq!(at(&root, window), Some(Route::Setup));
    click("Discard changes", window);
    window.simulate_keystrokes("escape");
    assert_eq!(at(&root, window), Some(Route::Settings));
}

#[gpui_kit::test]
fn a_new_year_is_one_button(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "new-year");
    let window = &mut window;
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| {
                shell.go_and(Route::Setup, Some(Start::NewYear), window, cx);
            });
        });
    });
    window.run_until_parked();
    // nothing typed: leaving asks nothing
    go(&root, Route::Today, window);
    assert_eq!(at(&root, window), Some(Route::Today));
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| {
                shell.go_and(Route::Setup, Some(Start::NewYear), window, cx);
            });
        });
    });
    window.run_until_parked();
    window.simulate_keystrokes("enter");
    assert_eq!(at(&root, window), Some(Route::Courses));
    let next = ["Year 2", "Semester 1", "2027-08-31", "2027-12-21", ""];
    assert_eq!(terms(window)[1], next);
}
