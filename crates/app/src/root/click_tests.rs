//! Double-clicks in a whole headless window: the second click never lands on what the first one
//! put there.

use std::path::PathBuf;

use bagel_core::courses::{self, AssessmentInput};
use bagel_core::library::{self, ItemInput};
use bagel_core::links::{self, Owner};
use bagel_core::{cv, steps, sync};
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::Root;
use super::quit_tests::{bagel, click, go};
use crate::shell::{Route, db};

/// The `n`th press of a run.
fn press(at: Point<Pixels>, n: usize, window: &mut VisualTestContext) {
    window.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: n,
        first_mouse: false,
    });
    window.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: n,
    });
    window.run_until_parked();
}

fn double(at: Point<Pixels>, window: &mut VisualTestContext) {
    press(at, 1, window);
    press(at, 2, window);
}

fn reopen(root: &Entity<Root>, route: Route, window: &mut VisualTestContext) {
    go(root, Route::Settings, window);
    go(root, route, window);
}

fn files(name: &str) -> Vec<PathBuf> {
    let dir = std::env::temp_dir().join(format!("bagel-clicks-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    (0..3)
        .map(|i| {
            let p = dir.join(format!("notes{i}.txt"));
            std::fs::write(&p, "x").unwrap();
            p
        })
        .collect()
}

#[gpui_kit::test]
fn unlinking_takes_one(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "unlink");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let files = files("unlink");
    let add = |i: usize, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            links::add_link(&db(cx), Owner::Assessment(id), "file", &files[i], None).unwrap();
        });
    };
    // a name finds the last of its buttons, so the first row's is found while it is alone
    add(0, window);
    go(&root, Route::Assessment(id), window);
    let first = window.debug_bounds("Unlink").unwrap().center();
    add(1, window);
    add(2, window);
    reopen(&root, Route::Assessment(id), window);
    double(first, window);
    let count = |window: &mut VisualTestContext| {
        window.update(|_, cx| links::links(&db(cx), Owner::Assessment(id)).unwrap().len())
    };
    assert_eq!(count(window), 2);
    // a click of its own still works
    press(first, 1, window);
    assert_eq!(count(window), 1);
}

#[gpui_kit::test]
fn unlinking_a_reference_takes_one(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "unlinkref");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let add = |title: &str, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            let book = ItemInput {
                kind: "book".into(),
                title: title.into(),
                ..Default::default()
            };
            let book = library::add_item(&db(cx), &book).unwrap();
            library::add_use(&db(cx), book, Owner::Assessment(id), None).unwrap();
        });
    };
    add("Aa", window);
    go(&root, Route::Assessment(id), window);
    let first = window.debug_bounds("Unlink").unwrap().center();
    add("Bb", window);
    add("Cc", window);
    reopen(&root, Route::Assessment(id), window);
    double(first, window);
    let left = window.update(|_, cx| library::assessment_references(&db(cx), id).unwrap().len());
    assert_eq!(left, 2);
}

#[gpui_kit::test]
fn marking_submitted_marks_once(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "submit");
    let window = &mut window;
    for width in [860., 1600.] {
        window.simulate_resize(size(px(width), px(1000.)));
        window.update(|_, cx| courses::set_status(&db(cx), id, "pending").unwrap());
        reopen(&root, Route::Assessment(id), window);
        let b = window.debug_bounds("Mark submitted").unwrap();
        for part in [0.1, 0.5, 0.9] {
            window.update(|_, cx| courses::set_status(&db(cx), id, "pending").unwrap());
            reopen(&root, Route::Assessment(id), window);
            double(point(b.left() + b.size.width * part, b.center().y), window);
            let status = window.update(|_, cx| courses::assessment(&db(cx), id).unwrap().status);
            assert_eq!(status, "submitted", "at {part} of {width}");
            assert!(window.debug_bounds("Cancel").is_none(), "no form opened");
        }
    }
}

/// "Move up" is the one button meant to be pressed twice.
#[gpui_kit::test]
fn moving_up_twice_moves_two_places(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "move");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    window.update(|_, cx| {
        for s in ["one", "two", "three", "four"] {
            steps::add_step(&db(cx), id, s).unwrap();
        }
    });
    go(&root, Route::Assessment(id), window);
    let order = |window: &mut VisualTestContext| -> Vec<String> {
        window.update(|_, cx| {
            let steps = steps::steps(&db(cx), id).unwrap();
            steps.into_iter().map(|s| s.text).collect()
        })
    };
    let last = window.debug_bounds("Move up").unwrap().center();
    double(last, window);
    assert_eq!(order(window), ["one", "four", "two", "three"]);
    press(last, 3, window);
    press(last, 4, window);
    assert_eq!(order(window), ["four", "one", "two", "three"]);
}

