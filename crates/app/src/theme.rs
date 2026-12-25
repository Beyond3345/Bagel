//! Bagel's own theme: the plan's Wenyuan palette, applied to the component kit.
//! The one place colour values live; everything else reads `cx.global::<BagelTheme>()`.

// colours stay `0xrrggbb`, as the plan prints them
#![allow(clippy::unreadable_literal)]

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Font, FontFallbacks, Global, Hsla, WindowAppearance, font, px, rgb, rgba};

/// The twelve hue slots. A course stores the slot name, never a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
    Red,
    Orange,
    Amber,
    Olive,
    Green,
    Emerald,
    Teal,
    Cyan,
    Blue,
    Purple,
    Magenta,
    Grey,
}

impl Hue {
    pub const ALL: [Self; 12] = [
        Self::Red,
        Self::Orange,
        Self::Amber,
        Self::Olive,
        Self::Green,
        Self::Emerald,
        Self::Teal,
        Self::Cyan,
        Self::Blue,
        Self::Purple,
        Self::Magenta,
        Self::Grey,
    ];

    pub fn slot(self) -> &'static str {
        [
            "red", "orange", "amber", "olive", "green", "emerald", "teal", "cyan", "blue",
            "purple", "magenta", "grey",
        ][self as usize]
    }

    pub fn from_slot(slot: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.slot() == slot)
    }
}

/// One mode's values, as `0xRRGGBB`: surfaces, then `(text, fill)` per hue in `Hue::ALL` order.
struct Palette {
    bg: u32,
    panel: u32,
    subtle: u32,
    text: u32,
    mute: u32,
    faint: u32,
    /// `0xRRGGBBAA`
    line: u32,
    line_strong: u32,
    hues: [(u32, u32); 12],
}

/// Kaihua paper.
const LIGHT: Palette = Palette {
    bg: 0xf6f5f1,
    panel: 0xfffefb,
    subtle: 0xf1efe9,
    text: 0x16181c,
    mute: 0x50545b,
    faint: 0x646870,
    line: 0x0000_001f,
    line_strong: 0x0000_0047,
    hues: [
        (0xac4a42, 0xfee7e4),
        (0x955a29, 0xfee8d8),
        (0x876416, 0xf8ebd5),
        (0x656f37, 0xebefdd),
        (0x44763e, 0xe1f3df),
        (0x35765b, 0xdef3e8),
        (0x267573, 0xdcf2f1),
        (0x2c7185, 0xdcf1f8),
        (0x406aa9, 0xe3eefe),
        (0x755d9d, 0xf0e9ff),
        (0x8f5777, 0xfbe6f1),
        (0x616a73, 0xeaedf1),
    ],
};

/// Roof ink.
const DARK: Palette = Palette {
    bg: 0x14161a,
    panel: 0x1c1f24,
    subtle: 0x252930,
    text: 0xeef0f2,
    mute: 0xa3a8b0,
    faint: 0x9196a0,
    line: 0xffff_ff1f,
    line_strong: 0xffff_ff47,
    hues: [
        (0xd78076, 0x422825),
        (0xc68d62, 0x3e2c1f),
        (0xb9944d, 0x3a2e19),
        (0x93a05f, 0x2f331f),
        (0x72a76d, 0x253523),
        (0x5faa89, 0x1f362c),
        (0x55a7a3, 0x1d3534),
        (0x5ba4ba, 0x1e343b),
        (0x739bd7, 0x243144),
        (0xa58dd0, 0x332c41),
        (0xc485a8, 0x3d2934),
        (0x929ba5, 0x2e3134),
    ],
};

