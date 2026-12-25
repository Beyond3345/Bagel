//! Settings › About: the version, updates with what's new in them, and the data folder.

use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::screens::files::short_path;
use crate::theme::BagelTheme;
use crate::ui;
use crate::update::{State, Updates};

impl SettingsPage {
    pub(super) fn about(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let dir = cx.global::<crate::root::DataDir>().0.clone();
        let mut out = vec![
            opt(
                "Bagel",
                format!(
                    "Version {}. Courses, working files, a reference library and a CV.",
                    env!("CARGO_PKG_VERSION")
                ),
                div(),
            ),
            Self::updates(t, cx),
        ];
        out.extend(Self::whats_new(cx));
        out.push(opt(
            "Data folder",
            short_path(&dir),
            ui::ghost("reveal-data", Some("folder"), "Show", t)
                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
        ));
        out
    }

    /// The release notes, signed with the update, once asked for.
    fn whats_new(cx: &Context<Self>) -> Option<Opt> {
        let u = crate::update::updates(cx).read(cx);
        let release = u.release().filter(|_| u.show_notes)?;
        Some(Opt {
            stack: true,
            ..opt(
                "What's new",
                format!("In Bagel {}.", release.version),
                div()
                    .w_full()
                    .text_size(px(12.))
                    .child(TextView::markdown("release-notes", release.notes.clone())),
            )
        })
    }

    fn updates(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        use bagel_core::update::{CURRENT, RELEASES, available};
        let u = crate::update::updates(cx);
        let act = |label| {
            let u = u.clone();
            ui::button("update", Some("sync"), label, t)
                .on_click(move |_, _, cx| u.update(cx, Updates::act))
                .into_any_element()
        };
        let nothing = || div().into_any_element();
        let (about, control): (String, AnyElement) = match &u.read(cx).state {
            _ if !available() => (
                "This build can't check for updates. New versions are on the release page.".into(),
                ui::button("update", Some("ext"), "Release page", t)
                    .on_click(|_, _, cx| cx.open_url(RELEASES))
                    .into_any_element(),
            ),
            State::Idle | State::Checking => ("Checking for a new version…".into(), nothing()),
            State::UpToDate => (
                format!("Bagel {CURRENT} is the latest version."),
                act("Check now"),
            ),
            State::Available(r) => (
                format!("Bagel {} is available. You have {CURRENT}.", r.version),
                act("Download"),
            ),
            State::Downloading(..) => (
                u.read(cx).notice().unwrap_or_default().to_string(),
                ui::button("update-cancel", None, "Cancel", t)
                    .on_click({
                        let u = u.clone();
                        move |_, _, cx| u.update(cx, Updates::cancel)
                    })
                    .into_any_element(),
            ),
            State::Ready(..) => (
                "Downloaded and checked. Open the installer to finish; your data stays where it is."
                    .into(),
                act("Open installer"),
            ),
            State::Failed(e) => (e.clone(), act("Try again")),
        };
        let has_notes = u.read(cx).release().is_some_and(|r| !r.notes.is_empty());
        let shown = u.read(cx).show_notes;
        let control = div()
            .flex()
            .gap(px(8.))
            .when(has_notes, |d| {
                let label = if shown {
                    "Hide what's new"
                } else {
                    "What's new"
                };
                d.child(
                    ui::ghost("update-notes", None, label, t).on_click(move |_, _, cx| {
                        u.update(cx, |u, cx| {
                            u.show_notes = !u.show_notes;
                            cx.notify();
                        });
                    }),
                )
            })
            .child(control);
        opt("Updates", about, control)
    }
}
