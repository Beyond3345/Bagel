//! Following a project's `.bib` files: reading them brings the Library in step with their entries.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::bib::{Known, bib_index, file_name, fill_gaps, record_bib_use, save_entry};
use super::reindex;
use crate::bibtex::{self, Broken, Entry, Identity};
use crate::{Result, links, settings};

mod uses;
pub(crate) use uses::leave_project;
use uses::{InBib, elsewhere_used, listed_twice, settle_gone, uses_of};

/// What a sync did. `changed` is false when no file's modified time had moved since the last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub changed: bool,
    pub added: usize,
    pub matched: usize,
    /// Uses whose entry has gone from the file (marked, not deleted).
    pub removed: usize,
    /// There is no such file (yet).
    pub missing: bool,
    /// What is wrong with a file, for the person to put right. Said at each read until it is.
    pub notes: Vec<String>,
}

/// The setting that keeps when this device last read a `.bib`, up to the file's path.
fn read_stamps(assessment_id: i64) -> String {
    format!("bib_read.{assessment_id}.")
}

/// Makes the next sync read the assessment's `.bib` files even if they haven't changed ("Sync now").
/// The paths stay: they are how `other_bibs` knows a file that was renamed.
pub fn forget_bib_reads(conn: &Connection, assessment_id: i64) -> Result<()> {
    let at = read_stamps(assessment_id);
    conn.execute(
        "UPDATE settings SET value = '' WHERE substr(key, 1, length(?1)) = ?1",
        [at],
    )?;
    Ok(())
}

/// Put before a stamp when sync brought references from another computer: the file is looked at
/// again, but as it hasn't changed here it only adds what is missing.
const AGAIN: &str = "again:";

/// Another computer changed something about references: every file followed here is looked at again.
pub(crate) fn look_again(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE settings SET value = ?1 || value
          WHERE key LIKE 'bib_read.%' AND value <> '' AND value NOT LIKE ?1 || '%'",
        [AGAIN],
    )?;
    Ok(())
}

const MISSING: &str = "4:missing";

