//! Where the keyboard is after Tab, the search palette and a question about unsaved text; and that
//! such a question can always be seen and answered.

use bagel_core::courses;
use bagel_core::cv;
use bagel_core::library::{self, ItemInput};
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

use super::Root;
use super::quit_tests::{bagel, click, go, settle};
use crate::menu::{GoBack, GoProjects, OpenPalette, Quit};
use crate::shell::{CvAt, Route, db};

fn press(name: &'static str, window: &mut VisualTestContext) {
    click(name, window);
    settle(window);
}

fn searching(root: &Entity<Root>, window: &mut VisualTestContext) -> bool {
    root.read_with(window, |r, cx| {
        r.shell.as_ref().unwrap().read(cx).searching()
    })
}

fn shown(root: &Entity<Root>, window: &mut VisualTestContext) -> Option<Route> {
    root.read_with(window, |r, cx| r.shell.as_ref().unwrap().read(cx).route())
}

fn search(window: &mut VisualTestContext) {
    window.dispatch_action(OpenPalette);
    window.run_until_parked();
}

fn course_of(assessment: i64, window: &mut VisualTestContext) -> i64 {
    window.update(|_, cx| courses::assessment(&db(cx), assessment).unwrap().course_id)
}

#[gpui_kit::test]
fn tab_leaves_a_field_of_several_lines(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "tabkey");
    let window = &mut window;
    go(&root, Route::Cv(CvAt::People(None)), window);
    press("Add a person", window);
    window.simulate_input("Ann");
    window.simulate_keystrokes("tab tab tab");
    window.simulate_input("ann@example.com");
    window.simulate_keystrokes("tab");
    window.simulate_input("Notes");
    window.simulate_keystrokes("tab");
    window.simulate_input("lost");
    window.simulate_keystrokes("shift-tab shift-tab");
    window.simulate_keystrokes("end");
    window.simulate_input(".hk");
    press("Save", window);
    let ann = window.update(|_, cx| cv::people(&db(cx)).unwrap().remove(0));
    assert_eq!(ann.notes.as_deref(), Some("Notes"));
    assert_eq!(ann.email.as_deref(), Some("ann@example.com.hk"));
}

#[gpui_kit::test]
fn closing_the_palette_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "palettekey");
    let window = &mut window;
    go(&root, Route::Library(None), window);
    press("Add", window);
    window.simulate_input("Cl");
    search(window);
    window.simulate_input("zzz");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    window.simulate_input("ay");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    let found = window.update(|_, cx| library::by_course(&db(cx)).unwrap().remove(0));
    assert_eq!(found.items[0].title, "Clay");
}

#[gpui_kit::test]
fn a_menu_item_closes_the_palette(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "palettemenu");
    let window = &mut window;
    search(window);
    assert!(searching(&root, window));
    window.dispatch_action(GoProjects);
    window.run_until_parked();
    assert!(!searching(&root, window));
    assert_eq!(shown(&root, window), Some(Route::Projects));
    // and a question from quitting isn't under it
    go(&root, Route::Library(None), window);
    press("Add", window);
    window.simulate_input("Clay");
    search(window);
    window.dispatch_action(Quit);
    window.run_until_parked();
    assert!(!searching(&root, window) && window.pending_prompt().is_some());
    window.simulate_prompt_answer("Cancel");
}

#[gpui_kit::test]
fn a_course_of_another_term_can_be_added_to(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "otherterm");
    let window = &mut window;
    let course = course_of(id, window);
    window.update(|window, cx| {
        let conn = db(cx);
        let term = courses::course(&conn, course).unwrap().term_id;
        let other = term_after(&conn);
        assert_ne!(term, Some(other));
        conn.execute("UPDATE courses SET term_id = ?1", [other])
            .unwrap();
        drop(conn);
        super::reload(window, cx);
    });
    window.run_until_parked();
    go(&root, Route::Assessment(id), window);
    search(window);
    window.simulate_input("add assessment");
    window.simulate_keystrokes("enter");
    settle(window);
    assert_eq!(shown(&root, window), Some(Route::Course(course)));
}

fn term_after(conn: &bagel_core::rusqlite::Connection) -> i64 {
    let day = |m, d| chrono::NaiveDate::from_ymd_opt(2027, m, d);
    courses::add_term(conn, "Year 1", "Semester 2", day(1, 11), day(5, 20)).unwrap()
}

