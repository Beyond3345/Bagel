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
    tracing_subscriber::fmt().with_env_filter("info").init();
    let dir = match data_dir() {
        Ok(d) => d,
        Err(err) => {
            tracing::error!(%err, "can't find Bagel's data folder");
            say(&format!(
                "Bagel can't make the folder for its data.\n\n{err:#}"
            ));
            std::process::exit(1);
        }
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
