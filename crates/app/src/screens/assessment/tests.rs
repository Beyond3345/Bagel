//! The assessment page in a whole headless window.

use bagel_core::courses::{self, AssessmentInput};
use bagel_core::handin;
use bagel_core::library::{self, ItemInput};
use gpui_kit::{
    AppContext as _, ClipboardItem, Modifiers, TestAppContext, VisualTestContext, point, px, size,
};

use super::AssessmentPage;
use crate::root::DataDir;
use crate::root::quit_tests::{bagel, click, go, opened, settle};
use crate::shell::{Page as _, Route, db};

#[gpui_kit::test]
fn the_best_of_a_group_or_a_bonus_is_chosen_in_the_edit_panel(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "counts");
    let window = &mut window;
    let second = window.update(|_, cx| {
        let conn = db(cx);
        let course = courses::assessment(&conn, id).unwrap().course_id;
        let lab = AssessmentInput {
            kind: "lab".into(),
            title: "Second lab".into(),
            due: "2026-12-02".into(),
            ..Default::default()
        };
        courses::add_assessment(&conn, course, &lab).unwrap()
    });
    let saved = |window: &mut VisualTestContext, id| {
        window.update(|_, cx| courses::assessment(&db(cx), id).unwrap())
    };
    go(&root, Route::Assessment(id), window);
    click("Edit", window);
    opened(window);
    // the other lab is in the group already, and the keyboard is in the number
    click("If among the best", window);
    window.run_until_parked();
    assert!(window.debug_bounds("Second lab").unwrap().right() < px(860.));
    window.simulate_input("1");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    let other = saved(window, second);
    assert_eq!((other.weight, other.keep_best), (20.0, Some(1)));
    assert_eq!(other.best_group.as_deref(), Some("Lab"));

    click("Edit", window);
    opened(window);
    click("As a bonus", window);
    window.run_until_parked();
    // the panel's own Save, left of Cancel: the score has one too
    let cancel = window.debug_bounds("Cancel").unwrap();
    let save = point(cancel.left() - px(20.), cancel.center().y);
    window.simulate_click(save, Modifiers::default());
    window.run_until_parked();
    let now = saved(window, id);
    assert!(now.bonus && now.best_group.is_none());
}

/// Copies given to a hand-in page before Bagel was closed.
#[gpui_kit::test]
fn an_unfinished_hand_in_is_picked_up(cx: &mut TestAppContext) {
    let (_, mut window, id) = bagel(cx, "handin-out");
    window.update(|window, cx| {
        let dir = cx.global::<DataDir>().0.clone();
        let files = ["report.pdf", "code.zip"].map(|n| dir.join(n));
        for f in &files {
            std::fs::write(f, "made up").unwrap();
        }
        let staged = handin::stage(&dir, id, &files).unwrap();
        handin::note_out(&db(cx), id, &staged).unwrap();

        let page = cx.new(|cx| AssessmentPage::new(id, window, cx));
        let panel = |p: &AssessmentPage| p.handin.panel.as_ref().map(|p| p.chosen.len());
        assert_eq!(panel(page.read(cx)), Some(2));
        assert!(page.read(cx).handin.out.is_some());
        // nothing is recorded by looking
        assert_eq!(handin::get(&db(cx), id).unwrap().handed, None);

        // the original is gone: the copies are still what went in
        std::fs::remove_file(&files[1]).unwrap();
        let page = cx.new(|cx| AssessmentPage::new(id, window, cx));
        assert_eq!(panel(page.read(cx)), Some(0));
        page.update(cx, |p, cx| p.set_status("submitted", cx));
        let handed = handin::get(&db(cx), id).unwrap();
        assert_eq!(handed.files.len(), 2);
        assert_eq!(handin::kept(&dir, id, &handed).len(), 2);
        assert!(page.read(cx).handin.panel.is_none() && page.read(cx).handin.out.is_none());
    });
}

#[gpui_kit::test]
fn notes_are_saved_as_the_page_goes(cx: &mut TestAppContext) {
    let (_, mut window, id) = bagel(cx, "notes");
    let saved = |cx: &gpui_kit::App| courses::notes(&db(cx), id).unwrap();
    let page = window.update(|window, cx| {
        let page = cx.new(|cx| AssessmentPage::new(id, window, cx));
        page.update(cx, |p, cx| {
            p.notes
                .input
                .update(cx, |s, cx| s.set_value("2000 words", window, cx));
            assert!(p.notes_unsaved(cx));
        });
        page
    });
    window.update(|_, _| drop(page));
    window.run_until_parked();
    window.update(|window, cx| {
        assert_eq!(saved(cx), "2000 words");
        let page = cx.new(|cx| AssessmentPage::new(id, window, cx));
        assert!(!page.read(cx).notes_unsaved(cx));
        // changed on another computer while the page is open
        courses::set_notes(&db(cx), id, "2000 words", "1500 words").unwrap();
        page.update(cx, |p, cx| {
            assert!(p.read_again(None, window, cx));
            assert_eq!(p.notes.input.read(cx).value(), "1500 words");
        });
    });
}

