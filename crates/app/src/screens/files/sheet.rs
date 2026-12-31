//! The link sheet (render 10): Spectrum's projects, the likely match first, or any folder or file
//! from the system dialog (Word, Excel, a Python or CAD folder, anything). One choice then asks
//! for an optional nickname and tags; several at once are linked under their own names.
//! The same naming step edits a link. Nothing is copied; Spectrum's list is only read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bagel_core::links::{self, Link, Owner};
use bagel_core::spectrum::Project;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, hsla, px,
};

use super::{ago, read_registry, short_path};
use crate::form::{self, Unsaved};
use crate::shell::db;
use crate::ui::{self, Problem};

/// Emitted when the sheet closes; `true` when a link was made.
pub struct SheetClosed(pub bool);

/// The second step: what was chosen (or the link being edited), with its nickname and tags.
struct Naming {
    kind: String,
    path: PathBuf,
    spectrum_id: Option<String>,
    editing: Option<i64>,
    name: Entity<InputState>,
    tags: Entity<InputState>,
    _subs: [Subscription; 2],
}

pub struct LinkSheet {
    owner: Owner,
    naming: Option<Naming>,
    title: String,
    projects: Vec<Project>,
    /// "edited 2 h ago" for each project's folder, read once: drawing must not ask the disk.
    edited: HashMap<PathBuf, String>,
    /// Paths already linked somewhere, with where: "Linked to Lab report 1".
    linked: Vec<(PathBuf, String)>,
    search: Entity<InputState>,
    /// Some of several were linked: the page reads its links again however the sheet closes.
    added: bool,
    problem: Option<Problem>,
    original: bool,
    /// A tag every new link gets (the course page's Course guide, Lectures...).
    preset: Option<&'static str>,
    unsaved: Unsaved,
    _sub: Subscription,
}

impl EventEmitter<SheetClosed> for LinkSheet {}

