//! What was just opened, refused or asked is in view, also in the smallest window.

use std::path::PathBuf;

use bagel_core::cv;
use bagel_core::library::{self, ItemInput};
use gpui_kit::{
    MouseDownEvent, MouseUpEvent, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::quit_tests::{bagel, click, go, settle};
use crate::shell::{CvAt, Route, db};

const SIZES: [(f32, f32); 3] = [(860., 520.), (1030., 660.), (1600., 1000.)];

fn resize((w, h): (f32, f32), window: &mut VisualTestContext) {
    window.simulate_resize(size(px(w), px(h)));
    window.run_until_parked();
}

fn press(name: &'static str, window: &mut VisualTestContext) {
    click(name, window);
    settle(window);
}

/// Between the title bar and the status bar.
fn in_view(name: &'static str, window: &mut VisualTestContext) -> bool {
    let height = window.update(|window, _| window.viewport_size().height);
    (window.debug_bounds(name)).is_some_and(|b| b.top() >= px(36.) && b.bottom() <= height)
}

fn top(name: &'static str, window: &mut VisualTestContext) -> Pixels {
    window.debug_bounds(name).expect(name).top()
}

/// A swipe at `at`, by `dy`.
fn swipe(at: (f32, f32), dy: f32, window: &mut VisualTestContext) {
    window.simulate_event(ScrollEvent {
        position: point(px(at.0), px(at.1)),
        delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
        ..Default::default()
    });
    settle(window);
}

#[gpui_kit::test]
fn a_library_form_that_cannot_be_saved_says_so_in_view(cx: &mut TestAppContext) {
    for (i, at) in SIZES.into_iter().enumerate() {
        let (root, mut window, _) = bagel(cx, &format!("refused{i}"));
        let window = &mut window;
        go(&root, Route::Library(None), window);
        resize((at.0, 3000.), window);
        press("Add", window);
        let save = window.debug_bounds("Save").unwrap();
        resize(at, window);
        // to the end of the form, where Save is
        swipe((save.left().into(), 200.), -3000., window);
        assert!(in_view("Save", window), "{at:?}");
        press("Save", window);
        assert!(in_view("problem", window), "{at:?}");
    }
}

#[gpui_kit::test]
fn a_narrow_library_shows_the_item_chosen(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "narrow");
    let window = &mut window;
    window.update(|_, cx| {
        for n in 0..30 {
            let book = ItemInput {
                kind: "book".into(),
                title: format!("Book {n:02}"),
                ..Default::default()
            };
            library::add_item(&db(cx), &book).unwrap();
        }
    });
    go(&root, Route::Library(None), window);
    settle(window);
    press("Book 03", window);
    assert!(in_view("Edit", window) && window.debug_bounds("Book 03").is_none());
    press("Back to the list", window);
    assert!(in_view("Book 03", window));
    press("Add", window);
    window.simulate_input("Clay");
    assert!(window.debug_bounds("Book 03").is_none());
    // Escape's question is in view from the top of the form
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(in_view("Keep editing", window));
    // wide, the list and the item are side by side
    press("Discard changes", window);
    resize(SIZES[2], window);
    press("Book 03", window);
    assert!(in_view("Edit", window) && in_view("Book 03", window));
}

#[gpui_kit::test]
fn a_cv_record_opens_in_view(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "cvview");
    let window = &mut window;
    let last = window.update(|_, cx| {
        let conn = db(cx);
        let section = cv::sections(&conn).unwrap().first().map(|s| s.id);
        let section = section
            .unwrap_or_else(|| cv::add_section(&conn, "Experience", "entries", false).unwrap());
        let mut last = 0;
        for n in 0..12 {
            let record = cv::EntryInput {
                title: format!("Record {n:02}"),
                ..Default::default()
            };
            last = cv::add_entry(&conn, section, &record).unwrap();
        }
        for n in 0..20 {
            let person = cv::PersonInput {
                name: format!("Person {n:02}"),
                ..Default::default()
            };
            cv::add_person(&conn, &person).unwrap();
        }
        last
    });
    go(&root, Route::Cv(CvAt::Records), window);
    settle(window);
    assert!(in_view("Add", window), "the page opens on its list");
    assert!(!in_view("Still going on", window));
    press("Record 10", window);
    assert!(in_view("Still going on", window));
    go(&root, Route::Cv(CvAt::Record(last)), window);
    settle(window);
    assert!(in_view("Still going on", window), "opened from elsewhere");
    // a person's form opens above the list
    go(&root, Route::Cv(CvAt::People(None)), window);
    swipe((500., 300.), -3000., window);
    press("Add a person", window);
    assert!(in_view("Save", window));
}