/// "Hand in" on an overdue row leads to the panel, and the row fits every window.
#[gpui_kit::test]
fn handing_in_starts_from_today(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "handin-today");
    let window = &mut window;
    for (w, h) in [(860., 520.), (1030., 660.), (1600., 1000.)] {
        window.simulate_resize(size(px(w), px(h)));
        go(&root, Route::Today, window);
        settle(window);
        let [title, hand_in, mark] = ["Lab report", "Hand in", "Mark submitted"]
            .map(|name| window.debug_bounds(name).expect(name));
        assert!(title.size.width > px(100.), "{w}: {title:?}");
        assert!(title.right() <= hand_in.left() && hand_in.right() <= mark.left());
        assert!(mark.right() < px(w));
        click("Hand in", window);
        settle(window);
        let open = window.debug_bounds("Open hand-in page").expect("the panel");
        assert!(open.bottom() < px(h), "{w}: {open:?}");
    }
}

#[gpui_kit::test]
fn several_references_go_in_one_after_another(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "refs");
    let window = &mut window;
    window.update(|_, cx| {
        for title in ["Clay", "Sand", "Silt"] {
            let item = ItemInput {
                kind: "book".into(),
                title: title.into(),
                ..ItemInput::default()
            };
            let item = library::add_item(&db(cx), &item).unwrap();
            if title == "Clay" {
                let owner = bagel_core::links::Owner::Assessment(id);
                library::add_use(&db(cx), item, owner, None).unwrap();
            }
        }
    });
    window.simulate_resize(size(px(860.), px(1600.)));
    go(&root, Route::Assessment(id), window);
    click("Add from Library or paste BibTeX", window);
    settle(window);
    let count = |window: &mut gpui_kit::VisualTestContext| {
        window.update(|_, cx| library::assessment_references(&db(cx), id).unwrap().len())
    };
    for n in [2, 3] {
        click("Add", window);
        settle(window);
        assert_eq!(count(window), n);
        assert!(window.debug_bounds("Done").is_some(), "still open");
    }
    assert!(window.debug_bounds("Add").is_none(), "all are in the list");
    click("Done", window);
    settle(window);
    assert!(window.debug_bounds("Add pasted").is_none());
}

#[gpui_kit::test]
fn a_web_page_is_linked_from_its_address(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "webpage");
    let window = &mut window;
    window.simulate_resize(size(px(1600.), px(1000.)));
    go(&root, Route::Assessment(id), window);
    click("Link a Spectrum project, folder, file or web page", window);
    // the sheet and its row fit the smallest window too
    window.simulate_resize(size(px(860.), px(520.)));
    settle(window);
    let link = window.debug_bounds("Link page").expect("the button");
    assert!(link.right() < px(860.) && link.bottom() < px(520.));
    // the address is typed left of its button
    window.simulate_click(
        gpui_kit::point(link.left() - px(100.), link.center().y),
        gpui_kit::Modifiers::default(),
    );
    window.simulate_input("www.example.edu/quiz");
    window.simulate_keystrokes("enter");
    settle(window);
    click("Link", window);
    settle(window);
    window.update(|_, cx| {
        let all = bagel_core::links::assessment_links(&db(cx), id).unwrap();
        let page = all.iter().find(|l| l.kind == bagel_core::links::WEB);
        let address = page.and_then(|l| l.path.to_str());
        assert_eq!(address, Some("https://www.example.edu/quiz"));
    });
}

#[gpui_kit::test]
fn a_pasted_list_is_as_many_steps(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "paste-steps");
    let window = &mut window;
    let steps = |window: &mut VisualTestContext| {
        let all = window.update(|_, cx| bagel_core::steps::steps(&db(cx), id).unwrap());
        all.into_iter().map(|s| s.text).collect::<Vec<_>>()
    };
    go(&root, Route::Assessment(id), window);
    window.write_to_clipboard(ClipboardItem::new_string("- Read\n- Write".into()));
    click("Add a step", window);
    window.dispatch_action(gpui_kit::component::input::Paste);
    window.run_until_parked();
    assert_eq!(steps(window), ["Read", "Write"]);
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.undo_last(window, cx));
        });
    });
    window.run_until_parked();
    assert_eq!(steps(window), [""; 0]);
}
