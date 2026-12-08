//! The system fingerprint prompt (Touch ID, Windows Hello) through `robius-authentication`.
//! Bagel only gets yes or no back. Linux uses the password only, so it never asks.

use std::sync::mpsc;

use robius_authentication::{
    AndroidText, BiometricStrength, Context, PolicyBuilder, Text, WindowsText,
};

/// The sensor's name on this system: "Touch ID" on a Mac, "Windows Hello" on Windows.
pub const NAME: &str = if cfg!(windows) {
    "Windows Hello"
} else {
    "Touch ID"
};

/// Whether this system can show a fingerprint prompt at all.
pub const AVAILABLE: bool = cfg!(any(target_os = "macos", windows));

const WINDOWS_TEXT: WindowsText = match WindowsText::new("Bagel", "Unlock Bagel") {
    Some(text) => text,
    None => panic!("Windows prompt text is too long"),
};

/// Shows the prompt and waits for the answer: `Ok` when accepted, else a plain message.
/// Blocks: call it off the UI thread.
pub fn ask(reason: &str) -> Result<(), String> {
    if !AVAILABLE {
        return Err(
            "This system has no supported fingerprint prompt; Bagel uses the password here.".into(),
        );
    }
    let Some(policy) = PolicyBuilder::new()
        .biometrics(Some(BiometricStrength::Strong))
        .password(false)
        .build()
    else {
        return Err("This system cannot show a fingerprint prompt.".into());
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
        return Err(format!(
            "The fingerprint prompt could not start. Use the password instead. ({e:?})"
        ));
    }
    match rx.recv() {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!(
            "Fingerprint not accepted. Use the password instead. ({e:?})"
        )),
        Err(_) => {
            Err("The fingerprint prompt closed without an answer. Use the password instead.".into())
        }
    }
}
