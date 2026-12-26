//! Quitting with something unsaved, in a whole headless window: ⌘Q and the close button both ask,
//! and what was typed goes only when the person says so.

use bagel_core::courses::{AssessmentInput, CourseInput, TermInput};
use bagel_core::{courses, grades::Scale, study};
use gpui_kit::{Global, Modifiers, TestAppContext, VisualTestContext, px, size};

use super::Root;
use crate::menu::Quit;
use crate::shell::{Route, db};
use crate::theme::BagelTheme;

/// Set when Bagel quits.
pub(super) struct Quitting;
impl Global for Quitting {}

/// Bagel's window at its smallest, on new made-up data: one course with one assessment.
fn bagel(cx: &mut TestAppContext, name: &str) -> (gpui_kit::Entity<Root>, VisualTestContext, i64) {
    let dir = std::env::temp_dir().join(format!("bagel-quit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let assessment = {
        let conn = bagel_core::lock::open_data(&dir, None).unwrap();
        let day = |m, d| chrono::NaiveDate::from_ymd_opt(2026, m, d);
        let term = TermInput {
            year: "Year 1".into(),
            name: "Semester 1".into(),
            starts: day(9, 1),
            ends: day(12, 22),
            exams: day(12, 8).zip(day(12, 22)),
        };
        let term = study::first_run(&conn, Scale::Four, &[term]).unwrap()[0];
        let course = CourseInput {
            code: "SOIL1001".into(),
            name: "Soil".into(),
            credits: 3.0,
            target: None,
            icon: None,
            hue: None,
        };
        let course = courses::add_course(&conn, term, &course).unwrap();
        let assessment = AssessmentInput {
            kind: "lab".into(),
            title: "Lab report".into(),
            weight: 20.0,
            due: "2026-12-01".into(),
            max_score: None,
        };
        courses::add_assessment(&conn, course, &assessment).unwrap()
    };
    cx.update(|cx| {
        BagelTheme::init(cx);
        BagelTheme::apply_remembered(&dir, cx);
        crate::menu::init(cx);
    });
    let at = dir.clone();
    let (root, window) = cx.add_window_view(|window, cx| Root::new(at, window, cx));
    let window = window.clone();
    window.simulate_resize(size(px(860.), px(520.)));
    window.run_until_parked();
    cx.on_quit(move || {
        let _ = std::fs::remove_dir_all(dir);
    });
    (root, window, assessment)
}

fn go(root: &gpui_kit::Entity<Root>, route: Route, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.go(route, window, cx));
        });
    });
    window.run_until_parked();
}

fn click(name: &'static str, window: &mut VisualTestContext) {
    let at = window.debug_bounds(name).expect(name).center();
    window.simulate_click(at, Modifiers::default());
}

fn quitting(window: &mut VisualTestContext) -> bool {
    window.update(|_, cx| cx.has_global::<Quitting>())
}

#[gpui_kit::test]
fn an_unsaved_library_form(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "form");
    let window = &mut window;
    go(&root, Route::Library(None), window);
    click("Add", window);
    window.simulate_input("Clay");
    let asks = |window: &mut VisualTestContext| {
        let (title, _) = window.pending_prompt().expect("a question");
        assert_eq!(title, "A form in the Library isn't saved");
        assert!(!quitting(window));
    };

    window.dispatch_action(Quit);
    asks(window);
    window.simulate_prompt_answer("Cancel");
    window.run_until_parked();
    assert!(!quitting(window));

    // the close button, and what was typed is still there: it asks again
    assert!(!window.simulate_close());
    window.run_until_parked();
    asks(window);
    window.simulate_prompt_answer("Cancel");
    window.run_until_parked();
    window.simulate_input("ey");
    window.simulate_keystrokes("enter");
    let title: String = window.update(|_, cx| {
        db(cx)
            .query_row("SELECT title FROM library_items", [], |r| r.get(0))
            .unwrap()
    });
    assert_eq!(title, "Clayey");

    click("Add", window);
    window.simulate_input("Sand");
    window.dispatch_action(Quit);
    asks(window);
    window.simulate_prompt_answer("Quit");
    window.run_until_parked();
    assert!(quitting(window));
}

#[gpui_kit::test]
fn a_typed_score(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "score");
    let window = &mut window;
    go(&root, Route::Assessment(id), window);
    click("score", window);
    window.simulate_input("8");
    assert!(window.debug_bounds("Discard changes").is_none());

    window.dispatch_action(Quit);
    assert!(!quitting(window));
    click("Keep editing", window);
    assert!(window.debug_bounds("Discard changes").is_none());

    // the close button asks the same, and the score is still there to save
    assert!(!window.simulate_close());
    window.run_until_parked();
    assert!(!quitting(window));
    click("Keep editing", window);
    click("score", window);
    window.simulate_input("5");
    click("Save", window);
    let score = |window: &mut VisualTestContext| {
        window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().score)
    };
    assert_eq!(score(window), Some(85.0));

    click("score", window);
    window.simulate_input("1");
    window.dispatch_action(Quit);
    assert!(!quitting(window));
    click("Discard changes", window);
    window.dispatch_action(Quit);
    assert!(quitting(window));
    assert_eq!(score(window), Some(85.0));
}

/// The smallest window: nothing runs out of it.
#[gpui_kit::test]
fn small_window_layouts(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "small");
    let window = &mut window;
    go(&root, Route::Setup, window);
    let button = window
        .debug_bounds("Space out from the first start")
        .unwrap();
    assert!(button.right() < px(840.), "{button:?}");
    // a term's facts wrap between two of them, and leave the buttons their place
    go(&root, Route::Courses, window);
    let button = window.debug_bounds("Add course").unwrap();
    assert!(button.right() < px(860.), "{button:?}");
}
