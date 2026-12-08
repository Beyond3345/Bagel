//! Bagel: courses, working files, a reference library and a CV, in one native window.

use std::rc::Rc;

use anyhow::Context as _;
use gpui_kit::{
    App, AppContext as _, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, point, px, size,
};

mod assets;
mod fingerprint;
mod screens;
mod shell;
mod theme;
mod ui;

use shell::{Db, Shell};
use theme::{Appearance, BagelTheme, ColourStyle};

pub const BUNDLE_ID: &str = "com.beyond3345.bagel";

fn open_db() -> anyhow::Result<bagel_core::rusqlite::Connection> {
    // BAGEL_DATA_DIR points a test run at a scratch folder instead of the real data
    let dir = match std::env::var_os("BAGEL_DATA_DIR") {
        Some(d) => d.into(),
        None => bagel_core::app_dir(BUNDLE_ID).context("no home folder to keep Bagel's data in")?,
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(bagel_core::db::open(&dir.join("bagel.db"), None)?)
}

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let conn = match open_db() {
        Ok(c) => c,
        Err(err) => {
            tracing::error!(%err, "can't open the database");
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(assets::Assets::new())
        .run(move |cx: &mut App| {
            BagelTheme::init(cx);
            BagelTheme::apply(Appearance::System, ColourStyle::Colour, cx);
            cx.set_global(Db(Rc::new(conn)));
            let bounds = Bounds::centered(None, size(px(1030.), px(660.)), cx);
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
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            });
            if let Err(err) = opened {
                tracing::error!(%err, "can't open the window");
                cx.quit();
            }
        });
}
