//! The system fingerprint prompt (Touch ID) through `robius-authentication`. Bagel only gets yes
//! or no back. Windows and Linux use the password only: the key is kept in the macOS keychain,
//! and there is no such place for it yet elsewhere, so nothing is offered there.

use std::sync::mpsc;

use robius_authentication::{
    AndroidText, BiometricStrength, Context, Error, PolicyBuilder, Text, WindowsText,
};

/// The sensor's name.
pub const NAME: &str = "Touch ID";

/// Whether Bagel can unlock with a fingerprint here.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// Why the prompt gave no yes.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The prompt was closed, by the person or the system: nothing to report.
    Cancelled,
    /// What went wrong and what to do, in plain words.
    Because(String),
}

impl From<&Error> for Refused {
    fn from(e: &Error) -> Self {
        let why = match e {
            Error::UserCanceled
            | Error::AppCanceled
            | Error::SystemCanceled
            | Error::UserFallback => return Self::Cancelled,
            Error::Authentication => {
                "That fingerprint wasn't recognised. Try again, or type your password."
            }
            Error::Exhausted => {
                "Too many tries. Touch ID is off until you unlock your Mac with its password. Type your Bagel password here."
            }
            Error::NotEnrolled | Error::PasscodeNotSet => {
                "No fingerprint is set up on this Mac. Add one in System Settings, Touch ID & Password, or type your password."
            }
            Error::BiometryDisconnected | Error::NotPaired => {
                "The keyboard with Touch ID isn't connected. Connect it, or type your password."
            }
            Error::Unavailable | Error::NotInteractive => {
                "Touch ID can't be used right now, for example with the lid closed. Type your password."
            }
            _ => "Touch ID didn't work. Type your password.",
        };
        Self::Because(why.into())
    }
}

const WINDOWS_TEXT: WindowsText = match WindowsText::new("Bagel", "Unlock Bagel") {
    Some(text) => text,
    None => panic!("Windows prompt text is too long"),
};

/// Shows the prompt and waits for the answer. Blocks: call it off the UI thread.
pub fn ask(reason: &str) -> Result<(), Refused> {
    let Some(policy) = PolicyBuilder::new()
        .biometrics(Some(BiometricStrength::Strong))
        .password(false)
        .build()
        .filter(|_| AVAILABLE)
    else {
        return Err((&Error::Unavailable).into());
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
    let answer = match Context::new(()).authenticate(text, &policy, move |result| {
        let _ = tx.send(result);
    }) {
        Ok(()) => rx.recv().unwrap_or(Err(Error::Unknown)),
        Err(e) => Err(e),
    };
    answer.map_err(|e| {
        tracing::info!(%e, "no fingerprint unlock");
        Refused::from(&e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_is_no_error() {
        assert_eq!(Refused::from(&Error::UserCanceled), Refused::Cancelled);
        assert_eq!(Refused::from(&Error::SystemCanceled), Refused::Cancelled);
        // every other reason says what to do, without the library's own names
        for e in [
            Error::Authentication,
            Error::Exhausted,
            Error::NotEnrolled,
            Error::Unknown,
        ] {
            let Refused::Because(why) = Refused::from(&e) else {
                panic!("{e:?} says nothing");
            };
            assert!(
                why.contains("password") && !why.contains(&format!("{e:?}")),
                "{why}"
            );
        }
    }
}
