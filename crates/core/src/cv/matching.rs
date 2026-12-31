//! The three-tier match, ported from uniToolkit's CV search engine: a record scores one point for
//! each keyword it contains (English words whole, with a plural ending; Chinese, which has no
//! spaces, as two-character pieces). The tiers are new (decided 9 December 2026): relative to the best record, most related
//! from 60% of its score, semi-related from 20%, the rest not related.

use rusqlite::Connection;

use super::{Entry, entries, roles, sections, skills};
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
    /// The keyword chips: keywords a record or a skill contains, in the order given.
    pub found: Vec<String>,
    /// The other keywords: nothing on the CV says them.
    pub missing: Vec<String>,
    /// Every record (earlier roles count toward the record above them), best first.
    pub records: Vec<Scored>,
}

const STOP_WORDS: [&str; 143] = [
    "the", "a", "an", "and", "or", "but", "in", "on", "at", "to", "for", "of", "with", "by",
    "from", "as", "is", "was", "are", "were", "been", "be", "have", "has", "had", "do", "does",
    "did", "will", "would", "could", "should", "may", "might", "can", "this", "that", "these",
    "those", "i", "you", "he", "she", "it", "we", "they", "my", "your", "our", "their", "us", "if",
    "no", "so", "up", "about", "above", "across", "after", "all", "along", "already", "also", "am",
    "among", "another", "any", "anyone", "because", "become", "before", "being", "below",
    "between", "both", "during", "each", "either", "enough", "etc", "ever", "every", "few",
    "further", "get", "her", "here", "him", "his", "how", "however", "into", "its", "just", "like",
    "many", "more", "most", "much", "must", "need", "new", "not", "now", "off", "one", "only",
    "other", "others", "out", "over", "own", "per", "please", "same", "shall", "since", "some",
    "such", "than", "them", "then", "there", "through", "too", "under", "until", "upon", "very",
    "want", "well", "what", "when", "where", "whether", "which", "while", "who", "whose", "why",
    "within", "without", "yet",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Chinese characters.
fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Characters that only join Chinese words together: no piece crosses them.
const HAN_JOINS: &str = "的了和及與与或是為为於于之並并等我你您他她們们";

/// Two-character words found in every advert.
const HAN_STOP: [&str; 12] = [
    "以上", "以下", "有關", "有关", "相關", "相关", "負責", "负责", "具備", "具备", "可以", "如有",
];

/// Short words worth matching, by how they are written: names of languages and fields in capitals.
/// One letter alone only for the two languages called that.
fn short_name(w: &str) -> bool {
    match w.chars().count() {
        1 => matches!(w, "C" | "R"),
        _ => w.chars().all(|c| !c.is_lowercase()) && w.chars().any(char::is_uppercase),
    }
}

/// What an advert asks for: English words longer than two letters or written like a name (AI, C#,
/// R), and Chinese in two-character pieces. Lower case, no stop words, each once, in order.
pub fn advert_keywords(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |w: String| {
        if !out.contains(&w) {
            out.push(w);
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let han = is_han(chars[i]);
        while i < chars.len() && is_word(chars[i]) && is_han(chars[i]) == han {
            i += 1;
        }
        if i == start {
            i += 1; // a space or a mark
            continue;
        }
        if han {
            for part in chars[start..i].split(|c| HAN_JOINS.contains(*c)) {
                for pair in part.windows(2) {
                    let w: String = pair.iter().collect();
                    if !HAN_STOP.contains(&w.as_str()) {
                        add(w);
                    }
                }
            }
            continue;
        }
        let word = i;
        // C#, F#, C++: at most the two marks, after one letter
        while word == start + 1 && i < word + 2 && matches!(chars.get(i), Some('#' | '+')) {
            i += 1;
        }
        let w: String = chars[start..i].iter().collect();
        let lower = w.to_lowercase();
        // R&D is one thing, not the language R
        let joined = chars.get(i) == Some(&'&') || (start > 0 && chars[start - 1] == '&');
        let long = lower.chars().count() > 2;
        let short = i > word || (!joined && short_name(&w));
        if (long || short) && !STOP_WORDS.contains(&lower.as_str()) {
            add(lower);
        }
    }
    out
}

/// Whether lower-cased `text` contains `keyword`, in the singular or the plural: an advert asks
/// for "projects" and a record says "project".
fn contains(text: &str, keyword: &str) -> bool {
    let word = keyword.len() > 3 && keyword.is_ascii();
    let end = |s: &str| keyword.strip_suffix(s).filter(|_| word);
    let hiss = |stem: &&str| {
        ["s", "x", "z", "ch", "sh"]
            .iter()
            .any(|h| stem.ends_with(h))
    };
    let others = [
        end("ies").map(|stem| format!("{stem}y")),
        end("y").map(|stem| format!("{stem}ies")),
        end("es").filter(hiss).map(str::to_owned),
        end("s")
            .filter(|stem| !stem.ends_with('s'))
            .map(str::to_owned),
    ];
    contains_word(text, keyword) || others.iter().flatten().any(|w| contains_word(text, w))
}

/// Whether lower-cased `text` contains `keyword`: as plain text when it is not ASCII, else as a
/// whole word that may end in `s` or `es` (short names like AI and R only as they are).
fn contains_word(text: &str, keyword: &str) -> bool {
    if !keyword.is_ascii() {
        return text.contains(keyword);
    }
    let short = keyword.len() <= 2;
    // Chinese beside an English word is a boundary, as a space would be
    let within = |c: char| {
        (is_word(c) && !is_han(c)) || (keyword.len() == 1 && matches!(c, '#' | '+' | '&'))
    };
    text.match_indices(keyword).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let rest = &text[i + keyword.len()..];
        let rest = if short {
            rest
        } else {
            rest.strip_prefix("es")
                .filter(|r| !r.starts_with(within))
                .or_else(|| rest.strip_prefix('s'))
                .unwrap_or(rest)
        };
        !before.is_some_and(within) && !rest.starts_with(within)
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
    let mut known = String::new();
    for section in sections(conn)? {
        if section.kind != "entries" {
            for s in skills(conn, section.id)? {
                known += &format!("{}\n{}\n", s.name, s.note.unwrap_or_default()).to_lowercase();
            }
            continue;
        }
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
    let (found, missing) = words
        .into_iter()
        .partition(|w| records.iter().any(|r| r.matched.contains(w)) || contains(&known, w));
    Ok(Match {
        found,
        missing,
        records,
    })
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
        assert_eq!(
            advert_keywords("土木工程 and AI"),
            ["土木", "木工", "工程", "ai"]
        );
        assert_eq!(
            advert_keywords("負責結構的設計和AutoCAD繪圖"),
            ["責結", "結構", "設計", "autocad", "繪圖"]
        );
        assert_eq!(
            advert_keywords("C#, C++ or R; we do R&D at UI level. To go up"),
            ["c#", "c++", "r", "ui", "level"]
        );
        assert!(contains("wrote it in r and c#", "r"));
        assert!(contains("wrote it in r and c#", "c#"));
        assert!(!contains("wrote it in c# and c++, for r&d", "c"));
        assert!(!contains("wrote it in c# and c++, for r&d", "r"));
        assert!(contains("用ai設計", "ai") && !contains("aid, cs", "ai"));
        assert!(contains("ran two competitions", "competition"));
        assert!(contains("built boxes", "box"));
        assert!(contains("a bridge project", "projects"));
        assert!(contains("led a company, took a class", "companies"));
        assert!(contains("led two companies, took a class", "company"));
        assert!(contains("took a class", "classes"));
        assert!(!contains("a clas", "class"));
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

    #[test]
    fn a_skill_counts_and_the_rest_is_missing() {
        let c = db::open_in_memory().unwrap();
        let skills = add_section(&c, "Skills", "skills", false).unwrap();
        crate::cv::add_skill(&c, skills, "AutoCAD", None, Some("drawings")).unwrap();
        let words = ["autocad", "drawing", "welding"].map(str::to_owned);
        let m = match_records(&c, &words).unwrap();
        assert_eq!(m.found, ["autocad", "drawing"]);
        assert_eq!(m.missing, ["welding"]);
    }
}
