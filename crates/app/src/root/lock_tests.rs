//! The lock and quitting while the data file is being changed, and a recovery key nobody has
//! saved, in a whole headless window. Invented data only.

use std::path::PathBuf;
use std::time::Duration;

use bagel_core::db::Key;
use bagel_core::lock;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::quit_tests::{Quitting, bagel};
use super::{Change, Root, Told};
use crate::menu::Quit;

const PASSWORD: &str = "correct horse";

/// Bagel open with the lock on: its folder, its key and the recovery key.
fn with_lock(
    root: &Entity<Root>,
    window: &VisualTestContext,
) -> (PathBuf, Key, bagel_core::lock::Secret) {
    let dir = root.read_with(window, |r, _| r.dir.clone());
    let recovery = lock::turn_on_lock(&dir, PASSWORD).unwrap();
    let key = lock::unlock(&dir, PASSWORD).unwrap();
    (dir, key, recovery)
}

fn quitting(window: &mut VisualTestContext) -> bool {
    window.update(|_, cx| cx.has_global::<Quitting>())
}

fn asked(window: &mut VisualTestContext) -> String {
    window.run_until_parked();
    window.pending_prompt().expect("a question").0
}

#[gpui_kit::test]
fn idle_time_that_passes_during_a_change_locks_after_it(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "idle-change");
    let window = &mut window;
    let (_, key, _) = with_lock(&root, window);
    window.update(|w, cx| {
        root.update(cx, |r, cx| {
            r.change(Change::Encrypt(true, key), w, cx);
            // sixteen minutes asleep, then a key press
            r.last_input.1 -= Duration::from_mins(16);
            r.woke(w, cx);
            assert!(r.lock.is_none(), "unlocking now would open the old file");
            r.input(w, cx);
        });
    });
    window.run_until_parked();
    root.read_with(window, |r, _| {
        assert!(r.data.working.is_none() && r.data.told.is_some());
        assert!(r.lock.is_some(), "open without a password");
    });
}

#[gpui_kit::test]
fn a_change_does_not_unlock(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "locked-change");
    let window = &mut window;
    let (_, key, _) = with_lock(&root, window);
    window.update(|w, cx| {
        root.update(cx, |r, cx| {
            // locked by hand while the password for the change was being checked
            r.lock_now(w, cx);
            r.change(Change::Encrypt(true, key), w, cx);
        });
    });
    window.run_until_parked();
    assert!(root.read_with(window, |r, _| r.lock.is_some() && r.data.working.is_none()));
}

#[gpui_kit::test]
fn quitting_during_a_change_asks(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "quit-change");
    let window = &mut window;
    let (_, key, _) = with_lock(&root, window);
    window.update(|w, cx| {
        root.update(cx, |r, cx| {
            r.change(Change::Encrypt(true, key), w, cx);
            r.quit(w, cx);
        });
    });
    assert!(!quitting(window));
    assert_eq!(asked(window), "Bagel is still changing your data file");
    // by now it is done, so nothing stands in the way
    window.simulate_prompt_answer("Quit");
    window.run_until_parked();
    assert!(quitting(window));
}

#[gpui_kit::test]
fn quitting_locked_asks_about_a_recovery_key(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "quit-key");
    let window = &mut window;
    let (_, _, recovery) = with_lock(&root, window);
    window.update(|w, cx| {
        root.update(cx, |r, cx| {
            // the key waits behind another message
            r.tell(Told::new("Done", vec!["Done.".into()]), w, cx);
            r.tell(Told::recovery_key(recovery), w, cx);
            r.lock_now(w, cx);
        });
    });
    window.dispatch_action(Quit);
    assert_eq!(asked(window), "Your recovery key is still showing");
    assert!(!quitting(window));
    window.simulate_prompt_answer("Quit");
    window.run_until_parked();
    assert!(quitting(window), "the lock doesn't keep Bagel open");
}

#[gpui_kit::test]
fn a_damaged_lock_file_is_not_no_lock(cx: &mut TestAppContext) {
    let (root, mut window, _) = bagel(cx, "lock-damaged");
    let window = &mut window;
    let (dir, ..) = with_lock(&root, window);
    window.update(|w, cx| {
        root.update(cx, |r, cx| {
            assert!(!r.check_idle(w, cx));
            std::fs::write(lock::lock_path(&dir), "{").unwrap();
            r.last_input.1 -= Duration::from_mins(16);
            assert!(r.check_idle(w, cx), "the idle lock still comes");
        });
    });
    assert!(window.update(|_, cx| super::lock_state(cx).on));
}
