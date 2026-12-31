//! `package-mac`: `dist/mac/Bagel.app`, signed with the hardened runtime, in `dist/Bagel-<v>.dmg`
//! with an Applications link, then notarised and stapled. `BAGEL_SIGN_IDENTITY` names a Developer
//! ID Application certificate in the keychain (ad hoc when unset); `BAGEL_NOTARY_PROFILE` names a
//! `notarytool store-credentials` profile (notarisation is skipped when unset).

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, ensure};

use crate::{VERSION, build_release, dist, root, run};

pub fn package() -> Result<()> {
    ensure!(
        std::env::consts::ARCH == "aarch64",
        "package-mac builds the Apple silicon DMG (the manifest's aarch64-apple-darwin) and runs on an Apple silicon Mac"
    );
    let identity = std::env::var("BAGEL_SIGN_IDENTITY")
        .ok()
        .filter(|s| !s.is_empty());
    let notary = std::env::var("BAGEL_NOTARY_PROFILE")
        .ok()
        .filter(|s| !s.is_empty());
    ensure!(
        notary.is_none() || identity.is_some(),
        "BAGEL_NOTARY_PROFILE is set but BAGEL_SIGN_IDENTITY isn't: Apple notarises only a Developer ID signature"
    );

    let exe = build_release()?;
    oldest(&exe)?;
    let stage = dist()?.join("mac");
    if stage.exists() {
        std::fs::remove_dir_all(&stage)?;
    }
    let app = stage.join("app/Bagel.app");
    let contents = app.join("Contents");
    std::fs::create_dir_all(contents.join("MacOS"))?;
    std::fs::create_dir_all(contents.join("Resources"))?;
    std::fs::copy(&exe, contents.join("MacOS/bagel"))?;
    std::fs::copy(
        root().join("assets/logo/bagel.icns"),
        contents.join("Resources/bagel.icns"),
    )?;
    crate::licences::write(&contents.join("Resources"))?;
    std::fs::write(contents.join("Info.plist"), info_plist()?)?;

    match &identity {
        Some(id) => eprintln!("signing with {id}"),
        None => eprintln!(
            "BAGEL_SIGN_IDENTITY isn't set: signing ad hoc (-). The app runs on this Mac; on others Gatekeeper refuses it."
        ),
    }
    codesign(&app, identity.as_deref())?;
    run(Command::new("codesign")
        .args(["--verify", "--strict", "--verbose=2"])
        .arg(&app))?;

    std::os::unix::fs::symlink("/Applications", stage.join("app/Applications"))?;
    let dmg = dist()?.join(format!("Bagel-{VERSION}.dmg"));
    run(Command::new("hdiutil")
        .args([
            "create",
            "-volname",
            &format!("Bagel {VERSION}"),
            "-fs",
            "HFS+",
            "-format",
            "UDZO",
            "-ov",
        ])
        .arg("-srcfolder")
        .arg(stage.join("app"))
        .arg(&dmg))?;
    if identity.is_some() {
        codesign(&dmg, identity.as_deref())?;
    }

    match notary {
        Some(profile) => {
            run(Command::new("xcrun")
                .args([
                    "notarytool",
                    "submit",
                    "--keychain-profile",
                    &profile,
                    "--wait",
                ])
                .arg(&dmg))?;
            run(Command::new("xcrun").args(["stapler", "staple"]).arg(&dmg))?;
        }
        None => eprintln!(
            "BAGEL_NOTARY_PROFILE isn't set: notarisation skipped. Set it to a `xcrun notarytool store-credentials` profile to notarise and staple."
        ),
    }
    let size = dmg.metadata()?.len();
    eprintln!(
        "{} ({}.{} MB)",
        dmg.display(),
        size / 1_000_000,
        size / 100_000 % 10
    );
    Ok(())
}

/// Refuses a program built for a newer macOS than Info.plist promises.
fn oldest(exe: &Path) -> Result<()> {
    let out = Command::new("vtool")
        .arg("-show-build")
        .arg(exe)
        .output()
        .context("can't start vtool")?;
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let built = (out.lines()).find_map(|l| l.trim().strip_prefix("minos "));
    let built = built.context("vtool says no minos")?;
    let plist = std::fs::read_to_string(root().join("crates/app/macos/Info.plist"))?;
    ensure!(
        plist.contains(&format!(
            "<key>LSMinimumSystemVersion</key><string>{built}</string>"
        )),
        "the program needs macOS {built}, which isn't what Info.plist says (see .cargo/config.toml)"
    );
    Ok(())
}

/// `crates/app/macos/Info.plist` with the workspace version added.
fn info_plist() -> Result<String> {
    let path = root().join("crates/app/macos/Info.plist");
    let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    ensure!(
        text.contains("</dict>"),
        "{} has no </dict>",
        path.display()
    );
    let version = format!(
        "<key>CFBundleShortVersionString</key><string>{VERSION}</string>\n<key>CFBundleVersion</key><string>{}</string>\n</dict>",
        crate::numeric_version()
    );
    Ok(text.replacen("</dict>", &version, 1))
}

/// Hardened runtime; a secure timestamp with a real identity (notarisation needs one).
fn codesign(path: &Path, identity: Option<&str>) -> Result<()> {
    let mut cmd = Command::new("codesign");
    cmd.args([
        "--force",
        "--options",
        "runtime",
        "--sign",
        identity.unwrap_or("-"),
    ]);
    if identity.is_some() {
        cmd.arg("--timestamp");
    }
    run(cmd.arg(path))
}
