//! How fresh linked files are: the newest file, source and PDF in a linked folder.

use std::collections::VecDeque;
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

const JUNK: [&str; 3] = ["node_modules", "target", "__pycache__"];
/// Folders a program writes finished files into: nothing there is work, but the PDF may be.
const BUILT: [&str; 2] = ["build", "dist"];
// ponytail: a hard cap on entries read, so a huge linked folder never stalls a screen; a background
// walk with a cache if people link whole drives
const WALK_CAP: usize = 5000;

/// Files that aren't anyone's work: hidden ones, Office's lock files (`~$report.docx`) and the
/// system's own.
pub(crate) fn scratch(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with("~$")
        || ["desktop.ini", "thumbs.db"].contains(&name.to_lowercase().as_str())
}

/// Every file under `root` with its modified time: hidden and `scratch` files and build output
/// skipped, at most `WALK_CAP` entries read, symbolic links not followed. Unreadable entries are
/// left out.
pub fn walk(root: &Path) -> Vec<(PathBuf, SystemTime)> {
    let all = walk_built(root).into_iter();
    all.filter(|(.., built)| !built)
        .map(|(p, m, _)| (p, m))
        .collect()
}

/// `walk` with what is in `build` and `dist` folders, marked `true`. They are read last, so they
/// don't use up the cap.
pub(crate) fn walk_built(root: &Path) -> Vec<(PathBuf, SystemTime, bool)> {
    let mut out = Vec::new();
    let mut dirs = VecDeque::from([(root.to_path_buf(), false)]);
    let mut seen = 0;
    while let Some((dir, built)) = dirs.pop_back() {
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
                if built || BUILT.contains(&name.as_ref()) {
                    dirs.push_front((entry.path(), true));
                } else if !name.starts_with('.')
                    && !JUNK.contains(&name.as_ref())
                    && !name.starts_with("_minted")
                {
                    dirs.push_back((entry.path(), false));
                }
            } else if kind.is_file()
                && !scratch(&name)
                && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
            {
                out.push((entry.path(), modified, built));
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
            .map_or_default(|m| vec![(path.to_path_buf(), m, false)])
    } else {
        walk_built(path)
    };
    let newest = |exts: &[&str], with_built: bool| {
        files
            .iter()
            .filter(|(p, _, built)| {
                (with_built || !built)
                    && (exts.is_empty()
                        || p.extension()
                            .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x))))
            })
            .max_by_key(|(_, m, _)| *m)
            .map(|(p, m, _)| FileTime {
                path: p.clone(),
                modified: *m,
            })
    };
    Freshness {
        newest: newest(&[], false),
        source: newest(&["tex", "typ"], false),
        pdf: newest(&["pdf"], true),
    }
}
