//! Bagel: courses, working files, a reference library and a CV, in one native window.

// a release build on Windows opens no console window beside Bagel's own
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Context as _;
use gpui_kit::{
    App, AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowOptions, point, px, size,
};

mod assets;
mod calendar;
mod fingerprint;
#[allow(dead_code, unused_imports)] // until the hand-in panel uses it
mod hand_browser;
mod lock_screen;
mod motion;
mod palette;
mod root;
mod screens;
mod shell;
mod sync;
mod theme;
mod ui;
mod update;

use theme::{Appearance, BagelTheme, ColourStyle};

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

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let dir = match data_dir() {
        Ok(d) => d,
        Err(err) => {
            tracing::error!(%err, "can't find Bagel's data folder");
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(assets::Assets::new())
        .run(move |cx: &mut App| {
            BagelTheme::init(cx);
            BagelTheme::apply(Appearance::System, ColourStyle::Colour, cx);
            // ⌘K for the palette, ⌘, for Settings as in every Mac app; Ctrl elsewhere
            let (palette, settings) = if cfg!(target_os = "macos") {
                ("cmd-k", "cmd-,")
            } else {
                ("ctrl-k", "ctrl-,")
            };
            cx.bind_keys([
                KeyBinding::new(palette, shell::OpenPalette, None),
                KeyBinding::new(settings, shell::OpenSettings, None),
            ]);
            // BAGEL_SIZE=860x520 opens at another size, for checking layouts at the limits
            let (w, h) = std::env::var("BAGEL_SIZE")
                .ok()
                .and_then(|v| {
                    v.split_once('x')
                        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                })
                .unwrap_or((1030., 660.));
            let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Bagel".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.), px(12.))),
                }),
                app_owns_titlebar_drag: true,
                window_background: WindowBackgroundAppearance::Opaque,
                window_min_size: Some(size(px(860.), px(520.))),
                app_id: Some(BUNDLE_ID.into()),
                ..WindowOptions::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| root::Root::new(dir.clone(), window, cx))
            });
            // GPUI 0.3 opens windows asynchronously
            cx.spawn(async move |cx| {
                if let Err(err) = opened.await {
                    tracing::error!(%err, "can't open the window");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
