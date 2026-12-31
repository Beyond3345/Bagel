//! What a Word paragraph's style says about it.

use std::collections::HashMap;

use super::{attr, name, tags, unescape};

#[derive(Default)]
struct Style {
    name: String,
    based_on: String,
    outline: Option<usize>,
    /// It numbers its paragraphs or gives them a bullet.
    list: bool,
    /// The level of that list, from 0.
    depth: usize,
}

/// The paragraph styles by id. Word names its own styles in English in the file whatever language
/// it shows them in, while ids differ: Chinese Word's "heading 1" has the id `1`.
#[derive(Default)]
pub(super) struct Styles(HashMap<String, Style>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Looks {
    Plain,
    /// With its level, from 1.
    Heading(usize),
    /// With its level, from 0.
    List(usize),
}

/// The level of `w:outlineLvl`, from 1; 0 for body text, which is 9 there.
pub(super) fn outline(val: &str) -> Option<usize> {
    val.parse()
        .ok()
        .map(|l: usize| if l < 9 { l + 1 } else { 0 })
}

/// The number at the end of "heading 2" or "List Bullet 3".
fn number(name: &str) -> Option<usize> {
    name.rsplit(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

impl Styles {
    pub(super) fn read(xml: &str) -> Self {
        let mut all = HashMap::new();
        let mut now: Option<(String, Style)> = None;
        for (_, tag) in tags(xml) {
            let val = || attr(tag, "w:val").unwrap_or_default();
            match (name(tag), &mut now) {
                ("w:style", _) => {
                    now = attr(tag, "w:styleId").map(|id| (id.to_owned(), Style::default()));
                }
                ("/w:style", _) => all.extend(now.take()),
                ("w:name", Some((_, s))) => s.name = unescape(val()).to_lowercase(),
                ("w:basedOn", Some((_, s))) => val().clone_into(&mut s.based_on),
                ("w:outlineLvl", Some((_, s))) => s.outline = outline(val()),
                // only with a number: Word's own Subtitle has a `w:numPr` without a list
                ("w:numId", Some((_, s))) => s.list = val() != "0",
                ("w:ilvl", Some((_, s))) => s.depth = val().parse().unwrap_or(0),
                _ => {}
            }
        }
        Self(all)
    }

    /// What a paragraph of this style is; a style of your own follows the one it is based on.
    pub(super) fn looks(&self, id: &str) -> Looks {
        let mut id = id;
        // ponytail: a fixed number of steps ends a loop of styles based on each other
        for _ in 0..10 {
            let style = self.0.get(id);
            let name = style.map_or_else(|| id.to_lowercase(), |s| s.name.clone());
            let named = ["heading", "標題", "标题"]
                .iter()
                .any(|h| name.starts_with(h));
            let level = style.and_then(|s| s.outline).filter(|l| *l > 0);
            if let Some(level) = level.or_else(|| named.then(|| number(&name).unwrap_or(1))) {
                return Looks::Heading(level);
            }
            if style.is_some_and(|s| s.list) {
                return Looks::List(style.map_or(0, |s| s.depth));
            }
            if name.starts_with("list") {
                return Looks::List(number(&name).unwrap_or(1).saturating_sub(1));
            }
            match style {
                Some(s) if !s.based_on.is_empty() => id = &s.based_on,
                _ => break,
            }
        }
        Looks::Plain
    }
}
