//! The web view, minus the ways to drop or paste a file, and the field a page's prompt gets.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    ClassType as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
};
use objc2_app_kit::{
    NSDragOperation, NSDraggingInfo, NSEvent, NSEventModifierFlags, NSPasteboard, NSPasteboardType,
    NSResponder, NSTextField,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

use super::{board_holds_file, guide::Guide};

pub(super) struct PageState {
    guide: Retained<Guide>,
    home: Retained<NSURL>,
}

define_class!(
    // SAFETY: WKWebView may be subclassed; every override calls super or refuses. No Drop.
    /// The web view, minus the ways to drop or paste a file, plus the shortcuts that an Edit menu
    /// would give (Bagel has none).
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PageState]
    pub(super) struct PageView;

    // SAFETY: the signatures match NSView's, NSResponder's and NSDraggingDestination's.
    impl PageView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(
            &self,
            drag: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> NSDragOperation {
            if board_holds_file(&drag.draggingPasteboard()) {
                self.ivars().guide.refuse_file(self);
                return NSDragOperation::None;
            }
            // SAFETY: WKWebView implements this.
            unsafe { msg_send![super(self), draggingEntered: drag] }
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(
            &self,
            drag: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> NSDragOperation {
            if board_holds_file(&drag.draggingPasteboard()) {
                return NSDragOperation::None;
            }
            // SAFETY: WKWebView implements this.
            unsafe { msg_send![super(self), draggingUpdated: drag] }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, drag: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            // SAFETY: WKWebView implements this.
            !board_holds_file(&drag.draggingPasteboard())
                && unsafe { msg_send![super(self), performDragOperation: drag] }
        }

        /// No Services: "Import from iPhone" would put a photo in the page.
        #[unsafe(method(validRequestorForSendType:returnType:))]
        fn valid_requestor(
            &self,
            _: Option<&NSPasteboardType>,
            _: Option<&NSPasteboardType>,
        ) -> *mut AnyObject {
            std::ptr::null_mut()
        }

        #[unsafe(method(paste:))]
        fn paste(&self, sender: Option<&AnyObject>) {
            if board_holds_file(&NSPasteboard::generalPasteboard()) {
                self.ivars().guide.refuse_file(self);
            } else {
                // SAFETY: WKWebView implements this.
                unsafe { msg_send![super(self), paste: sender] }
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            let (command, shift, key) = pressed(event);
            // ours even when the page would like them
            // (some keyboards have + behind shift)
            (command && (!shift || key == "+") && self.window_key(&key)) || {
                // The page goes first: editors have their own undo. WebKit sends the event round
                // again when the page leaves it, and answers false that time.
                // SAFETY: WKWebView implements this.
                let taken: bool = unsafe { msg_send![super(self), performKeyEquivalent: event] };
                taken || (command && edit(self, &key, shift))
            }
        }
    }
);

impl PageView {
    pub(super) fn uploading(&self) -> bool {
        self.ivars().guide.uploading()
    }

    pub(super) fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        config: &WKWebViewConfiguration,
        guide: Retained<Guide>,
        home: Retained<NSURL>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PageState { guide, home });
        // SAFETY: WKWebView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: config] }
    }

    fn window_key(&self, key: &str) -> bool {
        match key {
            "w" => {
                if let Some(window) = self.window() {
                    window.performClose(None);
                }
            }
            "r" => self.reload_or_retry(),
            "s" => self.keep(),
            // SAFETY: plain calls on a live page; with nowhere to go, nothing happens.
            "[" => drop(unsafe { self.goBack() }),
            "]" => drop(unsafe { self.goForward() }),
            // SAFETY: a getter and a setter.
            "=" | "+" | "-" | "0" => unsafe { self.setPageZoom(zoomed(self.pageZoom(), key)) },
            _ => return false,
        }
        true
    }

    /// Keeps the page on screen as proof.
    pub(super) fn keep(&self) {
        self.ivars().guide.keep_page(self);
    }

    fn reload_or_retry(&self) {
        // SAFETY: a page that never opened has no URL to reload, so the first one is asked again.
        unsafe {
            if self.URL().is_some() {
                self.reload();
            } else {
                self.loadRequest(&NSURLRequest::requestWithURL(&self.ivars().home));
            }
        }
    }
}

/// The page's size after ⌘+, ⌘− or ⌘0: a tenth more or less, from half to three times.
pub(super) fn zoomed(now: f64, key: &str) -> f64 {
    match key {
        "0" => 1.,
        "-" => (now / 1.1).max(0.5),
        _ => (now * 1.1).min(3.),
    }
}

define_class!(
    // SAFETY: NSTextField may be subclassed; the override calls super. No Drop.
    /// The field of a page's `prompt()`. Its sheet is a window of its own, which `PageView`'s
    /// shortcuts don't reach.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    pub(super) struct PromptField;

    // SAFETY: the signature matches NSView's.
    impl PromptField {
        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, event: &NSEvent) -> bool {
            let (command, shift, key) = pressed(event);
            (command
                && self
                    .currentEditor()
                    .is_some_and(|text| edit(&text, &key, shift)))
                // SAFETY: NSTextField implements this.
                || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }
    }
);

impl PromptField {
    pub(super) fn new(_: MainThreadMarker, text: &NSString) -> Retained<Self> {
        // SAFETY: NSTextField's class method, which makes one of the class it is sent to (this one
        // has no ivars to set up). The marker says this is the main thread.
        let this: Retained<Self> = unsafe { msg_send![Self::class(), textFieldWithString: text] };
        this.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(260., 24.)));
        this
    }
}

/// The Edit menu's shortcuts, done by the page or by a field's editor. `false` for other keys.
fn edit(on: &NSResponder, key: &str, shift: bool) -> bool {
    let none = None::<&AnyObject>;
    // SAFETY: WKWebView and NSText implement the standard edit actions, which take a sender or nil.
    unsafe {
        match (key, shift) {
            ("x", false) => msg_send![on, cut: none],
            ("c", false) => msg_send![on, copy: none],
            ("v", false) => msg_send![on, paste: none],
            ("a", false) => msg_send![on, selectAll: none],
            ("z", _) => {
                if let Some(undo) = on.undoManager() {
                    if shift { undo.redo() } else { undo.undo() }
                }
            }
            _ => return false,
        }
    }
    true
}

/// Whether ⌘ is held (with nothing else but shift), whether shift is, and the key.
fn pressed(event: &NSEvent) -> (bool, bool, String) {
    let held = event.modifierFlags()
        & (NSEventModifierFlags::Command
            | NSEventModifierFlags::Shift
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Control);
    let shift = held.contains(NSEventModifierFlags::Shift);
    let command = held.difference(NSEventModifierFlags::Shift) == NSEventModifierFlags::Command;
    let key = event
        .characters()
        .map_or_default(|c| c.to_string().to_lowercase());
    (command, shift, key)
}
