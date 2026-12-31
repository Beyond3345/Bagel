//! The menu bar (macOS), the shortcuts, and what each of them does. They are the app's own
//! actions, not a screen's, so they work wherever the focus is, and also while the hand-in window
//! is in front.

use std::rc::Rc;

use gpui_kit::component::TitleBar;
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{
    Action, App, Context, KeyBinding, KeyBindingContextPredicate, Menu, MenuItem, OsAction, Window,
};

use crate::hand_browser;
use crate::root::Root;
use crate::shell::{CvAt, Route};
use crate::window::with_main;

gpui_kit::actions!(
    bagel,
    [
        About,
        OpenSettings,
        LockNow,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        GoToday,
        GoCourses,
        GoProjects,
        GoLibrary,
        GoCv,
        GoBack,
        OpenPalette,
        Minimise,
        Zoom,
        CloseWindow
    ]
);

pub fn init(cx: &mut App) {
    // ⌘K for the palette, ⌘, for Settings as in every Mac app; Ctrl elsewhere
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-k", OpenPalette, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
            KeyBinding::new("cmd-m", Minimise, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("cmd-1", GoToday, None),
            KeyBinding::new("cmd-2", GoCourses, None),
            KeyBinding::new("cmd-3", GoProjects, None),
            KeyBinding::new("cmd-4", GoLibrary, None),
            KeyBinding::new("cmd-5", GoCv, None),
            KeyBinding::new("ctrl-cmd-l", LockNow, None),
            KeyBinding::new("cmd-[", GoBack, None),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-k", OpenPalette, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("ctrl-1", GoToday, None),
            KeyBinding::new("ctrl-2", GoCourses, None),
            KeyBinding::new("ctrl-3", GoProjects, None),
            KeyBinding::new("ctrl-4", GoLibrary, None),
            KeyBinding::new("ctrl-5", GoCv, None),
            KeyBinding::new("ctrl-alt-l", LockNow, None),
            KeyBinding::new("alt-left", GoBack, None),
        ]);
        // Windows has Alt+F4, which the system turns into closing the window
        if cfg!(target_os = "linux") {
            cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
        }
    }

    // Tab leaves a field of several lines too, where the kit's own binding types spaces
    for (key, action) in [("tab", "root::Tab"), ("shift-tab", "root::TabPrev")] {
        let field = KeyBindingContextPredicate::parse("Input").ok().map(Rc::new);
        let bound = cx
            .build_action(action, None)
            .ok()
            .and_then(|action| KeyBinding::load(key, action, field, false, None, cx).ok());
        cx.bind_keys(bound);
    }

    on(cx, |_: &Quit, root, window, cx| root.quit(window, cx));
    on(cx, |_: &CloseWindow, root, window, cx| {
        root.close_window(window, cx);
    });
    on(cx, |_: &LockNow, root, window, cx| {
        root.lock_now(window, cx);
    });
    // these two are for the window in front, which can be the hand-in window
    on(cx, |_: &Minimise, _, window, _| {
        if !hand_browser::minimise() {
            window.minimize_window();
        }
    });
    on(cx, |_: &Zoom, _, window, _| {
        if !hand_browser::zoom() {
            window.zoom_window();
        }
    });
    // a text field undoes its own typing first, and passes this on when there is nothing left
    on(cx, |_: &Undo, root, window, cx| {
        let typing = window.context_stack().iter().any(|c| c.contains("Input"));
        if !typing {
            root.with_shell(cx, |shell, cx| shell.undo_last(window, cx));
        }
    });
    on(cx, |_: &OpenPalette, root, window, cx| {
        root.with_shell(cx, |shell, cx| shell.open_palette(window, cx));
    });
    on(cx, |_: &OpenSettings, root, window, cx| {
        root.with_shell(cx, |shell, cx| shell.jump(Route::Settings, window, cx));
    });
    on(cx, |_: &About, root, window, cx| {
        root.with_shell(cx, |shell, cx| shell.open_settings("About", window, cx));
    });
    on(cx, |_: &GoBack, root, window, cx| {
        root.with_shell(cx, |shell, cx| shell.back(window, cx));
    });
    go::<GoToday>(cx, Route::Today);
    go::<GoCourses>(cx, Route::Courses);
    go::<GoProjects>(cx, Route::Projects);
    go::<GoLibrary>(cx, Route::Library(None));
    go::<GoCv>(cx, Route::Cv(CvAt::Records));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());

    // Windows and Linux have no menu bar: the sidebar and the palette reach the same places
    if cfg!(target_os = "macos") {
        cx.set_menus(menus());
    }
}

/// The window's title bar. On Linux it draws its own X, which would close the window at once: it
/// asks and saves as the menu's Close does.
pub fn title_bar() -> TitleBar {
    TitleBar::new()
        .on_close_window(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx))
}

/// Runs an action on Bagel's window, whichever window it was sent from.
fn on<A: Action>(
    cx: &mut App,
    f: impl Fn(&A, &mut Root, &mut Window, &mut Context<Root>) + Clone + 'static,
) {
    cx.on_action(move |action: &A, cx| {
        let (f, action) = (f.clone(), action.boxed_clone());
        with_main(cx, move |root, window, cx| {
            if let Some(action) = action.as_any().downcast_ref::<A>() {
                f(action, root, window, cx);
            }
        });
    });
}

fn go<A: Action>(cx: &mut App, route: Route) {
    on(cx, move |_: &A, root, window, cx| {
        root.with_shell(cx, |shell, cx| shell.jump(route, window, cx));
    });
}

fn menus() -> [Menu; 4] {
    let item = MenuItem::separator;
    [
        Menu::new("Bagel").items([
            MenuItem::action("About Bagel", About),
            item(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::action("Lock Now", LockNow),
            item(),
            MenuItem::action("Hide Bagel", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            item(),
            MenuItem::action("Quit Bagel", Quit),
        ]),
        // the text fields' own actions, grey while no field is being typed in; Undo also brings back
        // what was just removed
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            item(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Go").items([
            MenuItem::action("Search or Run a Command", OpenPalette),
            item(),
            MenuItem::action("Back", GoBack),
            MenuItem::action("Today", GoToday),
            MenuItem::action("Courses", GoCourses),
            MenuItem::action("Projects", GoProjects),
            MenuItem::action("Library", GoLibrary),
            MenuItem::action("CV", GoCv),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimise", Minimise),
            MenuItem::action("Zoom", Zoom),
            item(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]
}