/// A new course being typed, another term picked: the page and the sidebar both stay, and typing
/// goes on where it stopped.
#[gpui_kit::test]
fn a_page_that_stays_keeps_its_term_and_its_field(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "keepterm");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    window.update(|window, cx| {
        term_after(&db(cx));
        super::reload(window, cx);
    });
    window.run_until_parked();
    go(&root, Route::Courses, window);
    search(window);
    window.simulate_input("add course");
    window.simulate_keystrokes("enter");
    settle(window);
    window.simulate_input("CLAY10");
    let was = window
        .debug_bounds("Term: Year 1 · Semester 1")
        .map_or("Term: Year 1 · Semester 2", |_| "Term: Year 1 · Semester 1");
    let other = if was.ends_with('1') {
        "Year 1 · Semester 2"
    } else {
        "Year 1 · Semester 1"
    };
    press(was, window);
    press(other, window);
    window.debug_bounds(was).expect("the sidebar stays too");
    press("Keep editing", window);
    window.simulate_input("01");
    window.simulate_keystrokes("tab");
    window.simulate_input("Clay");
    window.simulate_keystrokes("tab");
    window.simulate_input("3");
    window.simulate_keystrokes("enter");
    settle(window);
    let codes: Vec<String> = window.update(|_, cx| {
        let conn = db(cx);
        let mut all = conn
            .prepare("SELECT code FROM courses ORDER BY code")
            .unwrap();
        let rows = all.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    });
    assert_eq!(codes, ["CLAY1001", "SOIL1001"]);
    // with nothing typed the term changes
    press(was, window);
    press(other, window);
    assert!(window.debug_bounds(was).is_none());
}

#[gpui_kit::test]
fn both_questions_of_a_course_can_be_answered(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "twoquestions");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let course = course_of(id, window);
    go(&root, Route::Course(course), window);
    // the add row's title, then the edit panel's code
    let add = window.debug_bounds("Choose a date").unwrap();
    window.simulate_click(
        gpui_kit::point(px(260.), add.center().y),
        gpui_kit::Modifiers::default(),
    );
    window.simulate_input("Quiz");
    go(&root, Route::Today, window);
    window.debug_bounds("Discard changes").expect("a question");
    press("Edit", window);
    window.simulate_input("X");
    go(&root, Route::Today, window);
    settle(window);
    // the lower one first
    let lower = window.debug_bounds("Discard changes").unwrap();
    press("Discard changes", window);
    let upper = window.debug_bounds("Discard changes").unwrap();
    assert!(upper.top() < lower.top() - px(30.));
    press("Discard changes", window);
    go(&root, Route::Today, window);
    assert_eq!(shown(&root, window), Some(Route::Today));
}

#[gpui_kit::test]
fn a_question_is_not_under_a_sheet(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "undersheet");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    go(&root, Route::Assessment(id), window);
    press("Edit", window);
    window.simulate_input("X");
    press("Link a Spectrum project, folder, file or web page", window);
    window.debug_bounds("Choose folder").expect("the sheet");
    go(&root, Route::Today, window);
    settle(window);
    window.debug_bounds("Keep editing").expect("the question");
    assert!(window.debug_bounds("Choose folder").is_none());
}

#[gpui_kit::test]
fn pasted_references_stay_when_another_is_added(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "refspaste");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let book = window.update(|_, cx| {
        let book = ItemInput {
            kind: "book".into(),
            title: "Soil".into(),
            ..Default::default()
        };
        library::add_item(&db(cx), &book).unwrap()
    });
    go(&root, Route::Assessment(id), window);
    press("Add from Library or paste BibTeX", window);
    // under the search, the list and its label
    let end = window.debug_bounds("Add pasted").unwrap();
    window.simulate_click(
        gpui_kit::point(end.left() - px(200.), end.top() - px(60.)),
        gpui_kit::Modifiers::default(),
    );
    window.simulate_input("@book{a, title = {A}}");
    press("Add", window);
    window.debug_bounds("Add pasted").expect("still open");
    let uses = window.update(|_, cx| library::uses(&db(cx), book).unwrap().len());
    assert_eq!(uses, 1);
    press("Add pasted", window);
    assert!(window.debug_bounds("Add pasted").is_none());
}

#[gpui_kit::test]
fn back_goes_to_the_page_before(cx: &mut TestAppContext) {
    let (root, mut window, assessment) = bagel(cx, "backkey");
    let window = &mut window;
    let course = course_of(assessment, window);
    let back = |window: &mut VisualTestContext| {
        window.dispatch_action(GoBack);
        settle(window);
        shown(&root, window)
    };
    let first = shown(&root, window);
    assert_eq!(back(window), first, "nothing before the first page");
    go(&root, Route::Courses, window);
    go(&root, Route::Course(course), window);
    go(&root, Route::Assessment(assessment), window);
    assert_eq!(back(window), Some(Route::Course(course)));
    assert_eq!(back(window), Some(Route::Courses));
    go(&root, Route::Projects, window);
    assert_eq!(back(window), Some(Route::Courses));
    assert_eq!(back(window), first);
    assert_eq!(back(window), first);
}

#[gpui_kit::test]
fn tab_starts_in_the_page_after_a_change(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "tabpage");
    let window = &mut window;
    go(&root, Route::Projects, window);
    window.simulate_keystrokes("tab");
    window.run_until_parked();
    let shell = root.read_with(window, |r, _| r.shell.clone().unwrap());
    window.update(|window, cx| assert!(shell.read(cx).page_has_keyboard(window, cx)));
}
