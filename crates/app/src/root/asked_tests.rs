//! Save, Discard changes and Keep editing in the question about unsaved text: which of them go on
//! to the page that was asked for, or quit. And that a closed letter goes back to its application.

use bagel_core::{courses, cv, settings};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};

use super::Root;
use super::quit_tests::{Quitting, bagel, click, go, settle};
use crate::menu::{OpenPalette, Quit};
use crate::shell::{CvAt, Route, db};

fn shown(root: &Entity<Root>, window: &mut VisualTestContext) -> Option<Route> {
    window.run_until_parked();
    root.read_with(window, |r, cx| r.shell.as_ref().unwrap().read(cx).route())
}

fn press(name: &'static str, window: &mut VisualTestContext) {
    click(name, window);
    settle(window);
}

/// The question's Save, left of Keep editing: the form can have a Save of its own.
fn save(window: &mut VisualTestContext) {
    settle(window);
    let keep = window.debug_bounds("Keep editing").expect("a question");
    let at = point(keep.left() - px(20.), keep.center().y);
    window.simulate_click(at, Modifiers::default());
    settle(window);
}

fn asks(window: &mut VisualTestContext) -> bool {
    window.debug_bounds("Keep editing").is_some()
}

#[gpui_kit::test]
fn an_answer_goes_on_to_the_page_asked_for(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "asked-page");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let here = Some(Route::Assessment(id));
    let score = |window: &mut VisualTestContext| {
        window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().score)
    };
    go(&root, Route::Assessment(id), window);
    click("score", window);
    window.simulate_input("abc");

    // can't be saved: it stays, and what was asked is over
    go(&root, Route::Courses, window);
    save(window);
    assert_eq!((shown(&root, window), score(window)), (here, None));
    assert!(!asks(window));
    click("score", window);
    window.simulate_keystrokes("backspace backspace backspace");
    window.simulate_input("85");
    window.simulate_keystrokes("enter");
    assert_eq!((shown(&root, window), score(window)), (here, Some(85.)));

    // kept for editing: saving later goes nowhere
    window.simulate_keystrokes("backspace");
    go(&root, Route::Courses, window);
    press("Keep editing", window);
    window.simulate_keystrokes("enter");
    assert_eq!((shown(&root, window), score(window)), (here, Some(8.)));

    window.simulate_input("1");
    go(&root, Route::Courses, window);
    save(window);
    assert_eq!(score(window), Some(81.));
    assert_eq!(shown(&root, window), Some(Route::Courses));

    go(&root, Route::Assessment(id), window);
    click("score", window);
    window.simulate_input("x");
    go(&root, Route::Courses, window);
    press("Discard changes", window);
    assert_eq!(score(window), Some(81.));
    assert_eq!(shown(&root, window), Some(Route::Courses));
}

#[gpui_kit::test]
fn save_goes_on_quitting(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "asked-quit");
    let window = &mut window;
    go(&root, Route::Assessment(id), window);
    click("score", window);
    window.simulate_input("85");
    window.dispatch_action(Quit);
    save(window);
    window.update(|_, cx| {
        assert_eq!(courses::assessment(&db(cx), id).unwrap().score, Some(85.));
        assert!(cx.has_global::<Quitting>());
    });
}

/// Two forms on one page: each is asked about, then it goes on.
#[gpui_kit::test]
fn a_second_form_asks_before_going_on(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "asked-two");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    go(&root, Route::Assessment(id), window);
    click("score", window);
    window.simulate_input("85");
    press("Edit", window);
    window.simulate_input("X");
    go(&root, Route::Courses, window);
    save(window);
    assert_eq!(shown(&root, window), Some(Route::Assessment(id)));
    save(window);
    assert_eq!(shown(&root, window), Some(Route::Courses));
    let a = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap());
    assert!(a.title.contains('X') && a.score == Some(85.));
}

#[gpui_kit::test]
fn a_letter_goes_back_to_its_application(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "asked-letter");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let (letter, application) = window.update(|_, cx| {
        let conn = db(cx);
        let person = cv::PersonInput {
            name: "Dr Wong".into(),
            ..Default::default()
        };
        let letter = cv::LetterInput {
            referee_id: cv::add_person(&conn, &person).unwrap(),
            status: "asked".into(),
            ..Default::default()
        };
        let application = cv::ApplicationInput {
            kind: "job".into(),
            title: "Site assistant".into(),
            status: "planning".into(),
            ..Default::default()
        };
        (
            cv::add_letter(&conn, &letter).unwrap(),
            cv::add_application(&conn, &application).unwrap(),
        )
    });
    go(&root, Route::Application(application), window);
    go(&root, Route::Cv(CvAt::Letters(Some(letter))), window);
    press("Done", window);
    assert_eq!(shown(&root, window), Some(Route::Application(application)));
    // opened from anywhere else it leaves the list of letters
    go(&root, Route::Today, window);
    go(&root, Route::Cv(CvAt::Letters(Some(letter))), window);
    press("Done", window);
    assert_eq!(shown(&root, window), Some(Route::Cv(CvAt::Letters(None))));
}

#[gpui_kit::test]
fn a_terms_folder_is_renamed_in_its_form(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "asked-folder");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let uni = std::env::temp_dir().join(format!("bagel-asked-uni-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&uni);
    std::fs::create_dir_all(&uni).unwrap();
    go(&root, Route::Courses, window);
    press("Edit", window);
    assert!(window.debug_bounds("term-folder").is_none(), "no folders");
    window.simulate_keystrokes("escape");
    window.update(|_, cx| {
        let conn = db(cx);
        settings::set(&conn, settings::BASE_FOLDER, uni.to_str()).unwrap();
        settings::set(&conn, settings::ORGANISE, Some("1")).unwrap();
        bagel_core::files::ensure_all(&conn).unwrap();
    });
    assert!(uni.join("Y1T1/SOIL1001").is_dir());
    std::fs::create_dir(uni.join("Taken")).unwrap();
    press("Edit", window);
    let all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    for (name, is) in [("Taken", "Y1T1"), ("大一上", "大一上")] {
        press("term-folder", window);
        window.simulate_keystrokes(all);
        window.simulate_input(name);
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert!(uni.join(is).join("SOIL1001").is_dir(), "{name}");
    }
    assert!(window.debug_bounds("term-folder").is_none(), "saved");
    std::fs::remove_dir_all(uni).unwrap();
}

#[gpui_kit::test]
fn the_palettes_field_says_which_result_is_chosen(cx: &mut TestAppContext) {
    let (_, mut window, _) = bagel(cx, "asked-palette");
    let window = &mut window;
    let chosen = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, _| {
            let all = gpui_kit::base::test_support::snapshots(window);
            let names = all.iter().filter_map(|e| e.label());
            let mut names = names.filter_map(|n| Some(n.split_once("Chosen: ")?.1.to_owned()));
            names.next().expect("a name")
        })
    };
    window.dispatch_action(OpenPalette);
    window.run_until_parked();
    window.simulate_input("go to");
    assert_eq!(chosen(window), "Go to Today, Command");
    window.simulate_keystrokes("down");
    assert_eq!(chosen(window), "Go to Courses, Command");
}
