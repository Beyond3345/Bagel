//! Settings (render 11): panes on the left, one card of options on the right, and a search that
//! matches options across every pane. Each option carries one sentence saying what it does.

mod about;
mod averages;
mod backup;
mod bands;
mod folders;
mod grades;
mod removed;
mod safety;
mod syncing;

use bagel_core::grades::{Band, Scale};
use bagel_core::{backup as copies, settings, sync};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use super::files::registry;
use super::{cv, main_column};
use crate::form::Unsaved;
use crate::hand_browser;
use crate::shell::{Nav, Page, Route, db};
use crate::theme::{self, Appearance, BagelTheme, ColourStyle};
use crate::ui::{self, Problem};
pub use grades::{grade_changes, scale_question};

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

/// The Files and Backup panes' places in `PANES` and `options`.
const FILES: usize = 2;
const BACKUP: usize = 6;

/// In bytes.
#[derive(Default)]
struct Sizes {
    data: Option<i64>,
    /// How many copies, and all of them together.
    backups: Option<(usize, i64)>,
    sync: Option<i64>,
}

pub struct SettingsPage {
    pane: usize,
    search: Entity<InputState>,
    /// Each band with its name, lowest-percentage and points fields.
    bands: Vec<(Band, [Entity<InputState>; 3])>,
    /// The same fields for a grade to add.
    new_band: [Entity<InputState>; 3],
    /// A grade to remove that is some course's final grade: asking first.
    band_gone: Option<String>,
    /// Credits and average from before Bagel, and what those fields showed at first.
    before: [Entity<InputState>; 2],
    before_was: Vec<String>,
    /// A grading system picked but not yet confirmed.
    scale_pending: Option<Scale>,
    /// Subfolder names picked but not yet confirmed: 1 is Chinese.
    /// The course subfolders chosen, before they are made; and the ones typed.
    subs_pending: Option<Vec<String>>,
    own_subs: Option<Entity<InputState>>,
    safety: safety::Safety,
    sync: syncing::SyncFields,
    /// A University folder chosen while the old one still exists: asking whether it moved.
    new_base: Option<folders::NewBase>,
    problem: Option<Problem>,
    /// How much space things take, read when the page opened.
    sizes: Sizes,
    /// A backup asked for here is being made.
    working: bool,
    original: bool,
    /// Asks before a grade band Bagel refused is left behind.
    unsaved: Unsaved,
    subs: Vec<Subscription>,
}

impl EventEmitter<Nav> for SettingsPage {}