/// When a `.bib` was last changed, as kept after a read. The number is the reader's version: a newer one
/// reads every file once more.
fn stamp_of(bib: &Path) -> Result<String> {
    match std::fs::metadata(bib).and_then(|m| m.modified()) {
        Ok(t) => Ok(format!(
            "4:{}",
            t.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(MISSING.into()),
        Err(e) => Err(e.into()),
    }
}

/// A `.bib` this device follows or has read for an assessment.
struct File {
    path: PathBuf,
    /// Its place inside the project, as uses name it.
    name: String,
    /// The document loads it: its new entries are added. Any other is only checked for what went.
    followed: bool,
    /// The setting to keep once it is read. `None` is one left behind: renamed, deleted, or in a
    /// project that isn't linked any more.
    stamp: Option<String>,
    /// Followed, but not on this device yet (a project in a synced folder): its uses stay.
    awaited: bool,
    /// Not changed since it was read here: what another computer says since then stands.
    again: bool,
    /// `None` when it can't be read now: its uses stay.
    entries: Option<Vec<(Entry, Identity)>>,
    broken: Vec<Broken>,
}

/// The folders an assessment's `.bib` files can be in, its project first.
fn homes(conn: &Connection, assessment_id: i64, bibs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut links = links::links(conn, links::Owner::Assessment(assessment_id))?;
    links.retain(|l| !l.missing && l.kind != "file");
    links.sort_by_key(|l| !l.is_project());
    let mut homes: Vec<PathBuf> = links.into_iter().map(|l| l.path).collect();
    homes.extend(
        bibs.iter()
            .filter_map(|b| b.parent().map(Path::to_path_buf)),
    );
    Ok(homes)
}

/// `chapters/references.bib`, the same on every computer.
fn name_in(homes: &[PathBuf], bib: &Path) -> String {
    let inside = homes.iter().find_map(|h| bib.strip_prefix(h).ok());
    let parts: Vec<_> =
        inside.map_or_default(|rel| rel.iter().map(|c| c.to_string_lossy()).collect());
    if parts.is_empty() {
        file_name(bib)
    } else {
        links::nfc(&parts.join("/"))
    }
}

/// How the uses of an assessment name this `.bib` of its project.
pub(super) fn name_of(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<String> {
    let homes = homes(conn, assessment_id, &[bib.to_path_buf()])?;
    Ok(name_in(&homes, bib))
}

/// The files followed, then every other one this device has read for the assessment. Nothing in
/// them is read yet. Also whether they are all as they were at the last read.
fn files_of(conn: &Connection, assessment_id: i64, bibs: &[PathBuf]) -> Result<(Vec<File>, bool)> {
    let at = read_stamps(assessment_id);
    let homes = homes(conn, assessment_id, bibs)?;
    let mut paths: Vec<PathBuf> = bibs.to_vec();
    let read: Vec<PathBuf> = conn
        .prepare("SELECT substr(key, length(?1) + 1) FROM settings WHERE substr(key, 1, length(?1)) = ?1")?
        .query_map([&at], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?
        .collect::<rusqlite::Result<_>>()?;
    paths.extend(read.into_iter().filter(|p| !bibs.contains(p)));
    let (mut files, mut same) = (Vec::new(), true);
    for (i, path) in paths.into_iter().enumerate() {
        let followed = i < bibs.len();
        let stamp = if followed {
            Some(stamp_of(&path)?)
        } else {
            // one followed again later is read in full, so its stamp says `other`; one that can't
            // be looked at is tried again next time
            let here = path.is_file() && homes.iter().any(|h| path.starts_with(h));
            here.then(|| stamp_of(&path).map_or_else(|_| String::new(), |s| format!("other:{s}")))
        };
        let before = settings::get(conn, &format!("{at}{}", path.display()))?;
        let awaited = followed && before.is_none() && stamp.as_deref() == Some(MISSING);
        same &= awaited || (stamp.is_some() && before == stamp);
        files.push(File {
            name: name_in(&homes, &path),
            again: before
                .as_deref()
                .and_then(|b| b.strip_prefix(AGAIN))
                .is_some_and(|b| stamp.as_deref() == Some(b)),
            path,
            followed,
            stamp,
            awaited,
            entries: None,
            broken: Vec::new(),
        });
    }
    Ok((files, same))
}

/// Reads what the files hold; what is wrong with one goes into `notes`.
fn read_all(files: &mut [File], notes: &mut Vec<String>) -> Result<()> {
    for f in files.iter_mut().filter(|f| !f.awaited) {
        if f.stamp.is_none() {
            f.entries = Some(Vec::new());
            continue;
        }
        let (text, guessed) = match bibtex::read_noting(&f.path) {
            Ok(read) => read,
            Err(e) if f.followed => return Err(e),
            Err(_) => {
                f.stamp = Some(String::new());
                continue;
            }
        };
        let (entries, broken) = bibtex::parse_noting(&text);
        let known = entries.into_iter().map(|e| {
            let ident = bibtex::identity(&e);
            (e, ident)
        });
        f.entries = Some(known.collect());
        f.broken = broken;
        if !f.followed {
            continue;
        }
        let before = notes.len();
        if guessed {
            notes.push(format!(
                "{} isn't saved as UTF-8, so names and titles may be wrong. Save it as UTF-8 in your editor.",
                f.name
            ));
        }
        if let [first, more @ ..] = f.broken.as_slice() {
            let what = if more.is_empty() {
                format!("1 entry of {} can't be read ({first}).", f.name)
            } else {
                let first = f.broken.iter().take(3).map(ToString::to_string);
                format!(
                    "{} entries of {} can't be read ({}).",
                    f.broken.len(),
                    f.name,
                    first.collect::<Vec<_>>().join("; ")
                )
            };
            notes.push(format!("{what} Check that every {{ has its }}."));
        }
        if notes.len() > before {
            // read again next time, or the page would stop saying it
            f.stamp = Some(String::new());
        }
    }
    Ok(())
}

/// The item an entry of a file belongs to. First the same work: the one this key has here, else any in
/// the Library. Else the one this key has here, corrected since; unless the key was given to another
/// work, or that work is still in the file under another key. Never one of `taken`, the items of
/// other entries read here.
fn item_of(
    index: &[Known],
    under_key: &[Known],
    (e, ident): (&Entry, &Identity),
    in_file: &[(Entry, Identity)],
    taken: impl Fn(i64) -> bool,
) -> Option<i64> {
    // in their order: this file's own come before those of the project's other files
    under_key
        .iter()
        .chain(index)
        .find(|k| k.is(e, ident) && !taken(k.id))
        .or_else(|| {
            under_key.iter().find(|k| {
                !taken(k.id)
                    && !bibtex::key_reused(&k.ident, ident)
                    && !in_file.iter().any(|(x, i)| k.is(x, i))
            })
        })
        .map(|k| k.id)
}

/// Whether two items each have a file, another one: then both stay.
fn two_files(conn: &Connection, a: i64, b: i64) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT count(DISTINCT file_path) > 1 FROM library_items WHERE id IN (?1, ?2)",
        [a, b],
        |r| r.get(0),
    )?)
}

/// `sync_project_bibs` for one file.
pub fn sync_project_bib(conn: &Connection, assessment_id: i64, bib: &Path) -> Result<Synced> {
    sync_project_bibs(conn, assessment_id, &[bib.to_path_buf()])
}

/// An entry read, the item it went to, and the file it is in.
struct Given<'a> {
    item: i64,
    entry: &'a Entry,
    ident: &'a Identity,
    file: usize,
}

