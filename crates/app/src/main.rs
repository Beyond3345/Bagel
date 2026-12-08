//! Bagel, Phase 0: one themed window holding the spikes (Traditional Chinese input, the
//! Spectrum link, the fingerprint prompt). Not the app's real screens.

use bagel_core::spectrum;
use gpui_kit::component::TitleBar;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, AppContext as _, Bounds, ClickEvent, Context, Div, Entity, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, div, point, px, size,
};
use spectrum_theme::{ColourStyle, SpectrumTheme, ThemeMode};

mod fingerprint;

const TITLE_BAR_HEIGHT: f32 = 40.;

struct BagelView {
    input: Entity<InputState>,
    status: SharedString,
}

impl BagelView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type 功課 or 期末考試 here"));
        Self {
            input,
            status: "Ready.".into(),
        }
    }

    fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = text.into();
        tracing::info!(status = %self.status, "spike");
        cx.notify();
    }

    fn open_in_spectrum(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = spectrum::data_dir().map(|d| d.join("registry.json")) else {
            self.set_status("Spectrum's data folder could not be found.", cx);
            return;
        };
        let projects = match spectrum::read_registry(&file) {
            Ok(r) => r.projects,
            Err(e) => {
                self.set_status(format!("{e} ({})", e.original()), cx);
                return;
            }
        };
        let Some(first) = projects.iter().find(|p| !p.archived && p.path.is_dir()) else {
            let text = format!(
                "Spectrum lists {} projects; none is a folder here.",
                projects.len()
            );
            self.set_status(text, cx);
            return;
        };
        let (name, path, count) = (first.name.clone(), first.path.clone(), projects.len());
        let task = cx
            .background_executor()
            .spawn(async move { spectrum::open_folder(&path) });
        cx.spawn(async move |this, cx| {
            let text = match task.await {
                Ok(()) => {
                    format!("Spectrum lists {count} projects. Opened \u{201c}{name}\u{201d}.")
                }
                Err(e) => format!("{e} ({})", e.original()),
            };
            this.update(cx, |this, cx| this.set_status(text, cx)).ok();
        })
        .detach();
    }

    fn ask_fingerprint(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.set_status("Waiting for the system prompt…", cx);
        let task = cx
            .background_executor()
            .spawn(async { fingerprint::ask("unlock Bagel (Phase 0 test)") });
        cx.spawn(async move |this, cx| {
            let text = task.await;
            this.update(cx, |this, cx| this.set_status(text, cx)).ok();
        })
        .detach();
    }

    fn title_bar(theme: &SpectrumTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = non_drag(div().id("palette"))
            .w(px(340.))
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.bg_panel)
            .text_size(px(12.))
            .text_color(theme.text_tertiary)
            .cursor_pointer()
            .hover(|s| s.border_color(theme.border_strong))
            .child("⌕  Search or run a command")
            .child("⌘K")
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_status("Palette field clicked. The palette itself is Phase 1.", cx);
            }));
        let row = div()
            .w(px(0.))
            .flex_grow(1.)
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ghost_button("home", "⌂  Home", theme).on_click(cx.listener(
                |this, _, _, cx| {
                    this.set_status("Home clicked (the window did not move).", cx);
                },
            )))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text_secondary)
                    .child("Today"),
            )
            .child(div().flex_grow(1.))
            .child(palette)
            .child(div().flex_grow(1.))
            .child(
                ghost_button("sidebar", "▥", theme).on_click(cx.listener(|this, _, _, cx| {
                    this.set_status("Sidebar toggle clicked.", cx);
                })),
            )
            .child(div().w(px(4.)));
        TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(theme.bg_app)
            .border_color(theme.border)
            .child(row)
    }
}

/// Title-bar controls are non-drag regions: blocking the mouse keeps the bar's drag area out of
/// the hit test (the Windows caption test), and preventing default stops the bar's window move.
fn non_drag(el: Stateful<Div>) -> Stateful<Div> {
    el.occlude()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

/// Plain button, bordered on hover: never filled, never a gradient.
fn ghost_button(id: &'static str, label: &'static str, theme: &SpectrumTheme) -> Stateful<Div> {
    non_drag(div().id(id))
        .h(px(26.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(10.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .text_size(px(13.))
        .text_color(theme.text)
        .cursor_pointer()
        .hover(|s| s.border_color(theme.border).bg(theme.bg_hover))
        .child(label)
}

fn bordered_button(id: &'static str, label: &'static str, theme: &SpectrumTheme) -> Stateful<Div> {
    ghost_button(id, label, theme).border_color(theme.border)
}

impl Render for BagelView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<SpectrumTheme>().clone();
        let buttons = div()
            .flex()
            .gap(px(8.))
            .child(
                bordered_button("open-spectrum", "Open a project in Spectrum", &theme)
                    .on_click(cx.listener(Self::open_in_spectrum)),
            )
            .child(
                bordered_button("fingerprint", fingerprint::BUTTON_LABEL, &theme)
                    .on_click(cx.listener(Self::ask_fingerprint)),
            );
        let card = div()
            .w(px(520.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.bg_panel)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Phase 0 spikes"),
            )
            .child(
                div()
                    .text_color(theme.text_secondary)
                    .child("Traditional Chinese input"),
            )
            .child(Input::new(&self.input))
            .child(buttons)
            .child(
                div()
                    .id("status")
                    .text_size(px(12.))
                    .text_color(theme.text_secondary)
                    .child(self.status.clone()),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg_canvas)
            .text_color(theme.text)
            .text_size(px(14.))
            .child(Self::title_bar(&theme, cx))
            .child(
                div()
                    .flex_grow(1.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(card),
            )
    }
}

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    gpui_kit::application().run(|cx: &mut App| {
        spectrum_theme::init(cx);
        SpectrumTheme::apply(ThemeMode::System, ColourStyle::default(), cx);
        let bounds = Bounds::centered(None, size(px(1030.), px(660.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Bagel".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(13.))),
            }),
            app_owns_titlebar_drag: true,
            window_background: WindowBackgroundAppearance::Opaque,
            window_min_size: Some(size(px(860.), px(520.))),
            app_id: Some("com.beyond3345.bagel".into()),
            ..WindowOptions::default()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| BagelView::new(window, cx))
        });
        if let Err(err) = opened {
            tracing::error!(%err, "can't open the window");
            cx.quit();
        }
    });
}
