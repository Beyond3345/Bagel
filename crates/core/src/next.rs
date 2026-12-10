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
pub fn score(weight: u32, hours_left: f64, boost_pts: Option<f64>) -> f64 {
    let days = (hours_left / 24.0).max(0.5);
    f64::from(weight) / days * (1.0 + boost_pts.unwrap_or(0.0).max(0.0) / 100.0)
}

/// The weight a project's deadline ranks with: deadlines carry no marks but still matter.
// ponytail: one fixed value, a per-project importance setting if 10 ranks them wrongly
pub const PROJECT_WEIGHT: u32 = 10;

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
            let weight = if projects.contains(&a.course_id) {
                PROJECT_WEIGHT
            } else {
                a.weight
            };
            let score = score(weight, hours, boost.get(&a.course_id).copied().flatten());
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
        let quiz = score(5, 24.0, None);
        let truss = score(15, 3.4 * 24.0, Some(2.3));
        let exam = score(50, 13.4 * 24.0, Some(2.3));
        assert!(quiz > truss && truss > exam, "{quiz} {truss} {exam}");
        assert!((score(10, 1.0, None) - 20.0).abs() < 1e-9, "half-day floor");
        assert!(
            (score(10, 48.0, Some(-5.0)) - 5.0).abs() < 1e-9,
            "ahead never sinks"
        );
    }
}
