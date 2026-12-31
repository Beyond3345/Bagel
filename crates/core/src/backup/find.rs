//! Finding the copies Bagel has made of its data.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use rusqlite::Connection;

use super::{HALF, KEPT, default_folder, made};
use crate::{db, settings};

/// The folders Bagel knows backups may be in: its own data folder, the default one, and the
/// chosen one.
pub fn folders(conn: Option<&Connection>, dir: &Path) -> Vec<PathBuf> {
    let chosen = conn.and_then(|c| settings::get(c, settings::BACKUP_FOLDER).ok().flatten());
    let mut out = vec![dir.to_owned(), default_folder(dir)];
    out.extend(chosen.map(PathBuf::from));
    // the same folder may be written in two ways
    let mut seen = Vec::new();
    out.retain(|f| {
        let real = f.canonicalize().unwrap_or_else(|_| f.clone());
        let new = !seen.contains(&real);
        seen.push(real);
        new
    });
    out
}

/// The files in `folders` that Bagel made as copies of its data, by name; also half-made ones.
fn copies(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter_map(|f| fs::read_dir(f).ok())
        .flat_map(Iterator::flatten)
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let db = p.extension().is_some_and(|e| e == "db") || name.ends_with(HALF);
            (db && (name.starts_with("Bagel-") || name.starts_with(KEPT)))
                // the name older versions kept the data under
                || name == "bagel.db.before-restore"
        })
        .collect()
}

/// How many copies there are, and the bytes they take together.
pub fn space(folders: &[PathBuf]) -> (usize, u64) {
    let sizes = copies(folders)
        .into_iter()
        .filter_map(|p| fs::metadata(p).ok());
    sizes.fold((0, 0), |(n, sum), m| (n + 1, sum + m.len()))
}

/// The newest backups in `folders`, to offer for a restore.
pub fn recent(folders: &[PathBuf], most: usize) -> Vec<(PathBuf, NaiveDateTime)> {
    let mut found: Vec<_> = copies(folders)
        .into_iter()
        .filter(|p| !p.to_string_lossy().ends_with(HALF))
        .filter_map(|p| made(&p).map(|t| (p, t)))
        .collect();
    found.sort_by_key(|(_, made)| std::cmp::Reverse(*made));
    found.truncate(most);
    found
}

/// Copies of the data that can be read without a password, plus the folder of handed-in files
/// when it holds any: what stays readable after encryption is turned on.
pub fn readable_copies(dir: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = copies(folders);
    found.retain(|p| matches!(db::is_encrypted(p), Ok(false)));
    found.sort();
    let hand_in = dir.join("hand-in");
    if holds_a_file(&hand_in) {
        found.push(hand_in);
    }
    found
}

fn holds_a_file(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.any(|e| e.is_ok_and(|e| e.path().is_file() || holds_a_file(&e.path())))
    })
}