#[gpui_kit::test]
fn a_row_opens_its_page_and_nothing_more(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "rows");
    let window = &mut window;
    let names = ["Club A", "Club B", "Club C", "Club D", "Club E", "Club F"];
    window.update(|_, cx| {
        for name in names {
            let project = courses::add_project(&db(cx), "project", name, None, None).unwrap();
            for day in 1..8 {
                let deadline = AssessmentInput {
                    kind: "project".into(),
                    title: format!("Deadline {day}"),
                    weight: 10.0,
                    due: format!("2027-02-{day:02}"),
                    max_score: None,
                };
                courses::add_assessment(&db(cx), project, &deadline).unwrap();
            }
        }
    });
    for (w, h) in [(860., 520.), (1030., 660.), (1600., 1000.)] {
        window.simulate_resize(size(px(w), px(h)));
        for name in names {
            for part in [0.05, 0.3, 0.6, 0.95] {
                go(&root, Route::Projects, window);
                let Some(b) = window.debug_bounds(name) else {
                    continue;
                };
                if b.center().y > px(h - 40.) {
                    continue;
                }
                let at = point(b.left() + b.size.width * part, b.center().y);
                press(at, 1, window);
                let writes =
                    |window: &mut VisualTestContext| window.update(|_, cx| db(cx).total_changes());
                let before = writes(window);
                press(at, 2, window);
                assert_eq!(writes(window), before, "{name} at {part} of {w}");
                assert!(window.debug_bounds("Cancel").is_none(), "a form opened");
            }
        }
    }
}

#[gpui_kit::test]
fn restoring_brings_back_one(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "restore");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let dir = std::env::temp_dir().join(format!("bagel-clicks-sync-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let remove = |name: &str, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            let conn = db(cx);
            let person = cv::PersonInput {
                name: name.into(),
                ..Default::default()
            };
            let id = cv::add_person(&conn, &person).unwrap();
            cv::remove_person(&conn, id).unwrap();
            conn.execute(
                "INSERT INTO sync_removed (tbl, row_id, data, at) VALUES ('people', ?1, ?2, ?3)",
                bagel_core::rusqlite::params![
                    id,
                    format!("{{\"id\":{id},\"name\":\"{name}\"}}"),
                    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
                ],
            )
            .unwrap();
        });
    };
    window.update(|_, cx| {
        sync::turn_on(&db(cx), &dir, "One").unwrap();
        crate::shell::remember_pane(crate::screens::settings::pane("Sync"), cx);
    });
    remove("Ann", window);
    go(&root, Route::Settings, window);
    let first = window.debug_bounds("Restore").unwrap().center();
    remove("Ben", window);
    remove("Cat", window);
    go(&root, Route::Today, window);
    go(&root, Route::Settings, window);
    double(first, window);
    let people = window.update(|_, cx| cv::people(&db(cx)).unwrap().len());
    assert_eq!(people, 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The chips of an application are only on the page: nothing is written when one goes.
#[gpui_kit::test]
fn removing_a_keyword_takes_one(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "chips");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    let id = window.update(|_, cx| {
        let conn = db(cx);
        let section = cv::add_section(&conn, "Experience", "entries", false).unwrap();
        for word in ["steel", "steam", "stone"] {
            let record = cv::EntryInput {
                title: format!("{word} work"),
                ..Default::default()
            };
            cv::add_entry(&conn, section, &record).unwrap();
        }
        let job = cv::ApplicationInput {
            kind: "job".into(),
            title: "Site engineer".into(),
            status: "planning".into(),
            description: Some("steel steam stone".into()),
            ..Default::default()
        };
        cv::add_application(&conn, &job).unwrap()
    });
    go(&root, Route::Application(id), window);
    let shown = |window: &mut VisualTestContext| {
        ["steel", "steam", "stone"].map(|w| {
            let name: &'static str = Box::leak(format!("Remove keyword {w}").into_boxed_str());
            window.debug_bounds(name)
        })
    };
    double(shown(window)[0].unwrap().center(), window);
    let left = shown(window).map(|b| b.is_some());
    assert_eq!(left, [false, true, true]);
}

#[gpui_kit::test]
fn a_palette_row_opens_one_page(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "clickpalette");
    let window = &mut window;
    window.simulate_resize(size(px(1300.), px(900.)));
    window.update(|_, cx| {
        for n in 0..12 {
            let name = format!("Club {n}");
            courses::add_project(&db(cx), "project", &name, None, None).unwrap();
        }
    });
    let page = |window: &mut VisualTestContext| {
        root.read_with(window, |r, cx| r.shell.as_ref().unwrap().read(cx).route())
    };
    // a row that leads elsewhere, and one that leads to the page already showing
    for from in [Route::Today, Route::Projects] {
        go(&root, from, window);
        click("Search or run a command", window);
        window.run_until_parked();
        double(point(px(650.), px(220.)), window);
        assert_eq!(page(window), Some(Route::Projects));
    }
}
