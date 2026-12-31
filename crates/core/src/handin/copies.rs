//! Bagel's own copies: the ones out to be handed in, and the ones kept as proof.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::choose::ready;
use super::{HandIn, file_name, get};
use crate::{Error, Result, courses, settings};

/// A copy to hand in. Its folder holds only what goes in together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub path: PathBuf,
    pub name: String,
    pub sha: String,
    /// The file it was made from.
    pub from: PathBuf,
}

/// The copies given to a hand-in page and not yet marked submitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    /// When they were made (`2026-12-23T14:05`).
    pub at: String,
    pub files: Vec<Staged>,
}

/// A file's SHA-256, in lower-case hex.
pub(crate) fn hash(path: &Path) -> Result<String> {
    use std::fmt::Write as _;
    use std::io::Read as _;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// Where the copy to hand in waits, alone.
fn folder(data_dir: &Path, id: i64) -> PathBuf {
    data_dir.join("hand-in").join(id.to_string())
}

/// Where copies marked submitted are kept, each in a folder named by its hash.
fn kept_folder(data_dir: &Path, id: i64) -> PathBuf {
    data_dir.join("hand-in/kept").join(id.to_string())
}

/// The kept copies of what was handed in, those that are on this device and unchanged.
pub fn kept(data_dir: &Path, id: i64, handed: &HandIn) -> Vec<PathBuf> {
    // names and hashes can come from another device through sync: only plain file names are looked up
    let plain = |s: &str| Path::new(s).file_name().map(ToOwned::to_owned);
    let all = kept_folder(data_dir, id);
    (handed.files.iter())
        .filter_map(|(name, sha)| {
            let p = all.join(plain(sha)?).join(plain(name)?);
            (hash(&p).ok()? == *sha).then_some(p)
        })
        .collect()
}

/// Keeps the hand-in page as the student saw it, as a PDF. A plain file, like the kept copies; it
/// stays when a newer hand-in replaces those.
pub fn keep_receipt(data_dir: &Path, id: i64, pdf: &[u8]) -> Result<PathBuf> {
    let all = kept_folder(data_dir, id);
    std::fs::create_dir_all(&all)?;
    let name = chrono::Local::now().format("receipt %Y-%m-%d %H.%M.%S.pdf");
    let (half, whole) = (all.join("receipt.part"), all.join(name.to_string()));
    std::fs::write(&half, pdf)
        .and_then(|()| std::fs::rename(&half, &whole))
        .map_err(|e| Error::file(&whole, "saved", &e))?;
    Ok(whole)
}

/// The newest receipt on this device and when it was kept (`2026-12-23T14:05`).
pub fn receipt(data_dir: &Path, id: i64) -> Option<(PathBuf, String)> {
    let at = |p: &Path| {
        let name = file_name(p);
        let day = name.strip_prefix("receipt ")?.strip_suffix(".pdf")?;
        let day = chrono::NaiveDateTime::parse_from_str(day, "%Y-%m-%d %H.%M.%S").ok()?;
        Some(day.format("%Y-%m-%dT%H:%M").to_string())
    };
    let files = std::fs::read_dir(kept_folder(data_dir, id)).ok()?;
    let newest = files
        .flatten()
        .map(|e| e.path())
        .filter(|p| at(p).is_some())
        .max()?;
    let at = at(&newest)?;
    Some((newest, at))
}

/// Two files with one name can't be handed in together: one would take the other's place, in
/// Bagel's folder and on most hand-in pages.
pub fn same_name(files: &[PathBuf]) -> Result<()> {
    let names: Vec<String> = files.iter().map(|f| file_name(f)).collect();
    let folded = |n: &String| crate::links::nfc(n).to_lowercase();
    for (i, name) in names.iter().enumerate() {
        if names[..i].iter().any(|n| folded(n) == folded(name)) {
            return Err(Error::Rule(format!(
                "Two of the files are called {name}. Rename one of them, then choose it again."
            )));
        }
    }
    Ok(())
}

/// Copies the files, and nothing else, into the assessment's hand-in folder. Later edits to the
/// originals don't change what is handed in. Earlier copies there go only once the new ones are
/// complete, and the kept copies of an earlier hand-in are not touched.
pub fn stage(data_dir: &Path, id: i64, files: &[PathBuf]) -> Result<Vec<Staged>> {
    if files.is_empty() {
        return Err(Error::Rule("Choose the file to hand in first.".into()));
    }
    same_name(files)?;
    let own = data_dir.join("hand-in").canonicalize();
    for file in files {
        ready(file)?;
        if let (Ok(f), Ok(d)) = (file.canonicalize(), &own)
            && f.starts_with(d)
        {
            return Err(Error::Rule(
                "That is Bagel's own copy of an earlier hand-in. Choose the original file.".into(),
            ));
        }
    }
    let dir = folder(data_dir, id);
    let incoming = dir.with_extension("new");
    clear(&incoming)?;
    std::fs::create_dir_all(&incoming)?;
    let copy = |file: &PathBuf| {
        let name = file_name(file);
        let to = incoming.join(&name);
        std::fs::copy(file, &to).map_err(|e| Error::file(file, "copied", &e))?;
        Ok(Staged {
            sha: hash(&to)?,
            path: dir.join(&name),
            name,
            from: file.clone(),
        })
    };
    let staged = match files.iter().map(copy).collect::<Result<Vec<_>>>() {
        Ok(staged) => staged,
        Err(e) => {
            let _ = clear(&incoming);
            return Err(e);
        }
    };
    clear(&dir)?;
    std::fs::rename(&incoming, &dir)?;
    Ok(staged)
}

/// Where the copies that are out are remembered: on this device only, as the copies are.
fn out_key(id: i64) -> String {
    format!("ui.handin_out.{id}")
}

/// One of them: its name, its hash, and the file it was made from.
#[derive(Serialize, Deserialize)]
struct Noted(String, String, String);

/// Remembers the copies a hand-in page was given, also after Bagel quits.
pub fn note_out(conn: &Connection, id: i64, staged: &[Staged]) -> Result<()> {
    let files: Vec<Noted> = (staged.iter())
        .map(|s| {
            Noted(
                s.name.clone(),
                s.sha.clone(),
                s.from.to_string_lossy().into(),
            )
        })
        .collect();
    let text = serde_json::json!([now(), files]).to_string();
    settings::set(conn, &out_key(id), Some(&text))
}

/// The copies that are out for this assessment, as they were given to the page. `record` finds out
/// whether they still are what they were.
pub fn out(conn: &Connection, data_dir: &Path, id: i64) -> Result<Option<Out>> {
    let dir = folder(data_dir, id);
    // a restored backup can remember copies that this device never had
    let text = settings::get(conn, &out_key(id))?.filter(|_| dir.is_dir());
    let Some((at, files)) =
        text.and_then(|t| serde_json::from_str::<(String, Vec<Noted>)>(&t).ok())
    else {
        return Ok(None);
    };
    let files: Vec<Staged> = files
        .into_iter()
        .map(|Noted(name, sha, from)| Staged {
            path: dir.join(file_name(Path::new(&name))),
            name,
            sha,
            from: from.into(),
        })
        .collect();
    Ok((!files.is_empty()).then_some(Out { at, files }))
}

/// Forgets the copies that are out. They stay on disk: they may have gone in all the same.
pub fn forget_out(conn: &Connection, id: i64) -> Result<()> {
    settings::set(conn, &out_key(id), None)
}

/// The student says they never went in: the copies go too.
pub fn drop_out(conn: &Connection, data_dir: &Path, id: i64) -> Result<()> {
    forget_out(conn, id)?;
    Ok(clear(&folder(data_dir, id))?)
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

fn clear(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// The student saw the page accept the files: keeps the copies, records them and marks the
/// assessment submitted. One that already has a mark keeps it. All copies are kept before the
/// database names any, and older ones go only after that, so a failure at any point leaves the
/// record and its files agreeing.
pub fn record(conn: &Connection, data_dir: &Path, id: i64, staged: &[Staged]) -> Result<()> {
    let Some(first) = staged.first() else {
        return Err(Error::Rule("Choose the file to hand in first.".into()));
    };
    courses::assessment(conn, id)?; // removed meanwhile: nothing is copied
    let before = get(conn, id)?.files;
    let all = kept_folder(data_dir, id);
    for s in staged {
        let dir = all.join(&s.sha);
        let copy = dir.join(&s.name);
        let good = |p: &Path| hash(p).is_ok_and(|sha| sha == s.sha);
        if good(&copy) {
            continue;
        }
        if !good(&s.path) {
            return Err(Error::Rule(format!(
                "Bagel's copy of {} was changed or removed. Open the hand-in page again and check which file it shows.",
                s.name
            )));
        }
        std::fs::create_dir_all(&dir)?;
        let _ = std::fs::remove_file(&copy); // what an interrupted copy left
        std::fs::copy(&s.path, &copy)?;
    }
    let files: Vec<_> = staged.iter().map(|s| (&s.name, &s.sha)).collect();
    conn.execute(
        "UPDATE assessments SET handed_file = ?2, handed_at = ?3, handed_sha = ?4, handed_files = ?5, \
         status = CASE status WHEN 'pending' THEN 'submitted' ELSE status END WHERE id = ?1",
        params![
            id,
            first.name,
            now(),
            first.sha,
            serde_json::json!(files).to_string()
        ],
    )?;
    // recorded: tidying up may fail without harm, the next hand-in does it again
    for e in std::fs::read_dir(&all).into_iter().flatten().flatten() {
        // the ones before stay until the next hand-in: Undo goes back to them
        let needed = (before.iter().map(|(_, sha)| sha))
            .chain(staged.iter().map(|s| &s.sha))
            .any(|sha| e.file_name() == sha.as_str());
        // (a receipt, a file beside these folders, stays)
        if !needed && e.path().is_dir() {
            let _ = clear(&e.path());
        }
    }
    let _ = clear(&folder(data_dir, id));
    Ok(())
}
