//! The system fingerprint prompt (Touch ID, Windows Hello) through `robius-authentication`.
//! Bagel only gets yes or no back. Linux uses the password only, so it never asks.
#![allow(dead_code)] // the lock screen uses it (Phase 4)

use std::sync::mpsc;

use robius_authentication::{
    AndroidText, BiometricStrength, Context, PolicyBuilder, Text, WindowsText,
};

pub const BUTTON_LABEL: &str = if cfg!(windows) {
    "Test Windows Hello"
} else if cfg!(target_os = "macos") {
    "Test Touch ID"
} else {
    "Test fingerprint"
};

const WINDOWS_TEXT: WindowsText = match WindowsText::new("Bagel", "Unlock Bagel (Phase 0 test)") {
    Some(text) => text,
    None => panic!("Windows prompt text is too long"),
};

/// Shows the prompt and waits for the answer. Blocks: call it off the UI thread.
pub fn ask(reason: &str) -> String {
    if !cfg!(any(target_os = "macos", windows)) {
        return "This system has no supported fingerprint prompt; Bagel uses the password here."
            .into();
    }
    let Some(policy) = PolicyBuilder::new()
        .biometrics(Some(BiometricStrength::Strong))
        .password(false)
        .build()
    else {
        return "This system cannot show a fingerprint prompt.".into();
    };
    let text = Text {
        android: AndroidText {
            title: "Bagel",
            subtitle: None,
            description: None,
        },
        apple: reason,
        windows: WINDOWS_TEXT,
    };
    let (tx, rx) = mpsc::channel();
    let started = Context::new(()).authenticate(text, &policy, move |result| {
        let _ = tx.send(result);
    });
    if let Err(e) = started {
        return format!(
            "The fingerprint prompt could not start. Use the password instead. ({e:?})"
        );
    }
    match rx.recv() {
        Ok(Ok(())) => "Fingerprint accepted.".into(),
        Ok(Err(e)) => format!("Fingerprint not accepted. Use the password instead. ({e:?})"),
        Err(_) => "The fingerprint prompt closed without an answer.".into(),
    }
}
