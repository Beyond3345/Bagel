//! The page itself, in a headless window on made-up data.

use bagel_core::{courses, handin};
use gpui_kit::{AppContext as _, TestAppContext};

use super::AssessmentPage;
use crate::root::DataDir;
use crate::root::quit_tests::bagel;
use crate::shell::{Page as _, db};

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
