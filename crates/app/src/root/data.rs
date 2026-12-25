//! Opening the data and changing it as a whole. Turning encryption on or off and restoring a
//! backup need the database closed: the shell goes away, the work runs off the UI thread, and the
//! data opens again, all in this process, so the key is never written anywhere. Automatic backups
//! are started from here too.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use bagel_core::backup::{self, LockAfter, Restored};
use bagel_core::db::{self, Key};
use bagel_core::rusqlite::Connection;
use bagel_core::{Error, lock, settings, sync};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, IntoElement as _, ParentElement as _,
    Styled as _, Subscription, WeakEntity, Window, div, px,
};

use super::open_error::{OpenError, TryAgain};
use super::told::{Closed, Told};
use super::{Locked, Root};
use crate::shell::{Db, Shell};
use crate::ui;

/// How often an open Bagel looks whether an automatic backup is due.
const BACKUP_CHECK: Duration = Duration::from_hours(1);

/// A change to the whole data file. The key is the one the file has or gets.
pub enum Change {
    Encrypt(bool, Key),
    Restore { file: PathBuf, key: Option<Key> },
}

/// What Root keeps about the open data.
#[derive(Default)]
pub(super) struct Data {
    /// The key it was opened with, to open it again after a change.
    key: Option<Key>,
    /// Root's observers of the shell it made; dropped with it.
    subs: Vec<Subscription>,
    /// Shown instead of the shell while the data can't be opened.
    pub(super) failed: Option<(Entity<OpenError>, Subscription)>,
    /// What is being done while the data is closed.
    pub(super) working: Option<&'static str>,
    /// A recovery key or the result of a change, over everything until it is closed.
    pub(super) told: Option<(Entity<Told>, Subscription)>,
    /// Messages that came while another was shown.
    waiting: VecDeque<Told>,
    backing_up: bool,
    /// The sync and backup rounds run once per process.
    rounds: bool,
}

struct Handle(WeakEntity<Root>);
impl Global for Handle {}

fn with_root(
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) {
    // after the caller's own update: a change drops the page it was asked from
    window.defer(cx, move |window, cx| {
        if let Some(root) = cx.try_global::<Handle>().and_then(|h| h.0.upgrade()) {
            root.update(cx, |root, cx| f(root, window, cx));
        }
    });
}

/// Closes the data, makes the change and opens the data again.
pub fn change(change: Change, window: &mut Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| {
        root.change(change, window, cx);
    });
}

/// Shows a message or a recovery key over the window. It belongs to Root and not to a page, so
/// neither leaving the page nor a sync refresh can lose it. One that comes while another is shown
/// waits for it to be closed: that one may be a recovery key, which can't be shown again.
pub fn tell(told: Told, window: &mut Window, cx: &mut App) {
    with_root(window, cx, |root, window, cx| root.tell(told, window, cx));
}

/// A line in the status bar, whichever page is open.
pub fn say(text: String, window: &mut Window, cx: &mut App) {
    with_root(window, cx, |root, _, cx| {
        if let Some(shell) = &root.shell {
            shell.update(cx, |s, cx| s.say(text, cx));
        }
    });
}

/// A change an older Bagel wrote down to finish at the next open. It needed the password again
/// then and is not made now.
fn drop_old_pending(dir: &Path) -> Option<String> {
    std::fs::remove_file(dir.join("bagel-pending.txt")).ok()?;
    Some(
        "The change you asked for before the update was not made. Make it again in Settings."
            .into(),
    )
}

type SyncEntry = (PathBuf, Key, String);

/// Where this computer is registered to sync, to take its old identity out after a restore.
fn sync_entry(conn: &Connection) -> Option<SyncEntry> {
    let folder = sync::state_folder(conn).ok().flatten()?;
    let id = sync::this_device(conn).ok().flatten()?;
    let key = sync::vault::key_of(&sync::code(conn).ok().flatten()?).ok()?;
    Some((sync::vault::root(Path::new(&folder)), key, id))
}

/// What joining sync again after a restore does, and how to keep the restored data instead.
pub const SYNC_JOIN: &str = "Joining the other computers again replaces the data on this one, the restored data included, with theirs.";
pub const SYNC_KEEP: &str = "To keep the restored data for every computer, or if no other computer syncs: turn sync on here in Settings › Sync and choose Start a new sync folder. Then turn sync off on the others and join them to it with the new sync code.";

