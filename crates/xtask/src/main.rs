//! Release packaging for Bagel, run as `cargo xtask <command>`. Outputs go to `dist/`.
//!
//! - `package-mac`: `Bagel.app`, code signed, in a DMG, notarised when a profile is set.
//! - `package-win`: the Inno Setup script and, on Windows, the setup program.
//! - `package-linux`: a `.tar.gz` and, when `dpkg-deb` is present, a `.deb`.
//! - `check-win`: compiles everything for Windows on a Mac, without linking or running it.
//! - `make-manifest`, `sign-manifest`, `update-key`: the updater's `latest.json` and its signature.

mod licences;
mod manifest;
mod package_linux;
#[cfg(target_os = "macos")]
mod package_mac;
mod package_win;
mod sign;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context as _, ensure};

const USAGE: &str = "usage: cargo xtask package-mac | package-win | package-linux | check-win
       | make-manifest --version <v> --out <latest.json> [--notes <file>] [--mac <dmg>] [--win <exe>] [--linux <file>]
       | sign-manifest <latest.json> | update-key new|public";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        #[cfg(target_os = "macos")]
        ["package-mac"] => package_mac::package(),
        #[cfg(not(target_os = "macos"))]
        ["package-mac"] => Err(anyhow::anyhow!("package-mac runs on macOS")),
        ["package-win"] => package_win::package(),
        ["package-linux"] => package_linux::package(),
        ["check-win"] => check_win(),
        ["make-manifest", ..] => manifest::run_cli(&args[1..]),
        ["sign-manifest", file] => sign::sign_manifest(Path::new(file)),
        ["update-key", "new"] => sign::new_key(),
        ["update-key", "public"] => sign::print_public_key(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Needs `cargo-xwin`, the target `x86_64-pc-windows-msvc` and Homebrew's OpenSSL. The bundled OpenSSL
/// can't be configured for Windows on a Mac, so its headers come from there and its libraries are
/// empty files: nothing is linked.
fn check_win() -> anyhow::Result<()> {
    let libs = root().join("target/check-win");
    std::fs::create_dir_all(&libs)?;
    for lib in ["libssl.lib", "libcrypto.lib"] {
        std::fs::write(libs.join(lib), "")?;
    }
    run(Command::new(env!("CARGO"))
        .args(["xwin", "check", "--workspace", "--all-targets", "--locked"])
        .args(["--target", "x86_64-pc-windows-msvc"])
        .env("X86_64_PC_WINDOWS_MSVC_OPENSSL_NO_VENDOR", "1")
        .env(
            "X86_64_PC_WINDOWS_MSVC_OPENSSL_INCLUDE_DIR",
            "/opt/homebrew/opt/openssl@3/include",
        )
        .env("X86_64_PC_WINDOWS_MSVC_OPENSSL_LIB_DIR", &libs)
        .current_dir(root()))
}

/// The workspace root.
fn root() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.ancestors().nth(2).unwrap_or(xtask).to_path_buf()
}

/// The version every package carries: the workspace's.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `1.0.0` for `1.0.0-beta.1`: macOS's `CFBundleVersion` and Windows' file version take numbers only.
fn numeric_version() -> &'static str {
    VERSION.split('-').next().unwrap_or(VERSION)
}

/// `dist/`, created if missing.
fn dist() -> anyhow::Result<PathBuf> {
    let dir = root().join("dist");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Runs a command, echoing it, and fails when it does.
fn run(cmd: &mut Command) -> anyhow::Result<()> {
    eprintln!("$ {cmd:?}");
    let status = cmd
        .status()
        .with_context(|| format!("can't start {}", cmd.get_program().display()))?;
    ensure!(
        status.success(),
        "{} failed ({status})",
        cmd.get_program().display()
    );
    Ok(())
}

/// Whether a program is on the PATH.
fn found(program: &str) -> bool {
    Command::new(program).arg("--version").output().is_ok()
}

/// `cargo build --release --locked -p bagel` for the host; returns the binary.
fn build_release() -> anyhow::Result<PathBuf> {
    run(Command::new(env!("CARGO"))
        .args(["build", "--release", "--locked", "-p", "bagel"])
        .current_dir(root()))?;
    let exe = root()
        .join("target/release")
        .join(format!("bagel{}", std::env::consts::EXE_SUFFIX));
    ensure!(exe.is_file(), "{} wasn't built", exe.display());
    Ok(exe)
}
