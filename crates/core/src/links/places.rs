//! Which folder names mean the Lectures or the Tutorials tab.

use super::{LECTURES, TUTORIALS};

/// Whether a subfolder's name means this tab: a word that starts with "lect" or "tut" ("Lecture
/// notes", "01 Lectures", not "Selected readings"), or the Chinese one.
pub fn means(tag: &str, name: &str) -> bool {
    let name = super::nfc(name).to_lowercase();
    let (start, chinese) = match tag {
        LECTURES => ("lect", ["講義", "讲义"]),
        TUTORIALS => ("tut", ["習題", "习题"]),
        _ => return false,
    };
    chinese.iter().any(|w| name.contains(w))
        || name
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|w| w.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        for name in ["Lectures", "lecture notes", "01_Lectures", "課堂講義"] {
            assert!(means(LECTURES, name), "{name}");
        }
        for name in ["Tutorials", "Week 1 tut", "习题课"] {
            assert!(means(TUTORIALS, name), "{name}");
        }
        for name in [
            "Selected readings",
            "Reflections",
            "Institute forms",
            "Statutes",
        ] {
            assert!(!means(LECTURES, name) && !means(TUTORIALS, name), "{name}");
        }
        assert!(
            means(LECTURES, "Lectures and tutorials") && means(TUTORIALS, "Lectures and tutorials")
        );
    }
}
