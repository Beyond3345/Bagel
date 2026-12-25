//! The "Do next" list: overdue work on its own, then pending work ranked by
//! weight ÷ max(days left, ½) × (1 + max(0, needed − target) ÷ 100).

use std::collections::HashMap;

use chrono::NaiveDateTime;
use rusqlite::Connection;

use crate::Result;
use crate::courses::{self, Assessment};

#[derive(Debug)]
pub struct Ranked {
    pub assessment: Assessment,
    pub score: f64,
}

#[derive(Debug, Default)]
pub struct DoNext {
    /// Pending work past its due time, oldest first.
    pub overdue: Vec<Assessment>,
    /// Pending work still to come, highest score first.
    pub ranked: Vec<Ranked>,
}

/// The score for one pending assessment. `boost_pts` is the course's `needed − target`, if known.
pub fn score(weight: f64, hours_left: f64, boost_pts: Option<f64>) -> f64 {
    let days = (hours_left / 24.0).max(0.5);
    weight / days * (1.0 + boost_pts.unwrap_or(0.0).max(0.0) / 100.0)
}

/// A project deadline's importance, chosen when it is set and stored in its weight column: the
/// weight it ranks with. Ranking already divides by the days left, so a deadline climbs as it
/// nears; `URGENT_DAYS` before it, the score is doubled on top.
pub const IMPORTANCE: [(&str, f64); 4] = [
    ("Low", 5.0),
    ("Normal", 10.0),
    ("High", 20.0),
    ("Critical", 40.0),
];
pub const URGENT_DAYS: f64 = 3.0;

/// The level a stored weight stands for; deadlines made before levels existed are Normal.
pub fn importance(weight: f64) -> usize {
    IMPORTANCE
        .iter()
        .rposition(|(_, w)| weight >= *w)
        .unwrap_or(1)
}

pub fn do_next(conn: &Connection, term_id: i64, now: NaiveDateTime) -> Result<DoNext> {
    let projects: std::collections::HashSet<i64> =
        courses::projects(conn)?.into_iter().map(|p| p.id).collect();
    let mut boost: HashMap<i64, Option<f64>> = HashMap::new();
    for c in courses::courses(conn, term_id)? {
        let s = courses::standing(conn, c.id)?;
        boost.insert(c.id, s.needed.zip(c.target).map(|(n, t)| n - f64::from(t)));
    }
    let mut out = DoNext::default();
    for a in courses::term_assessments(conn, term_id)? {
        let Some(due) = a.due_at().filter(|_| a.status == "pending") else {
            continue;
        };
        if due < now {
            out.overdue.push(a);
        } else {
            #[allow(clippy::cast_precision_loss)] // minutes in a term fit an f64 exactly
            let hours = (due - now).num_minutes() as f64 / 60.0;
            let score = if projects.contains(&a.course_id) {
                let weight = IMPORTANCE[importance(a.weight)].1;
                let urgent = if hours / 24.0 <= URGENT_DAYS {
                    2.0
                } else {
                    1.0
                };
                score(weight, hours, None) * urgent
            } else {
                score(a.weight, hours, boost.get(&a.course_id).copied().flatten())
            };
            out.ranked.push(Ranked {
                assessment: a,
                score,
            });
        }
    }
    out.ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.assessment.due.cmp(&b.assessment.due))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_example_order() {
        // the plan's Today render: Quiz 4 (5%, tomorrow) before the truss report (15%, ~3.4 days)
        // and the exam (50%, ~13.4 days, CIVL2101 needs 82.3 for 80)
        let quiz = score(5.0, 24.0, None);
        let truss = score(15.0, 3.4 * 24.0, Some(2.3));
        let exam = score(50.0, 13.4 * 24.0, Some(2.3));
        assert!(quiz > truss && truss > exam, "{quiz} {truss} {exam}");
        assert!(
            (score(10.0, 1.0, None) - 20.0).abs() < 1e-9,
            "half-day floor"
        );
        assert!(
            (score(10.0, 48.0, Some(-5.0)) - 5.0).abs() < 1e-9,
            "ahead never sinks"
        );
    }

    #[test]
    fn importance_levels() {
        assert_eq!(importance(0.0), 1, "old deadlines are Normal");
        assert_eq!(importance(5.0), 0);
        assert_eq!(importance(20.0), 2);
        assert_eq!(importance(40.0), 3);
    }
}
