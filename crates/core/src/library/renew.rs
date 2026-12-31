//! What an older Bagel read wrongly from entries, put right once when the data is opened.

use rusqlite::{Connection, params};

use super::bib::said;
use super::{join_keywords, merge_keywords, reindex};
use crate::{Result, bibtex, settings};

/// The setting is this device's own, so each computer does it, all with the same result.
const DONE: &str = "ui.library_read";

type Row = (
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Reads each stored entry again: signs written as TeX commands in titles and authors, keywords in
/// TeX, links in TeX. What was typed over in Bagel stays. Every item's search text is written anew.
pub(crate) fn renew_old(conn: &Connection) -> Result<()> {
    if settings::get(conn, DONE)?.is_some() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    let rows: Vec<Row> = tx
        .prepare("SELECT id, title, creators, keywords, url, bibtex FROM library_items")?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, title, creators, keywords, url, entry) in rows {
        let entry = entry.as_deref().map(bibtex::parse);
        if let Some(e) = entry.and_then(|e| e.into_iter().next()) {
            let new = said(&e);
            let title = new
                .title
                .filter(|n| misread(&title, n, e.get("title")))
                .unwrap_or(title);
            let creators = match (creators, new.creators) {
                (Some(old), Some(n)) if misread(&old, &n, "") => Some(n),
                (old, _) => old,
            };
            let plain = merge_keywords(keywords.as_deref());
            let plain: Vec<String> = plain.iter().map(|k| bibtex::latex_to_text(k)).collect();
            let keywords = join_keywords(&merge_keywords(plain.iter().map(String::as_str)));
            let url = url.map(|u| {
                if u.contains('\\') {
                    crate::links::with_scheme(&bibtex::plain_url(&u)).unwrap_or(u)
                } else {
                    u
                }
            });
            tx.execute(
                "UPDATE library_items SET title = ?2, creators = ?3, keywords = ?4, url = ?5
                  WHERE id = ?1",
                params![id, title, creators, keywords, url],
            )?;
        }
        reindex(&tx, id)?;
    }
    settings::set(&tx, DONE, Some("1"))?;
    Ok(tx.commit()?)
}

/// Whether `old` is what an older Bagel made of the text it now reads as `new`: the signs between
/// the letters differ, a logo is missing, or a link's address stands in front.
fn misread(old: &str, new: &str, raw: &str) -> bool {
    let letters = |s: &str| -> String { s.chars().filter(|c| c.is_alphanumeric()).collect() };
    let (a, b) = (letters(old), letters(new));
    let no_logo = |s: &str| {
        s.replace("BibTeX", "")
            .replace("LaTeX", "")
            .replace("TeX", "")
    };
    old != new
        && (a == b
            || (raw.contains("TeX") && a == no_logo(&b))
            || (raw.contains("\\href") && a.ends_with(&b)))
}
