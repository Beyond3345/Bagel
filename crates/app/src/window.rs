//! Bagel's one window: where it opens, reaching it from anywhere, and saving what is being typed
//! before it goes.

use std::path::Path;

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Pixels, WeakEntity, Window, WindowBounds, WindowOptions,
    point, px, size,
};

use crate::root::{DataDir, Root};

/// The smallest window every screen is laid out for.
pub const MIN: (f32, f32) = (860., 520.);
const FIRST: (f32, f32) = (1030., 660.);

/// `x y width height`, `max` or `window`, and the display's id, as the window was last closed.
const PLACE: &str = "bagel-window.txt";

struct Main(AnyWindowHandle, WeakEntity<Root>);
impl gpui_kit::Global for Main {}

/// Called by the window's root as it is made.
pub fn set_main(root: WeakEntity<Root>, window: &Window, cx: &mut App) {
    cx.set_global(Main(window.window_handle(), root));
    // Quit from the Dock or a log-out ends here too. It comes before sync's own last round, which
    // then sends what this saves.
    cx.on_app_quit(|cx| {
        let window = cx.global::<Main>().0;
        let _ = window.update(cx, |_, window, cx| {
            save_typed(window, cx);
            // the page's own saving at quit comes after sync's round
            crate::screens::cv::may_leave(window, cx);
            remember(window, cx);
        });
        async {}
    })
    .detach();
}

/// Runs `f` on Bagel's window and its root once the current update is over (a menu or shortcut
/// arrives while the window is busy sending it).
pub fn with_main(
    cx: &mut App,
    f: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static,
) {
    cx.defer(move |cx| {
        let Some(Main(window, root)) = cx.try_global::<Main>() else {
            return;
        };
        let (window, root) = (*window, root.clone());
        let _ = window.update(cx, |_, window, cx| {
            root.update(cx, |root, cx| f(root, window, cx))
        });
    });
}

/// Takes the focus from the field being typed in and tells it so now. Some fields save when they
/// lose the focus (Library notes), but GPUI tells them on the next frame, which is too late when
/// their page or the window is about to go. They have saved once the queued events have run, so
/// follow this with a `defer`.
pub fn save_typed(window: &mut Window, cx: &mut App) {
    crate::form::remember_field(window, cx);
    window.blur(cx);
    window.draw(cx).clear(cx);
}

/// Opens where it was closed, if that place is still on a screen, else in the middle.
/// `BAGEL_SIZE=860x520` wins, for checking layouts at the limits.
pub fn place(dir: &Path, cx: &App) -> WindowOptions {
    let asked = std::env::var("BAGEL_SIZE").ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    });
    let centred =
        |(w, h): (f32, f32)| WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx));
    let mut options = WindowOptions::default();
    if let Some(asked) = asked {
        options.window_bounds = Some(centred(asked));
        return options;
    }
    let saved = std::fs::read_to_string(dir.join(PLACE)).ok();
    let Some((bounds, max, display)) = saved.as_deref().and_then(parse) else {
        options.window_bounds = Some(centred(FIRST));
        return options;
    };
    let screen = cx
        .displays()
        .into_iter()
        .find(|d| d.uuid().is_ok_and(|id| id.to_string() == display))
        .filter(|d| reachable(bounds, d.bounds()));
    options.window_bounds = Some(match &screen {
        Some(_) if max => WindowBounds::Maximized(bounds),
        Some(_) => WindowBounds::Windowed(bounds),
        None => centred((bounds.size.width.into(), bounds.size.height.into())),
    });
    options.display_id = screen.map(|d| d.id());
    options
}

/// Whether the middle of the title bar is on the screen, so the window can be dragged.
fn reachable(window: Bounds<Pixels>, screen: Bounds<Pixels>) -> bool {
    screen.contains(&point(window.center().x, window.origin.y + px(18.)))
}

fn parse(saved: &str) -> Option<(Bounds<Pixels>, bool, &str)> {
    let words: Vec<&str> = saved.split_whitespace().collect();
    let [left, top, width, height, state, display] = words[..] else {
        return None;
    };
    let n = |s: &str| s.parse::<f32>().ok().filter(|n| n.is_finite());
    let extent = size(px(n(width)?.max(MIN.0)), px(n(height)?.max(MIN.1)));
    Some((
        Bounds::new(point(px(n(left)?), px(n(top)?)), extent),
        state == "max",
        display,
    ))
}

fn remember(window: &Window, cx: &App) {
    let Some(display) = window.display(cx).and_then(|d| d.uuid().ok()) else {
        return;
    };
    if std::env::var_os("BAGEL_SIZE").is_some() {
        return;
    }
    let state = match window.window_bounds() {
        WindowBounds::Maximized(_) => "max",
        _ => "window",
    };
    let b = window.window_bounds().get_bounds();
    let n = |p: Pixels| f32::from(p);
    let words = format!(
        "{} {} {} {} {state} {display}",
        n(b.origin.x),
        n(b.origin.y),
        n(b.size.width),
        n(b.size.height)
    );
    if let Err(err) = std::fs::write(cx.global::<DataDir>().0.join(PLACE), words) {
        tracing::warn!(%err, "can't remember the window's place");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_place() {
        let (b, max, display) = parse("10 -20.5 900 700 window ab-cd").unwrap();
        assert_eq!(b.origin, point(px(10.), px(-20.5)));
        assert_eq!(b.size, size(px(900.), px(700.)));
        assert!(!max);
        assert_eq!(display, "ab-cd");
        // never smaller than the layouts allow; nonsense is no place
        assert_eq!(
            parse("0 0 1 1 max x").unwrap().0.size,
            size(px(860.), px(520.))
        );
        for bad in ["", "1 2 3", "a b c d window x", "NaN 0 900 700 window x"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_window_off_the_screen_is_not_reachable() {
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)));
        let at = |x, y| Bounds::new(point(px(x), px(y)), size(px(1000.), px(600.)));
        assert!(reachable(at(100., 50.), screen));
        assert!(reachable(at(-300., 50.), screen));
        assert!(!reachable(at(1300., 50.), screen));
        assert!(!reachable(at(100., 890.), screen));
        assert!(!reachable(at(100., -40.), screen));
    }
}