impl LinkSheet {
    pub fn new(owner: Owner, title: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search Spectrum's projects"));
        let sub = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
        let conn = db(cx);
        let mut linked = Vec::new();
        // ponytail: the shared path only; a link relinked on this device alone isn't marked as linked
        if let Ok(mut st) = conn.prepare(
            "SELECT l.path, coalesce(a.title, p.title), l.course_id FROM links l
             LEFT JOIN assessments a ON a.id = l.assessment_id
             LEFT JOIN applications p ON p.id = l.application_id",
        ) {
            let names = bagel_core::courses::names(&conn).unwrap_or_default();
            let rows = st.query_map([], |r| {
                let course = r
                    .get::<_, Option<i64>>(2)?
                    .and_then(|c| names.get(&c).cloned());
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?.or(course),
                ))
            });
            for (stored, owner) in rows.into_iter().flatten().flatten() {
                if let Ok(p) = links::resolve(&conn, &stored) {
                    linked.push((p, owner.unwrap_or_default()));
                }
            }
        }
        let (list, problem) = match read_registry() {
            Some(Err(e)) => (Vec::new(), Some(e.into())),
            list => (list.and_then(Result::ok).unwrap_or_default(), None),
        };
        let projects: Vec<_> = list.into_iter().filter(|p| !p.archived).collect();
        // the search shows only when there is something to search
        if !projects.is_empty() {
            search.update(cx, |s, cx| s.focus(window, cx));
        }
        Self {
            owner,
            naming: None,
            title: title.to_owned(),
            edited: (projects.iter())
                .filter_map(|p| {
                    let at = std::fs::metadata(&p.path).and_then(|m| m.modified()).ok()?;
                    Some((p.path.clone(), format!("edited {}", ago(at))))
                })
                .collect(),
            projects,
            linked,
            search,
            added: false,
            problem,
            original: false,
            preset: None,
            unsaved: Unsaved::default(),
            _sub: sub,
        }
    }

    /// New links get `tag`.
    pub fn tagged(mut self, tag: Option<&'static str>) -> Self {
        self.preset = tag;
        self
    }

    /// Projects ordered by how many words of the title (or the search) they share, best first.
    fn ordered(&self, cx: &Context<Self>) -> Vec<&Project> {
        let q = self.search.read(cx).value().trim().to_lowercase();
        let words: Vec<String> = if q.is_empty() {
            self.title.to_lowercase()
        } else {
            q.clone()
        }
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_owned)
        .collect();
        let mut list: Vec<(usize, &Project)> = self
            .projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || p.path.to_string_lossy().to_lowercase().contains(&q)
            })
            .map(|p| {
                let hay = format!("{} {}", p.name, p.path.display()).to_lowercase();
                (words.iter().filter(|w| hay.contains(w.as_str())).count(), p)
            })
            .collect();
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        list.into_iter().map(|(_, p)| p).collect()
    }

    /// Opens straight on the naming step for an existing link.
    pub fn editing(mut self, l: &Link, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.name_step(
            &l.kind,
            l.path.clone(),
            l.spectrum_id.clone(),
            Some(l),
            window,
            cx,
        );
        self
    }

    /// A project or folder on a course is its notes. A document that is really a folder (a Mac
    /// shows Scrivener's as a file) links as a folder.
    fn kind_for(&self, kind: &str, path: &Path) -> String {
        match (self.owner, kind) {
            (_, "file") if path.is_dir() => "folder".into(),
            (Owner::Course(_), "spectrum" | "folder") => "notes".into(),
            (_, k) => k.into(),
        }
    }

    fn name_step(
        &mut self,
        kind: &str,
        path: PathBuf,
        spectrum_id: Option<String>,
        editing: Option<&Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = spectrum_id
            .as_deref()
            .and_then(|id| self.projects.iter().find(|p| p.id == id))
            .map_or_else(
                || {
                    path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                },
                |p| p.name.clone(),
            );
        let name =
            cx.new(|cx| InputState::new(window, cx).placeholder(format!("Shown as {shown}")));
        let tags = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. python, data"));
        if let (None, Some(tag)) = (editing, self.preset) {
            tags.update(cx, |s, cx| s.set_value(tag, window, cx));
        }
        if let Some(l) = editing {
            let (label, joined) = (l.label.clone().unwrap_or_default(), l.tags.join(", "));
            name.update(cx, |s, cx| s.set_value(label, window, cx));
            tags.update(cx, |s, cx| s.set_value(joined, window, cx));
        }
        let enter = |this: &mut Self, _, e: &InputEvent, cx: &mut Context<Self>| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.save(cx);
            }
        };
        let subs = [cx.subscribe(&name, enter), cx.subscribe(&tags, enter)];
        name.update(cx, |s, cx| s.focus(window, cx));
        self.unsaved = Unsaved::opened(form::values(&[name.clone(), tags.clone()], cx));
        self.problem = None;
        self.naming = Some(Naming {
            kind: kind.into(),
            path,
            spectrum_id,
            editing: editing.map(|l| l.id),
            name,
            tags,
            _subs: subs,
        });
        cx.notify();
    }

    /// Whether the naming step has something typed; then it asks about it.
    pub fn asks(&mut self, cx: &mut Context<Self>) -> bool {
        let now = (self.naming.as_ref())
            .map_or_default(|n| form::values(&[n.name.clone(), n.tags.clone()], cx));
        cx.notify();
        self.naming.is_some() && !self.unsaved.may_close(&now)
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.asks(cx) {
            self.close(window, cx);
        }
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SheetClosed(self.added));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(n) = &self.naming else { return };
        let now = form::values(&[n.name.clone(), n.tags.clone()], cx);
        let conn = db(cx);
        let set = |id, v: &[String]| {
            links::set_label(&conn, id, Some(&v[0]), &links::split_tags(Some(&v[1])))
        };
        let done = match n.editing {
            Some(id) => links::link(&conn, id).and_then(|l| {
                let fresh = vec![l.label.unwrap_or_default(), l.tags.join(", ")];
                set(id, &self.unsaved.over(&now, fresh))
            }),
            None => links::add_link(
                &conn,
                self.owner,
                &n.kind,
                &n.path,
                n.spectrum_id.as_deref(),
            )
            .and_then(|id| set(id, &now)),
        };
        match done {
            Ok(()) => cx.emit(SheetClosed(true)),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// Several files or folders at once: each is linked under its own name, no naming step.
    fn link_all(&mut self, kind: &str, paths: &[PathBuf], cx: &mut Context<Self>) {
        let conn = db(cx);
        let had = links::links(&conn, self.owner).unwrap_or_default();
        let mut failed = Vec::new();
        for p in paths {
            // linked before, perhaps by the first try of this: that is what was asked for
            if had.iter().any(|l| links::same_place(&l.path, p)) {
                continue;
            }
            let done = links::add_link(&conn, self.owner, &self.kind_for(kind, p), p, None)
                .and_then(|id| {
                    self.added = true;
                    match self.preset {
                        Some(tag) => links::set_label(&conn, id, None, &[tag.to_owned()]),
                        None => Ok(()),
                    }
                });
            if let Err(e) = done {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                failed.push(format!("{name}: {e}"));
            }
        }
        if failed.is_empty() {
            cx.emit(SheetClosed(true));
        } else {
            if self.added {
                failed.push("The others are linked.".into());
            }
            self.problem = Some(bagel_core::Error::Rule(failed.join(" ")).into());
            cx.notify();
        }
    }

    fn choose(files: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories: !files,
            multiple: true,
            prompt: Some("Link".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let kind = if files { "file" } else { "folder" };
                match paths.as_slice() {
                    [] => {}
                    [one] => {
                        let kind = this.kind_for(kind, one);
                        this.name_step(&kind, one.clone(), None, None, window, cx);
                    }
                    many => this.link_all(kind, many, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn naming_body(n: &Naming, t: &crate::theme::BagelTheme) -> gpui_kit::Div {
        let (glyph, hue) = super::glyph(&n.kind, &n.path);
        let (k, fill) = t.hue(hue);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                ui::row(t, true)
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(fill)
                            .child(ui::ui_icon(glyph, 14., k)),
                    )
                    .child(ui::title_detail(
                        n.path
                            .file_name()
                            .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
                        short_path(&n.path),
                        t,
                    )),
            )
            .child(ui::field("Nickname (optional)", Input::new(&n.name), t))
            .child(ui::field(
                "Tags, separated by commas",
                Input::new(&n.tags),
                t,
            ))
    }
}

impl Render for LinkSheet {
    #[allow(clippy::too_many_lines)] // the sheet's two steps, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let rows: Vec<_> = self
            .ordered(cx)
            .into_iter()
            .take(40)
            .enumerate()
            .map(|(i, p)| {
                let edited = (self.edited.get(&p.path)).map_or("folder not found", String::as_str);
                let elsewhere = self
                    .linked
                    .iter()
                    .find(|(lp, _)| *lp == p.path)
                    .map(|(_, w)| w.clone());
                let (path, id) = (p.path.clone(), p.id.clone());
                let (k, fill) = t.hue(crate::theme::Hue::Orange);
                ui::row(&t, false)
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(fill)
                            .child(ui::ui_icon("spectrum", 14., k)),
                    )
                    .child(ui::title_detail(
                        p.name.clone(),
                        format!("{} · {edited}", short_path(&p.path)),
                        &t,
                    ))
                    .when_some(elsewhere, |r, w| {
                        r.child(ui::tag(format!("Linked to {w}"), None, &t).max_w(px(160.)))
                    })
                    .child(
                        ui::button(("link", i), None, "Link", &t).on_click(cx.listener(
                            move |this, _, window, cx| {
                                let kind = this.kind_for("spectrum", &path);
                                this.name_step(
                                    &kind,
                                    path.clone(),
                                    Some(id.clone()),
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
            })
            .collect();
        let count = self.projects.len();
        let heading = match &self.naming {
            Some(Naming {
                editing: Some(_), ..
            }) => "Rename link".to_owned(),
            Some(_) => "Name this link".to_owned(),
            None => format!("Link to \u{201c}{}\u{201d}", self.title),
        };
        let card = ui::panel(&t)
            .w(px(560.))
            .max_h(px(480.))
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(div().flex_grow(1.).min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(heading))
                    .child(ui::ghost("cancel", None, "Cancel", &t).on_click(cx.listener(|this, _, w, cx| this.close(w, cx)))),
            )
            .when_some(self.naming.as_ref(), |c, n| {
                let editing = n.editing.is_some();
                c.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .px(px(16.))
                        .py(px(14.))
                        .child(Self::naming_body(n, &t))
                        .children(self.unsaved.question(&t, Self::close, |this, _, _| this.unsaved.keep(), cx))
                        .when_some(self.problem.as_ref(), |c, p| c.child(ui::error_box("sheet-err", p, self.original, &t, toggle.clone())))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .when(!editing, |d| {
                                    d.child(ui::ghost("back", None, "Back", &t).on_click(cx.listener(|this, _, _, cx| {
                                        this.naming = None;
                                        this.problem = None;
                                        cx.notify();
                                    })))
                                })
                                .child(ui::button("save", Some("link"), if editing { "Save" } else { "Link" }, &t).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
                        ),
                )
            })
            .when(self.naming.is_none(), |c| c.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(14.))
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(ui::button("choose-folder", Some("folder"), "Choose folder", &t).on_click(cx.listener(|_, _, window, cx| Self::choose(false, window, cx))))
                            .child(ui::button("choose-file", Some("file"), "Choose file", &t).on_click(cx.listener(|_, _, window, cx| Self::choose(true, window, cx)))),
                    )
                    .when(count > 0, |c| {
                        c.child(Input::new(&self.search))
                            .child(ui::panel(&t).id("projects").max_h(px(260.)).overflow_y_scroll().children(rows))
                    })
                    .when_some(self.problem.as_ref(), |c, p| c.child(ui::error_box("sheet-err", p, self.original, &t, toggle.clone())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(ui::ui_icon("info", 13., t.faint))
                            .child(ui::muted(
                                if count > 0 {
                                    format!("{} read from Spectrum's list. Bagel never changes that list.", crate::screens::count(count, "project"))
                                } else {
                                    "Link any folder or file: a Word report, a spreadsheet, a Python or CAD folder.".into()
                                },
                                &t,
                            )),
                    ),
            ));
        form::on_escape(div(), Self::escape, cx)
            .id("sheet-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .justify_center()
            .pt(px(60.))
            .child(ui::sheet_card("sheet-card", window, cx).child(card))
    }
}
