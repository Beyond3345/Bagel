//! The three-tier match, ported from uniToolkit's CV search engine: a record scores one point for
//! each keyword it contains (English words whole, with a plural ending; other scripts as plain
//! text). The tiers are new (decided 9 December 2026): relative to the best record, most related
//! from 60% of its score, semi-related from 20%, the rest not related.

use rusqlite::Connection;

use super::{Entry, entries, roles, sections};
use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    Most,
    Semi,
    NotRelated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scored {
    pub entry: Entry,
    /// The section's title: "Experience".
    pub section: String,
    pub score: u32,
    pub tier: Tier,
    /// The keywords this record contains.
    pub matched: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Match {
    /// The keyword chips: keywords at least one record contains, in the order given.
    pub found: Vec<String>,
    /// Every record (earlier roles count toward the record above them), best first.
    pub records: Vec<Scored>,
}

const STOP_WORDS: [&str; 50] = [
    "the", "a", "an", "and", "or", "but", "in", "on", "at", "to", "for", "of", "with", "by",
    "from", "as", "is", "was", "are", "were", "been", "be", "have", "has", "had", "do", "does",
    "did", "will", "would", "could", "should", "may", "might", "can", "this", "that", "these",
    "those", "i", "you", "he", "she", "it", "we", "they", "my", "your", "our", "their",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words of an advert worth matching: lower case, longer than two letters, no stop words,
/// each once, in the order they appear.
pub fn advert_keywords(text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !is_word(c)) {
        if w.chars().count() > 2 && !STOP_WORDS.contains(&w) && !out.iter().any(|o| o == w) {
            out.push(w.to_owned());
        }
    }
    out
}

/// Whether lower-cased `text` contains `keyword`: as plain text when it is not ASCII, else as a
/// whole word that may end in `s` or `es`.
fn contains(text: &str, keyword: &str) -> bool {
    if !keyword.is_ascii() {
        return text.contains(keyword);
    }
    text.match_indices(keyword).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let rest = &text[i + keyword.len()..];
        let rest = rest
            .strip_prefix("es")
            .filter(|r| !r.starts_with(is_word))
            .or_else(|| rest.strip_prefix('s'))
            .unwrap_or(rest);
        !before.is_some_and(is_word) && !rest.starts_with(is_word)
    })
}

fn tier(score: u32, best: u32) -> Tier {
    if score > 0 && score * 10 >= best * 6 {
        Tier::Most
    } else if score > 0 && score * 10 >= best * 2 {
        Tier::Semi
    } else {
        Tier::NotRelated
    }
}

/// Scores every record against `keywords` (from `advert_keywords`, less any chip the user removed).
pub fn match_records(conn: &Connection, keywords: &[String]) -> Result<Match> {
    let mut words: Vec<String> = Vec::new();
    for k in keywords {
        let k = k.trim().to_lowercase();
        if !k.is_empty() && !words.contains(&k) {
            words.push(k);
        }
    }
    let mut records = Vec::new();
    for section in sections(conn)?.into_iter().filter(|s| s.kind == "entries") {
        for entry in entries(conn, section.id)? {
            let mut text = vec![section.title.clone(), record_text(&entry)];
            text.extend(roles(conn, entry.id)?.iter().map(record_text));
            let text = text.join("\n").to_lowercase();
            let matched: Vec<String> = words
                .iter()
                .filter(|w| contains(&text, w))
                .cloned()
                .collect();
            records.push(Scored {
                score: u32::try_from(matched.len()).unwrap_or(u32::MAX),
                entry,
                section: section.title.clone(),
                tier: Tier::NotRelated,
                matched,
            });
        }
    }
    let best = records.iter().map(|r| r.score).max().unwrap_or(0);
    for r in &mut records {
        r.tier = tier(r.score, best);
    }
    // Highest score first, the newer record first on a tie.
    records.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.entry.starts.cmp(&a.entry.starts))
    });
    let found = words
        .into_iter()
        .filter(|w| records.iter().any(|r| r.matched.contains(w)))
        .collect();
    Ok(Match { found, records })
}

fn record_text(e: &Entry) -> String {
    let mut parts = vec![e.title.clone()];
    parts.extend(e.place.clone());
    parts.extend(e.bullets.iter().cloned());
    parts.extend(e.links.iter().map(|l| l.label.clone()));
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cv::{EntryInput, add_entry, add_role, add_section};
    use crate::db;

    #[test]
    fn keywords_and_word_matching() {
        assert_eq!(
            advert_keywords("For second-year engineering students. The design, the DESIGN!"),
            ["second", "year", "engineering", "students", "design"]
        );
        assert_eq!(advert_keywords("土木工程 and AI"), ["土木工程"]);
        assert!(contains("ran two competitions", "competition"));
        assert!(contains("built boxes", "box"));
        assert!(contains("(design)", "design"));
        assert!(!contains("redesign work", "design"));
        assert!(!contains("designer", "design"));
        assert!(contains("土木工程學會", "工程"));
    }

    #[test]
    fn tiers_are_relative_to_the_best() {
        assert_eq!(
            [11, 9, 6, 5, 3, 2, 0].map(|s| tier(s, 11)),
            [
                Tier::Most,
                Tier::Most,
                Tier::Semi,
                Tier::Semi,
                Tier::Semi,
                Tier::NotRelated,
                Tier::NotRelated
            ]
        );
        assert_eq!(tier(0, 0), Tier::NotRelated);
        assert_eq!(tier(1, 1), Tier::Most);
    }

    #[test]
    fn records_ranked_against_an_advert() {
        let c = db::open_in_memory().unwrap();
        let projects = add_section(&c, "Projects", "entries", false).unwrap();
        let work = add_section(&c, "Experience", "entries", false).unwrap();
        let rec = |section, title: &str, starts: &str, bullets: &[&str]| {
            add_entry(
                &c,
                section,
                &EntryInput {
                    title: title.into(),
                    starts: Some(starts.into()),
                    bullets: bullets.iter().map(|b| (*b).to_owned()).collect(),
                    ..EntryInput::default()
                },
            )
            .unwrap()
        };
        let bridge = rec(
            projects,
            "Bridge design competition",
            "2026-03",
            &["Built a truss in engineering class."],
        );
        let president = rec(work, "President", "2026-09", &["Service to students."]);
        rec(work, "Shop assistant", "2024-01", &["Stocked shelves."]);
        let tutor = rec(work, "Tutor", "2025-09", &[]);
        add_role(
            &c,
            president,
            &EntryInput {
                title: "Events officer".into(),
                bullets: vec!["Ran a design competition.".into()],
                ..EntryInput::default()
            },
        )
        .unwrap();

        let words = advert_keywords(
            "Engineering students with a design or competition achievement, and service.",
        );
        let m = match_records(&c, &words).unwrap();
        assert_eq!(
            m.found,
            [
                "engineering",
                "students",
                "design",
                "competition",
                "service"
            ]
        );
        let ranked: Vec<(i64, u32, Tier)> = m
            .records
            .iter()
            .map(|r| (r.entry.id, r.score, r.tier))
            .collect();
        // President: service and students, with design and competition through the earlier role.
        // Bridge: engineering, design, competition. Score ties go to the newer record.
        assert_eq!(ranked[0], (president, 4, Tier::Most));
        assert_eq!(ranked[1], (bridge, 3, Tier::Most));
        assert_eq!(ranked[2], (tutor, 0, Tier::NotRelated));
        assert_eq!(ranked[3].2, Tier::NotRelated);
        assert_eq!(m.records[0].section, "Experience");
    }
}
