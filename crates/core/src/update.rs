//! The updater, Bagel's only network calls besides the hand-in window: the latest release's signed `latest.json`, and the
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
use ureq::tls::{RootCerts, TlsConfig};

/// The page with every release, betas too.
pub const RELEASES: &str = "https://github.com/Beyond3345/Bagel/releases";
const LATEST: &str = "https://github.com/Beyond3345/Bagel/releases/latest/download/latest.json";
/// The newest beta: a pre-release whose two files are replaced with each beta (docs/manual-checklist.md,
/// part 12). `releases/latest` never leads to a pre-release.
const BETAS: &str =
    "https://github.com/Beyond3345/Bagel/releases/download/beta-channel/latest.json";
const PUBLIC_KEY: Option<&str> = option_env!("BAGEL_UPDATE_PUB");
/// A connection that sends nothing for this long has stalled.
const STALL: Duration = Duration::from_secs(30);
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

/// An installer may take as long as the connection needs, as long as something keeps arriving.
fn agent(stall: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(stall))
        .timeout_per_read(Some(stall))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn offline(e: &ureq::Error) -> Error {
    Error::Rule(format!(
        "Bagel couldn't reach GitHub for updates ({e}). Check your connection, then try again."
    ))
}

/// A small file, all of it within a minute. `None` when there is no such file.
fn fetch(agent: &ureq::Agent, url: &str) -> Result<Option<Vec<u8>>> {
    let got = agent
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_mins(1)))
        .build()
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(1 << 20).read_to_vec());
    match got {
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        r => r.map(Some).map_err(|e| offline(&e)),
    }
}

/// What a check found.
#[derive(Debug, Clone)]
pub enum Answer {
    Newer(Release),
    UpToDate,
    /// Nothing to install, and why: the release page has the rest.
    Nothing(String),
}

/// Ask GitHub for the latest release; a beta also asks for the latest beta.
pub fn check() -> Result<Answer> {
    let key = PUBLIC_KEY.ok_or_else(|| Error::Rule("This build has no update key.".into()))?;
    check_at(CURRENT, LATEST, BETAS, key)
}

fn check_at(current: &str, latest: &str, betas: &str, key: &str) -> Result<Answer> {
    let agent = agent(STALL);
    // `None`: nothing of the kind yet (only drafts and betas), or one without an update file
    let read = |url: &str| -> Result<Option<Release>> {
        let Some(manifest) = fetch(&agent, url)? else {
            return Ok(None);
        };
        let sig = fetch(&agent, &format!("{url}.sig"))?.unwrap_or_default();
        verify(&manifest, &sig, key).map(Some)
    };
    let full = read(latest)?;
    let beta = if is_beta(current) { read(betas)? } else { None };
    Ok(answer(current, full, beta))
}

fn is_beta(version: &str) -> bool {
    parts(version).is_some_and(|v| !v.1)
}

/// What the latest full release and the latest beta mean for `current`: the higher one counts. A beta
/// is called the latest version only when the latest beta is known.
fn answer(current: &str, full: Option<Release>, beta: Option<Release>) -> Answer {
    let unsure = is_beta(current) && beta.is_none();
    let latest = match (full, beta) {
        (Some(f), Some(b)) if parts(&b.version) > parts(&f.version) => Some(b),
        (f, b) => f.or(b),
    };
    match latest {
        Some(r) if newer(current, &r.version) && r.asset().is_some() => Answer::Newer(r),
        Some(r) if newer(current, &r.version) => Answer::Nothing(format!(
            "Bagel {} is out, but not yet for this system.",
            r.version
        )),
        _ if unsure => Answer::Nothing(format!(
            "No full release newer than Bagel {current} is out. Newer betas are on the release page."
        )),
        Some(_) => Answer::UpToDate,
        None => {
            Answer::Nothing("Bagel couldn't find update information. See the release page.".into())
        }
    }
}

/// Whether the installer fits the way this Bagel was installed: on Linux it is a .deb, which is
/// no use to whoever unpacked the .tar.gz.
pub fn installs_here() -> bool {
    !cfg!(target_os = "linux")
        || std::env::current_exe().is_ok_and(|exe| exe == Path::new("/usr/bin/bagel"))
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

/// One dotted piece of a pre-release: numbers compare as numbers and come before words (semver).
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Piece<'a> {
    Number(u64),
    Word(&'a str),
}

/// The three numbers, whether it is a full release (which sorts after its own pre-releases), and
/// the pre-release's pieces.
type Version<'a> = ([u64; 3], bool, Vec<Piece<'a>>);

fn parts(v: &str) -> Option<Version<'_>> {
    let v = v.trim().trim_start_matches('v');
    // `+build` says nothing about age
    let v = v.split_once('+').map_or(v, |(v, _)| v);
    let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    let pieces = pre.map_or_default(|p| {
        p.split('.')
            .map(|x| x.parse().map_or(Piece::Word(x), Piece::Number))
            .collect()
    });
    Some(([n.next()??, n.next()??, n.next()??], pre.is_none(), pieces))
}

