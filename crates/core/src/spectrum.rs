//! The Spectrum link: read its project list, open a folder in it. Bagel never writes to
//! Spectrum's data folder.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Error, Result};

const BUNDLE_ID: &str = "com.beyond3345.spectrum";

#[derive(Debug, Deserialize)]
pub struct Registry {
    pub version: u32,
    #[serde(default)]
    pub projects: Vec<Project>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub path: PathBuf,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub archived: bool,
}

/// Spectrum's data folder.
pub fn data_dir() -> Option<PathBuf> {
    crate::app_dir(BUNDLE_ID)
}

/// Reads `registry.json`. Anything but version 1 is refused, so the caller falls back to the
/// folder chooser.
pub fn read_registry(file: &Path) -> Result<Registry> {
    parse_registry(&std::fs::read_to_string(file)?)
}

fn parse_registry(text: &str) -> Result<Registry> {
    let registry: Registry = serde_json::from_str(text)?;
    if registry.version != 1 {
        return Err(Error::Rule(format!(
            "Spectrum's project list is version {}; Bagel reads version 1. Choose the folder instead.",
            registry.version
        )));
    }
    Ok(registry)
}

/// Opens `folder` in Spectrum: hands it to the running copy, or starts Spectrum with it.
pub fn open_folder(folder: &Path) -> Result<()> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Error::Rule(format!(
            "The folder {} no longer exists.",
            folder.display()
        )));
    }
    if hand_to_running(folder).is_ok() {
        return Ok(());
    }
    launch(folder)
}

/// Writes `"<absolute path>\n"` to Spectrum's single-instance socket or pipe.
fn hand_to_running(folder: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let line = format!("{}\n", folder.display());
    #[cfg(unix)]
    {
        let sock = data_dir().unwrap_or_default().join("instance.sock");
        let mut s = std::os::unix::net::UnixStream::connect(sock)?;
        s.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        s.write_all(line.as_bytes())
    }
    #[cfg(windows)]
    {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let pipe = format!(r"\\.\pipe\{BUNDLE_ID}.{user}");
        std::fs::OpenOptions::new()
            .write(true)
            .open(pipe)?
            .write_all(line.as_bytes())
    }
}

/// macOS's `open` answers at once whether Spectrum started. Elsewhere the program itself runs, so
/// waiting for it would last until Spectrum closes.
fn launch(folder: &Path) -> Result<()> {
    if cfg!(target_os = "macos") {
        let status = std::process::Command::new("open")
            .args(["-b", BUNDLE_ID])
            .arg(folder)
            .status()?;
        if !status.success() {
            return Err(Error::Rule(
                "Spectrum could not be started. Check that it is installed, then try again.".into(),
            ));
        }
        return Ok(());
    }
    start("spectrum", folder)
}

fn start(program: &str, folder: &Path) -> Result<()> {
    use std::process::Stdio;
    let mut cmd = std::process::Command::new(program);
    cmd.arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| {
        Error::Rule(if e.kind() == std::io::ErrorKind::NotFound {
            "Spectrum was not found on this computer. Install it, or open the folder in your file manager."
                .into()
        } else {
            format!("Spectrum could not be started ({e}). Open Spectrum yourself, then try again.")
        })
    })?;
    // Linux keeps an ended program listed until someone asks how it went
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version_one_only() {
        let r = parse_registry(
            r#"{"version":1,"projects":[{"id":"a1","path":"/tmp/x","name":"Lab 2","tags":[],"addedAt":"2026-01-01"}]}"#,
        )
        .unwrap();
        assert_eq!(r.projects[0].name, "Lab 2");
        assert!(parse_registry(r#"{"version":2,"projects":[]}"#).is_err());
        assert!(open_folder(Path::new("relative/path")).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn starting_spectrum_does_not_wait_for_it_to_close() {
        let began = std::time::Instant::now();
        // `sleep 5`: a program that stays open
        start("sleep", Path::new("5")).unwrap();
        assert!(began.elapsed() < std::time::Duration::from_secs(4));
        let e = start("bagel-no-such-program", Path::new("/")).unwrap_err();
        assert!(e.to_string().contains("not found"), "{e}");
    }
}