/// System UI font on each platform, with the Traditional Chinese faces first among the
/// fallbacks: left to itself the system falls back to a Simplified Chinese face.
#[cfg(target_os = "macos")]
const FONTS: (&str, &str, &[&str]) = (
    ".AppleSystemUIFont",
    "SF Mono",
    &["PingFang HK", "PingFang TC"],
);
#[cfg(windows)]
const FONTS: (&str, &str, &[&str]) = (
    "Segoe UI",
    "Consolas",
    &["Microsoft JhengHei UI", "Microsoft JhengHei"],
);
#[cfg(not(any(target_os = "macos", windows)))]
const FONTS: (&str, &str, &[&str]) = (
    "DejaVu Sans",
    "DejaVu Sans Mono",
    &["Noto Sans CJK HK", "Noto Sans CJK TC"],
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Colour (the twelve hues) or Simple (every hue grey).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColourStyle {
    #[default]
    Colour,
    Simple,
}

/// Settings keys for the appearance choices.
pub const THEME: &str = "ui.theme";
pub const STYLE: &str = "ui.style";
pub const ERRORS: &str = "ui.errors";

/// The theme and colour style again, as plain words beside the database: the lock screen shows
/// before the database can be read.
const REMEMBERED: &str = "bagel-theme.txt";

/// The choices from their saved words; anything else is the default.
fn choices(theme: &str, style: &str) -> (Appearance, ColourStyle) {
    let appearance = match theme {
        "light" => Appearance::Light,
        "dark" => Appearance::Dark,
        _ => Appearance::System,
    };
    let style = if style == "simple" {
        ColourStyle::Simple
    } else {
        ColourStyle::Colour
    };
    (appearance, style)
}

#[derive(Clone)]
pub struct BagelTheme {
    pub appearance: Appearance,
    pub style: ColourStyle,
    pub dark: bool,
    pub bg: Hsla,
    pub panel: Hsla,
    pub subtle: Hsla,
    pub text: Hsla,
    pub mute: Hsla,
    pub faint: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub accent: Hsla,
    /// Error boxes open on the original message instead of the plain one (Settings).
    pub original_errors: bool,
    hues: [(Hsla, Hsla); 12],
}

impl Global for BagelTheme {}

impl BagelTheme {
    fn new(appearance: Appearance, style: ColourStyle, system: WindowAppearance) -> Self {
        let dark = match appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => matches!(
                system,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let p = if dark { &DARK } else { &LIGHT };
        let c = |v: u32| Hsla::from(rgb(v));
        let hues = p.hues.map(|(t, f)| (c(t), c(f)));
        Self {
            appearance,
            style,
            original_errors: false,
            dark,
            bg: c(p.bg),
            panel: c(p.panel),
            subtle: c(p.subtle),
            text: c(p.text),
            mute: c(p.mute),
            faint: c(p.faint),
            line: rgba(p.line).into(),
            line_strong: rgba(p.line_strong).into(),
            accent: hues[Hue::Blue as usize].0,
            hues,
        }
    }

    /// `(text, fill)` for a hue; grey for every hue in the Simple style.
    pub fn hue(&self, hue: Hue) -> (Hsla, Hsla) {
        let hue = if self.style == ColourStyle::Simple {
            Hue::Grey
        } else {
            hue
        };
        self.hues[hue as usize]
    }

    /// The root font: the system UI face with the Traditional Chinese fallbacks.
    pub fn ui_font() -> Font {
        let mut f = font(FONTS.0);
        f.fallbacks = Some(FontFallbacks::from_fonts(
            FONTS.2.iter().map(|s| (*s).to_owned()).collect(),
        ));
        f
    }

    /// Initialises the component kit with Bagel's fonts. Call once, before [`Self::apply`].
    pub fn init(cx: &mut App) {
        let mut kit = Theme::default();
        kit.font_family = FONTS.0.into();
        kit.mono_font_family = FONTS.1.into();
        cx.set_global(kit);
        gpui_kit::init(cx);
    }

    /// Builds the theme for the current system appearance and hands its colours to the kit.
    pub fn apply(appearance: Appearance, style: ColourStyle, cx: &mut App) {
        let mut theme = Self::new(appearance, style, cx.window_appearance());
        theme.original_errors = cx.try_global::<Self>().is_some_and(|t| t.original_errors);
        Theme::change(
            if theme.dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );
        let t = theme.clone();
        Theme::update(cx, |k| {
            k.font_size = px(14.);
            k.font_family = FONTS.0.into();
            k.radius = px(10.);
            k.radius_lg = px(12.);
            let blue_fill = t.hues[Hue::Blue as usize].1;
            k.colors.background = t.panel;
            k.colors.foreground = t.text;
            k.colors.border = t.line;
            k.colors.input = t.line_strong;
            k.colors.ring = t.accent;
            k.colors.caret = t.accent;
            k.colors.selection = blue_fill;
            k.colors.muted = t.subtle;
            k.colors.muted_foreground = t.mute;
            k.colors.accent = t.subtle;
            k.colors.accent_foreground = t.text;
            k.colors.secondary = t.subtle;
            k.colors.secondary_foreground = t.text;
            k.colors.primary = t.accent;
            k.colors.popover = t.panel;
            k.colors.popover_foreground = t.text;
            k.colors.title_bar = t.bg;
            k.colors.title_bar_border = t.line;
            k.colors.window_border = t.line_strong;
        });
        cx.set_global(theme);
    }

    /// Applies the choices saved in Settings (`ui.theme`, `ui.style`, `ui.errors`).
    pub fn apply_saved(conn: &bagel_core::rusqlite::Connection, cx: &mut App) {
        let get = |k| {
            bagel_core::settings::get(conn, k)
                .ok()
                .flatten()
                .unwrap_or_default()
        };
        let (theme, style) = (get(THEME), get(STYLE));
        if let Some(dir) = cx.try_global::<crate::root::DataDir>() {
            let (file, words) = (dir.0.join(REMEMBERED), format!("{theme} {style}"));
            if std::fs::read_to_string(&file).is_ok_and(|old| old == words) {
                // as it was
            } else if let Err(err) = std::fs::write(&file, words) {
                tracing::warn!(%err, "can't remember the theme for the lock screen");
            }
        }
        let (appearance, style) = choices(&theme, &style);
        let original = get(ERRORS) == "original";
        Self::apply(appearance, style, cx);
        cx.global_mut::<Self>().original_errors = original;
    }

    /// The last saved choices, before the database is open (the lock screen).
    pub fn apply_remembered(dir: &std::path::Path, cx: &mut App) {
        let words = std::fs::read_to_string(dir.join(REMEMBERED)).unwrap_or_default();
        // "theme style", either of them empty when never chosen
        let (theme, style) = words.split_once(' ').unwrap_or_default();
        let (appearance, style) = choices(theme, style);
        Self::apply(appearance, style, cx);
    }

    /// Re-applies after the system switches light and dark.
    pub fn follow_system(cx: &mut App) {
        let (appearance, style) = {
            let t = cx.global::<Self>();
            (t.appearance, t.style)
        };
        if appearance == Appearance::System {
            Self::apply(appearance, style, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_round_trip() {
        for h in Hue::ALL {
            assert_eq!(Hue::from_slot(h.slot()), Some(h));
        }
        assert_eq!(Hue::from_slot("#ff0000"), None);
    }

    #[test]
    fn saved_words() {
        let both = |w: &str| {
            let (a, b) = w.split_once(' ').unwrap_or_default();
            choices(a, b)
        };
        assert_eq!(both("dark simple"), (Appearance::Dark, ColourStyle::Simple));
        assert_eq!(both("light "), (Appearance::Light, ColourStyle::Colour));
        assert_eq!(both(" simple"), (Appearance::System, ColourStyle::Simple));
        assert_eq!(both(""), (Appearance::System, ColourStyle::Colour));
    }

    fn lum(v: u32) -> f64 {
        let ch = |s: u32| {
            let c = f64::from(s & 0xff) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(v >> 16) + 0.7152 * ch(v >> 8) + 0.0722 * ch(v)
    }

    fn ratio(a: u32, b: u32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Text and both greys: at least 4.5:1 on every surface, and on a hue's fill except the
    /// lighter grey, which isn't used there.
    #[test]
    fn grey_text_contrast() {
        for p in [&LIGHT, &DARK] {
            let surfaces = [p.bg, p.panel, p.subtle];
            let greys = surfaces.map(|on| (p.faint, on));
            let fills = p.hues.iter().map(|(_, fill)| *fill);
            let rest = surfaces.into_iter().chain(fills);
            let rest = rest.flat_map(|on| [(p.text, on), (p.mute, on)]);
            for (text, on) in rest.chain(greys) {
                let r = ratio(text, on);
                assert!(r >= 4.5, "{text:06x} on {on:06x}: {r:.2}");
            }
        }
    }

    /// The plan asks for at least 4.6:1 for hue text on its fill and on the page.
    #[test]
    fn hue_text_contrast() {
        for p in [&LIGHT, &DARK] {
            for (i, (text, fill)) in p.hues.iter().enumerate() {
                let worst = ratio(*text, *fill)
                    .min(ratio(*text, p.bg))
                    .min(ratio(*text, p.panel));
                assert!(worst >= 4.6, "{} {worst:.2}", Hue::ALL[i].slot());
            }
        }
    }
}
