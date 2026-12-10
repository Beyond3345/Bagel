//! Grade maths: where a course stands, the weight check, and term and cumulative GPA.

use crate::{Error, Result};

/// One assessment as the maths sees it. `score` is `None` until marked ("not yet", never 0).
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub weight: u32,
    pub score: Option<f64>,
    pub max_score: f64,
}

#[derive(Debug, PartialEq)]
pub struct Standing {
    /// Average of marked work, in percent. `None` while nothing is marked.
    pub so_far: Option<f64>,
    /// Marks secured out of 100: the sum of score / max × weight.
    pub banked: f64,
    /// Weight not yet marked, in percent.
    pub remaining: u32,
    /// Percent needed on the remaining weight to reach the target. `None` without a target or
    /// with nothing left to mark.
    pub needed: Option<f64>,
}

pub fn standing(marks: &[Mark], target: Option<u32>) -> Standing {
    let (mut banked, mut marked) = (0.0, 0u32);
    for m in marks {
        if let Some(score) = m.score {
            banked += score / m.max_score * f64::from(m.weight);
            marked += m.weight;
        }
    }
    let remaining = 100u32.saturating_sub(marked);
    Standing {
        so_far: (marked > 0).then(|| banked / f64::from(marked) * 100.0),
        banked,
        remaining,
        needed: target
            .filter(|_| remaining > 0)
            .map(|t| (f64::from(t) - banked) / f64::from(remaining) * 100.0),
    }
}

/// Refuses a weight that would take a course past 100%. Weight 0 is allowed.
pub fn check_weight(existing: &[u32], new: u32) -> Result<()> {
    let have: u32 = existing.iter().sum();
    let total = have + new;
    if new > 100 || total > 100 {
        return Err(Error::Rule(format!(
            "The weights would add up to {total}%. This course already has {have}% entered. \
             Lower another assessment first, or enter 0 if this assessment does not count \
             toward the grade."
        )));
    }
    Ok(())
}

/// One band of a GPA scale, kept in Settings › Courses and grades.
#[derive(Clone, Debug)]
pub struct Band {
    pub grade: String,
    /// Lowest percentage that earns this grade, for projecting a grade before the final one.
    pub from: f64,
    pub points: f64,
}

/// A course in a GPA sum: its credits and either its final grade or a projected percentage.
pub struct GpaCourse<'a> {
    pub credits: u32,
    pub final_grade: Option<&'a str>,
    pub projected: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct Gpa {
    pub value: f64,
    /// True when any course used a projected grade; the label then says "projected".
    pub projected: bool,
}

/// Credit-weighted GPA over the courses that have a final or projected grade.
/// `scale` is ordered from the highest band down.
pub fn gpa(courses: &[GpaCourse], scale: &[Band]) -> Option<Gpa> {
    let (mut points, mut credits, mut projected) = (0.0, 0u32, false);
    for c in courses {
        let band = match (c.final_grade, c.projected) {
            (Some(g), _) => scale.iter().find(|b| b.grade == g),
            (None, Some(p)) => {
                projected = true;
                scale.iter().find(|b| p >= b.from)
            }
            (None, None) => None,
        };
        if let Some(b) = band {
            points += b.points * f64::from(c.credits);
            credits += c.credits;
        }
    }
    (credits > 0).then(|| Gpa {
        value: points / f64::from(credits),
        projected,
    })
}

/// The grading systems Bagel knows. The points scales start from common bands the user edits to
/// match their university; WAM averages the marks themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// A = 4.0 (most of North America).
    Four,
    /// A+ = 4.3 (Hong Kong and others).
    FourThree,
    /// HD = 7 (Australia's 7-point GPA).
    Seven,
    /// Weighted average mark: the credit-weighted mean of percentage marks.
    Wam,
}

impl Scale {
    pub const ALL: [Self; 4] = [Self::Four, Self::FourThree, Self::Seven, Self::Wam];

