//! What stays when the data changes under an open page, and what a file dialog's answer does when
//! the page that asked is gone. In a whole headless window.

use std::path::PathBuf;

use bagel_core::courses;
use bagel_core::cv::{self, FileOwner};
use bagel_core::library::{self, ItemInput};
use bagel_core::links::{self, Owner};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

use super::Root;
use super::quit_tests::{bagel, click, go, settle};
use crate::shell::{CvAt, Route, db};

const BIG: (f32, f32) = (1600., 1000.);

/// What a change from another computer, and Undo, do.
fn refresh(root: &Entity<Root>, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.refresh(window, cx));
        });
    });
    window.run_until_parked();
}

fn shown(root: &Entity<Root>, window: &mut VisualTestContext) -> Option<Route> {
    root.read_with(window, |r, cx| r.shell.as_ref().unwrap().read(cx).route())
}

fn press(name: &'static str, window: &mut VisualTestContext) {
    click(name, window);
    window.run_until_parked();
}

/// A file of its own for each test.
fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-place-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, "x").unwrap();
    file
}

pub fn choose(file: PathBuf, window: &mut VisualTestContext) {
    window.simulate_path_prompt_response(move |_| Some(vec![file]));
    window.run_until_parked();
}

fn book(title: &str, window: &mut VisualTestContext) -> i64 {
    window.update(|_, cx| {
        let book = ItemInput {
            kind: "book".into(),
            title: title.into(),
            ..Default::default()
        };
        library::add_item(&db(cx), &book).unwrap()
    })
}

fn record(title: &str, window: &mut VisualTestContext) -> i64 {
    window.update(|_, cx| {
        let conn = db(cx);
        let section = match cv::sections(&conn).unwrap().first() {
            Some(s) => s.id,
            None => cv::add_section(&conn, "Experience", "entries", false).unwrap(),
        };
        let record = cv::EntryInput {
            title: title.into(),
            ..Default::default()
        };
        cv::add_entry(&conn, section, &record).unwrap()
    })
}

#[gpui_kit::test]
fn a_course_keeps_its_tab(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "tab");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let course = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().course_id);
    go(&root, Route::Course(course), window);
    press("Library · 0", window);
    window.debug_bounds("Add from Library").expect("the tab");
    let a = book("Soil mechanics", window);
    window.update(|_, cx| library::add_use(&db(cx), a, Owner::Course(course), None).unwrap());
    refresh(&root, window);
    window
        .debug_bounds("Add from Library")
        .expect("still that tab");
    window
        .debug_bounds("Soil mechanics")
        .expect("with what arrived");
    // Undo reads the page again the same way
    press("Unlink", window);
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.undo_last(window, cx));
        });
    });
    window.run_until_parked();
    window
        .debug_bounds("Soil mechanics")
        .expect("back, on the same tab");
    // a course that is gone says so
    window.update(|_, cx| courses::remove_course(&db(cx), course, true).unwrap());
    refresh(&root, window);
    assert!(window.debug_bounds("Add from Library").is_none());
}

#[gpui_kit::test]
fn the_library_keeps_its_item(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "item");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    book("Soil mechanics", window);
    go(&root, Route::Library(None), window);
    assert!(window.debug_bounds("Edit").is_none());
    settle(window);
    press("Soil mechanics", window);
    window.debug_bounds("Edit").expect("the item");
    refresh(&root, window);
    window.debug_bounds("Edit").expect("still the item");
}

/// The folder chosen on the import's first page, with a change arriving before and after.
#[gpui_kit::test]
fn the_import_keeps_the_chosen_folder(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "importfolder");
    let window = &mut window;
    let uni = std::env::temp_dir().join(format!("bagel-place-uni-{}", std::process::id()));
    std::fs::create_dir_all(uni.join("Y1T1/COMP1080")).unwrap();
    for (during, after) in [(true, false), (false, true)] {
        go(&root, Route::ImportFolder, window);
        press("Choose folder", window);
        if during {
            refresh(&root, window);
        }
        choose(uni.clone(), window);
        if after {
            refresh(&root, window);
        }
        press("Next", window);
        window.debug_bounds("Back").expect("the next question");
        go(&root, Route::Today, window);
        if window.debug_bounds("Discard changes").is_some() {
            press("Discard changes", window);
        }
    }
    let _ = std::fs::remove_dir_all(uni);
}

