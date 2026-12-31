//! The assessment page in a whole headless window.

use bagel_core::courses::{self, AssessmentInput};
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};

use crate::root::quit_tests::{bagel, click, go, opened};
use crate::shell::{Route, db};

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
