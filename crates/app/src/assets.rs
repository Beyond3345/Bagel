//! Bagel's icons (`icons/course/*.svg`, `icons/ui/*.svg`) and logo, then the kit's own.

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// The full-colour app logo, drawn with `img`.
pub const LOGO: &str = "logo/bagel.svg";

pub struct Assets(gpui_kit::assets::Assets);

impl Assets {
    pub fn new() -> Self {
        Self(gpui_kit::assets::Assets::new(""))
    }
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/logo/bagel.svg"
            ))));
        }
        match ICONS.iter().find(|(p, _)| *p == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => self.0.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut out: Vec<SharedString> = ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| (*p).into())
            .collect();
        out.extend(self.0.list(path)?);
        Ok(out)
    }
}

/// Path of a course icon by id (`truss`), as the course table stores it.
pub fn course_icon(id: &str) -> SharedString {
    format!("icons/course/{id}.svg").into()
}

/// Path of an interface icon by name (`home`, `search`).
pub fn ui_icon(name: &str) -> SharedString {
    format!("icons/ui/{name}.svg").into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_are_embedded() {
        assert!(super::ICONS.len() >= 109 + 30);
        assert!(super::ICONS.iter().any(|(p, _)| *p == "icons/ui/home.svg"));
        let logo = gpui_kit::AssetSource::load(&super::Assets::new(), super::LOGO);
        assert!(logo.is_ok_and(|b| b.is_some()));
    }
}
