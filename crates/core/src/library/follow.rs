//! Following a project's `.bib`: reading it brings the Library in step with its entries.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use super::bib::{Known, bib_index, file_name, record_bib_use, save_entry};
use super::reindex;
use crate::bibtex::{self, Entry, Identity};
use crate::{Result, links, settings};

/// What a sync did. `changed` is false when the file's modified time had not moved since the last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub changed: bool,
    pub added: usize,
    pub matched: usize,
    /// Uses whose entry has gone from the file (marked, not deleted).
    pub removed: usize,
}

/// The setting that keeps when this device last read a `.bib`, up to the file's path.
fn read_stamps(assessment_id: i64) -> String {
    format!("bib_read.{assessment_id}.")
}

/// Makes the next sync read the assessment's `.bib` even if it hasn't changed ("Sync now"). The paths
/// stay: they are how `other_bibs` knows a file that was renamed.
pub fn forget_bib_reads(conn: &Connection, assessment_id: i64) -> Result<()> {
    let at = read_stamps(assessment_id);
    conn.execute(
        "UPDATE settings SET value = '' WHERE substr(key, 1, length(?1)) = ?1",
        [at],
    )?;
    Ok(())
}

const MISSING: &str = "3:missing";

/// When a `.bib` was last changed, as kept after a read. The number is the reader's version: a newer one
/// reads every file once more.
fn stamp_of(bib: &Path) -> Result<String> {
    match std::fs::metadata(bib).and_then(|m| m.modified()) {
        Ok(t) => Ok(format!(
            "3:{}",
            t.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MISSING.into()),
        Err(e) => Err(e.into()),
    }
}

/// Every other `.bib` this device has read for the assessment, with its stamp while it is still in the
/// project. `None` is one left behind: renamed, deleted, or in a project that isn't linked any more.
/// The stamp says `other`, so a file followed again later is read in full.
fn other_bibs(
    conn: &Connection,
    assessment_id: i64,
    bib: &Path,
) -> Result<Vec<(PathBuf, Option<String>)>> {
    let at = read_stamps(assessment_id);
    let mut read: Vec<PathBuf> = conn
        .prepare("SELECT substr(key, length(?1) + 1) FROM settings WHERE substr(key, 1, length(?1)) = ?1")?
        .query_map([&at], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?
        .collect::<rusqlite::Result<_>>()?;
    read.retain(|p| p != bib);
    if read.is_empty() {
        return Ok(Vec::new());
    }
    let mut homes: Vec<PathBuf> = links::assessment_links(conn, assessment_id)?
        .into_iter()
        .filter(|l| l.from_course.is_none() && !l.missing)
        .map(|l| l.path)
        .collect();
    homes.extend(bib.parent().map(Path::to_path_buf));
    Ok(read
        .into_iter()
        .map(|p| {
            let here = p.is_file() && homes.iter().any(|h| p.starts_with(h));
            // one that can't be looked at is tried again next time
            let stamp =
                here.then(|| stamp_of(&p).map_or_else(|_| String::new(), |s| format!("other:{s}")));
            (p, stamp)
        })
        .collect())
}

fn entries_of(bib: &Path) -> Result<Vec<(Entry, Identity)>> {
    Ok(bibtex::parse(&bibtex::read(bib)?)
        .into_iter()
        .map(|e| {
            let ident = bibtex::identity(&e);
            (e, ident)
        })
        .collect())
}

/// A use whose entry was in a `.bib` at the last read.
struct InBib {
    item: i64,
    key: Option<String>,
    file: String,
}

/// Marks the uses whose entry has gone from one of the `others`, and returns their items. One of these
/// files is only checked for that: what is new in it isn't added. One that can't be read keeps its
/// uses, and its stamp is emptied so it is tried again.
fn mark_gone(
    conn: &Connection,
    assessment_id: i64,
    uses: &[InBib],
    index: &[Known],
    others: &mut [(PathBuf, Option<String>)],
) -> Result<HashSet<i64>> {
    // by name, as uses are; `None` can't be read
    let mut held: HashMap<String, Option<Vec<(Entry, Identity)>>> = HashMap::new();
    for (path, stamp) in others {
        let found = held
            .entry(file_name(path))
            .or_insert_with(|| Some(Vec::new()));
        if stamp.is_none() {
            continue;
        }
        if let Ok(more) = entries_of(path) {
            if let Some(found) = found {
                found.extend(more);
            }
        } else {
            *found = None;
            *stamp = Some(String::new());
        }
    }
    let mut gone = HashSet::new();
    for u in uses {
        let Some(Some(entries)) = held.get(&u.file) else {
            continue;
        };
        let known = index.iter().find(|k| k.id == u.item);
        let there = entries.iter().any(|(e, ident)| {
            known.is_some_and(|k| k.is(e, ident))
                || (u.key.as_ref() == Some(&e.key)
                    && known.is_none_or(|k| !bibtex::key_reused(&k.ident, ident)))
        });
        if !there {
            conn.execute(
                "UPDATE library_uses SET in_bib = 0 WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
                params![u.item, assessment_id, u.file],
            )?;
            gone.insert(u.item);
        }
    }
    Ok(gone)
}

/// The item an entry of a file belongs to. First the same work: the one this key has here, else any in
/// the Library. Else the one this key has here, corrected since; unless the key was given to another
/// work, or that work is still in the file under another key. Never one of `taken`, the items of
/// other entries of this file.
fn item_of(
    index: &[Known],
    under_key: &[i64],
    e: &Entry,
    ident: &Identity,
    in_file: &[(Entry, Identity)],
    taken: &HashSet<i64>,
) -> Option<i64> {
    // in their order: this file's own come before those of the project's other files
    let here = || {
        let ids = under_key.iter();
        ids.filter_map(|id| index.iter().find(|k| k.id == *id))
            .filter(|k| !taken.contains(&k.id))
    };
    here()
        .chain(index)
        .find(|k| !taken.contains(&k.id) && k.is(e, ident))
        .or_else(|| {
            here().find(|k| {
                !bibtex::key_reused(&k.ident, ident) && !in_file.iter().any(|(x, i)| k.is(x, i))
            })
        })
        .map(|k| k.id)
}

/// Items that are the entry too: two computers that read a new one before syncing each made one,
/// under the same key. Two that each have a file, another one, both stay.
fn twins(
    conn: &Connection,
    id: i64,
    under_key: &[i64],
    index: &[Known],
    e: &Entry,
    ident: &Identity,
) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    for k in index.iter().filter(|k| k.id != id && k.is(e, ident)) {
        if !under_key.contains(&k.id) {
            continue;
        }
        let two_files: bool = conn.query_row(
            "SELECT count(DISTINCT file_path) > 1 FROM library_items WHERE id IN (?1, ?2)",
            [id, k.id],
            |r| r.get(0),
        )?;
        if !two_files {
            out.push(k.id);
        }
    }
    Ok(out)
}

/// Whether an entry read on two computers is still listed twice (see `twins`).
fn listed_twice(conn: &Connection, assessment_id: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM library_uses a JOIN library_uses b
            ON b.assessment_id = a.assessment_id AND b.id > a.id AND b.item_id <> a.item_id
           AND b.bib_file = a.bib_file AND b.cite_key = a.cite_key AND b.in_bib = 1
           JOIN library_items x ON x.id = a.item_id JOIN library_items y ON y.id = b.item_id
          WHERE a.assessment_id = ?1 AND a.in_bib = 1
            AND (x.file_path IS NULL OR y.file_path IS NULL OR x.file_path = y.file_path))",
        [assessment_id],
        |r| r.get(0),
    )?)
}