    /// The value stored in the database.
    pub fn key(self) -> &'static str {
        match self {
            Self::Four => "4.0",
            Self::FourThree => "4.3",
            Self::Seven => "7",
            Self::Wam => "wam",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Starting bands, highest first. Empty for WAM, which has none.
    pub fn preset_bands(self) -> Vec<Band> {
        let rows: &[(&str, f64, f64)] = match self {
            Self::Four => &[
                ("A", 93.0, 4.0),
                ("A-", 90.0, 3.7),
                ("B+", 87.0, 3.3),
                ("B", 83.0, 3.0),
                ("B-", 80.0, 2.7),
                ("C+", 77.0, 2.3),
                ("C", 73.0, 2.0),
                ("C-", 70.0, 1.7),
                ("D+", 67.0, 1.3),
                ("D", 63.0, 1.0),
                ("D-", 60.0, 0.7),
                ("F", 0.0, 0.0),
            ],
            Self::FourThree => &[
                ("A+", 90.0, 4.3),
                ("A", 85.0, 4.0),
                ("A-", 80.0, 3.7),
                ("B+", 75.0, 3.3),
                ("B", 70.0, 3.0),
                ("B-", 65.0, 2.7),
                ("C+", 60.0, 2.3),
                ("C", 55.0, 2.0),
                ("C-", 50.0, 1.7),
                ("D+", 45.0, 1.3),
                ("D", 40.0, 1.0),
                ("F", 0.0, 0.0),
            ],
            Self::Seven => &[
                ("HD", 85.0, 7.0),
                ("D", 75.0, 6.0),
                ("C", 65.0, 5.0),
                ("P", 50.0, 4.0),
                ("F", 0.0, 0.0),
            ],
            Self::Wam => &[],
        };
        rows.iter()
            .map(|&(g, from, points)| Band {
                grade: g.into(),
                from,
                points,
            })
            .collect()
    }
}

/// Weighted average mark over courses with a final mark (`final_grade` holds the number, e.g.
/// "78") or else a projected percentage.
pub fn wam(courses: &[GpaCourse]) -> Option<Gpa> {
    let (mut sum, mut credits, mut projected) = (0.0, 0u32, false);
    for c in courses {
        let mark = match (
            c.final_grade.and_then(|g| g.trim().parse::<f64>().ok()),
            c.projected,
        ) {
            (Some(m), _) => m,
            (None, Some(p)) => {
                projected = true;
                p
            }
            (None, None) => continue,
        };
        sum += mark * f64::from(c.credits);
        credits += c.credits;
    }
    (credits > 0).then(|| Gpa {
        value: sum / f64::from(credits),
        projected,
    })
}

/// Reads a course's final grade as the university gives it: a grade (`B+`, any case) or its
/// points (`3.3`), stored as the grade so the GPA counts it; on WAM, the mark (`78`).
pub fn parse_final(input: &str, bands: &[Band]) -> Result<String> {
    let s = input.trim().trim_end_matches('%').trim();
    if bands.is_empty() {
        return s
            .parse::<f64>()
            .ok()
            .filter(|m| (0.0..=100.0).contains(m))
            .map(|_| s.to_owned())
            .ok_or_else(|| Error::Rule("The final mark is a number from 0 to 100.".into()));
    }
    let by_points = || {
        let v = s.parse::<f64>().ok()?;
        bands.iter().find(|b| (b.points - v).abs() < 0.05)
    };
    bands
        .iter()
        .find(|b| b.grade.eq_ignore_ascii_case(s))
        .or_else(by_points)
        .map(|b| b.grade.clone())
        .ok_or_else(|| {
            let grades: Vec<&str> = bands.iter().map(|b| b.grade.as_str()).collect();
            Error::Rule(format!(
                "\u{201c}{s}\u{201d} isn't a grade here. Enter one of {} or its points.",
                grades.join(", ")
            ))
        })
}

/// Parses a course target entered as a percentage (`80`, `80%`), a target GPA (`4.0`, `3.7`),
/// or a grade letter (`A`, `B+`) into the stored percentage (`0..=100`).
pub fn parse_target(input: &str, bands: &[Band]) -> Result<Option<u32>> {
    let s = input.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if let Some(pct) = s.strip_suffix('%') {
        return pct
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|t| *t <= 100)
            .map(Some)
            .ok_or_else(|| {
                Error::Rule("The target is a percentage from 0 to 100, or leave it empty.".into())
            });
    }
    if let Some(b) = bands.iter().find(|b| b.grade.eq_ignore_ascii_case(s)) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pct = b.from.clamp(0.0, 100.0).round() as u32;
        return Ok(Some(pct));
    }
    if !bands.is_empty()
        && let Ok(v) = s.parse::<f64>()
        && v.is_finite()
        && v >= 0.0
    {
        let max_pts = bands.iter().map(|b| b.points).fold(0.0_f64, f64::max);
        let looks_like_gpa = s.contains('.') || (v > 0.0 && v <= max_pts);
        if looks_like_gpa {
            if v > max_pts + 1e-6 {
                return Err(Error::Rule(format!(
                    "Target GPA {s} is above this scale's highest grade ({max_pts:.1}). Enter a GPA up to {max_pts:.1} or add % for a percentage."
                )));
            }
            if let Some(b) = bands.iter().rev().find(|b| b.points + 1e-6 >= v) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let pct = b.from.clamp(0.0, 100.0).round() as u32;
                return Ok(Some(pct));
            }
        }
    }
    s.parse::<u32>().ok().filter(|t| *t <= 100).map(Some).ok_or_else(|| {
        Error::Rule(if bands.is_empty() {
            "The target is a percentage from 0 to 100, or leave it empty.".into()
        } else {
            "Enter a target percentage (e.g. 80), a target GPA (e.g. 4.0), or a grade (e.g. A), or leave it empty.".into()
        })
    })
}