#[gpui_kit::test]
fn a_file_is_attached_after_the_page_is_left(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "attach");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let id = record("Site assistant", window);
    let files = |window: &mut VisualTestContext| {
        window.update(|_, cx| {
            cv::attachments(&db(cx), FileOwner::Entry(id))
                .unwrap()
                .len()
        })
    };
    for (n, leave) in [(1, false), (2, true)] {
        go(&root, Route::Cv(CvAt::Record(id)), window);
        press("Attach a file", window);
        if leave {
            go(&root, Route::Today, window);
        } else {
            refresh(&root, window);
        }
        choose(file(&format!("letter{n}.txt")), window);
        assert_eq!(files(window), n);
    }
}

#[gpui_kit::test]
fn a_library_file_is_relinked_after_the_page_is_left(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "relink");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let id = book("Soil mechanics", window);
    let gone = file("old.pdf");
    window.update(|_, cx| {
        db(cx)
            .execute(
                "UPDATE library_items SET file_path = ?2 WHERE id = ?1",
                bagel_core::rusqlite::params![id, gone.to_string_lossy()],
            )
            .unwrap();
    });
    std::fs::remove_file(&gone).unwrap();
    for leave in [false, true] {
        let new = file(if leave { "new2.pdf" } else { "new1.pdf" });
        go(&root, Route::Library(Some(id)), window);
        press("Relink", window);
        if leave {
            go(&root, Route::Today, window);
        } else {
            refresh(&root, window);
        }
        choose(new.clone(), window);
        let now = window.update(|_, cx| library::item(&db(cx), id).unwrap().file);
        assert_eq!(now, Some(new.clone()));
        std::fs::remove_file(new).unwrap();
    }
}

#[gpui_kit::test]
fn a_relinked_file_is_no_longer_missing(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "relinklink");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let (gone, new) = (file("report.docx"), file("report2.docx"));
    window.update(|_, cx| {
        links::add_link(&db(cx), Owner::Assessment(id), "file", &gone, None).unwrap();
    });
    std::fs::remove_file(&gone).unwrap();
    go(&root, Route::Assessment(id), window);
    press("Relink", window);
    // the page that asked is gone, and another one for the same work is open
    go(&root, Route::Today, window);
    go(&root, Route::Assessment(id), window);
    choose(new, window);
    assert!(window.debug_bounds("Relink").is_none());
}

/// A cancelled quit saves the new record typed over another one: the page is then on the new one.
#[gpui_kit::test]
fn a_record_saved_on_the_way_out_is_the_one_shown(cx: &mut TestAppContext) {
    for what in ["Add a record", "Add an earlier role"] {
        let name = if what.contains("role") { "role" } else { "new" };
        let (root, mut window, _) = bagel(cx, name);
        let window = &mut window;
        window.simulate_resize(size(px(BIG.0), px(BIG.1)));
        let old = record("Old record", window);
        go(&root, Route::Cv(CvAt::Record(old)), window);
        settle(window);
        if what == "Add a record" {
            press("Add", window);
            press("Experience", window);
        } else {
            press(what, window);
        }
        if what == "Add a record" {
            // the place comes first there
            window.update(gpui_kit::Window::focus_next);
        }
        window.simulate_input("New record");
        window.update(crate::screens::cv::may_leave);
        window.run_until_parked();
        settle(window);
        press("Remove record", window);
        press("Remove", window);
        let left = window.update(|_, cx| {
            let conn = db(cx);
            let section = cv::sections(&conn).unwrap()[0].id;
            let mut left = cv::entries(&conn, section).unwrap();
            left.extend(cv::roles(&conn, old).unwrap());
            left.into_iter().map(|e| e.title).collect::<Vec<_>>()
        });
        assert_eq!(left, ["Old record"], "{what}");
    }
}

#[gpui_kit::test]
fn a_closed_letter_stays_closed(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "letter");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let letter = window.update(|_, cx| {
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
        cv::add_letter(&conn, &letter).unwrap()
    });
    go(&root, Route::Cv(CvAt::Letters(Some(letter))), window);
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert_eq!(shown(&root, window), Some(Route::Cv(CvAt::Letters(None))));
}

