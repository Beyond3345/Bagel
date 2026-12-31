//! The Library's sheets and lists clicked through in a whole headless window, at its smallest size
//! too. Invented data only.

use bagel_core::library::{self, Item, ItemInput};
use bagel_core::links::{self, Owner};
use gpui_kit::{Entity, ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, px, size};

use crate::root::Root;
use crate::root::quit_tests::{bagel, click, go};
use crate::shell::{Route, db};

fn items(window: &mut VisualTestContext) -> Vec<Item> {
    window.update(|_, cx| library::items(&db(cx)).unwrap())
}

fn paste(window: &mut VisualTestContext, text: &str) {
    window.update(|_, cx| library::paste_bibtex(&db(cx), text).unwrap());
}

fn undo(root: &Entity<Root>, window: &mut VisualTestContext) {
    window.update(|window, cx| {
        root.update(cx, |root, cx| {
            root.with_shell(cx, |shell, cx| shell.undo_last(window, cx));
        });
    });
    window.run_until_parked();
}

fn copied(window: &mut VisualTestContext) -> String {
    let clip = window.update(|_, cx| cx.read_from_clipboard());
    clip.and_then(|c| c.text()).unwrap_or_default()
}

#[gpui_kit::test]
fn dropped_files_are_added_together(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "lib-drop");
    let window = &mut window;
    let dir = std::env::temp_dir().join(format!("bagel-lib-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ExternalPaths::default();
    // more than fit: the button stays in sight
    for i in 10..22 {
        let f = dir.join(format!("Exam_{i}.pdf"));
        std::fs::write(&f, "x").unwrap();
        paths.0.push(f);
    }
    paths.0.push(dir.clone());
    go(&root, Route::Library(None), window);
    let position = window.debug_bounds("Add").unwrap().center();
    window.simulate_event(FileDropEvent::Entered { position, paths });
    window.simulate_event(FileDropEvent::Submit { position });
    window.run_until_parked();
    let add = window.debug_bounds("Add 12 files").expect("the list");
    assert!(add.bottom() < px(520.) && add.top() > px(0.));
    click("Past paper", window);
    click("Add 12 files", window);
    window.run_until_parked();
    let all = items(window);
    assert_eq!((all.len(), all[0].title.as_str()), (12, "Exam 10"));
    assert!(all.iter().all(|i| i.kind == "past_paper"));
    undo(&root, window);
    assert_eq!(items(window).len(), 0);
    assert!(dir.join("Exam_10.pdf").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[gpui_kit::test]
fn two_items_are_made_one_and_kinds_narrow_the_list(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "lib-same");
    let window = &mut window;
    window.simulate_resize(size(px(1030.), px(660.)));
    let keep = window.update(|_, cx| {
        let typed = |title: &str, kind: &str| ItemInput {
            title: title.into(),
            kind: kind.into(),
            ..ItemInput::default()
        };
        library::add_item(&db(cx), &typed("Clay slides", "slides")).unwrap();
        library::add_item(&db(cx), &typed("Soil mech", "book")).unwrap()
    });
    paste(
        window,
        "@book{craig, title={Soil Mechanics}, author={Craig, R}, year={2004}}",
    );
    go(&root, Route::Library(Some(keep)), window);
    click("Slides", window);
    window.run_until_parked();
    assert!(window.debug_bounds("Clay slides").is_some());
    assert!(window.debug_bounds("Soil Mechanics").is_none());
    click("Slides", window);
    window.run_until_parked();

    click("Same as another item…", window);
    window.run_until_parked();
    window.simulate_input("craig");
    window.run_until_parked();
    assert!(window.debug_bounds("Make them one").is_none());
    // the sheet's row is drawn over the list's
    click("Soil Mechanics", window);
    window.run_until_parked();
    click("Make them one", window);
    window.run_until_parked();
    let all = items(window);
    assert_eq!(all.len(), 2);
    let one = all.iter().find(|i| i.id == keep).unwrap();
    assert!(one.bibtex.is_some() && one.title == "Soil mech");
    undo(&root, window);
    assert_eq!(items(window).len(), 3);
}

#[gpui_kit::test]
fn keys_and_lists_are_copied(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "lib-copy");
    let window = &mut window;
    paste(
        window,
        "@book{young1990, title={Beams}, author={Young, T}, year={1990}} @book{ash2001, title={Cables}, author={Ash, K}, year={2001}}",
    );
    go(&root, Route::References, window);
    click("young1990", window);
    assert_eq!(copied(window), "young1990");
    click("Author", window);
    window.run_until_parked();
    let top = |w: &mut VisualTestContext, name| w.debug_bounds(name).unwrap().top();
    assert!(top(window, "ash2001") < top(window, "young1990"));
    click("Copy all shown", window);
    let text = copied(window);
    assert!(text.find("ash2001") < text.find("young1990") && text.contains("Beams"));
    for name in ["Newest", "Copy all shown", "young1990"] {
        assert!(
            window.debug_bounds(name).unwrap().right() < px(860.),
            "{name}"
        );
    }
}

#[gpui_kit::test]
fn a_taken_key_offers_a_free_one(cx: &mut TestAppContext) {
    let (root, mut window, id) = bagel(cx, "lib-key");
    let window = &mut window;
    let dir = std::env::temp_dir().join(format!("bagel-lib-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bib = dir.join("references.bib");
    std::fs::write(
        &bib,
        "@book{craig, title={Statics}, author={Craig, A}, year={1999}}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.tex"),
        "\\documentclass{article}\\begin{document}\\bibliography{references}\\end{document}",
    )
    .unwrap();
    window.update(|_, cx| {
        links::add_link(&db(cx), Owner::Assessment(id), "spectrum", &dir, None).unwrap();
    });
    paste(
        window,
        "@book{craig, title={Soil Mechanics}, author={Craig, R}, year={2004}}",
    );
    go(&root, Route::Assessment(id), window);
    window.simulate_resize(size(px(1030.), px(1400.)));
    window.run_until_parked();
    click("Add from Library or paste BibTeX", window);
    window.run_until_parked();
    window.simulate_input("mechanics");
    window.run_until_parked();
    click("Add", window);
    window.run_until_parked();
    click("Add as craig-2", window);
    window.run_until_parked();
    let text = std::fs::read_to_string(&bib).unwrap();
    assert!(
        text.contains("@book{craig-2, title={Soil Mechanics}"),
        "{text}"
    );
    assert!(window.debug_bounds("Add as craig-2").is_none(), "closed");
    std::fs::remove_dir_all(dir).unwrap();
}
