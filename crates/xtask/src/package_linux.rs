//! `package-linux`: `dist/Bagel-<v>-x86_64-linux.tar.gz` (the binary, the desktop file, `bagel.png`
//! and the licences)
//! and, when `dpkg-deb` is installed, `dist/bagel_<v>_amd64.deb`. The binary is built for the host,
//! so this runs on `x86_64` Linux.

use std::process::Command;

use anyhow::{Result, ensure};

use crate::{VERSION, build_release, dist, found, root, run};

/// Named after the window's app id, or the desktop can't match the window to its icon.
const DESKTOP_FILE: &str = "com.beyond3345.bagel.desktop";
const DESKTOP: &str = "[Desktop Entry]
Type=Application
Name=Bagel
Comment=Courses, assessments, references and CV for university students
Exec=bagel
Icon=bagel
Terminal=false
Categories=Education;Office;
StartupWMClass=com.beyond3345.bagel
";

pub fn package() -> Result<()> {
    ensure!(
        cfg!(target_os = "linux") && std::env::consts::ARCH == "x86_64",
        "package-linux runs on x86_64 Linux: the binary it packs is built for the machine it runs on"
    );
    let exe = build_release()?;
    let icon = root().join("assets/logo/bagel-512.png");
    let stage = dist()?.join("linux");
    if stage.exists() {
        std::fs::remove_dir_all(&stage)?;
    }

    let name = format!("Bagel-{VERSION}-x86_64-linux");
    let folder = stage.join(&name);
    std::fs::create_dir_all(&folder)?;
    std::fs::copy(&exe, folder.join("bagel"))?;
    std::fs::copy(&icon, folder.join("bagel.png"))?;
    std::fs::write(folder.join(DESKTOP_FILE), DESKTOP)?;
    crate::licences::write(&folder)?;
    let tar = dist()?.join(format!("{name}.tar.gz"));
    run(Command::new("tar")
        .arg("-czf")
        .arg(&tar)
        .arg("-C")
        .arg(&stage)
        .arg(&name))?;
    eprintln!("{}", tar.display());

    if !found("dpkg-deb") {
        eprintln!("dpkg-deb isn't installed: .deb skipped");
        return Ok(());
    }
    let deb = stage.join("deb");
    for dir in [
        "DEBIAN",
        "usr/bin",
        "usr/share/applications",
        "usr/share/doc/bagel",
        "usr/share/icons/hicolor/512x512/apps",
    ] {
        std::fs::create_dir_all(deb.join(dir))?;
    }
    std::fs::copy(&exe, deb.join("usr/bin/bagel"))?;
    std::fs::copy(
        &icon,
        deb.join("usr/share/icons/hicolor/512x512/apps/bagel.png"),
    )?;
    std::fs::write(
        deb.join("usr/share/applications").join(DESKTOP_FILE),
        DESKTOP,
    )?;
    let doc = deb.join("usr/share/doc/bagel");
    crate::licences::write(&doc)?;
    // the name Debian looks for
    std::fs::copy(doc.join("LICENSE"), doc.join("copyright"))?;
    // ponytail: Depends is GPUI's usual runtime libraries, not computed; dpkg-shlibdeps if one is missed.
    // Debian sorts 1.0.0-beta.1 after 1.0.0; 1.0.0~beta.1 sorts before it
    let deb_version = VERSION.replacen('-', "~", 1);
    std::fs::write(
        deb.join("DEBIAN/control"),
        format!(
            "Package: bagel
Version: {deb_version}
Architecture: amd64
Maintainer: Beyond3345
Homepage: https://github.com/Beyond3345/Bagel
Section: education
Priority: optional
Depends: libc6, libfontconfig1, libfreetype6, libvulkan1, libwayland-client0, libxcb1, libxkbcommon0, libxkbcommon-x11-0, xdg-utils
Description: Courses, assessments, references and CV for university students
"
        ),
    )?;
    let out = dist()?.join(format!("bagel_{VERSION}_amd64.deb"));
    run(Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group"])
        .arg(&deb)
        .arg(&out))?;
    eprintln!("{}", out.display());
    Ok(())
}