/// Formats a stored target percentage alongside its matching grade and GPA when a scale is active.
pub fn target_label(target: u32, bands: &[Band]) -> String {
    if let Some(b) = bands.iter().find(|b| f64::from(target) >= b.from) {
        format!("{target}% ({} · {:.1})", b.grade, b.points)
    } else {
        format!("{target}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(weight: u32, score: Option<f64>) -> Mark {
        Mark {
            weight,
            score,
            max_score: 100.0,
        }
    }

    #[test]
    fn standing_matches_the_plan_example() {
        // Plan: 75.7% on 35% marked, 26.5 banked, 82.3% needed on the remaining 65% for 80.
        let marks = [
            m(15, Some(70.0)),
            m(20, Some(80.0)),
            m(25, None),
            m(40, None),
        ];
        let s = standing(&marks, Some(80));
        assert!((s.banked - 26.5).abs() < 1e-9);
        assert_eq!(s.remaining, 65);
        assert!((s.so_far.unwrap() - 75.714).abs() < 1e-3);
        assert!((s.needed.unwrap() - 82.307).abs() < 1e-3);
    }

    #[test]
    fn unmarked_work_is_not_zero() {
        let s = standing(&[m(30, None)], None);
        assert_eq!(s.so_far, None);
        assert!(s.banked.abs() < f64::EPSILON);
        assert_eq!(s.needed, None);
        let out_of_20 = standing(
            &[Mark {
                weight: 10,
                score: Some(15.0),
                max_score: 20.0,
            }],
            None,
        );
        assert!((out_of_20.banked - 7.5).abs() < 1e-9);
    }

    #[test]
    fn weight_check() {
        assert!(check_weight(&[20, 50], 30).is_ok());
        assert!(check_weight(&[100], 0).is_ok());
        let e = check_weight(&[60, 40], 5).unwrap_err().to_string();
        assert!(e.starts_with("The weights would add up to 105%. This course already has 100%"));
        assert!(check_weight(&[], 101).is_err());
    }

    #[test]
    fn term_and_cumulative_gpa() {
        let scale = [
            Band {
                grade: "A".into(),
                from: 85.0,
                points: 4.0,
            },
            Band {
                grade: "B".into(),
                from: 70.0,
                points: 3.0,
            },
            Band {
                grade: "C".into(),
                from: 55.0,
                points: 2.0,
            },
            Band {
                grade: "F".into(),
                from: 0.0,
                points: 0.0,
            },
        ];
        let term = [
            GpaCourse {
                credits: 3,
                final_grade: Some("A"),
                projected: None,
            },
            GpaCourse {
                credits: 5,
                final_grade: Some("C"),
                projected: None,
            },
        ];
        let g = gpa(&term, &scale).unwrap();
        assert!((g.value - 2.75).abs() < 1e-9);
        assert!(!g.projected);

        let with_projection = [
            GpaCourse {
                credits: 3,
                final_grade: Some("A"),
                projected: Some(10.0),
            },
            GpaCourse {
                credits: 3,
                final_grade: None,
                projected: Some(72.0),
            },
            GpaCourse {
                credits: 3,
                final_grade: None,
                projected: None,
            },
        ];
        let g = gpa(&with_projection, &scale).unwrap();
        assert!((g.value - 3.5).abs() < 1e-9);
        assert!(g.projected);
        assert_eq!(gpa(&[], &scale), None);
    }

    #[test]
    fn preset_scales() {
        for scale in Scale::ALL {
            assert_eq!(Scale::from_key(scale.key()), Some(scale));
            let bands = scale.preset_bands();
            assert!(
                bands
                    .windows(2)
                    .all(|w| w[0].from > w[1].from && w[0].points >= w[1].points)
            );
            assert!(
                bands.last().is_none_or(|b| b.from == 0.0),
                "{scale:?} must cover 0%"
            );
        }
        let courses = [
            GpaCourse {
                credits: 3,
                final_grade: Some("A+"),
                projected: None,
            },
            GpaCourse {
                credits: 3,
                final_grade: None,
                projected: Some(71.0),
            },
        ];
        let g = gpa(&courses, &Scale::FourThree.preset_bands()).unwrap();
        assert!((g.value - 3.65).abs() < 1e-9);
        let g = gpa(
            &[GpaCourse {
                credits: 6,
                final_grade: None,
                projected: Some(80.0),
            }],
            &Scale::Seven.preset_bands(),
        );
        assert!((g.unwrap().value - 6.0).abs() < 1e-9);
        assert!(
            (gpa(&courses[1..], &Scale::Four.preset_bands())
                .unwrap()
                .value
                - 1.7)
                .abs()
                < 1e-9
        );
    }

    #[test]
    fn weighted_average_mark() {
        let courses = [
            GpaCourse {
                credits: 3,
                final_grade: Some("78"),
                projected: None,
            },
            GpaCourse {
                credits: 6,
                final_grade: None,
                projected: Some(70.0),
            },
            GpaCourse {
                credits: 3,
                final_grade: None,
                projected: None,
            },
        ];
        let w = wam(&courses).unwrap();
        assert!((w.value - 72.666_666).abs() < 1e-5);
        assert!(w.projected);
        assert_eq!(wam(&courses[2..]), None);
    }

    #[test]
    fn parse_target_accepts_percent_gpa_and_grade() {
        let bands = Scale::FourThree.preset_bands();
        assert_eq!(parse_target("", &bands).unwrap(), None);
        assert_eq!(parse_target("80", &bands).unwrap(), Some(80));
        assert_eq!(parse_target("80%", &bands).unwrap(), Some(80));
        assert_eq!(parse_target("4.0", &bands).unwrap(), Some(85));
        assert_eq!(parse_target("4.3", &bands).unwrap(), Some(90));
        assert_eq!(parse_target("3.7", &bands).unwrap(), Some(80));
        assert_eq!(parse_target("3.5", &bands).unwrap(), Some(80));
        assert_eq!(parse_target("a-", &bands).unwrap(), Some(80));
        assert_eq!(parse_target("4%", &bands).unwrap(), Some(4));
        assert!(parse_target("4.5", &bands).is_err());
        assert!(parse_target("105", &bands).is_err());
        assert_eq!(target_label(85, &bands), "85% (A · 4.0)");
        assert_eq!(target_label(85, &[]), "85%");
    }

    #[test]
    fn final_grade_as_letter_or_points() {
        let bands = Scale::FourThree.preset_bands();
        assert_eq!(parse_final("b+", &bands).unwrap(), "B+");
        assert_eq!(parse_final("3.3", &bands).unwrap(), "B+");
        assert!(parse_final("3.35", &bands).is_err());
        assert_eq!(parse_final("78", &[]).unwrap(), "78", "WAM keeps the mark");
        assert!(parse_final("B+", &[]).is_err());
    }
}
