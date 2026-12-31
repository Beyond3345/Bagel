//! Bagel: courses, working files, a reference library and a CV, in one native window.

// a release build on Windows opens no console window beside Bagel's own
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Context as _;
use gpui_kit::{
    App, AppContext as _, QuitMode, TitlebarOptions, WindowBackgroundAppearance, WindowOptions,
    point, px, size,
};

mod assets;
mod calendar;
mod clicks;
mod fingerprint;
mod form;
mod hand_browser;
mod lock_screen;
mod log;
mod menu;
mod motion;
mod palette;
mod pick;
mod restore;
mod root;
mod screens;
mod sheet;
mod shell;
mod sync;
mod theme;
mod ui;
mod undo;
mod update;
mod window;

use theme::BagelTheme;

pub const BUNDLE_ID: &str = "com.beyond3345.bagel";

/// The folder that holds `bagel.db` and the lock file.
fn data_dir() -> anyhow::Result<std::path::PathBuf> {
    // BAGEL_DATA_DIR points a test run at a scratch folder instead of the real data
    let dir = match std::env::var_os("BAGEL_DATA_DIR") {
        Some(d) => d.into(),
        None => bagel_core::app_dir(BUNDLE_ID).context("no home folder to keep Bagel's data in")?,
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Claims the data folder for this Bagel: two at once would restore, encrypt or clear up under each
/// other. The system lets go of the claim when the process ends, however it ends, so none is left
/// behind. `Ok(None)` where the folder's disk can't lock; `Err` when another Bagel has it.
fn claim(dir: &std::path::Path) -> Result<Option<std::fs::File>, AlreadyOpen> {
    let path = dir.join("bagel-open.lock");
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path);
    let locked = file.and_then(|f| match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    });
    match locked {
        Ok(Some(f)) => Ok(Some(f)),
        Ok(None) => Err(AlreadyOpen),
        Err(err) => {
            tracing::warn!(%err, "can't tell whether another Bagel is open");
            Ok(None)
        }
    }
}

#[derive(Debug)]
struct AlreadyOpen;

/// `claim`, waiting a moment for a Bagel that is just quitting.
fn claim_soon(dir: &std::path::Path) -> Result<Option<std::fs::File>, AlreadyOpen> {
    for _ in 0..15 {
        if let Ok(claim) = claim(dir) {
            return Ok(claim);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    claim(dir)
}

/// A message box from the system, for when Bagel has no window to say it in. The text goes in as an
/// argument or a variable, never as part of a script.
fn say(text: &str) {
    use std::process::Command;
    let shown = if cfg!(target_os = "macos") {
        Command::new("osascript")
            .args(["-e", "on run argv", "-e"])
            .arg("display alert \"Bagel can't start\" message (item 1 of argv) as critical")
            .args(["-e", "end run", text])
            .status()
    } else if cfg!(windows) {
        Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command"])
            .arg("Add-Type -AssemblyName PresentationFramework; [void][Windows.MessageBox]::Show($env:BAGEL_SAY, 'Bagel')")
            .env("BAGEL_SAY", text)
            .status()
    } else {
        Command::new("zenity")
            .args(["--error", "--no-markup", "--title=Bagel", "--text"])
            .arg(text)
            .status()
    };
    if let Err(err) = shown {
        tracing::error!(%err, "can't show the message");
    }
}

fn main() {
    let dir = match data_dir() {
        Ok(d) => d,
        Err(err) => {
            say(&format!(
                "Bagel can't make the folder for its data.\n\n{err:#}"
            ));
            std::process::exit(1);
        }
    };
    log::start(&dir);
    // held until the end, and taken before anything in the folder is read or cleared up
    let Ok(_claim) = claim_soon(&dir) else {
        tracing::error!("another Bagel is open on this data");
        say("Bagel is already open. Use the window that is open, or quit it first.");
        std::process::exit(1);
    };
    gpui_kit::application()
        .with_assets(assets::Assets::new())
        .run(move |cx: &mut App| {
            BagelTheme::init(cx);
            BagelTheme::apply_remembered(&dir, cx);
            menu::init(cx);
            // one window, so closing it is quitting, on a Mac too
            cx.set_quit_mode(QuitMode::LastWindowClosed);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Bagel".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.), px(12.))),
                }),
                app_owns_titlebar_drag: true,
                window_background: WindowBackgroundAppearance::Opaque,
                window_min_size: Some(size(px(window::MIN.0), px(window::MIN.1))),
                app_id: Some(BUNDLE_ID.into()),
                ..window::place(&dir, cx)
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| root::Root::new(dir.clone(), window, cx))
            });
            // GPUI 0.3 opens windows asynchronously
            cx.spawn(async move |cx| {
                if let Err(err) = opened.await {
                    tracing::error!(%err, "can't open the window");
                    say(&format!("Bagel can't open its window. The graphics driver may be missing or too old.\n\n{err:#}"));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_folder_has_one_bagel() {
        let dir = std::env::temp_dir().join(format!("bagel-claim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = claim(&dir).unwrap();
        assert!(first.is_some() && claim(&dir).is_err());
        // it ends, and its file stays: the next one gets in, as at the start of Bagel. A program
        // that another test starts just then can hold the claim for a moment
        drop(first);
        assert!(claim_soon(&dir).unwrap().is_some());
        std::fs::remove_dir_all(&dir).unwrap();
        // a folder that can't be locked is no reason to stay shut
        assert!(claim(&dir).unwrap().is_none());
    }
}
