//! The updater, Bagel's only network calls: the latest release's signed `latest.json`, and the
//! installer it names, checked against the SHA-256 the signed file gives. Nothing about the user
//! is sent. The manifest and its signature come from `cargo xtask make-manifest` and
//! `sign-manifest`; the public key is compiled in from `assets/update-key.pub` (see build.rs).

use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The release page, for "See what's new" and for builds without a signing key.
pub const RELEASES: &str = "https://github.com/Beyond3345/Bagel/releases/latest";
const LATEST: &str = "https://github.com/Beyond3345/Bagel/releases/latest/download/latest.json";
const PUBLIC_KEY: Option<&str> = option_env!("BAGEL_UPDATE_PUB");
/// The version this build is.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const TARGET: &str = "aarch64-apple-darwin";
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const TARGET: &str = "x86_64-pc-windows-msvc";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const TARGET: &str = "x86_64-unknown-linux-gnu";
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "x86_64")
)))]
const TARGET: &str = "";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    assets: HashMap<String, Asset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

impl Release {
    /// The installer for this computer, if the release has one.
    pub fn asset(&self) -> Option<&Asset> {
        self.assets.get(TARGET)
    }
}

/// Whether this build can check at all: it needs the release key compiled in.
pub fn available() -> bool {
    PUBLIC_KEY.is_some()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into()
}

fn offline(e: &ureq::Error) -> Error {
    if matches!(e, ureq::Error::StatusCode(404)) {
        return Error::Rule(
            "The latest release has no update file yet. New versions are on the release page."
                .into(),
        );
    }
    Error::Rule(format!(
        "Bagel couldn't reach GitHub to check for updates ({e}). Check your connection and try again later."
    ))
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    agent
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(1 << 20).read_to_vec())
        .map_err(|e| offline(&e))
}

/// Ask GitHub for the latest release. `Ok(None)` means this build is up to date.
pub fn check() -> Result<Option<Release>> {
    let key = PUBLIC_KEY.ok_or_else(|| Error::Rule("This build has no update key.".into()))?;
    let agent = agent();
    let manifest = fetch(&agent, LATEST)?;
    let sig = fetch(&agent, &format!("{LATEST}.sig"))?;
    let release = verify(&manifest, &sig, key)?;
    Ok(newer(CURRENT, &release.version).then_some(release))
}

/// Check the signature over the exact bytes, then read them.
fn verify(manifest: &[u8], sig: &[u8], key: &str) -> Result<Release> {
    let bad = || {
        Error::Rule(
            "The update's signature doesn't match, so Bagel won't use it. Download it from the release page instead.".into(),
        )
    };
    let key: [u8; 32] = STANDARD
        .decode(key.trim())
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(bad)?;
    let sig: [u8; 64] = STANDARD
        .decode(String::from_utf8_lossy(sig).trim())
        .ok()
        .and_then(|s| s.try_into().ok())
        .ok_or_else(bad)?;
    VerifyingKey::from_bytes(&key)
        .and_then(|k| k.verify(manifest, &Signature::from_bytes(&sig)))
        .map_err(|_| bad())?;
    Ok(serde_json::from_slice(manifest)?)
}

fn parts(v: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let v = v.trim().trim_start_matches('v');
    let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((n.next()??, n.next()??, n.next()??, pre))
}

/// Whether `candidate` is newer than `current`. A pre-release is offered only to a pre-release.
pub fn newer(current: &str, candidate: &str) -> bool {
    let (Some(a), Some(b)) = (parts(current), parts(candidate)) else {
        return false;
    };
    if b.3.is_some() && a.3.is_none() {
        return false;
    }
    // A release sorts after its own pre-releases.
    let key =
        |p: (u64, u64, u64, Option<&str>)| (p.0, p.1, p.2, p.3.is_none(), p.3.map(str::to_owned));
    key(b) > key(a)
}

/// Download the installer into `dir`, checking its size and SHA-256 before it is kept.
/// `progress` gets the bytes so far.
pub fn download(asset: &Asset, dir: &Path, mut progress: impl FnMut(u64)) -> Result<PathBuf> {
    let name = asset
        .url
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty() && !n.contains(['\\', ':']))
        .ok_or_else(|| Error::Rule("The update's file name isn't valid.".into()))?;
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let part = dir.join(format!("{name}.part"));
    let mut reader = agent()
        .get(&asset.url)
        .call()
        .map_err(|e| offline(&e))?
        .into_body()
        .into_reader();
    let mut file = std::fs::File::create(&part)?;
    let (mut hash, mut got, mut buf) = (Sha256::new(), 0u64, vec![0; 64 * 1024]);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > asset.size {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        progress(got);
    }
    drop(file);
    let hex = hash.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    if got != asset.size || !hex.eq_ignore_ascii_case(&asset.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(Error::Rule(
            "The download didn't arrive whole, so Bagel deleted it. Try again.".into(),
        ));
    }
    std::fs::rename(&part, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn versions_compare_as_semver() {
        assert!(newer("0.1.0", "0.2.0"));
        assert!(newer("0.1.9", "0.1.10"));
        assert!(newer("0.1.0", "v1.0.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.2.0", "0.1.5"));
        assert!(
            !newer("0.1.0", "0.2.0-beta.1"),
            "a release isn't offered a beta"
        );
        assert!(newer("0.2.0-beta.1", "0.2.0-beta.2"));
        assert!(newer("0.2.0-beta.2", "0.2.0"));
        assert!(!newer("0.1.0", "nonsense"));
    }

    #[test]
    fn only_a_signed_manifest_is_read() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let public = STANDARD.encode(key.verifying_key().to_bytes());
        let manifest = br#"{"version":"9.0.0","assets":{"x":{"url":"https://example.invalid/B.dmg","sha256":"00","size":1}}}"#;
        let sig = STANDARD.encode(key.sign(manifest).to_bytes());
        let release = verify(manifest, sig.as_bytes(), &public).expect("verifies");
        assert_eq!(release.version, "9.0.0");
        let mut tampered = manifest.to_vec();
        tampered[13] = b'8';
        assert!(verify(&tampered, sig.as_bytes(), &public).is_err());
        let other = STANDARD.encode(SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes());
        assert!(verify(manifest, sig.as_bytes(), &other).is_err());
        assert!(verify(manifest, b"not base64", &public).is_err());
    }

    /// Serves `body` once over plain HTTP on localhost and returns its address.
    fn serve(body: &'static [u8]) -> String {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            while r.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(body).unwrap();
        });
        format!("http://{addr}/Bagel-9.0.0.dmg")
    }

    #[test]
    fn a_download_is_kept_only_when_its_hash_matches() {
        let body: &[u8] = b"installer bytes";
        let sha = Sha256::digest(body).iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
        let dir = std::env::temp_dir().join(format!("bagel-update-test-{}", std::process::id()));
        let good = Asset {
            url: serve(b"installer bytes"),
            sha256: sha.clone(),
            size: 15,
        };
        let path = download(&good, &dir, |_| {}).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        let bad = Asset {
            url: serve(b"installer BYTES"),
            sha256: sha,
            size: 15,
        };
        let other = dir.join("again");
        assert!(download(&bad, &other, |_| {}).is_err());
        assert!(
            !other.join("Bagel-9.0.0.dmg").exists() && !other.join("Bagel-9.0.0.dmg.part").exists()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
