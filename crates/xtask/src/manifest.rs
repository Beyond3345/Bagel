//! `make-manifest`: the updater's `latest.json`, which `crates/core/src/update.rs` reads:
//! `{"version","notes","published","assets":{<target triple>:{"url","sha256","size"}}}`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

const REPO: &str = "Beyond3345/Bagel";

#[derive(Serialize)]
struct Manifest<'a> {
    version: &'a str,
    notes: String,
    published: String,
    assets: BTreeMap<&'static str, Asset>,
}

#[derive(Serialize)]
struct Asset {
    url: String,
    sha256: String,
    size: u64,
}

pub fn run_cli(args: &[String]) -> Result<()> {
    let (mut version, mut out, mut notes) = (None, None, String::new());
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--version" => version = Some(value.as_str()),
            "--out" => out = Some(Path::new(value)),
            "--notes" => notes = std::fs::read_to_string(value).context("reading --notes")?,
            "--mac" => files.push(("aarch64-apple-darwin", Path::new(value))),
            "--win" => files.push(("x86_64-pc-windows-msvc", Path::new(value))),
            "--linux" => files.push(("x86_64-unknown-linux-gnu", Path::new(value))),
            _ => bail!("{}", crate::USAGE),
        }
    }
    let version = version.context("--version is required")?;
    let out = out.context("--out is required")?;
    let published = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut bytes = build(version, notes.trim(), published, &files)?;
    bytes.push(b'\n');
    std::fs::write(out, bytes).with_context(|| out.display().to_string())?;
    eprintln!(
        "wrote {} (sign it: cargo xtask sign-manifest {0})",
        out.display()
    );
    Ok(())
}

fn build(
    version: &str,
    notes: &str,
    published: String,
    files: &[(&'static str, &Path)],
) -> Result<Vec<u8>> {
    let (core, pre) = version.split_once('-').unwrap_or((version, "a"));
    ensure!(
        core.split('.').count() == 3
            && core.split('.').all(|n| n.parse::<u64>().is_ok())
            && !pre.is_empty()
            && pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b)),
        "version {version:?} isn't like 0.2.0 or 0.2.0-beta.1"
    );
    ensure!(
        !files.is_empty(),
        "give at least one of --mac, --win, --linux"
    );
    let mut assets = BTreeMap::new();
    for &(target, path) in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "release asset name {name:?} must be letters, digits, '-', '_' and '.'"
        );
        let bytes = std::fs::read(path).with_context(|| path.display().to_string())?;
        ensure!(!bytes.is_empty(), "{} is empty", path.display());
        let mut sha256 = String::new();
        for b in Sha256::digest(&bytes) {
            let _ = write!(sha256, "{b:02x}");
        }
        let asset = Asset {
            url: format!("https://github.com/{REPO}/releases/download/v{version}/{name}"),
            sha256,
            size: bytes.len() as u64,
        };
        ensure!(
            assets.insert(target, asset).is_none(),
            "two assets for {target}"
        );
    }
    let manifest = Manifest {
        version,
        notes: notes.to_owned(),
        published,
        assets,
    };
    Ok(serde_json::to_vec_pretty(&manifest)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_has_the_updaters_shape() {
        let dir = std::env::temp_dir().join(format!("bagel-xtask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dmg = dir.join("Bagel-0.2.0.dmg");
        std::fs::write(&dmg, b"abc").unwrap();
        let bytes = build(
            "0.2.0",
            "Fixes.",
            "2026-12-09T10:00:00Z".into(),
            &[("aarch64-apple-darwin", &dmg)],
        )
        .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "version": "0.2.0",
                "notes": "Fixes.",
                "published": "2026-12-09T10:00:00Z",
                "assets": {"aarch64-apple-darwin": {
                    "url": "https://github.com/Beyond3345/Bagel/releases/download/v0.2.0/Bagel-0.2.0.dmg",
                    "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                    "size": 3
                }}
            })
        );
        assert!(build("0.2", "", String::new(), &[("aarch64-apple-darwin", &dmg)]).is_err());
        assert!(build("0.2.0", "", String::new(), &[]).is_err());
    }
}
