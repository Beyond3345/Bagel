//! Settings (render 11): panes on the left, one card of options on the right, and a search that
//! matches options across every pane. Each option carries one sentence saying what it does.

mod backup;
mod folders;
mod grades;
mod safety;
mod syncing;

use bagel_core::grades::{Band, Scale};
use bagel_core::settings;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use super::files::{registry, short_path};
use super::main_column;
use crate::shell::{Nav, db};
use crate::theme::{self, Appearance, BagelTheme, ColourStyle};
use crate::ui::{self, Problem};

pub const PANES: [(&str, &str); 8] = [
    ("Appearance", "sun"),
    ("Courses and grades", "courses"),
    ("Files", "folder"),
    ("Sync", "sync"),
    ("Spectrum", "spectrum"),
    ("Security", "lock"),
    ("Backup", "sync"),
    ("About", "info"),
];

/// A section's place in the list, by its name.
pub fn pane(name: &str) -> usize {
    PANES.iter().position(|(n, _)| *n == name).unwrap_or(0)
}

/// One option: its name, the sentence under it, and its control.
struct Opt {
    title: &'static str,
    about: String,
    control: AnyElement,
    /// The control goes under the text (a wide one, such as the bands).
    stack: bool,
}

fn opt(title: &'static str, about: impl Into<String>, control: impl IntoElement) -> Opt {
    Opt {
        title,
        about: about.into(),
        control: control.into_any_element(),
        stack: false,
    }
}

pub struct SettingsPage {
    pane: usize,
    search: Entity<InputState>,
    /// Each band with its lowest-percentage and points fields.
    bands: Vec<(Band, Entity<InputState>, Entity<InputState>)>,
    /// A sync round brought changes the band fields don't show yet.
    bands_due: bool,
    /// A grading system picked but not yet confirmed.
    scale_pending: Option<Scale>,
    safety: safety::Safety,
    sync: syncing::SyncFields,
    /// A University folder chosen while the old one still exists: asking whether it moved.
    new_base: Option<folders::NewBase>,
    problem: Option<Problem>,
    original: bool,
    subs: Vec<Subscription>,
}