/// Whether `candidate` is newer than `current`. A pre-release is offered only to a pre-release.
pub fn newer(current: &str, candidate: &str) -> bool {
    let (Some(a), Some(b)) = (parts(current), parts(candidate)) else {
        return false;
    };
    (b.1 || !a.1) && b > a
}

/// The file that says not to look for updates unasked. Not a setting: updates are looked for before the
/// data is unlocked.
const BY_HAND: &str = "no-update-check";

/// Whether Bagel looks for updates by itself.
pub fn automatic(data_dir: &Path) -> bool {
    !data_dir.join(BY_HAND).exists()
}

pub fn set_automatic(data_dir: &Path, on: bool) -> Result<()> {
    let file = data_dir.join(BY_HAND);
    match on {
        true if file.exists() => std::fs::remove_file(file)?,
        true => {}
        false => std::fs::write(file, "")?,
    }
    Ok(())
}

/// Whether this version runs on this data for the first time, after another one.
pub fn just_updated(conn: &rusqlite::Connection) -> Result<bool> {
    const LAST_RUN: &str = "update.last_run";
    let last = crate::settings::get(conn, LAST_RUN)?;
    if last.as_deref() == Some(CURRENT) {
        return Ok(false);
    }
    crate::settings::set(conn, LAST_RUN, Some(CURRENT))?;
    // the versions before this was kept left no word, only data
    Ok(
        last.is_some()
            || conn.query_row("SELECT EXISTS (SELECT 1 FROM terms)", [], |r| r.get(0))?,
    )
}

/// Where installers are kept: in Bagel's own data folder, which other users of this computer
/// can't write to (a shared `/tmp` would let them swap the file after it was checked).
fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("update")
}