fn told_restored(done: &Restored, sync_was_on: bool) -> Told {
    let mut lines = Vec::new();
    if let Some(name) = done.kept.as_ref().and_then(|k| k.file_name()) {
        lines.push(format!(
            "Your data from before is kept in Bagel's data folder as {}. You can restore it like any backup.",
            name.to_string_lossy()
        ));
    }
    lines.push(lock_words(done.lock).to_owned());
    if sync_was_on {
        lines.push(format!(
            "Sync is off on this computer now, so check the restored data first. {SYNC_JOIN} To do that, choose Add a device on another computer, then join in Settings › Sync."
        ));
        lines.push(SYNC_KEEP.into());
    }
    Told::new("Backup restored", lines).with_copies(done.kept.clone().into_iter().collect())
}

/// What the lock is after a restore, in the words used before and after it.
pub fn lock_words(after: LockAfter) -> &'static str {
    match after {
        LockAfter::Off => "The lock stays off and the data is not encrypted.",
        LockAfter::Removed => {
            "Bagel can't read the lock's file, so the lock is removed. Bagel opens without a password and the data is not encrypted: turn the lock on again in Settings › Security."
        }
        LockAfter::KeptPlain => {
            "The lock stays on with your current password. This backup is not encrypted, so your data won't be either: turn encryption on again in Settings › Security if you want it."
        }
        LockAfter::KeptEncrypted => {
            "The lock stays on with your current password, and the data is encrypted, like this backup."
        }
        LockAfter::FromBackup => {
            "The lock comes from this backup: Bagel opens with the password, or recovery key, the backup was made with. Any other password stops working. Unlocking with a fingerprint is off."
        }
    }
}

