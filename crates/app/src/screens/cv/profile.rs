//! "Profile and contact lines": one form for the letterhead (name in two scripts, headline,
//! summary, photo) and the contact lines, each with its kind so a style picks the icon.

use bagel_core::cv::{self, CONTACT_KINDS, Profile};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CvPage, fill, fill_area, text};
use crate::shell::{CvAt, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

const KIND_GLYPH: [&str; 3] = ["mail", "phone", "link"];

impl CvPage {
    pub(super) fn fill_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.profile.clone().unwrap_or_default();
        let [name, alt, headline, label, url, _] = &self.fields;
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
        fill(
            label,
            "",
            "What it shows, for example taiman@example.com",
            window,
            cx,
        );
        fill(url, "", "Where it points (optional)", window, cx);
        self.pick = 0;
    }

    fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [name, alt, headline, ..] = &self.fields;
        let p = Profile {
            name: text(name, cx),
            name_alt: Some(text(alt, cx)),
            headline: Some(text(headline, cx)),
            summary: Some(self.areas[0].read(cx).value().trim().to_owned()),
            has_photo: false,
        };
        let r = cv::set_profile(&db(cx), &p).map(|()| CvAt::Profile);
        self.done(r, window, cx);
    }

    fn save_contact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (label, url) = (text(&self.fields[3], cx), text(&self.fields[4], cx));
        let kind = CONTACT_KINDS[self.pick];
        let url = Some(url.as_str()).filter(|u| !u.is_empty());
        let conn = db(cx);
        let r = match self.editing {
            Some(id) => cv::update_contact(&conn, id, kind, &label, url),
            None => cv::add_contact(&conn, kind, &label, url).map(|_| ()),
        };
        self.done(r.map(|()| CvAt::Profile), window, cx);
    }

    /// Moves a contact line one place up (`-1`) or down.
    fn move_contact(&mut self, i: usize, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids: Vec<i64> = self.contacts.iter().map(|c| c.id).collect();
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        let Some(j) = j.filter(|j| *j < ids.len()) else {
            return;
        };
        ids.swap(i, j);
        let r = cv::reorder_contacts(&db(cx), &ids).map(|()| CvAt::Profile);
        self.done(r, window, cx);
    }

    fn pick_photo(window: &mut Window, cx: &mut Context<Self>) {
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
            this.update_in(cx, |this, window, cx| {
                let r = cv::set_photo(&db(cx), Some(&file)).map(|()| CvAt::Profile);
                this.done(r, window, cx);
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
            let (id, glyph) = (
                c.id,
                CONTACT_KINDS
                    .iter()
                    .position(|k| *k == c.kind)
                    .map_or("link", |k| KIND_GLYPH[k]),
            );
            let editing = self.editing == Some(id);
            let (kind, shown) = (c.kind.clone(), c.label.clone());
            let link = c.url.clone().unwrap_or_default();
            contacts = contacts.child(
                ui::row(t, false)
                    .when(editing, |r| r.bg(t.subtle))
                    .child(ui::ui_icon(glyph, 15., t.mute))
                    .child(ui::title_detail(c.label.clone(), c.href(), t))
                    .child(ui::ghost(("c-up", i), Some("chu"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_contact(i, true, w, cx)),
                    ))
                    .child(ui::ghost(("c-down", i), Some("chd"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_contact(i, false, w, cx)),
                    ))
                    .child(
                        ui::ghost(("c-edit", i), Some("pen"), "", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                this.editing = Some(id);
                                this.pick =
                                    CONTACT_KINDS.iter().position(|k| *k == kind).unwrap_or(0);
                                fill(&this.fields[3], shown.clone(), "", w, cx);
                                fill(
                                    &this.fields[4],
                                    link.clone(),
                                    "Where it points (optional)",
                                    w,
                                    cx,
                                );
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        ui::ghost(("c-del", i), None, "Remove", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                let r = cv::remove_contact(&db(cx), id).map(|()| CvAt::Profile);
                                this.done(r, w, cx);
                            },
                        )),
                    ),
            );
        }
        let me = cx.entity();
        contacts =
            contacts.child(
                div()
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
                        r.child(ui::ghost("c-cancel", None, "Cancel", t).on_click(
                            cx.listener(|this, _, w, cx| this.choose(CvAt::Profile, w, cx)),
                        ))
                    }),
            );
        div()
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
                        Hue::Emerald,
                        36.,
                        t,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Profile and contact lines"),
                            )
                            .child(ui::muted("The letterhead of every export", t)),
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
                            .on_click(cx.listener(|this, _, w, cx| this.save_profile(w, cx))),
                    )
                    .child(div().flex_grow(1.))
                    .child(ui::icon(crate::assets::course_icon("camera"), 15., t.faint))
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
                        .on_click(cx.listener(|_, _, w, cx| Self::pick_photo(w, cx))),
                    )
                    .when(has_photo, |r| {
                        r.child(
                            ui::ghost("photo-del", None, "Remove", t).on_click(cx.listener(
                                |this, _, w, cx| {
                                    let r = cv::set_photo(&db(cx), None).map(|()| CvAt::Profile);
                                    this.done(r, w, cx);
                                },
                            )),
                        )
                    }),
            )
            .child(ui::label(format!("Contact lines · {n}"), t))
            .child(contacts)
            .child(ui::muted(
                "Each line's kind lets the style pick its icon. Email and phone lines point to \
                 mailto: and tel: unless you give an address.",
                t,
            ))
    }
}