#[gpui_kit::test]
fn a_swipe_over_a_long_text_moves_the_page(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "swipe");
    let window = &mut window;
    window.update(|_, cx| {
        let summary = "A made-up line of the summary.\n".repeat(40);
        db(cx)
            .execute(
                "INSERT OR REPLACE INTO cv_profile (id, name, summary) VALUES (1, 'Ann', ?1)",
                [summary],
            )
            .unwrap();
    });
    resize((1100., 420.), window);
    go(&root, Route::Cv(CvAt::Profile), window);
    settle(window);
    let before = top("Save profile", window);
    let over: f32 = (before - px(45.)).into();
    // the text goes to its end first, then the page follows
    for _ in 0..12 {
        swipe((800., over), -120., window);
    }
    assert!(top("Save profile", window) < before - px(20.));
}

#[gpui_kit::test]
fn a_sheets_buttons_stay_in_view(cx: &mut TestAppContext) {
    let (_root, mut window, _) = bagel(cx, "toldlong");
    let window = &mut window;
    window.update(|window, cx| {
        let copies = (0..30).map(|n| PathBuf::from(format!("/made up/Bagel {n}.db")));
        super::tell(super::Told::readable(copies.collect()), window, cx);
    });
    settle(window);
    assert!(in_view("Done", window));
}

#[gpui_kit::test]
fn the_calendar_leaves_its_button_free(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "calendar");
    let window = &mut window;
    let (course, last) = window.update(|_, cx| {
        let conn = db(cx);
        let course = (bagel_core::courses::assessment(&conn, id).unwrap()).course_id;
        // it opens on the course's term, not always on this month
        let first = crate::calendar::CalendarState::for_due(&conn, course, "").month();
        let last = (first + chrono::Months::new(1)).pred_opt().unwrap();
        (course, last.format("%-d %B %Y").to_string())
    });
    let last: &'static str = last.leak();
    for at in SIZES {
        resize(at, window);
        go(&root, Route::Today, window);
        go(&root, Route::Course(course), window);
        swipe((500., 300.), -3000., window);
        press("Choose a date", window);
        let button = window.debug_bounds("Choose a date").unwrap();
        let head = window.debug_bounds("‹").unwrap();
        let last = window.debug_bounds(last).unwrap();
        assert!(
            head.top() >= button.bottom() || last.bottom() <= button.top(),
            "{at:?}: {button:?} {head:?}"
        );
    }
}

fn applications(n: usize, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-view-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bagel-applications.txt");
    let text = (0..n).map(|n| format!("title: Made-up Award {n}\nkind: scholarship\n"));
    std::fs::write(&file, text.collect::<Vec<_>>().join("\n")).unwrap();
    file
}

#[gpui_kit::test]
fn applications_are_added_once_and_the_sheet_fits(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "appsheet");
    let window = &mut window;
    let count = |window: &mut VisualTestContext| {
        window.update(|_, cx| cv::applications(&db(cx)).unwrap().len())
    };
    go(&root, Route::Cv(CvAt::Applications), window);
    press("Import applications", window);
    press("Choose file", window);
    let file = applications(30, "fits");
    window.simulate_path_prompt_response(move |_| Some(vec![file]));
    settle(window);
    assert!(in_view("Cancel", window) && in_view("Add", window));
    window.simulate_keystrokes("escape");
    settle(window);
    assert!(window.debug_bounds("Choose file").is_none());
    assert_eq!(count(window), 0);

    press("Import applications", window);
    press("Choose file", window);
    let file = applications(30, "fits");
    window.simulate_path_prompt_response(move |_| Some(vec![file]));
    settle(window);
    let at = window.debug_bounds("Add").unwrap().center();
    for click_count in [1, 2] {
        window.simulate_event(MouseDownEvent {
            position: at,
            click_count,
            ..Default::default()
        });
        window.simulate_event(MouseUpEvent {
            position: at,
            click_count,
            ..Default::default()
        });
    }
    settle(window);
    assert_eq!(count(window), 30);
    assert!(window.debug_bounds("Choose file").is_none());
}

/// Opening a result and going back, as when working through a reading list.
#[gpui_kit::test]
fn the_library_and_references_come_back_where_they_were_left(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "come-back");
    let window = &mut window;
    window.update(|_, cx| {
        for n in 0..60 {
            let bib = format!("@book{{b{n:02}, title = {{Book {n:02}}}}}");
            library::paste_bibtex(&db(cx), &bib).unwrap();
        }
    });
    for page in [Route::Library(None), Route::References] {
        go(&root, page, window);
        settle(window);
        let at = window.debug_bounds("Book 10").unwrap().center();
        window.simulate_event(gpui_kit::ScrollEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-300.))),
            ..Default::default()
        });
        settle(window);
        let was = window.debug_bounds("Book 20").unwrap();
        go(&root, Route::Today, window);
        go(&root, page, window);
        settle(window);
        assert_eq!(window.debug_bounds("Book 20").unwrap(), was);
    }
    press("Cited", window);
    assert!(!in_view("Book 01", window));
    go(&root, Route::Today, window);
    go(&root, Route::References, window);
    settle(window);
    assert!(!in_view("Book 01", window));
}
