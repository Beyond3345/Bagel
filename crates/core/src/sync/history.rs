//! What sync changed that the user may want to see: fields two computers changed at once, and
//! what goes wrong when each keeps its own half of a change.

use rusqlite::{Connection, params};
use serde_json::Value as Json;

use super::words::{field, name, noun, value};
use super::{Conflict, apply, capture};
use crate::Result;

/// Two files with one name, linked to the same course or assessment on two computers before they
/// synced: the drive keeps both and renames one, and both links open the other.
pub(super) fn same_file(conn: &Connection, ops: &[capture::Op]) -> Result<Vec<Conflict>> {
    let mut out: Vec<Conflict> = Vec::new();
    for op in ops {
        let path = op.set.as_ref().filter(|_| op.t == "links");
        let Some(path) = path.and_then(|s| s.get("path")).and_then(Json::as_str) else {
            continue;
        };
        let mut st = conn.prepare(
            "SELECT o.path FROM links l JOIN links o ON o.id <> l.id AND o.kind = 'file'
                AND o.course_id IS l.course_id AND o.assessment_id IS l.assessment_id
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
    pub table: String,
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
         FROM sync_conflicts ORDER BY id DESC LIMIT 200",
    )?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (table, column): (String, String) = (r.get(0)?, r.get(1)?);
        let text = |i: usize| -> Result<String> {
            let v: Option<String> = r.get(i)?;
            value(conn, &table, &column, &v.unwrap_or_default())
        };
        out.push(Listed {
            name: name(conn, &table, &r.get(5)?)?,
            kept: text(2)?,
            replaced: text(3)?,
            at: r.get(4)?,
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
                let graded = "UPDATE assessments SET status = 'graded'
                              WHERE id = ?1 AND score IS NOT NULL AND status <> 'graded'";
                let id = capture::from_json(&op.id);
                if (has("score") || has("status")) && conn.execute(graded, [&id])? > 0 {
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

/// A value as it is kept for the list: a photo or file only by that name, a long text cut short.
/// A path stays whole.
pub(super) fn short(v: &Json) -> String {
    const MOST: usize = 80;
    match v {
        Json::Object(_) => Json::from("a picture or file").to_string(),
        Json::String(s) if s.chars().count() > MOST && !s.contains(['/', '\\']) => {
            Json::from(format!("{}…", s.chars().take(MOST).collect::<String>())).to_string()
        }
        v => v.to_string(),
    }
}
