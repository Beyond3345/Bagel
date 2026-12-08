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
}