/// Reads an assessment's `.bib` and brings the Library in step: each entry becomes (or matches, see
/// `item_of`) an item used by the assessment; a use whose entry has gone is marked `in_bib = 0` and the
/// item stays. So are the uses from a `.bib` the assessment has left, or gone from another one still in
/// the project. Skipped when no file's modified time has moved. A missing file reads as
/// empty, unless this device has never read it.
pub fn sync_project_bib(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<Synced> {
    crate::courses::assessment(conn, assessment_id)?;
    let at = read_stamps(assessment_id);
    let mut stamps = other_bibs(conn, assessment_id, bib)?;
    let ours = stamps.len();
    // one never read here may not have arrived yet (a project in a synced folder): its uses stay
    let now = stamp_of(bib)?;
    let awaited =
        now == MISSING && settings::get(conn, &format!("{at}{}", bib.display()))?.is_none();
    if !awaited {
        stamps.push((bib.to_path_buf(), Some(now)));
    }
    let mut same = !listed_twice(conn, assessment_id)?;
    for (p, s) in &stamps {
        same &= s.is_some() && settings::get(conn, &format!("{at}{}", p.display()))? == *s;
    }
    if same {
        return Ok(Synced::default());
    }
    let entries = entries_of(bib)?;
    let file = file_name(bib);
    let tx = conn.unchecked_transaction()?;
    let mut index = bib_index(conn)?;
    let mut out = Synced {
        changed: true,
        ..Synced::default()
    };
    // before anything is marked: a renamed file's keys still say whose entry one is
    let uses: Vec<InBib> = conn
        .prepare(
            "SELECT item_id, cite_key, bib_file FROM library_uses \
             WHERE assessment_id = ?1 AND bib_file IS NOT NULL AND in_bib = 1 ORDER BY id",
        )?
        .query_map([assessment_id], |r| {
            Ok(InBib {
                item: r.get(0)?,
                key: r.get(1)?,
                file: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let (here, elsewhere): (Vec<InBib>, Vec<InBib>) =
        uses.into_iter().partition(|u| u.file == file);
    let mut before = mark_gone(conn, assessment_id, &elsewhere, &index, &mut stamps[..ours])?;
    if !awaited {
        before.extend(here.iter().map(|u| u.item));
    }
    let mut now = HashSet::new();
    let under = |key: &str| -> Vec<i64> {
        here.iter()
            .chain(&elsewhere)
            .filter(|u| u.key.as_deref() == Some(key))
            .map(|u| u.item)
            .collect()
    };
    // the entries whose item is known first, so that a new one much like them doesn't take it
    let mut order: Vec<&(Entry, Identity)> = entries.iter().collect();
    order.sort_by_cached_key(|(e, ident)| {
        let ids = under(&e.key);
        !index.iter().any(|k| ids.contains(&k.id) && k.is(e, ident))
    });
    let mut given: Vec<(i64, &Entry, &Identity)> = Vec::new();
    for (e, ident) in order {
        let under_key = under(&e.key);
        // two entries of one file are two works, unless they are the same to the letter or share an id
        let taken = given
            .iter()
            .filter(|(_, x, i)| x.key != e.key && x.raw != e.raw && !bibtex::same_id(i, ident))
            .map(|(id, ..)| *id)
            .collect::<HashSet<i64>>();
        let mut found = item_of(&index, &under_key, e, ident, &entries, &taken);
        // of two copies every computer keeps the older, or each would remove the other's
        let copies = index
            .iter()
            .filter(|k| under_key.contains(&k.id) && !taken.contains(&k.id) && k.is(e, ident));
        if let Some(oldest) = copies.map(|k| k.id).min() {
            found = Some(oldest);
        }
        let id = save_entry(conn, e, found)?;
        given.push((id, e, ident));
        if found.is_some() {
            out.matched += 1;
        } else {
            out.added += 1;
        }
        index.retain(|k| k.id != id);
        index.push(Known::new(id, e));
        record_bib_use(conn, id, assessment_id, &e.key, &file)?;
        now.insert(id);
        for twin in twins(conn, id, &under_key, &index, e, ident)? {
            super::doubles::fold(conn, id, twin)?;
            index.retain(|k| k.id != twin);
            before.remove(&twin);
            // the file may have it under a second key, read already
            now.remove(&twin);
            for g in given.iter_mut().filter(|g| g.0 == twin) {
                g.0 = id;
            }
        }
    }
    for id in before.difference(&now) {
        conn.execute(
            "UPDATE library_uses SET in_bib = 0 WHERE item_id = ?1 AND assessment_id = ?2 AND bib_file = ?3",
            params![id, assessment_id, file],
        )?;
        out.removed += 1;
    }
    for id in before.union(&now) {
        reindex(conn, *id)?;
    }
    for (p, s) in &stamps {
        settings::set(conn, &format!("{at}{}", p.display()), s.as_deref())?;
    }
    tx.commit()?;
    Ok(out)
}