impl Page for SettingsPage {}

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
                    if arrived != std::mem::replace(&mut seen, arrived) {
                        this.bring_bands(window, cx);
                    }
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
            new_band: ["Grade", "From %", "Points"]
                .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph))),
            band_gone: None,
            before: ["Credits", "Average"]
                .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph))),
            before_was: Vec::new(),
            scale_pending: None,
            subs_pending: None,
            own_subs: None,
            safety: safety::Safety::default(),
            sync,
            new_base: None,
            problem: None,
            sizes: Sizes::default(),
            working: false,
            original: false,
            unsaved: Unsaved::default(),
            subs,
        };
        me.load_bands(window, cx);
        me.load_before(window, cx);
        Self::measure(cx);
        cv::guard(cx, Self::leaving);
        me
    }

    /// Reads the sizes in the background: a cloud folder can be slow.
    fn measure(cx: &mut Context<Self>) {
        let conn = db(cx);
        let dir = safety::dir(cx);
        let folders = copies::folders(Some(&conn), &dir);
        let sync = sync::state_folder(&conn).ok().flatten();
        let read = cx.background_spawn(async move {
            let bytes = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
            let (n, all) = copies::space(&folders);
            Sizes {
                data: std::fs::metadata(dir.join(bagel_core::db::FILE))
                    .ok()
                    .map(|m| bytes(m.len())),
                backups: Some((n, bytes(all))),
                sync: sync.map(|f| bytes(sync::vault::space(&sync::vault::root(f.as_ref())))),
            }
        });
        cx.spawn(async move |this, cx| {
            let sizes = read.await;
            this.update(cx, |this, cx| {
                this.sizes = sizes;
                cx.notify();
            })
            .ok();
        })
        .detach();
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
                format!(
                    "Found {} in Spectrum's list. Linked folders open there.",
                    super::count(projects, "project")
                )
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

    /// Security: what a university page leaves in the hand-in window, which only macOS has.
    fn sign_ins(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        opt(
            "Hand-in sign-ins",
            "The hand-in window keeps you signed in to your university's pages. Forget them on a shared computer.",
            ui::ghost("forget-sign-ins", None, "Forget sign-ins", t).on_click(cx.listener(
                |this, _, _, cx| {
                    let r = if hand_browser::is_open() {
                        Err(bagel_core::Error::Rule(
                            "Close the hand-in window first, then forget the sign-ins.".into(),
                        ))
                    } else {
                        hand_browser::forget_sign_ins();
                        cx.emit(Nav::Say(
                            "Sign-ins forgotten. The next hand-in page asks again.".into(),
                        ));
                        Ok(())
                    };
                    this.problem = r.err().map(Into::into);
                    cx.notify();
                },
            )),
        )
    }

    /// Opened from the first-run questions, to restore or join: the way back to them.
    fn unfinished(t: &BagelTheme, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(t.subtle)
            .child(ui::ui_icon("info", 15., t.mute))
            .child(div().flex_1().min_w(px(220.)).child(ui::muted(
                "Bagel isn't set up yet. Restore a backup or join your other computer here, or answer the setup questions.",
                t,
            )))
            .child(
                ui::button("finish-setup", None, "Back to setup", t)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Setup)))),
            )
    }

    fn options(
        &self,
        pane: usize,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Opt> {
        match pane {
            0 => Self::appearance(t, cx),
            1 => self.grades(t, cx),
            FILES => self.folders(t, cx),
            3 => self.syncing(t, window, cx),
            4 => Self::spectrum(t),
            5 => {
                let mut opts = Self::security(t, cx);
                if cfg!(target_os = "macos") {
                    opts.push(Self::sign_ins(t, cx));
                }
                opts
            }
            BACKUP => self.backup(t, cx),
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
        // Undo and another device change these, and their fields are kept between frames
        self.bring_bands(window, cx);
        // a small window has the sections in a wrapped row above the options, not a tall list
        let narrow = window.viewport_size().width < px(1000.);
        let t = ui::theme(cx);
        let q = self.search.read(cx).value().trim().to_lowercase();
        let panes = div()
            .flex_none()
            .flex()
            .gap(px(2.))
            .when(narrow, |d| d.w_full().flex_wrap().items_center())
            .when(!narrow, |d| d.w(px(190.)).flex_col())
            .child(
                div()
                    .when(narrow, |d| d.w(px(180.)).pr(px(6.)))
                    .when(!narrow, |d| d.pb(px(8.)))
                    .child(Input::new(&self.search)),
            )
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
                    .min_h(px(28.))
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
            let opts = self.options(self.pane, &t, window, cx);
            cards.push(card(PANES[self.pane].0, opts, narrow, &t));
        } else {
            for (i, (name, _)) in PANES.iter().enumerate() {
                let hits: Vec<Opt> = self
                    .options(i, &t, window, cx)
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
            .when(narrow, gpui_kit::Styled::w_full)
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(cards);
        // outside what scrolls: the field or button it is about may be anywhere on the page
        let problem = self.problem.as_ref().map(|p| {
            let error = ui::error_box("settings-err", p, self.original, &t, toggle);
            div().flex_none().px(px(20.)).pt(px(12.)).child(error)
        });
        let sheet = self.safety_sheet(&t, cx);
        let set_up = matches!(bagel_core::study::scale(&db(cx)), Ok(Some(_)));
        let page = div().size_full().flex().flex_col().children(problem).child(
            div().flex_1().min_h_0().child(
                main_column()
                    .id("settings")
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .when(!set_up, |m| m.child(Self::unfinished(&t, cx)))
                    .child(
                        div()
                            .flex()
                            .when(narrow, gpui_kit::Styled::flex_col)
                            .gap(px(16.))
                            .items_start()
                            .child(panes)
                            .child(body),
                    ),
            ),
        );
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.unsaved.keep();
        div()
            .size_full()
            .relative()
            .child(self.unsaved.above(page, &t, Self::discard_bands, keep, cx))
            .children(sheet)
    }
}