#[gpui_kit::test]
fn restoring_asks_about_a_form_left_in_the_library(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "restoreform");
    let window = &mut window;
    go(&root, Route::Library(None), window);
    press("Add", window);
    window.simulate_input("Clay");
    go(&root, Route::Settings, window);
    let waiting =
        |window: &mut VisualTestContext| window.update(|_, cx| super::keep::form_waiting(cx));
    assert!(waiting(window));
    window.update(|window, cx| {
        let file = PathBuf::from("no such backup");
        super::change(super::Change::Restore { file, key: None }, window, cx);
    });
    window.run_until_parked();
    let (title, _) = window.pending_prompt().expect("a question");
    assert_eq!(title, "A form in the Library isn't saved");
    window.simulate_prompt_answer("Cancel");
    window.run_until_parked();
    assert!(waiting(window));
    window.debug_bounds("Home").expect("nothing was closed");
}

/// Folders in the person's own words, imported twice: the second time only what is new is listed.
#[gpui_kit::test]
fn an_import_again_shows_what_is_new(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "again");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let uni = std::env::temp_dir().join(format!("bagel-again-uni-{}", std::process::id()));
    let make = |dir: &str| std::fs::create_dir_all(uni.join(dir)).unwrap();
    for dir in ["COMP1080", "Linear Algebra", "Clubs"] {
        make(&format!("Year 1/Semester 2/{dir}"));
    }
    let steps = |n: usize, window: &mut VisualTestContext| {
        for _ in 0..n {
            press("Next", window);
        }
    };
    let courses = |window: &mut VisualTestContext| {
        window.update(|_, cx| {
            let conn = db(cx);
            let terms = courses::terms(&conn).unwrap();
            let term = terms.iter().find(|t| t.name == "Semester 2").unwrap();
            courses::courses(&conn, term.id).unwrap().len()
        })
    };
    go(&root, Route::ImportFolder, window);
    press("Choose folder", window);
    choose(uni.clone(), window);
    steps(3, window);
    assert!(window.debug_bounds("1 folder skipped before").is_none());
    // the first of the two, in the order of the folders: Clubs, Linear Algebra
    let answer = window.debug_bounds("Course").expect("the answer");
    window.simulate_click(answer.center(), Modifiers::default());
    window.run_until_parked();
    steps(1, window);
    press("Import", window);
    assert_eq!(courses(window), 2);

    make("Year 1/Semester 2/COMP2090");
    go(&root, Route::ImportFolder, window);
    press("Choose folder", window);
    choose(uni.clone(), window);
    steps(2, window);
    window
        .debug_bounds("1 folder already in Bagel or skipped before")
        .expect("the course it has");
    steps(1, window);
    window
        .debug_bounds("1 folder skipped before")
        .expect("the other one");
    steps(1, window);
    press("Import", window);
    assert_eq!(courses(window), 3);
    let _ = std::fs::remove_dir_all(uni);
}

#[gpui_kit::test]
fn a_file_moved_into_a_course_can_be_moved_back(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "moveback");
    let window = &mut window;
    window.simulate_resize(size(px(BIG.0), px(BIG.1)));
    let uni = std::env::temp_dir().join(format!("bagel-moveback-uni-{}", std::process::id()));
    std::fs::create_dir_all(&uni).unwrap();
    let course = window.update(|_, cx| {
        let conn = db(cx);
        let subs = bagel_core::files::ENGLISH.map(String::from);
        bagel_core::files::turn_on(&conn, &uni, &subs).unwrap();
        courses::assessment(&conn, id).unwrap().course_id
    });
    let from = file("slides.pdf");
    go(&root, Route::Course(course), window);
    press("Notes and files · 0", window);
    press("Add file", window);
    choose(from.clone(), window);
    press("Move in", window);
    settle(window);
    let links = |window: &mut VisualTestContext| {
        window.update(|_, cx| links::links(&db(cx), Owner::Course(course)).unwrap().len())
    };
    assert!(!from.exists());
    assert_eq!(links(window), 1);
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.undo_last(window, cx));
        });
    });
    window.run_until_parked();
    assert!(from.exists());
    assert_eq!(links(window), 0);
    let _ = std::fs::remove_dir_all(uni);
}
