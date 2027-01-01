//! The system Trash / Recycle Bin: moving a file or folder there, and back for Undo.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::{Error, Result, undo};

/// Something moved to the Trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Trashed {
    /// Where it was.
    pub from: PathBuf,
    /// Where it is in the Trash. Windows and Linux are asked by `from` instead.
    pub now: PathBuf,
}

/// Moves `path` to the Trash, noting it for Undo when one is being recorded.
pub(super) fn trash(conn: &Connection, path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let now = to_trash(path).map_err(|e| {
        Error::Rule(format!(
            "{} couldn't be moved to the Trash ({e}). Nothing was removed. Close it if it is open in another app, then try again. If its drive has no Trash, move it somewhere else yourself first.",
            path.display()
        ))
    })?;
    let from = path.to_path_buf();
    undo::trashed(conn, &Trashed { from, now });
    Ok(())
}

impl Trashed {
    /// Moves it back to where it was, never over something that is there now.
    pub(crate) fn put_back(&self) -> std::result::Result<(), String> {
        if self.from.exists() {
            return Err("something else is there now".into());
        }
        // renamed or moved since: made again, it would be a second folder beside the real one
        if !self.from.parent().is_some_and(Path::is_dir) {
            return Err("its folder has been renamed or moved since".into());
        }
        self.take_out()
    }

    #[cfg(any(test, target_os = "macos"))]
    fn take_out(&self) -> std::result::Result<(), String> {
        // Bagel may not list the Trash, but may move out what it put there itself
        std::fs::rename(&self.now, &self.from).map_err(|e| e.to_string())
    }

    #[cfg(not(any(test, target_os = "macos")))]
    fn take_out(&self) -> std::result::Result<(), String> {
        use ::trash::os_limited::{list, restore_all};
        let item = list()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|i| Some(i.name.as_os_str()) == self.from.file_name())
            // the Trash knows the folder by its real path, without symbolic links
            .filter(|i| {
                let real = |p: Option<&Path>| p.and_then(|p| p.canonicalize().ok());
                let dir = real(self.from.parent());
                dir.is_some() && real(Some(&i.original_parent)) == dir
            })
            .max_by_key(|i| i.time_deleted)
            .ok_or("it wasn't found there")?;
        restore_all([item]).map_err(|e| e.to_string())
    }
}

/// Through `NSFileManager` and not the crate, which doesn't say where the item went.
#[cfg(all(not(test), target_os = "macos"))]
fn to_trash(path: &Path) -> std::result::Result<PathBuf, String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let path = path.to_str().ok_or("its name can't be read")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let mut now = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut now))
        .map_err(|e| e.localizedDescription().to_string())?;
    // without it only Undo fails, and says that the file is in the Trash
    Ok(now
        .and_then(|u| u.path())
        .map_or_default(|p| PathBuf::from(p.to_string())))
}

#[cfg(all(not(test), not(target_os = "macos")))]
fn to_trash(path: &Path) -> std::result::Result<PathBuf, String> {
    ::trash::delete(path)
        .map(|()| PathBuf::new())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
thread_local! {
    /// The Trash of the test on this thread: one that looks into it sets a folder of its own.
    pub(crate) static TEST_TRASH: std::cell::RefCell<PathBuf> =
        std::cell::RefCell::new(std::env::temp_dir().join("bagel-test-trash"));
}

/// Tests never touch the real Trash: the file goes to a temporary folder, or is refused beside a
/// `no-trash` file.
#[cfg(test)]
fn to_trash(path: &Path) -> std::result::Result<PathBuf, String> {
    if path.with_file_name("no-trash").exists() {
        return Err("refused".into());
    }
    let bin = TEST_TRASH.with_borrow(Clone::clone);
    let now = bin.join(crate::db::new_id().to_string());
    std::fs::create_dir_all(&bin)
        .and_then(|()| std::fs::rename(path, &now))
        .map_err(|e| e.to_string())?;
    Ok(now)
}
