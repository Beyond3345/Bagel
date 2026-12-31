//! The search palette over a page: opening it, what a result does, and closing it.

use bagel_core::courses;
use gpui_kit::{App, AppContext as _, Context, Window};

use super::{Route, Shell, db};
use crate::palette::{Act, Chosen, Palette};

impl Shell {
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_none() {
            return;
        }
        if self.palette.is_some() {
            return self.take_focus(window, cx);
        }
        let entry = |c: &courses::Course| (c.id, c.short().to_owned());
        // the open one may be of another term, or archived, and not be in the sidebar
        let here = (self.open_course(cx)).and_then(|id| courses::course(&db(cx), id).ok());
        let courses: Vec<(i64, String)> = match &here {
            Some(c) => vec![entry(c)],
            None => self
                .courses
                .iter()
                .chain(&self.projects)
                .map(entry)
                .collect(),
        };
        let before = window.focused(cx);
        let palette = cx.new(|cx| Palette::new(courses, here.is_some(), window, cx));
        let sub = cx.subscribe_in(
            &palette,
            window,
            |this, _, Chosen(act): &Chosen, window, cx| {
                this.close_palette(window, cx);
                match act {
                    Some(Act::Go(route)) => this.go(*route, window, cx),
                    Some(Act::Start(route, start)) => {
                        this.go_and(*route, Some(*start), window, cx);
                    }
                    Some(Act::Settings(pane)) => this.open_settings(pane, window, cx),
                    Some(Act::SyncNow) if crate::sync::notice(cx).is_none() => {
                        this.open_settings("Sync", window, cx);
                    }
                    Some(Act::SyncNow) => crate::sync::now(cx),
                    Some(Act::LockNow) => {
                        window.dispatch_action(Box::new(crate::menu::LockNow), cx);
                    }
                    Some(Act::ToggleSidebar) => this.sidebar = !this.sidebar,
                    Some(Act::Open(path, true)) => {
                        let me = cx.entity();
                        let say: crate::screens::files::Say = std::rc::Rc::new(move |text, cx| {
                            me.update(cx, |this, cx| {
                                this.status = text.into();
                                cx.notify();
                            });
                        });
                        crate::screens::files::open_in_spectrum(path.clone(), say, cx);
                    }
                    Some(Act::Open(path, false)) => {
                        let me = cx.entity();
                        let say =
                            move |text, cx: &mut App| me.update(cx, |this, cx| this.say(text, cx));
                        // the shell is in the middle of this update
                        let path = path.clone();
                        cx.defer(move |cx| {
                            if path.to_str().is_some_and(bagel_core::links::is_web) {
                                crate::screens::files::open(&path, cx);
                            } else {
                                crate::screens::files::open_path(&path, say, cx);
                            }
                        });
                    }
                    None => {}
                }
                cx.notify();
            },
        );
        self.palette = Some((palette, sub));
        self.before_palette = before;
        cx.notify();
    }

    /// The keyboard goes back to where it was before the palette opened.
    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            match self.before_palette.take() {
                Some(focus) => window.focus(&focus, cx),
                None => self.take_focus(window, cx),
            }
            cx.notify();
        }
    }

    /// The course or project the page showing belongs to.
    pub(super) fn open_course(&self, cx: &App) -> Option<i64> {
        match self.route {
            Some(Route::Course(c)) => Some(c),
            Some(Route::Assessment(a)) => courses::assessment(&db(cx), a).ok().map(|a| a.course_id),
            _ => None,
        }
    }
}