/// Deletes installers left by earlier runs. Called at launch, when none is in use.
pub fn clean(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(folder(data_dir));
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Download the installer into Bagel's data folder, checking its size and SHA-256 before it is
/// kept. `go_on` gets the bytes so far, and stops the download by answering `false`.
pub fn download(asset: &Asset, data_dir: &Path, go_on: impl FnMut(u64) -> bool) -> Result<PathBuf> {
    download_with(&agent(STALL), asset, &folder(data_dir), go_on)
}

fn download_with(
    agent: &ureq::Agent,
    asset: &Asset,
    dir: &Path,
    mut go_on: impl FnMut(u64) -> bool,
) -> Result<PathBuf> {
    let name = asset
        .url
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty() && !n.contains(['\\', ':']))
        .ok_or_else(|| Error::Rule("The update's file name isn't valid.".into()))?;
    private_dir(dir)?;
    let path = dir.join(name);
    let part = dir.join(format!("{name}.part"));
    let mut reader = agent
        .get(&asset.url)
        .call()
        .map_err(|e| offline(&e))?
        .into_body()
        .into_reader();
    let stopped = || Error::Rule("The download was cancelled.".into());
    if !go_on(0) {
        return Err(stopped());
    }
    let mut file = std::fs::File::create(&part)?;
    let (mut hash, mut got, mut buf) = (Sha256::new(), 0u64, vec![0; 64 * 1024]);
    let copied = loop {
        let read = reader.read(&mut buf);
        // asked before anything else: once cancelled, the part file may be a newer download's
        if !go_on(got) {
            return Err(stopped());
        }
        match read {
            Ok(0) => break Ok(()),
            Ok(n) => {
                got += n as u64;
                if got > asset.size {
                    break Ok(());
                }
                hash.update(&buf[..n]);
                if let Err(e) = file.write_all(&buf[..n]) {
                    break Err(Error::Rule(format!(
                        "Bagel couldn't save the update ({e}). Check that the disk has room, then try again."
                    )));
                }
            }
            Err(e) => {
                break Err(Error::Rule(format!(
                    "The download stopped part way ({e}). Check your connection, then try again."
                )));
            }
        }
    };
    drop(file);
    let whole = copied.and_then(|()| {
        if got == asset.size && hex(hash).eq_ignore_ascii_case(&asset.sha256) {
            Ok(())
        } else {
            Err(Error::Rule(
                "The download didn't arrive whole, so Bagel deleted it. Try again.".into(),
            ))
        }
    });
    if let Err(e) = whole {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// Checks a downloaded installer again, right before it is opened: it may have waited for days.
/// One that changed is deleted.
pub fn recheck(asset: &Asset, installer: &Path) -> Result<()> {
    let same = crate::handin::hash(installer).is_ok_and(|h| h.eq_ignore_ascii_case(&asset.sha256));
    if same {
        return Ok(());
    }
    let _ = std::fs::remove_file(installer);
    Err(Error::Rule(
        "The downloaded update is gone or was changed, so Bagel didn't open it. Download it again."
            .into(),
    ))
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
        assert!(newer("1.0.0-beta.9", "1.0.0-beta.10"));
        assert!(!newer("1.0.0-beta.10", "1.0.0-beta.9"));
        assert!(newer("1.0.0-beta", "1.0.0-beta.1"));
        assert!(newer("1.0.0-2", "1.0.0-beta"));
        assert!(!newer("1.0.0", "1.0.0+rebuilt"));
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

    /// Answers one request on localhost with `reply`, keeps the connection open for `hold`, and
    /// returns the address.
    fn serve(reply: Vec<u8>, hold: Duration) -> String {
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
            s.write_all(&reply).unwrap();
            std::thread::sleep(hold);
        });
        format!("http://{addr}/Bagel-9.0.0.dmg")
    }

    /// A whole reply that says it has `size` bytes.
    fn reply(size: usize, body: &[u8]) -> Vec<u8> {
        let mut r =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n")
                .into_bytes();
        r.extend(body);
        r
    }

    fn sha(body: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(body);
        hex(h)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bagel-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_download_is_kept_only_when_its_hash_matches() {
        let body: &[u8] = b"installer bytes";
        let data = scratch("hash");
        let asset = |served: &[u8]| Asset {
            url: serve(reply(15, served), Duration::ZERO),
            sha256: sha(body),
            size: 15,
        };
        let good = asset(body);
        let path = download(&good, &data, |_| true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(folder(&data))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "nobody else can swap the file");
        }
        recheck(&good, &path).unwrap();
        std::fs::write(&path, b"something else!").unwrap();
        assert!(recheck(&good, &path).is_err());
        assert!(!path.exists(), "a changed installer doesn't stay");

        assert!(download(&asset(b"installer BYTES"), &data, |_| true).is_err());
        assert_eq!(std::fs::read_dir(folder(&data)).unwrap().count(), 0);
        clean(&data);
        assert!(!folder(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_stalled_download_gives_up_and_a_cancelled_one_stops() {
        let dir = scratch("stall");
        let asset = || Asset {
            url: serve(reply(1000, b"the first part"), Duration::from_secs(5)),
            sha256: String::new(),
            size: 1000,
        };
        let agent = agent(Duration::from_millis(300));
        let start = std::time::Instant::now();
        let e = download_with(&agent, &asset(), &dir, |_| true).unwrap_err();
        assert!(e.to_string().contains("stopped part way"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(4), "waited too long");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let e = download_with(&agent, &asset(), &dir, |_| false).unwrap_err();
        assert!(e.to_string().contains("cancelled"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_update_file_is_not_called_up_to_date() {
        let gone = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let url = serve(gone.to_vec(), Duration::ZERO);
        assert!(matches!(
            check_at("1.0.0", &url, &url, "").unwrap(),
            Answer::Nothing(_)
        ));
        let release = |version: &str, target: &str| {
            let asset = Asset {
                url: String::new(),
                sha256: String::new(),
                size: 1,
            };
            Some(Release {
                version: version.into(),
                assets: HashMap::from([(target.to_owned(), asset)]),
                ..Release::default()
            })
        };
        let text = |a| match a {
            Answer::Nothing(t) => t,
            a => panic!("{a:?}"),
        };
        assert!(text(answer("1.0.0", None, None)).contains("couldn't find"));
        assert!(text(answer("1.0.0-beta.3", None, None)).contains("Newer betas"));
        assert!(
            text(answer("1.0.0", release("1.1.0", "elsewhere"), None)).contains("not yet for this")
        );
        assert!(matches!(
            answer("1.0.0", release("1.0.0", TARGET), None),
            Answer::UpToDate
        ));
        assert!(matches!(
            answer("1.0.0-beta.3", release("1.0.0", TARGET), None),
            Answer::Newer(_)
        ));
        // the higher of the two, once the latest beta is known
        for (current, full, beta, want) in [
            (
                "1.0.0-beta.3",
                None,
                Some("1.0.0-beta.4"),
                Some("1.0.0-beta.4"),
            ),
            (
                "1.0.0-beta.3",
                Some("1.0.0"),
                Some("1.0.0-beta.4"),
                Some("1.0.0"),
            ),
            (
                "1.0.0-beta.3",
                Some("1.0.0"),
                Some("1.1.0-beta.1"),
                Some("1.1.0-beta.1"),
            ),
            ("1.0.0-beta.4", None, Some("1.0.0-beta.4"), None),
        ] {
            let of = |v: Option<&str>| v.and_then(|v| release(v, TARGET));
            match (answer(current, of(full), of(beta)), want) {
                (Answer::Newer(r), Some(v)) => assert_eq!(r.version, v),
                (Answer::UpToDate, None) => {}
                (a, _) => panic!("{current}: {a:?}"),
            }
        }
    }

    #[test]
    fn a_new_version_says_so_once() {
        let c = crate::db::open_in_memory().unwrap();
        assert!(!just_updated(&c).unwrap(), "new here");
        assert!(!just_updated(&c).unwrap());
        crate::settings::set(&c, "update.last_run", Some("0.9.0")).unwrap();
        assert!(just_updated(&c).unwrap() && !just_updated(&c).unwrap());
    }
}
