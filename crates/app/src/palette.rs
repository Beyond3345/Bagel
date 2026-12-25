//! The command palette (render 12): commands and records in one list, each labelled with its
//! area. A scrim covers the window and swallows clicks while it is open.

use std::path::PathBuf;

use bagel_core::{courses, cv, library, links, search};
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, hsla, px,
};

use crate::shell::{CvAt, Route, Start, db};
use crate::ui;

/// What choosing a result does.
#[derive(Clone, Debug)]
pub enum Act {
    Go(Route),
    /// Open a linked folder or file: in Spectrum when `true`, else with the system's app.
    Open(PathBuf, bool),
    /// Go there and open a form, or start something.
    Start(Route, Start),
    /// Settings, at a section.
    Settings(&'static str),
    LockNow,
    SyncNow,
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

/// Records looked up for a query, then shown of them.
const HITS: usize = 40;
const SHOWN: usize = 12;

/// How well a title answers a lowercase query: 0 starts with it, 1 has every word, 2 neither (the
/// match is in the notes or another field).
fn rank(title: &str, q: &str) -> u8 {
    let title = title.to_lowercase();
    if title.starts_with(q) {
        0
    } else if q.split_whitespace().all(|w| title.contains(w)) {
        1
    } else {
        2
    }
}

pub struct Palette {
    input: Entity<InputState>,
    /// The courses and projects "Add assessment" can add to: the open one, else the term's.
    courses: Vec<(i64, String)>,
    /// `courses` is the one open on screen, so adding to it shows before anything is typed.
    here: bool,
    items: Vec<Item>,
    selected: usize,
    scroll: ScrollHandle,
    /// The card's: Tab stays inside it.
    trap: FocusHandle,
    _sub: Subscription,
}

impl Palette {
    pub fn new(
        courses: Vec<(i64, String)>,
        here: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            courses,
            here,
            items: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            trap: cx.focus_handle(),
            _sub: sub,
        };
        me.refresh(cx);
        me
    }

    fn commands(&self, typed: bool) -> Vec<Item> {
        let fixed = [
            ("home", "Go to Today", Act::Go(Route::Today)),
            ("courses", "Go to Courses", Act::Go(Route::Courses)),
            ("flag", "Go to Projects", Act::Go(Route::Projects)),
            ("library", "Go to Library", Act::Go(Route::Library(None))),
            ("chd", "Go to References", Act::Go(Route::References)),
            ("award", "Go to CV", Act::Go(Route::Cv(CvAt::Records))),
            (
                "award",
                "Go to Applications",
                Act::Go(Route::Cv(CvAt::Applications)),
            ),
            (
                "mail",
                "Go to Reference letters",
                Act::Go(Route::Cv(CvAt::Letters(None))),
            ),
            (
                "plus",
                "Add course",
                Act::Start(Route::Courses, Start::NewCourse),
            ),
            (
                "cal",
                "Import timetable",
                Act::Start(Route::Courses, Start::ImportTimetable),
            ),
            ("sync", "Sync now", Act::SyncNow),
            (
                "sync",
                "Back up now",
                Act::Start(Route::Settings, Start::BackUp),
            ),
            ("lock", "Lock now", Act::LockNow),
            ("panel", "Show or hide the sidebar", Act::ToggleSidebar),
            ("sliders", "Open Settings", Act::Go(Route::Settings)),
        ];
        let command = |icon: &str, title: String, act| Item {
            icon: crate::assets::ui_icon(icon),
            title,
            area: "Command".into(),
            act,
        };
        let mut all = Vec::new();
        if typed || self.here {
            all.extend(self.courses.iter().map(|(id, code)| {
                let act = Act::Start(Route::Course(*id), Start::NewAssessment);
                command("plus", format!("Add assessment to {code}"), act)
            }));
        }
        all.extend(fixed.map(|(icon, title, act)| command(icon, title.into(), act)));
        // each section is for a search; before that, "Open Settings" is enough
        if typed {
            all.extend(crate::screens::settings::PANES.map(|(pane, icon)| {
                command(icon, format!("Settings: {pane}"), Act::Settings(pane))
            }));
        }
        all
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let q = self.input.read(cx).value().trim().to_lowercase();
        let mut items: Vec<Item> = Vec::new();
        let conn = db(cx);
        for hit in search::search(&conn, &q)
            .unwrap_or_default()
            .into_iter()
            .take(HITS)
        {
            let item = match hit.area.as_str() {
                "course" => courses::course(&conn, hit.row_id).ok().map(|c| Item {
                    icon: crate::assets::course_icon(c.icon.as_deref().unwrap_or("book")),
                    title: if c.is_project() {
                        c.name.clone()
                    } else {
                        format!("{} {}", c.code, c.name)
                    },
                    area: if c.is_project() {
                        ui::project_word(&c.kind).into()
                    } else {
                        "Course".into()
                    },
                    act: Act::Go(Route::Course(c.id)),
                }),
                "assessment" => courses::assessment(&conn, hit.row_id).ok().map(|a| {
                    let code = courses::course(&conn, a.course_id)
                        .map_or_default(|c| c.short().to_owned());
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
                area => cv_item(&conn, area, hit.row_id, &mut items),
            };
            items.extend(item);
        }
        // a match in the title comes before one in the notes, and only the best records show
        items.sort_by_key(|i| rank(&i.title, &q));
        items.truncate(SHOWN);
        let commands = self.commands(!q.is_empty());
        items.extend(commands.into_iter().filter(|c| rank(&c.title, &q) < 2));
        items.sort_by_key(|i| rank(&i.title, &q));
        self.items = items;
        self.selected = 0;
        self.scroll.scroll_to_item(0);
    }

    fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        // Return on "Nothing matches" keeps the palette and what was typed
        if let Some(item) = self.items.get(i) {
            cx.emit(Chosen(Some(item.act.clone())));
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let n = self.items.len().max(1);
        match e.keystroke.key.as_str() {
            "down" => self.selected = (self.selected + 1) % n,
            "up" => self.selected = (self.selected + n - 1) % n,
            "escape" => return cx.emit(Chosen(None)),
            _ => return,
        }
        self.scroll.scroll_to_item(self.selected);
        cx.stop_propagation();
        cx.notify();
    }
}

/// A CV search hit: a record, skill, person, letter or application. An exported application
/// also adds "Open … in Spectrum" to `extra`.
fn cv_item(
    conn: &bagel_core::rusqlite::Connection,
    area: &str,
    id: i64,
    extra: &mut Vec<Item>,
) -> Option<Item> {
    match area {
        "cv_entry" => cv::entry(conn, id).ok().map(|e| Item {
            icon: crate::assets::course_icon("briefcase"),
            title: e.title,
            area: format!("CV record{}", e.place.map_or_default(|p| format!(" · {p}"))),
            act: Act::Go(Route::Cv(CvAt::Record(e.id))),
        }),
        "cv_skill" => conn
            .query_row(
                "SELECT k.name, s.id, s.title FROM cv_skills k JOIN cv_sections s ON s.id = k.section_id
                 WHERE k.id = ?1",
                [id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)),
            )
            .ok()
            .map(|(name, section, title)| Item {
                icon: crate::assets::ui_icon("award"),
                title: name,
                area: format!("CV · {title}"),
                act: Act::Go(Route::Cv(CvAt::Section(section))),
            }),
        "person" => cv::person(conn, id).ok().map(|p| Item {
            icon: crate::assets::ui_icon("user"),
            title: p.name,
            area: "Person".into(),
            act: Act::Go(Route::Cv(CvAt::People(Some(p.id)))),
        }),
        "letter" => cv::letter(conn, id).ok().map(|l| Item {
            icon: crate::assets::ui_icon("mail"),
            title: format!("Letter from {}", l.referee),
            area: format!("Reference letter · {}", l.status.replace('_', " ")),
            act: Act::Go(Route::Cv(CvAt::Letters(Some(l.id)))),
        }),
        "application" => cv::application(conn, id).ok().map(|a| {
            // its Spectrum folder, once exported, opens straight from here
            if let Ok(Some(folder)) = cv::application_folder(conn, a.id) {
                extra.push(Item {
                    icon: crate::assets::ui_icon("spectrum"),
                    title: format!("Open {} in Spectrum", a.title),
                    area: "Application".into(),
                    act: Act::Open(folder, true),
                });
            }
            Item {
                icon: crate::assets::ui_icon("award"),
                title: a.title,
                area: format!("Application · {}", a.status),
                act: Act::Go(Route::Application(a.id)),
            }
        }),
        _ => None,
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
        // the rows sit right inside the scrolling part, which can then bring the chosen one into view
        let list = div()
            .id("results")
            .max_h(px(360.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(self.items.iter().enumerate().map(|(i, item)| {
                let on = i == self.selected;
                let name = format!("{}, {}", item.title, item.area);
                div()
                    .id(("result", i))
                    .role(Role::ListBoxOption)
                    .aria_label(name)
                    .aria_selected(on)
                    .flex_none()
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
            .child(list)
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
                    // a click beside the field: typing still goes to it
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.input.update(cx, |s, cx| s.focus(window, cx));
                    }))
                    .child(card)
                    .focus_trap("palette-card", &self.trap),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn title_matches_come_first() {
        assert_eq!(rank("Quiz 2", "quiz"), 0);
        assert_eq!(rank("COMP1010 Quiz 2", "quiz comp"), 1);
        assert_eq!(rank("Essay", "quiz"), 2);
        assert_eq!(rank("Add course", "course add"), 1);
        // nothing typed: every command shows, in its own order
        assert_eq!(rank("Go to Today", ""), 0);
    }
}
