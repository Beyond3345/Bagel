//! Course icons: the catalogue in `assets/icons/course/index.json`, and suggestions from a course
//! name by keyword stems ("structur" suggests the truss), the Python categoriser's technique.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct Icon {
    pub id: String,
    pub label: String,
    pub group: String,
    pub hue: String,
}

/// Extra words people put in course names that the labels don't contain.
const SYNONYMS: &[(&str, &str)] = &[
    ("circuit", "resistor"),
    ("electr", "resistor"),
    ("program", "code"),
    ("comput", "code"),
    ("math", "sigma"),
    ("calcul", "integral"),
    ("algebra", "matrix"),
    ("probab", "bell"),
    ("english", "speech"),
    ("writing", "speech"),
    ("communic", "speech"),
    ("geotech", "soil"),
    ("fluid", "hydraulics"),
    ("water", "hydraulics"),
    ("struct", "truss"),
    ("material", "bricks"),
    ("transport", "road"),
    ("security", "shield"),
    ("network", "network"),
    ("data", "db"),
    ("machine learning", "neural"),
    ("intellig", "neural"),
    ("account", "calc"),
    ("econom", "curves"),
    ("financ", "chart"),
    ("manag", "org"),
    ("biolog", "microscope"),
    ("chemi", "flask"),
    ("physic", "atom"),
    ("statist", "bell"),
    ("law", "pillars"),
    ("histor", "hourglass"),
    ("design", "palette"),
    ("project", "flag"),
];

pub fn index() -> Vec<Icon> {
    serde_json::from_str(include_str!("../../../assets/icons/course/index.json"))
        .unwrap_or_default()
}

/// Icon ids for a course name, best first. Empty when nothing matches.
pub fn suggest(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !["and", "the", "for", "with", "introduction"].contains(w))
        .collect();
    let stem = |w: &str| w.chars().take(5).collect::<String>();
    let mut scored: Vec<(usize, usize, String)> = Vec::new();
    for (pos, icon) in index().into_iter().enumerate() {
        let label = icon.label.to_lowercase();
        let keys: Vec<&str> = label
            .split(' ')
            .filter(|w| w.len() >= 3)
            .chain([icon.id.as_str()])
            .collect();
        // earlier words weigh more: "Soil Mechanics" is about soil first
        let mut hits: usize = words
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                keys.iter()
                    .any(|k| k.starts_with(&stem(w)) || w.starts_with(&stem(k)))
            })
            .map(|(i, _)| words.len() - i)
            .sum();
        hits += SYNONYMS
            .iter()
            .filter(|(word, id)| *id == icon.id && name.contains(word))
            .count();
        if hits > 0 {
            scored.push((hits, pos, icon.id));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<String> = Vec::new();
    for (_, _, id) in scored {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

pub fn hue_of(id: &str) -> Option<String> {
    index().into_iter().find(|i| i.id == id).map(|i| i.hue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions() {
        assert_eq!(index().len(), 109);
        assert_eq!(suggest("Structural Analysis")[0], "truss");
        assert_eq!(suggest("Soil Mechanics")[0], "soil");
        assert_eq!(suggest("Engineering Mathematics")[0], "sigma");
        assert!(suggest("Introduction to Programming").contains(&"code".to_owned()));
        assert_eq!(suggest("zzz"), Vec::<String>::new());
        assert_eq!(hue_of("truss").as_deref(), Some("teal"));
    }
}