impl EventEmitter<Nav> for SettingsPage {}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let subs = vec![
            cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&crate::update::updates(cx), |_, _, cx| cx.notify()),
            cx.observe_in(&crate::sync::syncer(cx), window, {
                let mut seen = crate::sync::syncer(cx).read(cx).arrived;
                move |this, syncer, window, cx| {
                    let arrived = syncer.read(cx).arrived;
                    // the band fields are the only data kept between frames
                    this.bands_due |= arrived != std::mem::replace(&mut seen, arrived);
                    this.bring_bands(window, cx);
                    cx.notify();
                }
            }),
        ];
        let sync = syncing::SyncFields::new(window, cx);
        let pane = std::env::var("BAGEL_OPEN")
            .ok()
            .and_then(|v| v.strip_prefix("settings:")?.parse().ok())
            .unwrap_or_else(|| crate::shell::settings_pane(cx));
        let mut me = Self {
            pane,
            search,
            bands: Vec::new(),
            bands_due: false,
            scale_pending: None,
            safety: safety::Safety::default(),
            sync,
            new_base: None,
            problem: None,
            original: false,
            subs,
        };
        me.load_bands(window, cx);
        me
    }

    pub(super) fn done(&mut self, r: bagel_core::Result<()>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => {
                self.problem = None;
                cx.emit(Nav::Changed);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn set(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        let r = settings::set(&db(cx), key, Some(value));
        theme::BagelTheme::apply_saved(&db(cx), cx);
        self.done(r, cx);
    }

    fn pick<F: Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static>(
        cx: &Context<Self>,
        f: F,
    ) -> impl Fn(usize, &mut Window, &mut App) + Clone + 'static {
        let me = cx.entity();
        let f = std::rc::Rc::new(f);
        move |i, window, cx| {
            let f = f.clone();
            me.update(cx, |this, cx| f(this, i, window, cx));
        }
    }

    fn appearance(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let theme_i = match t.appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        };
        vec![
            opt(
                "Theme",
                "System follows your computer's light or dark setting.",
                ui::seg(
                    "theme",
                    &["System", "Light", "Dark"],
                    theme_i,
                    t,
                    Self::pick(cx, |this, i, _, cx| {
                        this.set(theme::THEME, ["system", "light", "dark"][i], cx);
                    }),
                ),
            ),
            opt(
                "Colour style",
                "Colour gives each course and area its own hue. Simple keeps everything neutral.",
                ui::seg(
                    "style",
                    &["Colour", "Simple"],
                    usize::from(t.style == ColourStyle::Simple),
                    t,
                    Self::pick(cx, |this, i, _, cx| {
                        this.set(theme::STYLE, ["colour", "simple"][i], cx);
                    }),
                ),
            ),
            opt(
                "Error messages",
                "Plain explains the problem and the fix. Original shows the raw message.",
                ui::seg(
                    "errors",
                    &["Plain", "Original"],
                    usize::from(t.original_errors),
                    t,
                    Self::pick(cx, |this, i, _, cx| {
                        this.set(theme::ERRORS, ["plain", "original"][i], cx);
                    }),
                ),
            ),
        ]
    }

    fn spectrum(t: &BagelTheme) -> Vec<Opt> {
        let projects = registry().len();
        let found =
            bagel_core::spectrum::data_dir().is_some_and(|d| d.join("registry.json").is_file());
        vec![opt(
            "Spectrum",
            if found {
                format!("Found {projects} projects in Spectrum's list. Linked folders open there.")
            } else {
                "Spectrum was not found on this computer. Folders and files still link and open with their own apps.".into()
            },
            ui::tag(
                if found { "Connected" } else { "Not found" },
                found.then_some(crate::theme::Hue::Emerald),
                t,
            ),
        )]
    }

    fn about(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let dir = cx.global::<crate::root::DataDir>().0.clone();
        vec![
            opt(
                "Bagel",
                format!(
                    "Version {}. Courses, working files, a reference library and a CV.",
                    env!("CARGO_PKG_VERSION")
                ),
                div(),
            ),
            Self::updates(t, cx),
            opt(
                "Data folder",
                short_path(&dir),
                ui::ghost("reveal-data", Some("folder"), "Show", t)
                    .on_click(move |_, _, cx| cx.reveal_path(&dir)),
            ),
        ]
    }

    fn updates(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        use crate::update::State;
        use bagel_core::update::{CURRENT, RELEASES, available};
        let u = crate::update::updates(cx);
        let page = |label| {
            ui::button("update", Some("ext"), label, t)
                .on_click(|_, _, cx| cx.open_url(RELEASES))
                .into_any_element()
        };
        let act = |label| {
            let u = u.clone();
            ui::button("update", Some("sync"), label, t)
                .on_click(move |_, _, cx| u.update(cx, crate::update::Updates::act))
                .into_any_element()
        };
        let (about, control) = match &u.read(cx).state {
            _ if !available() => (
                "This build can't check for updates. New versions are on the release page.".into(),
                page("Release page"),
            ),
            State::Idle | State::Checking => ("Checking for a new version…".into(), div().into_any_element()),
            State::UpToDate => (format!("Bagel {CURRENT} is the latest version."), act("Check now")),
            State::Available(r) => (
                format!("Bagel {} is available. You have {CURRENT}.", r.version),
                act("Download"),
            ),
            State::Downloading(..) => (
                u.read(cx).notice().unwrap_or_default().to_string(),
                div().into_any_element(),
            ),
            State::Ready(_) => (
                "Downloaded and checked. Open the installer to finish; your data stays where it is.".into(),
                act("Open installer"),
            ),
            State::Failed(e) => (e.clone(), act("Try again")),
        };
        opt("Updates", about, control)
    }

    fn options(&self, pane: usize, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Opt> {
        match pane {
            0 => Self::appearance(t, cx),
            1 => self.grades(t, cx),
            2 => self.folders(t, cx),
            3 => self.syncing(t, cx),
            4 => Self::spectrum(t),
            5 => Self::security(t, cx),
            6 => Self::backup(t, cx),
            _ => Self::about(t, cx),
        }
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn card(title: &str, opts: Vec<Opt>, narrow: bool, t: &BagelTheme) -> Div {
    let n = opts.len();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(ui::label(title.to_owned(), t))
        .child(
            ui::panel(t).children(opts.into_iter().enumerate().map(|(i, o)| {
                let text = div()
                    .flex_grow(1.)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(o.title))
                    .child(ui::muted(o.about, t));
                ui::row(t, i + 1 == n)
                    .when(narrow || o.stack, |r| r.flex_col().items_start())
                    .py(px(10.))
                    .child(text)
                    .child(
                        div()
                            .flex_none()
                            .when(o.stack, gpui_kit::Styled::w_full)
                            .child(o.control),
                    )
            })),
        )
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shell::remember_pane(self.pane, cx);
        let narrow = window.viewport_size().width < px(1000.);
        let t = ui::theme(cx);
        let q = self.search.read(cx).value().trim().to_lowercase();
        let panes = div()
            .w(px(190.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().pb(px(8.)).child(Input::new(&self.search)))
            .children(PANES.iter().enumerate().map(|(i, (name, icon))| {
                let on = i == self.pane && q.is_empty();
                div()
                    .id(("pane", i))
                    .map(|d| ui::press(d, *name, &t))
                    .min_h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.subtle).font_weight(FontWeight::SEMIBOLD))
                    .hover(|d| d.bg(t.subtle))
                    .child(ui::ui_icon(icon, 15., t.faint))
                    .child(SharedString::from(*name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pane = i;
                        this.problem = None;
                        this.sync.leave(window, cx);
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }))
            }));
        let mut cards = Vec::new();
        if q.is_empty() {
            let opts = self.options(self.pane, &t, cx);
            cards.push(card(PANES[self.pane].0, opts, narrow, &t));
        } else {
            for (i, (name, _)) in PANES.iter().enumerate() {
                let hits: Vec<Opt> = self
                    .options(i, &t, cx)
                    .into_iter()
                    .filter(|o| {
                        name.to_lowercase().contains(&q)
                            || o.title.to_lowercase().contains(&q)
                            || o.about.to_lowercase().contains(&q)
                    })
                    .collect();
                if !hits.is_empty() {
                    cards.push(card(name, hits, narrow, &t));
                }
            }
            if cards.is_empty() {
                cards.push(ui::muted(
                    format!("No setting matches \u{201c}{q}\u{201d}."),
                    &t,
                ));
            }
        }
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let body = div()
            .flex_grow(1.)
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("settings-err", p, self.original, &t, toggle))
            })
            .children(cards);
        let sheet = self.safety_sheet(&t, cx);
        div()
            .size_full()
            .relative()
            .child(
                main_column()
                    .id("settings")
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(
                        div()
                            .flex()
                            .when(narrow, gpui_kit::Styled::flex_col)
                            .gap(px(16.))
                            .items_start()
                            .child(panes)
                            .child(body),
                    ),
            )
            .children(sheet)
    }
}
