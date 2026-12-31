//! Settings › About: the version, updates with what's new in them, and the data folder.

use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::root::DataDir;
use crate::screens::files::short_path;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;
use crate::update::{State, Updates};

/// Where the installers put the licence texts; none in a build run from the source.
fn licences() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let here = exe.parent()?;
    ["../Resources", "", "../share/doc/bagel"]
        .iter()
        .map(|d| here.join(d).join("THIRD-PARTY.txt"))
        .find(|f| f.is_file())
}

/// What a problem report needs.
fn details(cx: &App) -> String {
    let dir = cx.global::<DataDir>().0.clone();
    let conn = db(cx);
    let system = (std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok())
    .filter(|_| cfg!(target_os = "macos"))
    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    let data = (conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)))
        .map_or_else(|_| "?".to_owned(), |v| v.to_string());
    let lock = crate::root::lock_state(cx);
    let on = |b: bool| if b { "on" } else { "off" };
    format!(
        "Bagel {}\nSystem: {} {} {}\nData version: {data}\nLock: {}\nEncryption: {}\nSync: {}\n\nLast messages:\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        system.unwrap_or_default(),
        std::env::consts::ARCH,
        on(lock.on),
        on(lock.encrypted),
        bagel_core::sync::is_on(&conn).map_or("?", on),
        crate::log::last(&dir, 40),
    )
}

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
        if bagel_core::update::available() {
            out.push(Self::by_itself(t, cx));
        }
        out.push(Self::report(t, cx));
        out.extend(licences().map(|file| {
            opt(
                "Licences",
                "Bagel's own licence, and those of the software it is built from.",
                ui::ghost("licences", Some("file"), "Open", t)
                    .on_click(move |_, _, cx| cx.open_with_system(&file)),
            )
        }));
        out.push(opt(
            "Data folder",
            short_path(&dir),
            ui::ghost("reveal-data", Some("folder"), "Show", t)
                .on_click(move |_, _, cx| cx.reveal_path(&dir)),
        ));
        out
    }

    fn by_itself(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let on = bagel_core::update::automatic(&cx.global::<DataDir>().0);
        opt(
            "Look for updates by itself",
            "Asks GitHub when Bagel starts and every six hours. Nothing about you is sent.",
            div().flex().child(ui::seg(
                "update-auto",
                &["Off", "On"],
                usize::from(on),
                t,
                Self::pick(cx, |this, i, _, cx| {
                    let dir = cx.global::<DataDir>().0.clone();
                    if let Err(e) = bagel_core::update::set_automatic(&dir, i == 1) {
                        this.problem = Some(e.into());
                    }
                    cx.notify();
                }),
            )),
        )
    }

    fn report(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        opt(
            "Report a problem",
            "Copies the version, the system, which safety settings are on and Bagel's last messages, without file names or addresses. Reports on GitHub are public: read it before you post it.",
            div()
                .flex()
                .gap(px(8.))
                .child(
                    ui::button("report-copy", Some("copy"), "Copy details", t).on_click(
                        cx.listener(|_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(details(cx)));
                            cx.emit(Nav::Say("Copied. Paste it into the report.".into()));
                        }),
                    ),
                )
                .child(
                    ui::ghost("report-open", Some("ext"), "Open reports", t).on_click(
                        |_, _, cx| cx.open_url("https://github.com/Beyond3345/Bagel/issues"),
                    ),
                ),
        )
    }

    /// The release notes, signed with the update, once asked for.
    fn whats_new(cx: &Context<Self>) -> Option<Opt> {
        let u = crate::update::updates(cx).read(cx);
        if !u.show_notes {
            return None;
        }
        let (version, notes) = (u.release().filter(|r| !r.notes.is_empty()))
            .map_or((bagel_core::update::CURRENT, crate::update::NOTES), |r| {
                (&r.version, &r.notes)
            });
        Some(Opt {
            stack: true,
            ..opt(
                "What's new",
                format!("In Bagel {version}."),
                div()
                    .w_full()
                    .text_size(px(12.))
                    .child(TextView::markdown("release-notes", notes.to_owned())),
            )
        })
    }

    fn updates(t: &BagelTheme, cx: &Context<Self>) -> Opt {
        use bagel_core::update::{CURRENT, RELEASES, automatic, available};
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
            State::Idle if !automatic(&cx.global::<DataDir>().0) => (
                format!("You have Bagel {CURRENT}."),
                act("Check now"),
            ),
            State::Idle | State::Checking => ("Checking for a new version…".into(), nothing()),
            State::UpToDate => (
                format!("Bagel {CURRENT} is the latest version."),
                act("Check now"),
            ),
            State::Nothing(why) => (
                why.clone(),
                ui::button("update", Some("ext"), "Release page", t)
                    .on_click(|_, _, cx| cx.open_url(RELEASES))
                    .into_any_element(),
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
            // Finder can't replace a Bagel that is open
            State::Ready(..) if cfg!(target_os = "macos") => (
                "Downloaded and checked. Open the installer, quit Bagel, then drag the new Bagel to Applications; your data stays where it is.".into(),
                div()
                    .flex()
                    .gap(px(8.))
                    .child(act("Open installer"))
                    .child(ui::ghost("update-quit", None, "Quit Bagel", t).on_click(
                        |_, window, cx| window.dispatch_action(Box::new(crate::menu::Quit), cx),
                    ))
                    .into_any_element(),
            ),
            State::Ready(..) => (
                "Downloaded and checked. Open the installer to finish; your data stays where it is."
                    .into(),
                act("Open installer"),
            ),
            State::Failed(e) => (e.clone(), act("Try again")),
        };
        let shown = u.read(cx).show_notes;
        let control = div()
            .flex()
            .gap(px(8.))
            .child({
                let label = if shown {
                    "Hide what's new"
                } else {
                    "What's new"
                };
                ui::ghost("update-notes", None, label, t).on_click(move |_, _, cx| {
                    u.update(cx, |u, cx| {
                        u.show_notes = !u.show_notes;
                        cx.notify();
                    });
                })
            })
            .child(control);
        opt("Updates", about, control)
    }
}
