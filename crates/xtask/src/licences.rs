//! `LICENSE` and `THIRD-PARTY.txt` for the installers: Bagel's own licence, and the licence and
//! notice files of every crate in the lock file, with the libraries some of them bring along.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;

use crate::root;

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    license: Option<String>,
    source: Option<String>,
    manifest_path: PathBuf,
}

/// Puts both files into `dir`, which is made when it isn't there.
pub fn write(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::copy(root().join("LICENSE"), dir.join("LICENSE"))?;
    std::fs::write(dir.join("THIRD-PARTY.txt"), third_party()?)?;
    Ok(())
}

/// The files in `dir`, and in the folders right below it (a library a crate brings along).
fn texts(dir: &Path, deeper: bool, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_uppercase());
        let name = name.unwrap_or_default();
        if path.is_dir() {
            if deeper || name.starts_with("LICEN") {
                texts(&path, false, found);
            }
        } else if [
            "LICENSE",
            "LICENCE",
            "COPYING",
            "COPYRIGHT",
            "NOTICE",
            "UNLICENSE",
        ]
        .iter()
        .any(|n| name.starts_with(n))
        {
            found.push(path);
        }
    }
}

// Crates for other systems and for the tests are in it too: naming one too many does no harm.
fn third_party() -> Result<String> {
    let out = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(root())
        .output()
        .context("running cargo metadata")?;
    ensure!(
        out.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut packages = serde_json::from_slice::<Metadata>(&out.stdout)?.packages;
    // no source: Bagel's own
    packages.retain(|p| p.source.is_some());
    packages.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));

    let mut all = String::from(
        "Bagel is built from the software below. Each part keeps its own licence.\n\n",
    );
    // the same text stands in hundreds of crates: once each, with the crates it belongs to
    let mut by_text: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in &packages {
        let who = format!("{} {}", p.name, p.version);
        writeln!(
            all,
            "{who}: {}",
            p.license.as_deref().unwrap_or("see its text below")
        )?;
        let mut files = Vec::new();
        texts(
            p.manifest_path.parent().unwrap_or(Path::new("")),
            true,
            &mut files,
        );
        files.sort();
        for f in files {
            let text = String::from_utf8_lossy(&std::fs::read(&f)?).replace("\r\n", "\n");
            let users = by_text.entry(text.trim().to_owned()).or_default();
            if !users.contains(&who) {
                users.push(who.clone());
            }
        }
    }
    for (text, users) in by_text.iter().filter(|(t, _)| !t.is_empty()) {
        write!(
            all,
            "\n\n{}\n{}\n\n{text}\n",
            "=".repeat(80),
            users.join(", ")
        )?;
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_libraries_inside_crates_are_named_too() {
        let all = super::third_party().unwrap();
        assert!(all.contains("rusqlite "));
        assert!(
            all.contains("ZETETIC") || all.contains("Zetetic"),
            "SQLCipher's own text"
        );
        assert!(all.contains("Apache License"));
    }
}
