//! The command palette (render 12): commands and records in one list, each labelled with its
//! area. A scrim covers the window and swallows clicks while it is open.

use std::path::PathBuf;

use bagel_core::{courses, library, links, search};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, hsla, px,
};

use crate::shell::{Route, db};
use crate::ui;

/// What choosing a result does.
#[derive(Clone, Debug)]
pub enum Act {
    Go(Route),
    /// Open a linked folder or file: in Spectrum when `true`, else with the system's app.
    Open(PathBuf, bool),
    ToggleSidebar,
}

/// Emitted to the shell: `Some` runs the act, `None` just closes.
pub struct Chosen(pub Option<Act>);

impl EventEmitter<Chosen> for Palette {}

struct Item {
    icon: SharedString,
    title: String,
    area: String,
    act: Act,
}

pub struct Palette {
    input: Entity<InputState>,
    items: Vec<Item>,
    selected: usize,
    _sub: Subscription,
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search or run a command"));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&input, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.choose(this.selected, cx),
            InputEvent::Change => {
                this.refresh(cx);
                cx.notify();
            }
            _ => {}
        });
        let mut me = Self {
            input,
            items: Vec::new(),
            selected: 0,
            _sub: sub,
        };
        me.refresh(cx);
        me
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let q = self.input.read(cx).value().trim().to_lowercase();
        let commands = [
            ("home", "Go to Today", Act::Go(Route::Today)),
            ("courses", "Go to Courses", Act::Go(Route::Courses)),
            ("library", "Go to Library", Act::Go(Route::Library(None))),
            ("chd", "Go to References", Act::Go(Route::References)),
            ("plus", "Add assessment", Act::Go(Route::Courses)),
            ("plus", "Add course", Act::Go(Route::Courses)),
            ("panel", "Show or hide the sidebar", Act::ToggleSidebar),
            ("sliders", "Open Settings", Act::Go(Route::Settings)),
        ];
        let mut items: Vec<Item> = Vec::new();
        let conn = db(cx);
        for hit in search::search(&conn, &q)
            .unwrap_or_default()
            .into_iter()
            .take(12)
        {
            let item = match hit.area.as_str() {
                "course" => courses::course(&conn, hit.row_id).ok().map(|c| Item {
                    icon: crate::assets::course_icon(c.icon.as_deref().unwrap_or("book")),
                    title: format!("{} {}", c.code, c.name),
                    area: "Course".into(),
                    act: Act::Go(Route::Course(c.id)),
                }),
                "assessment" => courses::assessment(&conn, hit.row_id).ok().map(|a| {
                    let code = courses::course(&conn, a.course_id)
                        .map(|c| c.code)
                        .unwrap_or_default();
                    Item {
                        icon: crate::assets::course_icon(ui::kind_icon(&a.kind)),
                        title: a.title,
                        area: format!("Assessment · {code}"),
                        act: Act::Go(Route::Assessment(a.id)),
                    }
                }),
                "library" => library::item(&conn, hit.row_id).ok().map(|i| Item {
                    icon: crate::assets::ui_icon("library"),
                    title: i.title,
                    area: format!("Library · {}", i.kind.replace('_', " ")),
                    act: Act::Go(Route::Library(Some(i.id))),
                }),
                "link" => links::link(&conn, hit.row_id).ok().map(|l| {
                    let spectrum = l.kind == "spectrum" || l.spectrum_id.is_some();
                    let (glyph, _) = crate::screens::files::glyph(&l.kind, &l.path);
                    let tags = if l.tags.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", l.tags.join(", "))
                    };
                    Item {
                        icon: crate::assets::ui_icon(glyph),
                        title: format!(
                            "Open {}{}",
                            crate::screens::files::link_name(&l),
                            if spectrum { " in Spectrum" } else { "" }
                        ),
                        area: format!("Linked{tags}"),
                        act: Act::Open(l.path, spectrum),
                    }
                }),
                _ => None,
            };
            items.extend(item);
        }
        items.extend(
            commands
                .into_iter()
                .filter(|(_, title, _)| q.is_empty() || title.to_lowercase().contains(&q))
                .map(|(icon, title, act)| Item {
                    icon: crate::assets::ui_icon(icon),
                    title: title.into(),
                    area: "Command".into(),
                    act,
                }),
        );
        self.items = items;
        self.selected = 0;
    }

    fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        cx.emit(Chosen(self.items.get(i).map(|item| item.act.clone())));
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.items.len().max(1);
        match e.keystroke.key.as_str() {
            "down" => self.selected = (self.selected + 1) % n,
            "up" => self.selected = (self.selected + n - 1) % n,
            "escape" => return cx.emit(Chosen(None)),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let n = self.items.len();
        let list = div()
            .flex()
            .flex_col()
            .children(self.items.iter().enumerate().map(|(i, item)| {
                let on = i == self.selected;
                div()
                    .id(("result", i))
                    .px(px(12.))
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .when(on, |s| s.bg(t.subtle))
                    .when(i + 1 < n, |s| s.border_b_1().border_color(t.line))
                    .child(ui::icon(item.icon.clone(), 15., t.mute))
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(item.title.clone()),
                    )
                    .child(ui::muted(item.area.clone(), &t))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(i, cx)))
            }));
        let card = ui::panel(&t)
            .w(px(560.))
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(ui::ui_icon("search", 15., t.faint))
                    .child(
                        div()
                            .flex_grow(1.)
                            .child(Input::new(&self.input).appearance(false)),
                    )
                    .child(ui::muted("Esc to close", &t)),
            )
            .child(
                div()
                    .id("results")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .when(n == 0, |c| {
                c.child(div().p(px(12.)).child(ui::muted(
                    "Nothing matches. Try part of a title or a course code.",
                    &t,
                )))
            });
        div()
            .id("palette-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .justify_center()
            .pt(px(70.))
            .capture_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Chosen(None))))
            .child(
                div()
                    .id("palette-card")
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(card),
            )
    }
}
