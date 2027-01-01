//! What must hold after each step on one computer.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::one::Step;
use super::{COURSES, LINKS, folder, ids, texts, tree};
use crate::sync::tests::dump;
use crate::{library, links, settings};

/// Something that opens a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Link(i64),
    Item(i64),
}

/// A file by its text, a folder by its number on the disk: each keeps it when renamed or moved.
#[derive(Clone, Debug, PartialEq)]
enum Is {
    File(String),
    Folder(u64),
}

fn what(path: &Path) -> Option<Is> {
    if path.is_dir() {
        return Some(Is::Folder(std::fs::metadata(path).unwrap().ino()));
    }
    std::fs::read_to_string(path).ok().map(Is::File)
}

/// Everything in Bagel and on the disk at one moment.
pub(super) struct Snap {
    opens: BTreeMap<Key, (PathBuf, Option<Is>)>,
    courses: BTreeMap<i64, Option<Is>>,
    tree: BTreeSet<PathBuf>,
    files: BTreeMap<String, Vec<PathBuf>>,
    trash: BTreeMap<String, Vec<PathBuf>>,
    rows: String,
}

impl Snap {
    pub(super) fn of(conn: &Connection, dir: &Path) -> Self {
        let mut opens = BTreeMap::new();
        for id in ids(conn, LINKS) {
            let link = links::link(conn, id).unwrap();
            let is = what(&link.path).filter(|_| !link.missing);
            opens.insert(Key::Link(id), (link.path, is));
        }
        for item in library::items(conn).unwrap() {
            if let Some(file) = item.file {
                let is = what(&file);
                opens.insert(Key::Item(item.id), (file, is));
            }
        }
        let base = settings::get(conn, settings::BASE_FOLDER).unwrap().unwrap();
        let home = |id| what(&Path::new(&base).join(folder(conn, id)?));
        let (trash, tree): (BTreeSet<_>, BTreeSet<_>) = tree(dir)
            .into_iter()
            .partition(|p| p.starts_with(dir.join("trash")));
        let own =
            "SELECT group_concat(link_id || path) FROM (SELECT * FROM link_local_paths ORDER BY 1)";
        let own: Option<String> = conn.query_row(own, [], |r| r.get(0)).unwrap();
        Self {
            opens,
            courses: ids(conn, COURSES)
                .into_iter()
                .map(|id| (id, home(id)))
                .collect(),
            files: texts(&tree),
            trash: texts(&trash),
            tree,
            rows: dump(conn) + &own.unwrap_or_default(),
        }
    }

    fn rows_unlike(&self, other: &Self) -> Option<String> {
        let (a, b): (BTreeSet<_>, BTreeSet<_>) =
            (self.rows.lines().collect(), other.rows.lines().collect());
        let unlike: Vec<_> = a.symmetric_difference(&b).collect();
        (self.rows != other.rows).then(|| format!("{unlike:#?}"))
    }

    fn disk_unlike(&self, other: &Self) -> Option<String> {
        // what was downloaded for a step stays when it fails
        let all = self.tree.symmetric_difference(&other.tree);
        let all: Vec<_> = all
            .filter(|p| !p.iter().any(|name| name == "downloads"))
            .collect();
        (!all.is_empty()).then(|| format!("{all:?}"))
    }
}

pub(super) fn wrong(
    before: &Snap,
    after: &Snap,
    step: &Step,
    organised: bool,
    failed: bool,
) -> Vec<String> {
    let mut bad = lost(before, after, step);
    let opened = |key| {
        let there = before.opens.get(key);
        there.or_else(|| step.undone.as_ref()?.before.opens.get(key))
    };
    let moved_since = |was: &Is| {
        let undone = step.undone.as_ref();
        undone.is_some_and(|o| matches!(was, Is::File(text) if o.moved.contains(text)))
    };
    for (key, (path, is)) in &after.opens {
        if let Some((_, Some(was))) = opened(key)
            && is.as_ref() != Some(was)
            && !step.changed.contains(key)
            && !(is.is_none() && moved_since(was))
        {
            let path = path.display();
            bad.push(format!("{key:?} opened {was:?}, now {path} is {is:?}"));
        }
    }
    if organised && !step.other_base {
        for (id, was) in before.courses.iter().filter(|(_, was)| was.is_some()) {
            if after.courses.get(id).is_some_and(|is| is != was) {
                bad.push(format!("course {id} has another folder"));
            }
        }
    }
    if failed {
        let rows = before.rows_unlike(after);
        bad.extend(rows.map(|r| format!("it failed, but changed rows: {r}")));
        let disk = before
            .disk_unlike(after)
            .filter(|_| !only_subfolder(before, after));
        bad.extend(disk.map(|d| format!("it failed, but changed the disk: {d}")));
    }
    if let Some(undone) = step.undone.as_ref().filter(|o| o.steps_since == 1) {
        let then = &undone.before;
        let rows = then.rows_unlike(after);
        bad.extend(rows.map(|r| format!("undo left other rows: {r}")));
        let disk = then.disk_unlike(after);
        bad.extend(disk.map(|d| format!("undo left another disk: {d}")));
    }
    bad
}

/// Whether all that is new is one empty subfolder, made for a file that then went back.
fn only_subfolder(before: &Snap, after: &Snap) -> bool {
    let new: Vec<_> = after.tree.difference(&before.tree).collect();
    let new: Vec<_> = new
        .iter()
        .filter(|p| !p.iter().any(|n| n == "downloads"))
        .collect();
    before.tree.is_subset(&after.tree)
        && matches!(new[..], [dir] if dir.ends_with("Labs") || dir.ends_with("Lectures"))
}

/// Files that are nowhere any more, or in the Trash and shouldn't be.
fn lost(before: &Snap, after: &Snap, step: &Step) -> Vec<String> {
    let mut bad = Vec::new();
    for (text, at) in before.files.iter().chain(&before.trash) {
        if after.files.contains_key(text) {
            continue;
        }
        if !after.trash.contains_key(text) {
            bad.push(format!("{text} is lost: {at:?}"));
        } else if before.files.contains_key(text) {
            if !step.trashes {
                bad.push(format!("{text} went to the Trash unasked: {at:?}"));
            }
            // a linked file is looked at with the links
            let holds = |(key, (dir, is)): (&Key, &(PathBuf, Option<Is>))| {
                matches!(is, Some(Is::Folder(_)))
                    && after.opens.contains_key(key)
                    && at.iter().any(|f| f.starts_with(dir))
            };
            if before.opens.iter().any(holds) {
                bad.push(format!(
                    "{text} went to the Trash from a linked folder: {at:?}"
                ));
            }
        }
    }
    bad
}
