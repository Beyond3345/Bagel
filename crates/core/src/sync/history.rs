//! What sync changed that the user may want to see: fields two computers changed at once, and
//! what goes wrong when each keeps its own half of a change.

use rusqlite::types::Value;
use rusqlite::{Connection, params};
use serde_json::{Map, Value as Json};

use super::reindex::reindex;
use super::words::{field, name, noun, value};
use super::{Conflict, apply, capture};
use crate::{Error, Result};

/// Two files with one name, linked to the same course or assessment on two computers before they
/// synced: the drive keeps both and renames one, and both links open the other. So it is for two
/// courses with one folder, as when a course was added on each.
pub(super) fn same_file(conn: &Connection, ops: &[capture::Op]) -> Result<Vec<Conflict>> {
    let mut out: Vec<Conflict> = Vec::new();
    for op in ops {
        let path = op.set.as_ref().filter(|_| op.t == "links");
        let Some(path) = path.and_then(|s| s.get("path")).and_then(Json::as_str) else {
            continue;
        };
        if crate::links::is_web(path) {
            continue; // one page, whoever linked it
        }
        let mut st = conn.prepare(
            "SELECT o.path FROM links l JOIN links o ON o.id <> l.id AND o.kind = 'file'
                AND (o.course_id IS l.course_id AND o.assessment_id IS l.assessment_id
                  OR EXISTS (SELECT 1 FROM courses a JOIN courses b ON b.term_id = a.term_id
                       AND lower(b.folder) = lower(a.folder)
                     WHERE a.id = l.course_id AND b.id = o.course_id))
              WHERE l.id = ?1 AND l.kind = 'file' AND l.path = ?2 AND l.application_id IS NULL",
        )?;
        let others: Vec<String> = st
            .query_map(params![capture::from_json(&op.id), path], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let twin = others
            .iter()
            .any(|o| o.to_lowercase() == path.to_lowercase());
        if twin && !out.iter().any(|c| c.kept == path) {
            out.push(apply::conflict(
                "links",
                &op.id,
                "path",
                path.into(),
                path.into(),
            ));
        }
    }
    Ok(out)
}

/// A conflict as listed for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: i64,
    /// The replaced value is all here, so it can take the kept one's place (`use_other`).
    pub usable: bool,
    pub table: String,
    /// The row it is about; a setting has none.
    pub row: Option<i64>,
    pub column: String,
    /// What it is about: "COMP1080 · Quiz 1".
    pub name: String,
    pub kept: String,
    pub replaced: String,
    pub at: String,
}

/// Conflicts listed for the user, newest first.
pub fn conflicts(conn: &Connection) -> Result<Vec<Listed>> {
    // a photo or file listed before `apply::list` shortened them is not read whole
    let mut st = conn.prepare(
        "SELECT tbl, col, substr(kept, 1, 2000), substr(lost, 1, 2000), at, row_id
         , id FROM sync_conflicts WHERE NOT (tbl = 'settings' AND row_id NOT LIKE 'files.%'
             AND row_id NOT LIKE 'timetable.%')
         ORDER BY id DESC LIMIT 200",
    )?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (table, column): (String, String) = (r.get(0)?, r.get(1)?);
        let text = |i: usize| -> Result<String> {
            let v: Option<String> = r.get(i)?;
            value(conn, &table, &column, &v.unwrap_or_default())
        };
        let lost: Option<String> = r.get(3)?;
        let usable = whole(&lost.unwrap_or_default()).is_some()
            && r.get::<_, Option<String>>(2)? != r.get(3)?
            && column != OVER
            && column != CROSSED
            && table != "settings";
        out.push(Listed {
            id: r.get(6)?,
            usable,
            name: name(conn, &table, &r.get(5)?)?,
            kept: text(2)?,
            replaced: text(3)?,
            at: r.get(4)?,
            row: r.get(5).unwrap_or_default(),
            table,
            column,
        });
    }
    Ok(out)
}

