//! How fresh linked files are: the newest file, source and PDF in a linked folder.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTime {
    pub path: PathBuf,
    pub modified: SystemTime,
}

/// File times in a linked folder, for "main.tex edited 40 min ago · PDF built 38 min ago".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Freshness {
    /// The newest file of any kind.
    pub newest: Option<FileTime>,
    /// The newest `.tex` or `.typ`.
    pub source: Option<FileTime>,
    /// The newest `.pdf`.
    pub pdf: Option<FileTime>,
}

const JUNK: [&str; 5] = ["node_modules", "target", "build", "dist", "__pycache__"];
// ponytail: a hard cap on entries read, so a huge linked folder never stalls a screen; a background
// walk with a cache if people link whole drives
const WALK_CAP: usize = 5000;

/// Every file under `root` with its modified time: hidden folders and build output skipped, at most
/// `WALK_CAP` entries read, symbolic links not followed. Unreadable entries are left out.
pub fn walk(root: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            seen += 1;
            if seen > WALK_CAP {
                return out;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !name.starts_with('.')
                    && !JUNK.contains(&name.as_ref())
                    && !name.starts_with("_minted")
                {
                    dirs.push(entry.path());
                }
            } else if kind.is_file()
                && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
            {
                out.push((entry.path(), modified));
            }
        }
    }
    out
}

/// File times for a linked folder, or for one linked file.
pub fn freshness(path: &Path) -> Freshness {
    let files = if path.is_file() {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .map_or_default(|m| vec![(path.to_path_buf(), m)])
    } else {
        walk(path)
    };
    let newest = |exts: &[&str]| {
        files
            .iter()
            .filter(|(p, _)| {
                exts.is_empty()
                    || p.extension()
                        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
            })
            .max_by_key(|(_, m)| *m)
            .map(|(p, m)| FileTime {
                path: p.clone(),
                modified: *m,
            })
    };
    Freshness {
        newest: newest(&[]),
        source: newest(&["tex", "typ"]),
        pdf: newest(&["pdf"]),
    }
}
