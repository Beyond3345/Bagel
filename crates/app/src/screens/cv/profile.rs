//! "Profile and contact lines": one form for the letterhead (name in two scripts, headline,
//! summary, photo) and the contact lines, each with its kind so a style picks the icon.

use bagel_core::cv::{self, CONTACT_KINDS, Contact, Profile};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement as _, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, px,
};

use super::confirm::second_click;
use super::leave::Values;
use super::{CvPage, Part, fill, fill_area, uid};
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

const KIND_GLYPH: [&str; 3] = ["mail", "phone", "link"];

/// The letterhead a form's values describe.
fn letterhead(v: &Values) -> Profile {
    let [name, alt, headline, _, _, _, summary, _] = &v.text;
    Profile {
        name: name.clone(),
        name_alt: Some(alt.clone()),
        headline: Some(headline.clone()),
        summary: Some(summary.clone()),
        has_photo: false, // changes only through `set_photo`
    }
}

/// The contact line in the add row; `id` is the one being edited.
fn contact(id: Option<i64>, v: &Values) -> Contact {
    Contact {
        id: id.unwrap_or_default(),
        kind: CONTACT_KINDS[v.pick].into(),
        label: v.text[3].clone(),
        url: Some(v.text[4].clone()).filter(|u| !u.is_empty()),
    }
}