/// Reads the `.bib` files an assessment's document loads and brings the Library in step: each entry
/// becomes (or matches, see `item_of`) an item used by the assessment, listed once under the first
/// file that has it. A use whose entry has gone from every file is marked `in_bib = 0` and the item
/// stays. An entry that is as it was at the last read changes nothing, so what was typed in the
/// Library since stays. Skipped when no file's modified time has moved. A missing file reads as
/// empty, unless this device has never read it.
pub fn sync_project_bibs(
    conn: &Connection,
    assessment_id: i64,
    bibs: &[PathBuf],
) -> Result<Synced> {
    crate::courses::assessment(conn, assessment_id)?;
    let (mut files, same) = files_of(conn, assessment_id, bibs)?;
    let first = files.first().and_then(|f| f.stamp.as_deref());
    let mut out = Synced {
        missing: first == Some(MISSING),
        ..Synced::default()
    };
    if same && !listed_twice(conn, assessment_id)? {
        return Ok(out);
    }
    read_all(&mut files, &mut out.notes)?;
    out.changed = true;
    let tx = conn.unchecked_transaction()?;
    // before anything is marked: a renamed file's keys still say whose entry one is
    let uses = uses_of(conn, assessment_id)?;
    let mut reading = Reading {
        conn,
        assessment_id,
        uses: &uses,
        files: &files,
        index: bib_index(conn)?,
        given: Vec::new(),
        now: HashSet::new(),
        touched: HashSet::new(),
        out,
    };
    for (at, f) in files.iter().enumerate().filter(|(_, f)| f.followed) {
        reading.file(at, f)?;
    }
    let Reading {
        index,
        now,
        mut touched,
        mut out,
        ..
    } = reading;
    let marked = settle_gone(conn, assessment_id, &files, &uses, &now, &index)?;
    out.removed = marked.len();
    touched.extend(marked);
    for id in &touched {
        reindex(conn, *id)?;
    }
    let at = read_stamps(assessment_id);
    for f in files.iter().filter(|f| !f.awaited) {
        settings::set(
            conn,
            &format!("{at}{}", f.path.display()),
            f.stamp.as_deref(),
        )?;
    }
    tx.commit()?;
    Ok(out)
}

/// One read of an assessment's files, as far as it has come.
struct Reading<'a> {
    conn: &'a Connection,
    assessment_id: i64,
    /// As they were before it.
    uses: &'a [InBib],
    files: &'a [File],
    index: Vec<Known>,
    given: Vec<Given<'a>>,
    /// The items whose entry was read.
    now: HashSet<i64>,
    /// Those to index again.
    touched: HashSet<i64>,
    out: Synced,
}

impl<'a> Reading<'a> {
    fn file(&mut self, at: usize, f: &'a File) -> Result<()> {
        let entries = f.entries.as_deref().unwrap_or_default();
        // this file's own first, and those that have gone from it last
        let mut under: Vec<&InBib> = self.uses.iter().collect();
        under.sort_by_key(|u| (!u.in_bib, u.file != f.name));
        let of_key = |e: &Entry, index: &[Known]| -> Vec<(&InBib, Known)> {
            let same = under.iter().filter(|u| u.key.as_deref() == Some(&e.key));
            same.filter_map(|u| Some((*u, u.known(index)?))).collect()
        };
        let mut order: Vec<_> = entries
            .iter()
            .map(|x| (x, of_key(&x.0, &self.index)))
            .collect();
        // the entries whose item is known first, so that a new one much like them doesn't take it;
        // of one work under two keys, the one that is listed
        order.sort_by_cached_key(|((e, i), of)| {
            let listed = |(u, _): &(&InBib, Known)| u.is_at(&f.name, &e.key) && u.has(e);
            (!of.iter().any(listed), !of.iter().any(|(_, k)| k.is(e, i)))
        });
        for ((e, ident), of) in order {
            self.entry((at, f), (e, ident), of)?;
        }
        Ok(())
    }

