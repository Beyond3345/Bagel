//! The updater's release key (the scheme of Spectrum's Blueprint 14). `latest.json` is signed with
//! an Ed25519 key whose 32-byte seed is read, base64, from `BAGEL_UPDATE_KEY` (the owner's Keychain
//! and the GitHub Actions secret, nowhere else); the app checks it against `assets/update-key.pub`.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};

const ENV: &str = "BAGEL_UPDATE_KEY";

fn public_path() -> PathBuf {
    crate::root().join("assets/update-key.pub")
}

fn key_from(seed_b64: &str) -> anyhow::Result<SigningKey> {
    let seed: [u8; 32] = STANDARD
        .decode(seed_b64.trim())
        .with_context(|| format!("{ENV} isn't base64"))?
        .try_into()
        .map_err(|_| anyhow::anyhow!("{ENV} must decode to 32 bytes"))?;
    Ok(SigningKey::from_bytes(&seed))
}

fn key() -> anyhow::Result<SigningKey> {
    key_from(&std::env::var(ENV).with_context(|| format!("{ENV} isn't set"))?)
}

fn committed() -> anyhow::Result<VerifyingKey> {
    let path = public_path();
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "{}: no release key yet (`cargo xtask update-key new`)",
            path.display()
        )
    })?;
    let bytes: [u8; 32] = STANDARD
        .decode(text.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("update-key.pub must decode to 32 bytes"))?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

/// Base64 of the signature over `bytes`, refusing a key that isn't the committed one, so a wrong
/// secret fails the release and not the users.
fn sign_bytes(key: &SigningKey, expected: &VerifyingKey, bytes: &[u8]) -> anyhow::Result<String> {
    ensure!(
        key.verifying_key() == *expected,
        "{ENV} doesn't match assets/update-key.pub"
    );
    let signature = key.sign(bytes);
    expected.verify_strict(bytes, &signature)?;
    Ok(STANDARD.encode(signature.to_bytes()))
}

/// Writes `<file>.sig`: base64 of the signature over the file's exact bytes, no newline.
pub fn sign_manifest(file: &Path) -> anyhow::Result<()> {
    let bytes = std::fs::read(file).with_context(|| file.display().to_string())?;
    let signature = sign_bytes(&key()?, &committed()?, &bytes)?;
    let mut out = file.as_os_str().to_owned();
    out.push(".sig");
    std::fs::write(&out, signature)?;
    eprintln!("signed: {}", Path::new(&out).display());
    Ok(())
}

pub fn print_public_key() -> anyhow::Result<()> {
    let public = STANDARD.encode(key()?.verifying_key().to_bytes());
    writeln!(std::io::stdout(), "{public}")?;
    Ok(())
}

/// Creates the release key: prints the seed once and writes the public key. Refuses to replace an
/// existing key, since every installed copy trusts only that one.
pub fn new_key() -> anyhow::Result<()> {
    let path = public_path();
    if path.exists() {
        bail!(
            "{} already exists: replacing it would strand every installed copy. To change keys, ship the new public key in an update signed with the old one.",
            path.display()
        );
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("no system randomness: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    std::fs::write(
        &path,
        STANDARD.encode(key.verifying_key().to_bytes()) + "\n",
    )?;
    writeln!(std::io::stdout(), "{}", STANDARD.encode(seed))?;
    eprintln!(
        "\nThe line above is the release key's secret seed, shown this once. Store it now, then clear the terminal:
  Keychain:        security add-generic-password -a bagel -s \"Bagel update signing key\" -w '<seed>'
  GitHub Actions:  gh secret set {ENV} -R Beyond3345/Bagel   (paste the seed)
Wrote {}: commit it; the app trusts that public key.",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app's side of the check, from the base64 `.sig` text.
    fn verifies(public: &VerifyingKey, bytes: &[u8], sig_b64: &str) -> bool {
        STANDARD
            .decode(sig_b64)
            .ok()
            .and_then(|s| ed25519_dalek::Signature::from_slice(&s).ok())
            .is_some_and(|s| public.verify_strict(bytes, &s).is_ok())
    }

    #[test]
    fn a_signed_manifest_verifies_and_a_changed_one_or_wrong_key_does_not() {
        let key = key_from(&STANDARD.encode([7u8; 32])).unwrap();
        let public = key.verifying_key();
        let manifest = br#"{"version":"0.2.0"}"#;
        let sig = sign_bytes(&key, &public, manifest).unwrap();
        assert_eq!(STANDARD.decode(&sig).unwrap().len(), 64);
        assert!(verifies(&public, manifest, &sig));
        assert!(!verifies(&public, br#"{"version":"0.2.1"}"#, &sig));
        let other = key_from(&STANDARD.encode([8u8; 32])).unwrap();
        assert!(sign_bytes(&other, &public, manifest).is_err());
        assert!(key_from("c2hvcnQ=").is_err());
    }
}