impl Root {
    /// Finishes what a crash interrupted, then asks for the password or opens the data.
    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        cx.set_global(Handle(me));
        match backup::recover(&self.dir).and_then(|()| lock::lock_state(&self.dir)) {
            Ok(state) if state.on => self.show_lock(true, window, cx),
            Ok(_) => self.open(None, window, cx),
            // a lock file that can't be read doesn't mean there is no lock
            Err(e) => self.fail(&e, None, window, cx),
        }
    }

    /// Opens the database (first unlock only) and shows the shell.
    pub(super) fn open(&mut self, key: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        self.lock = None;
        self.last_input = super::now();
        if self.shell.is_none() {
            let conn = match lock::open_data(&self.dir, key.as_ref()) {
                Ok(conn) => conn,
                Err(e) => return self.fail(&e, key, window, cx),
            };
            self.data.failed = None;
            self.data.key = key;
            crate::theme::BagelTheme::apply_saved(&conn, cx);
            cx.set_global(Db(Rc::new(conn)));
            cx.set_global(Locked(false));
            self.start_rounds(cx);
            self.show_shell(window, cx);
        }
        cx.set_global(Locked(false));
        cx.notify();
    }

    fn show_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shell = cx.new(|cx| Shell::new(window, cx));
        if let Some(note) = drop_old_pending(&self.dir) {
            shell.update(cx, |s, cx| s.say(note, cx));
        }
        // the status bar shows the updater's notice
        let s = shell.clone();
        self.data.subs = vec![cx.observe(&crate::update::updates(cx), move |_, _, cx| {
            s.update(cx, |_, cx| cx.notify());
        })];
        // changes from another device: reload the sidebar and the open screen
        let s = shell.clone();
        let syncer = crate::sync::syncer(cx);
        let seen = std::cell::Cell::new(syncer.read(cx).arrived);
        self.data.subs.push(
            cx.observe_in(&syncer, window, move |_, syncer, window, cx| {
                let arrived = syncer.read(cx).arrived;
                s.update(cx, |s, cx| {
                    if arrived != seen.replace(arrived) {
                        s.refresh(window, cx);
                    }
                    cx.notify();
                });
            }),
        );
        self.shell = Some(shell);
    }

    /// Sync and automatic backups. After a change the rounds go on; sync's state starts again.
    fn start_rounds(&mut self, cx: &mut Context<Self>) {
        if self.data.rounds {
            crate::sync::syncer(cx).update(cx, |s, cx| {
                *s = crate::sync::Syncer::default();
                cx.notify();
            });
            crate::sync::now(cx);
            return;
        }
        self.data.rounds = true;
        crate::sync::start(cx);
        cx.spawn(async move |this, cx| {
            // the window shows first
            cx.background_executor().timer(Duration::from_secs(3)).await;
            while this.update(cx, Self::back_up_if_due).is_ok() {
                cx.background_executor().timer(BACKUP_CHECK).await;
            }
        })
        .detach();
    }

    fn back_up_if_due(&mut self, cx: &mut Context<Self>) {
        if self.data.backing_up || !cx.has_global::<Db>() {
            return;
        }
        let job = match backup::auto::start(&crate::shell::db(cx), &self.dir.join(db::FILE)) {
            Ok(None) => return,
            Ok(Some(job)) => job,
            Err(e) => return self.backed_up(&Err(e), cx),
        };
        self.data.backing_up = true;
        let copy = cx.background_spawn(async move { job.run() });
        cx.spawn(async move |this, cx| {
            let r = copy.await;
            this.update(cx, |this, cx| this.backed_up(&r, cx)).ok();
        })
        .detach();
    }

    fn backed_up(&mut self, r: &bagel_core::Result<PathBuf>, cx: &mut Context<Self>) {
        self.data.backing_up = false;
        let recorded = backup::auto::finish(&crate::shell::db(cx), r);
        let problem = r.as_ref().err().or(recorded.as_ref().err());
        if let Some(e) = problem {
            tracing::error!(original = e.original(), "automatic backup failed");
        }
        if let Some(shell) = &self.shell {
            let problem = problem.map(|e| format!("Automatic backup failed. {e}"));
            shell.update(cx, |s, cx| match problem {
                Some(p) => s.say(p, cx),
                None => cx.notify(),
            });
        }
    }

    /// The error screen: the reason in plain words, and what can be done about it.
    fn fail(&mut self, e: &Error, key: Option<Key>, window: &mut Window, cx: &mut Context<Self>) {
        tracing::error!(original = e.original(), "can't open the data");
        self.data.key = key;
        // no data, so nothing may sync or read it
        cx.set_global(Locked(true));
        let screen = cx.new(|cx| OpenError::new(self.dir.clone(), e, window, cx));
        let sub = cx.subscribe_in(&screen, window, |this, _, _: &TryAgain, window, cx| {
            // from the beginning: the lock file or the data may have been put right meanwhile
            this.data.key = None;
            this.start(window, cx);
        });
        self.data.failed = Some((screen, sub));
        cx.notify();
    }

    fn tell(&mut self, told: Told, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.told.is_some() {
            self.data.waiting.push_back(told);
            return;
        }
        let told = cx.new(|_| told);
        let sub = cx.subscribe_in(&told, window, |this, _, _: &Closed, window, cx| {
            this.data.told = None;
            // with none left, the keyboard goes back by itself (`take_focus`)
            if let Some(next) = this.data.waiting.pop_front() {
                this.tell(next, window, cx);
            }
            cx.notify();
        });
        self.data.told = Some((told, sub));
        cx.notify();
    }

    fn change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.working.is_some() {
            return;
        }
        let busy = "Bagel is still using your data file. Nothing was changed. Wait a moment, then try again.";
        if self.data.backing_up {
            let told = Told::new("Not yet", vec![busy.into()]);
            return self.tell(told, window, cx);
        }
        let (mut entry, mut tag) = (None, None);
        if cx.has_global::<Db>() {
            let Db(conn) = cx.remove_global::<Db>();
            entry = sync_entry(&conn);
            tag = settings::get(&conn, settings::AUTO_BACKUP_TAG)
                .ok()
                .flatten();
            let closed = Rc::try_unwrap(conn)
                .and_then(|conn| conn.close().map_err(|(conn, _)| Rc::new(conn)));
            if let Err(conn) = closed {
                cx.set_global(Db(conn));
                let told = Told::new("Not yet", vec![busy.into()]);
                return self.tell(told, window, cx);
            }
        }
        cx.set_global(Locked(true));
        crate::undo::forget(cx);
        crate::screens::assessment::handin::close_window(cx);
        // readable copies of files opened from the CV
        crate::screens::cv::clear_opened(cx);
        self.shell = None;
        self.data.subs.clear();
        self.data.failed = None;
        self.data.working = Some(match change {
            Change::Encrypt(true, _) => "Encrypting your data…",
            Change::Encrypt(false, _) => "Turning encryption off…",
            Change::Restore { .. } => "Restoring the backup…",
        });
        cx.notify();
        let dir = self.dir.clone();
        let work = cx.background_spawn(async move { make(&dir, change, entry, tag.as_deref()) });
        cx.spawn_in(window, async move |this, cx| {
            let r = work.await;
            this.update_in(cx, |this, window, cx| {
                this.data.working = None;
                let key = this.data.key.take();
                let (key, told) = match r {
                    Ok((new, told)) => (new.or(key), told),
                    Err(e) => (key, Told::new("That didn't work", vec![e.to_string()])),
                };
                this.open(key, window, cx);
                this.tell(told, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Drawn while there is no shell and no lock screen.
    pub(super) fn waiting(&self, cx: &App) -> Option<gpui_kit::AnyElement> {
        if let Some((failed, _)) = &self.data.failed {
            return Some(failed.clone().into_any_element());
        }
        let t = ui::theme(cx);
        self.data.working.map(|what| {
            div()
                .size_full()
                .bg(t.bg)
                .text_color(t.text)
                .font(crate::theme::BagelTheme::ui_font())
                .text_size(px(13.))
                .flex()
                .items_center()
                .justify_center()
                .child(what)
                .into_any_element()
        })
    }
}

/// The change itself, with the database closed. `entry` and `tag` are this computer's own, from
/// before: its place in the sync folder and the tag of its automatic backups. Returns the key the data has now, if it is new.
fn make(
    dir: &Path,
    change: Change,
    entry: Option<SyncEntry>,
    tag: Option<&str>,
) -> bagel_core::Result<(Option<Key>, Told)> {
    let db_path = dir.join(db::FILE);
    match change {
        Change::Encrypt(true, key) => {
            lock::encrypt_db(&db_path, &key)?;
            let conn = lock::open_data(dir, Some(&key))?;
            let copies = backup::readable_copies(dir, &backup::folders(Some(&conn), dir));
            Ok((Some(key), Told::encrypted(copies)))
        }
        Change::Encrypt(false, key) => {
            lock::decrypt_db(&db_path, &key)?;
            let lines = vec!["The data file is ordinary SQLite again. The lock stays on.".into()];
            Ok((Some(key), Told::new("Encryption is off", lines)))
        }
        Change::Restore { file, key } => {
            let done = backup::restore(&file, &db_path, key.as_ref())?;
            // so its earlier automatic backups still count towards the ones kept; without it they
            // only stay longer
            if tag.is_some()
                && let Ok(conn) = lock::open_data(dir, key.as_ref())
            {
                let _ = settings::set(&conn, settings::AUTO_BACKUP_TAG, tag);
            }
            // the identity this computer had; the one in the backup is not looked at
            let synced = entry.is_some() || done.sync_was_on;
            if let Some((root, key, id)) = entry {
                let _ = sync::vault::leave(&root, &key, &id);
            }
            Ok((key, told_restored(&done, synced)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_says_what_was_kept_and_what_happened_to_sync() {
        let done = Restored {
            kept: Some("/data/bagel-before-restore-2026-12-26-1405.db".into()),
            lock: LockAfter::FromBackup,
            sync_was_on: false,
        };
        let text = |sync| told_restored(&done, sync).lines().join(" ");
        assert!(text(true).contains("bagel-before-restore-2026-12-26-1405.db"));
        assert!(text(true).contains("Sync is off"));
        assert!(text(true).contains(SYNC_JOIN) && text(true).contains(SYNC_KEEP));
        assert!(!text(false).contains("Sync"));
        assert!(text(false).contains("password"));
        // the data may have been plain before
        assert!(!lock_words(LockAfter::KeptEncrypted).contains("stays encrypted"));
    }

    #[test]
    fn a_restore_keeps_this_computers_own_backup_tag() {
        let dir = std::env::temp_dir().join(format!("bagel-own-tag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let conn = lock::open_data(&dir, None).unwrap();
        settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("aaaa")).unwrap();
        let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b")).unwrap();
        drop(conn);
        for own in [Some("bbbb"), None] {
            let (file, key) = (file.clone(), None);
            make(&dir, Change::Restore { file, key }, None, own).unwrap();
            let conn = lock::open_data(&dir, None).unwrap();
            let tag = settings::get(&conn, settings::AUTO_BACKUP_TAG).unwrap();
            assert_eq!(tag.as_deref(), own);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_restore_takes_this_computer_out_of_the_sync_folder() {
        let dir = std::env::temp_dir().join(format!("bagel-sync-entry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shared")).unwrap();
        let conn = lock::open_data(&dir, None).unwrap();
        let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b")).unwrap();
        sync::turn_on(&conn, &dir.join("shared"), "A").unwrap();
        let entry = sync_entry(&conn).unwrap();
        let (root, sync_key, id) = entry.clone();
        assert!(sync::vault::device(&root, &sync_key, &id).is_some());
        drop(conn);
        make(&dir, Change::Restore { file, key: None }, Some(entry), None).unwrap();
        assert!(sync::vault::device(&root, &sync_key, &id).is_none());
        assert!(!sync::is_on(&lock::open_data(&dir, None).unwrap()).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