    /// `of`: what this entry's key had here.
    fn entry(
        &mut self,
        (at, f): (usize, &File),
        (e, ident): (&'a Entry, &'a Identity),
        mut of: Vec<(&InBib, Known)>,
    ) -> Result<()> {
        // two entries are two works, unless they are the same to the letter or, in one file, share
        // an id
        let taken = |id: i64| {
            self.given.iter().any(|g| {
                g.item == id
                    && g.entry.raw != e.raw
                    && if g.file == at {
                        g.entry.key != e.key && !bibtex::same_id(g.ident, ident)
                    } else {
                        !bibtex::same_work(g.ident, ident)
                    }
            })
        };
        // a twin may have gone since they were looked up
        of.retain(|(_, k)| self.index.iter().any(|i| i.id == k.id));
        // of two copies every computer keeps the older, or each would remove the other's
        let mut copies: Vec<i64> = of
            .iter()
            .filter(|(u, k)| u.in_bib && k.is(e, ident) && !taken(k.id))
            .map(|(_, k)| k.id)
            .collect();
        copies.sort_unstable();
        copies.dedup();
        // the same work in an earlier file: listed there, and a copy it had of its own joins that
        let earlier = |g: &&Given| g.file != at && bibtex::same_work(g.ident, ident);
        if let Some(g) = self.given.iter().find(earlier) {
            let (had, entry, name) = (g.item, g.entry, &self.files[g.file].name);
            copies.push(had);
            copies.sort_unstable();
            copies.dedup();
            self.now.extend(&copies);
            for twin in &copies[1..] {
                self.fold(copies[0], *twin)?;
            }
            if copies.len() > 1 && !f.again && self.given.iter().any(|g| g.item == copies[0]) {
                self.list(copies[0], entry, name)?;
            }
            return Ok(());
        }
        let under_key: Vec<Known> = of.into_iter().map(|(_, k)| k).collect();
        let in_file = f.entries.as_deref().unwrap_or_default();
        let found = (copies.first().copied())
            .or_else(|| item_of(&self.index, &under_key, (e, ident), in_file, taken));
        if let Some(g) = self.given.iter().find(|g| Some(g.item) == found) {
            // listed under another key, or an earlier file
            self.out.matched += usize::from(g.file == at);
            return Ok(());
        }
        let id = if let Some(id) = found {
            self.out.matched += 1;
            self.match_to(id, e, f)?;
            id
        } else {
            self.out.added += 1;
            let id = save_entry(self.conn, e, None)?;
            self.index.push(Known::new(id, e));
            self.list(id, e, &f.name)?;
            id
        };
        self.given.push(Given {
            item: id,
            entry: e,
            ident,
            file: at,
        });
        self.now.insert(id);
        copies.retain(|c| *c != id);
        for twin in &copies {
            self.fold(id, *twin)?;
        }
        if !copies.is_empty() && !f.again {
            self.list(id, e, &f.name)?; // the twin's use may say what the file said before
        }
        Ok(())
    }

    /// Writes what is new about an entry whose item is known.
    fn match_to(&mut self, id: i64, e: &Entry, f: &File) -> Result<()> {
        let had = self.uses.iter().find(|u| u.item == id);
        let as_before = had.is_some_and(|u| u.has(e));
        let listed = had.is_some_and(|u| u.in_bib);
        if listed && as_before && had.is_some_and(|u| u.is_at(&f.name, &e.key)) {
            return Ok(());
        }
        if f.again && listed {
            return Ok(()); // changed on another computer, which has a newer file
        }
        if as_before {
            // the item is as the student left it
        } else if f.again || (had.is_none() && elsewhere_used(self.conn, id, self.assessment_id)?) {
            fill_gaps(self.conn, e, id)?;
        } else {
            save_entry(self.conn, e, Some(id))?;
            self.index.retain(|k| k.id != id);
            self.index.push(Known::new(id, e));
        }
        self.list(id, e, &f.name)
    }

    fn list(&mut self, id: i64, e: &Entry, file: &str) -> Result<()> {
        self.touched.insert(id);
        record_bib_use(self.conn, id, self.assessment_id, e, file)
    }

    /// Makes two copies of one work into one, unless each has a file.
    fn fold(&mut self, id: i64, twin: i64) -> Result<()> {
        if two_files(self.conn, id, twin)? {
            return Ok(());
        }
        super::doubles::fold(self.conn, id, twin)?;
        self.index.retain(|k| k.id != twin);
        self.touched.insert(id);
        self.touched.remove(&twin);
        self.now.insert(twin);
        // the file may have it under a second key, read already
        for g in self.given.iter_mut().filter(|g| g.item == twin) {
            g.item = id;
        }
        Ok(())
    }
}