/// How many conflicts there are, for the status bar.
pub fn conflict_count(conn: &Connection) -> Result<usize> {
    let n: i64 = conn.query_row("SELECT count(*) FROM sync_conflicts", [], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Changes when the lists here do, and is cheap to ask for.
pub fn lists_mark(conn: &Connection) -> Result<[i64; 4]> {
    Ok(conn.query_row(
        "SELECT (SELECT count(*) FROM sync_conflicts), (SELECT max(id) FROM sync_conflicts),
                (SELECT count(*) FROM sync_removed), (SELECT max(id) FROM sync_removed)",
        [],
        |r| {
            let n = |i| r.get::<_, Option<i64>>(i).map(Option::unwrap_or_default);
            Ok([n(0)?, n(1)?, n(2)?, n(3)?])
        },
    )?)
}

/// Under these names `unfit` lists two fields that no longer go together.
const OVER: &str = "score>max_score";
const CROSSED: &str = "starts>ends";

impl Listed {
    /// The name of a file that was linked on two computers (see `same_file`), where there aren't
    /// two values to choose between.
    pub fn same_file(&self) -> Option<&str> {
        (self.table == "links" && self.column == "path" && self.kept == self.replaced)
            .then(|| crate::links::file_name(&self.kept))
    }

    /// What happened, in one sentence.
    pub fn says(&self) -> String {
        let Self {
            name,
            kept,
            replaced,
            ..
        } = self;
        if let Some(file) = self.same_file() {
            return format!(
                "{file} was added on two computers. If those are two files, your drive may have renamed one: link that one too."
            );
        }
        if self.table == "settings" && name.starts_with("timetable.") {
            return "The timetable was imported on two computers. The later import is shown."
                .into();
        }
        match self.column.as_str() {
            OVER => format!(
                "{name}: the mark {kept} is above the maximum, {replaced}. One was changed on each computer. Check both."
            ),
            CROSSED => format!(
                "{name} starts on {kept} but ends on {replaced}. One was changed on each computer. Check both."
            ),
            c if self.table == "settings" || name.is_empty() => {
                let what = if self.table == "settings" {
                    name.clone()
                } else {
                    field(c)
                };
                format!(
                    "{} · {what}: kept {kept}, replaced {replaced}.",
                    noun(&self.table, 1)
                )
            }
            c => format!("{name} · {}: kept {kept}, replaced {replaced}.", field(c)),
        }
    }
}

/// A saved value that is all there: not cut short, and not a picture or file.
fn whole(saved: &str) -> Option<Json> {
    let v: Json = serde_json::from_str(saved).ok()?;
    let cut = v.as_str().is_some_and(|s| s == A_FILE || s.ends_with(CUT));
    (!cut).then_some(v)
}

/// Puts the replaced value in the kept one's place, which goes to the other computers like any
/// change, and takes the conflict off the list.
pub fn use_other(conn: &Connection, id: i64) -> Result<()> {
    let (t, row, col, lost): (String, Value, String, String) = conn.query_row(
        "SELECT tbl, row_id, col, coalesce(lost, '') FROM sync_conflicts WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let table = capture::TABLES.iter().find(|(x, _)| *x == t);
    let (Some(&(t, pk)), Some(lost)) = (table, whole(&lost)) else {
        return Err(Error::Rule("The other value isn't kept whole.".into()));
    };
    if capture::read_row(conn, t, pk, &row, &[pk.to_owned()])?.is_none() {
        return Err(Error::Rule("This has been removed since.".into()));
    }
    let tx = conn.unchecked_transaction()?;
    apply::update(&tx, t, pk, &row, &Map::from_iter([(col.clone(), lost)])).map_err(|e| {
        if apply::broke(&e, "") {
            Error::Rule("The other value doesn't fit any more. Change it by hand.".into())
        } else {
            e
        }
    })?;
    if t == "assessments" && col == "score" {
        // as when a mark is typed
        tx.execute(GRADED, [&row])?;
    }
    reindex(&tx, t, &row)?;
    tx.execute("DELETE FROM sync_conflicts WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

pub fn clear_conflicts(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM sync_conflicts", [])?;
    Ok(())
}

/// Fields that go together but came from two computers: a mark whose work isn't marked graded
/// becomes graded, everywhere. A mark above its maximum, and a term that ends before it starts,
/// are for the user to settle: listed once.
pub(super) fn unfit(conn: &Connection, ops: &[capture::Op]) -> Result<Vec<Conflict>> {
    let mut out: Vec<Conflict> = Vec::new();
    for op in ops {
        let has = |c: &str| op.set.as_ref().is_some_and(|s| s.contains_key(c));
        let (col, sql) = match op.t.as_str() {
            "assessments" => {
                let id = capture::from_json(&op.id);
                if (has("score") || has("status")) && conn.execute(GRADED, [&id])? > 0 {
                    apply::tell(conn, "assessments", &id, "status")?;
                }
                if !has("score") && !has("max_score") {
                    continue;
                }
                let over =
                    "SELECT score, max_score FROM assessments WHERE id = ?1 AND score > max_score";
                (OVER, over)
            }
            "terms" if has("starts") || has("ends") => (
                CROSSED,
                "SELECT starts, ends FROM terms WHERE id = ?1 AND starts > ends",
            ),
            _ => continue,
        };
        let id = capture::from_json(&op.id);
        let mut st = conn.prepare(sql)?;
        let mut rows = st.query([&id])?;
        let Some(r) = rows.next()? else { continue };
        let (kept, lost) = (capture::to_json(r.get(0)?), capture::to_json(r.get(1)?));
        let c = apply::conflict(&op.t, &op.id, col, kept, lost);
        let listed: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sync_conflicts
              WHERE tbl = ?1 AND row_id = ?2 AND col = ?3 AND kept = ?4 AND lost = ?5)",
            params![op.t, id, col, c.kept.to_string(), c.lost.to_string()],
            |r| r.get(0),
        )?;
        if !listed && !out.contains(&c) {
            out.push(c);
        }
    }
    Ok(out)
}

/// Marked work is graded.
const GRADED: &str = "UPDATE assessments SET status = 'graded'
    WHERE id = ?1 AND score IS NOT NULL AND status <> 'graded'";

pub(super) const A_FILE: &str = "a picture or file";
const CUT: char = '…';

/// A value as it is kept for the list: a photo or file only by that name, a very long text cut
/// short. A path stays whole.
pub(super) fn short(v: &Json) -> String {
    // `conflicts` reads 2000 characters, and JSON may write one as two
    const MOST: usize = 900;
    match v {
        Json::Object(_) => Json::from(A_FILE).to_string(),
        Json::String(s) if s.chars().count() > MOST && !s.contains(['/', '\\']) => {
            Json::from(format!("{}{CUT}", s.chars().take(MOST).collect::<String>())).to_string()
        }
        v => v.to_string(),
    }
}
