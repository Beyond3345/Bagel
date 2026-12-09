//! `package-linux`: `dist/Bagel-<v>-x86_64-linux.tar.gz` (the binary, `bagel.desktop`, `bagel.png`)
//! and, when `dpkg-deb` is installed, `dist/bagel_<v>_amd64.deb`. The binary is built for the host,
//! so this runs on `x86_64` Linux.

use std::process::Command;

use anyhow::{Result, ensure};

use crate::{VERSION, build_release, dist, found, root, run};

const DESKTOP: &str = "[Desktop Entry]
Type=Application
Name=Bagel
Comment=Courses, assessments, references and CV for university students
Exec=bagel
Icon=bagel
Terminal=false
Categories=Education;Office;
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
    std::fs::write(folder.join("bagel.desktop"), DESKTOP)?;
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
        "usr/share/icons/hicolor/512x512/apps",
    ] {
        std::fs::create_dir_all(deb.join(dir))?;
    }
    std::fs::copy(&exe, deb.join("usr/bin/bagel"))?;
    std::fs::copy(
        &icon,
        deb.join("usr/share/icons/hicolor/512x512/apps/bagel.png"),
    )?;
    std::fs::write(deb.join("usr/share/applications/bagel.desktop"), DESKTOP)?;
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
Depends: libc6, libfontconfig1, libfreetype6, libvulkan1, libwayland-client0, libxcb1, libxkbcommon0, libxkbcommon-x11-0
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
