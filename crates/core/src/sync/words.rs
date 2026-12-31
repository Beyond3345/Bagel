//! What rows, tables and fields are called in what Settings › Sync lists.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::{Map, Value as Json};

use super::history::A_FILE;
use super::{apply, capture};
use crate::Result;

/// A table's row in words, for one or several.
pub(super) fn noun(t: &str, n: usize) -> String {
    let word = match t {
        "library_items" => "Library item",
        "library_uses" => "reference",
        "people" if n != 1 => return "people".into(),
        "people" => "person",
        "cv_profile" => "CV details",
        "cv_contacts" => "CV contact",
        "cv_sections" => "CV section",
        "cv_entries" if n != 1 => return "CV entries".into(),
        "cv_entries" => "CV entry",
        "cv_skills" => "CV skill",
        "application_items" => "choice for an application",
        "study" => "grading system",
        "grade_bands" => "grade band",
        "classes" => "class",
        t => t.strip_suffix('s').unwrap_or(t),
    };
    if n == 1 || word.ends_with('s') {
        word.into()
    } else {
        format!("{word}s")
    }
}

/// A field in words.
pub(super) fn field(c: &str) -> String {
    match c {
        "max_score" => "maximum mark".into(),
        "score" => "mark".into(),
        "due" => "due date".into(),
        "hue" => "colour".into(),
        "file_path" | "path" => "file".into(),
        "bibtex" => "BibTeX entry".into(),
        "in_bib" => "in the .bib file".into(),
        "cite_key" => "citation key".into(),
        "asked_on" => "date asked".into(),
        "received_on" => "date received".into(),
        c => c.strip_suffix("_id").unwrap_or(c).replace('_', " "),
    }
}

/// A saved value in words: no quotes, and the name of a row in place of its number.
pub(super) fn value(conn: &Connection, t: &str, c: &str, saved: &str) -> Result<String> {
    // text that isn't whole any more was a picture or file, kept before those were left out
    let v: Json = serde_json::from_str(saved).unwrap_or_else(|_| A_FILE.into());
    if c.ends_with("_id") && !v.is_null() {
        let points = apply::parents(conn, t)?.into_iter().find(|p| p.0 == c);
        let named = match points {
            Some((_, parent, _)) => name(conn, &parent, &capture::from_json(&v))?,
            None => String::new(),
        };
        return Ok(if named.is_empty() {
            "one that is gone".into()
        } else {
            named
        });
    }
    Ok(match v {
        Json::Null => "nothing".into(),
        Json::String(s) if s.is_empty() => "nothing".into(),
        Json::String(s) if s.chars().count() > 80 && !s.contains(['/', '\\']) => {
            format!("{}…", s.chars().take(80).collect::<String>())
        }
        Json::String(s) => s,
        Json::Object(_) => A_FILE.into(),
        v => v.as_f64().map_or_else(|| v.to_string(), |n| n.to_string()),
    })
}

/// The columns a row is known by.
fn known_by(t: &str) -> &'static [&'static str] {
    match t {
        "terms" => &["year", "name"],
        "courses" => &["code", "name"],
        "assessments" | "library_items" | "applications" | "cv_entries" | "cv_sections"
        | "classes" => &["title"],
        "steps" => &["text"],
        "people" | "cv_profile" | "cv_skills" | "attachments" => &["name"],
        "cv_contacts" => &["label", "url"],
        "letters" => &["purpose"],
        "links" => &["label", "path"],
        _ => &[],
    }
}

/// What a row belongs to that its name should say.
const OWNERS: [&str; 8] = [
    "course_id",
    "assessment_id",
    "application_id",
    "referee_id",
    "section_id",
    "entry_id",
    "letter_id",
    "item_id",
];

/// What a row is called, after what it belongs to: "COMP1080 · Quiz 1". It may be here, or among
/// what sync removed.
pub(super) fn name(conn: &Connection, t: &str, id: &Value) -> Result<String> {
    if let Value::Text(key) = id {
        return Ok(key.clone()); // a setting, a grade band
    }
    let owners = owners(conn, t)?;
    let columns = named_by(t, &owners);
    if columns.is_empty() {
        return Ok(String::new());
    }
    match read(conn, t, id, &columns)? {
        Some(row) => say(conn, t, &owners, &row),
        None => Ok(String::new()),
    }
}

/// The same for a row that is no longer there, from its fields.
pub(crate) fn name_of(conn: &Connection, t: &str, fields: &Map<String, Json>) -> Result<String> {
    let owners = owners(conn, t)?;
    let row: Vec<Value> = named_by(t, &owners)
        .into_iter()
        .map(|c| fields.get(c).map_or(Value::Null, capture::from_json))
        .collect();
    say(conn, t, &owners, &row)
}

/// The columns that say what a row belongs to, with the table each points at.
fn owners(conn: &Connection, t: &str) -> Result<Vec<(String, String, bool)>> {
    Ok((apply::parents(conn, t)?.into_iter())
        .filter(|(c, _, optional)| !optional && OWNERS.contains(&c.as_str()))
        .collect())
}

fn named_by<'a>(t: &str, owners: &'a [(String, String, bool)]) -> Vec<&'a str> {
    let own = known_by(t).iter().copied();
    own.chain(owners.iter().map(|o| o.0.as_str())).collect()
}

/// `row` has the columns of `named_by`.
fn say(
    conn: &Connection,
    t: &str,
    owners: &[(String, String, bool)],
    row: &[Value],
) -> Result<String> {
    let own = known_by(t);
    let mut parts = Vec::new();
    for c in OWNERS {
        let at = owners.iter().position(|o| o.0 == c);
        if let Some(i) = at.filter(|i| row[own.len() + i] != Value::Null) {
            let (parent, id) = (&owners[i].1, &row[own.len() + i]);
            let code = match parent.as_str() {
                "courses" => read(conn, parent, id, &["code"])?.and_then(|r| words(&r[..1])),
                _ => None,
            };
            parts.push(match code {
                Some(code) => code,
                None => name(conn, parent, id)?,
            });
        }
    }
    let mine = match t {
        "links" => words(&row[..1])
            .or_else(|| words(&row[1..2]).map(|p| crate::links::file_name(&p).to_owned())),
        "cv_contacts" => words(&row[..1]).or_else(|| words(&row[1..2])),
        _ => words(&row[..own.len()]),
    };
    parts.extend(mine);
    parts.retain(|p| !p.is_empty());
    Ok(parts.join(" · "))
}

fn words(row: &[Value]) -> Option<String> {
    let texts: Vec<&str> = row
        .iter()
        .filter_map(|v| match v {
            Value::Text(s) if !s.trim().is_empty() => Some(s.trim()),
            _ => None,
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join(" "))
}

fn read(conn: &Connection, t: &str, id: &Value, columns: &[&str]) -> Result<Option<Vec<Value>>> {
    let get = |r: &rusqlite::Row| (0..columns.len()).map(|i| r.get(i)).collect();
    let list = columns.join(", ");
    let here = conn
        .query_row(
            &format!("SELECT {list} FROM main.{t} WHERE id = ?1"),
            [id],
            get,
        )
        .optional()?;
    if here.is_some() {
        return Ok(here);
    }
    let list: Vec<String> = columns
        .iter()
        .map(|c| format!("json_extract(data, '$.{c}')"))
        .collect();
    Ok(conn
        .query_row(
            &format!(
                "SELECT {} FROM sync_removed WHERE tbl = ?1 AND row_id = ?2 ORDER BY id DESC LIMIT 1",
                list.join(", ")
            ),
            params![t, id],
            get,
        )
        .optional()?)
}