impl CvPage {
    pub(super) fn fill_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.profile.clone().unwrap_or_default();
        let [name, alt, headline, ..] = &self.fields;
        fill(
            name,
            p.name,
            "Your name as it prints, for example Chan Tai Man",
            window,
            cx,
        );
        fill(
            alt,
            p.name_alt.unwrap_or_default(),
            "In a second script, for example 陳大文",
            window,
            cx,
        );
        fill(
            headline,
            p.headline.unwrap_or_default(),
            "Headline, for example Civil Engineering",
            window,
            cx,
        );
        fill_area(
            &self.areas[0],
            p.summary.unwrap_or_default(),
            "A short summary, two or three sentences",
            window,
            cx,
        );
        self.fill_contact(None, window, cx);
    }

    /// The row that adds a contact line, blank or with the line being edited.
    pub(super) fn fill_contact(
        &mut self,
        line: Option<&Contact>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [_, _, _, label, url, _] = &self.fields;
        fill(
            label,
            line.map_or_default(|c| c.label.clone()),
            "What it shows, for example taiman@example.com",
            window,
            cx,
        );
        fill(
            url,
            line.and_then(|c| c.url.clone()).unwrap_or_default(),
            "Where it points (optional)",
            window,
            cx,
        );
        self.pick = line
            .and_then(|c| CONTACT_KINDS.iter().position(|k| *k == c.kind))
            .unwrap_or(0);
        self.editing = line.map(|c| c.id);
        self.mark(Part::Row, cx);
        cx.notify();
    }

    pub(super) fn write_profile(&self, cx: &App) -> bagel_core::Result<()> {
        cv::edit_profile(
            &db(cx),
            &letterhead(&self.clean),
            &letterhead(&self.now(cx)),
        )
    }

    pub(super) fn save_profile(&mut self, cx: &mut Context<Self>) {
        let r = self.write_profile(cx);
        if r.is_ok() {
            self.mark(Part::Main, cx);
        }
        self.keep(r, cx);
    }

    pub(super) fn write_contact(&self, cx: &App) -> bagel_core::Result<()> {
        let now = contact(self.editing, &self.now(cx));
        let conn = db(cx);
        if self.editing.is_some() {
            cv::edit_contact(&conn, &contact(self.editing, &self.clean), &now)
        } else {
            cv::add_contact(&conn, &now.kind, &now.label, now.url.as_deref()).map(|_| ())
        }
    }

    pub(super) fn save_contact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.write_contact(cx);
        if r.is_ok() {
            self.fill_contact(None, window, cx);
        }
        self.keep(r, cx);
    }

    /// Edits a line in the add row, after saving what was typed there.
    fn edit_contact(&mut self, line: &Contact, window: &mut Window, cx: &mut Context<Self>) {
        if self.changed(Part::Row, cx) {
            let r = self.write_contact(cx);
            let saved = r.is_ok();
            self.keep(r, cx);
            if !saved {
                return;
            }
        }
        // the line may be the one just saved
        let line = self.contacts.iter().find(|c| c.id == line.id).cloned();
        self.fill_contact(line.as_ref(), window, cx);
    }

    fn remove_contact(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let r = crate::undo::record("Contact removed", cx, |c| cv::remove_contact(c, id));
        if r.is_ok() && self.editing == Some(id) {
            self.fill_contact(None, window, cx);
        }
        self.keep(r, cx);
    }

    /// Moves a contact line one place up (`-1`) or down.
    fn move_contact(&mut self, i: usize, up: bool, cx: &mut Context<Self>) {
        let mut ids: Vec<i64> = self.contacts.iter().map(|c| c.id).collect();
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        let Some(j) = j.filter(|j| *j < ids.len()) else {
            return;
        };
        ids.swap(i, j);
        let r = cv::reorder_contacts(&db(cx), &ids);
        self.keep(r, cx);
    }

    fn pick_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the photo is kept with the name, which may be typed and not saved yet
        if !self.leave(window, cx) {
            return;
        }
        if self.profile.is_none() {
            let r = cv::set_photo(&db(cx), None);
            self.keep(r, cx);
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as photo".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = paths.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                let r = cv::set_photo(&db(cx), Some(&file));
                this.keep(r, cx);
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_lines)] // the profile form and its contact lines, read top to bottom
    pub(super) fn profile_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let [name, alt, headline, label, url, _] = &self.fields;
        let has_photo = self.profile.as_ref().is_some_and(|p| p.has_photo);
        let n = self.contacts.len();
        let mut contacts = ui::panel(t);
        for (i, c) in self.contacts.iter().enumerate() {
            let (id, key) = (c.id, uid(c.id));
            let glyph = CONTACT_KINDS
                .iter()
                .position(|k| *k == c.kind)
                .map_or("link", |k| KIND_GLYPH[k]);
            let editing = self.editing == Some(id);
            let line = c.clone();
            contacts = contacts.child(
                ui::row(t, false)
                    .when(editing, |r| r.bg(t.subtle))
                    .child(ui::ui_icon(glyph, 15., t.mute))
                    .child(ui::title_detail(c.label.clone(), c.href(), t))
                    .child(ui::icon_ghost(("c-up", key), "chu", "Move up", t).on_click(
                        cx.listener(move |this, _, _, cx| this.move_contact(i, true, cx)),
                    ))
                    .child(
                        ui::icon_ghost(("c-down", key), "chd", "Move down", t).on_click(
                            cx.listener(move |this, _, _, cx| this.move_contact(i, false, cx)),
                        ),
                    )
                    .child(ui::icon_ghost(("c-edit", key), "pen", "Edit", t).on_click(
                        cx.listener(move |this, _, w, cx| this.edit_contact(&line, w, cx)),
                    ))
                    .child(
                        ui::ghost(("c-del", key), None, "Remove", t).on_click(cx.listener(
                            move |this, e, w, cx| {
                                if !second_click(e) {
                                    this.remove_contact(id, w, cx);
                                }
                            },
                        )),
                    ),
            );
        }
        let me = cx.entity();
        contacts = contacts.child(
            Self::row_keys(div(), cx)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .child(ui::seg(
                    "c-kind",
                    &["Email", "Phone", "Link"],
                    self.pick,
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.pick = i;
                            cx.notify();
                        });
                    },
                ))
                .child(div().flex_grow(1.).min_w(px(200.)).child(Input::new(label)))
                .child(div().flex_grow(1.).min_w(px(160.)).child(Input::new(url)))
                .child(
                    ui::button(
                        "c-save",
                        Some(if self.editing.is_some() {
                            "check"
                        } else {
                            "plus"
                        }),
                        if self.editing.is_some() {
                            "Save line"
                        } else {
                            "Add line"
                        },
                        t,
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.save_contact(w, cx))),
                )
                .when(self.editing.is_some(), |r| {
                    r.child(
                        ui::ghost("c-cancel", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.fill_contact(None, w, cx))),
                    )
                }),
        );
        Self::form_keys(div(), cx)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::badge_at(
                        crate::assets::ui_icon("user"),
                        Hue::Magenta,
                        36.,
                        t,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_grow(1.)
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Profile and contact lines"),
                            )
                            .child(ui::muted("The letterhead of every export", t).truncate()),
                    )
                    .child(
                        ui::button("full-export", Some("spectrum"), "Export full CV", t)
                            .on_click(cx.listener(|this, _, w, cx| this.open_export(w, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        ui::field("Name", Input::new(name), t)
                            .flex_grow(1.)
                            .min_w(px(220.)),
                    )
                    .child(
                        ui::field("Name in a second script", Input::new(alt), t)
                            .flex_grow(1.)
                            .min_w(px(180.)),
                    ),
            )
            .child(ui::field("Headline", Input::new(headline), t))
            .child(ui::field(
                "Summary",
                div()
                    .h(px(70.))
                    .child(Textarea::new(&self.areas[0]).h_full()),
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        ui::button("p-save", Some("check"), "Save profile", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_profile(cx))),
                    )
                    .children(self.discard(t, cx))
                    .child(div().flex_grow(1.))
                    .child(match &self.photo {
                        Some(photo) => img(photo.clone())
                            .size(px(36.))
                            .rounded(px(6.))
                            .object_fit(gpui_kit::ObjectFit::Cover)
                            .into_any_element(),
                        None => ui::icon(crate::assets::course_icon("camera"), 15., t.faint)
                            .into_any_element(),
                    })
                    .child(ui::muted(
                        if has_photo {
                            "Photo kept inside Bagel"
                        } else {
                            "No photo"
                        },
                        t,
                    ))
                    .child(
                        ui::ghost(
                            "photo",
                            None,
                            if has_photo { "Change" } else { "Choose photo" },
                            t,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.pick_photo(w, cx))),
                    )
                    .when(has_photo, |r| {
                        r.child(
                            ui::ghost("photo-del", None, "Remove", t).on_click(cx.listener(
                                |this, _, _, cx| {
                                    let r = crate::undo::record("Photo removed", cx, |c| {
                                        cv::set_photo(c, None)
                                    });
                                    this.keep(r, cx);
                                },
                            )),
                        )
                    }),
            )
            .child(ui::label(format!("Contact lines · {n}"), t))
            .child(contacts)
            .children(self.row_question(t, cx))
            .child(ui::muted(
                "Each line's kind lets the style pick its icon. Email and phone lines point to \
                 mailto: and tel: unless you give an address.",
                t,
            ))
    }
}
