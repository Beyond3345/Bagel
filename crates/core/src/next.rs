//! The "Do next" list: overdue work and past exams on their own, then pending work ranked by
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
    /// Exams, tests and presentations whose time is over, not marked done yet, oldest first.
    pub past: Vec<Assessment>,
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

/// The least course work counts for: a compulsory task worth 0% still has to be done.
const LEAST_WEIGHT: f64 = 2.0;

/// What to do in a term, and around it (`courses::to_do`).
pub fn do_next(conn: &Connection, term_id: i64, now: NaiveDateTime) -> Result<DoNext> {
    let projects: std::collections::HashSet<i64> =
        courses::projects(conn)?.into_iter().map(|p| p.id).collect();
    let mut boost: HashMap<i64, Option<f64>> = HashMap::new();
    let mut out = DoNext::default();
    for a in courses::to_do(conn, term_id, now)? {
        let Some(due) = a.due_at().filter(|_| a.status == "pending") else {
            continue;
        };
        if due < now {
            if a.takes_place() {
                out.past.push(a);
            } else {
                out.overdue.push(a);
            }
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
                let boost = match boost.get(&a.course_id) {
                    Some(b) => *b,
                    None => *boost
                        .entry(a.course_id)
                        .or_insert(behind(conn, a.course_id)?),
                };
                score(a.weight.max(LEAST_WEIGHT), hours, boost)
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

/// The term's work handed in and not marked yet, oldest first. A course with its final grade waits
/// for no marks, and neither does work worth 0%.
pub fn waiting(conn: &Connection, term_id: i64) -> Result<Vec<Assessment>> {
    let courses = courses::courses(conn, term_id)?;
    let open = |a: &Assessment| (courses.iter()).any(|c| c.id == a.course_id && c.grade.is_none());
    let mut all = courses::term_assessments(conn, term_id)?;
    all.retain(|a| a.status == "submitted" && a.score.is_none() && a.weight > 0.0 && open(a));
    Ok(all)
}

/// How far what a course needs is above its target, if known.
fn behind(conn: &Connection, course_id: i64) -> Result<Option<f64>> {
    let target = courses::course(conn, course_id)?.target;
    let needed = courses::standing(conn, course_id)?.needed;
    // out of reach is no more urgent than needing full marks
    let needed = needed.map(|n| n.min(100.0));
    Ok(needed.zip(target).map(|(n, t)| n - f64::from(t)))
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
    fn a_target_out_of_reach_does_not_come_first() {
        let c = crate::db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let add = |code: &str, target, work: &[(&str, f64, Option<f64>)]| {
            let input = courses::CourseInput {
                code: code.into(),
                name: "N".into(),
                credits: 3.0,
                target: Some(target),
                ..Default::default()
            };
            let course = courses::add_course(&c, term, &input).unwrap();
            for (title, weight, score) in work {
                let input = courses::AssessmentInput {
                    kind: "quiz".into(),
                    title: (*title).into(),
                    weight: *weight,
                    due: "2026-12-11".into(),
                    max_score: None,
                };
                let id = courses::add_assessment(&c, course, &input).unwrap();
                if score.is_some() {
                    courses::set_score(&c, id, *score).unwrap();
                }
            }
        };
        add(
            "LOST1",
            90,
            &[("Exam", 95.0, Some(60.0)), ("Last quiz", 5.0, None)],
        );
        add(
            "OPEN1",
            80,
            &[("Quiz", 70.0, Some(80.0)), ("Project", 30.0, None)],
        );
        let now = "2026-12-06T10:00:00".parse().unwrap();
        let first = &do_next(&c, term, now).unwrap().ranked[0];
        assert_eq!(first.assessment.title, "Project");
    }

    #[test]
    fn around_a_term_the_others_work_shows_too() {
        let c = crate::db::open_in_memory().unwrap();
        let day = |s: &str| s.parse().ok();
        let term = |name: &str, from: &str, to: &str| {
            courses::add_term(&c, "Year 1", name, day(from), day(to)).unwrap()
        };
        let old = term("Term 0", "2026-05-01", "2026-08-01");
        let first = term("Term 1", "2026-09-01", "2026-12-20");
        let second = term("Term 2", "2027-01-11", "2027-04-30");
        let add = |term, kind: &str, work: &[(&str, &str)]| {
            let input = courses::CourseInput {
                code: format!("C{term}{kind}"),
                name: "N".into(),
                credits: 3.0,
                ..Default::default()
            };
            let course = courses::add_course(&c, term, &input).unwrap();
            for (title, due) in work {
                let input = courses::AssessmentInput {
                    kind: kind.into(),
                    title: (*title).into(),
                    weight: 0.0,
                    due: (*due).into(),
                    max_score: None,
                };
                courses::add_assessment(&c, course, &input).unwrap();
            }
        };
        add(old, "lab", &[("Forgotten", "2026-07-01")]);
        add(
            first,
            "quiz",
            &[("Late", "2026-12-01"), ("Extension", "2027-02-20")],
        );
        add(first, "exam", &[("Exam", "2026-12-10 14:00")]);
        add(
            second,
            "lab",
            &[("Soon", "2027-01-18"), ("Far", "2027-03-01")],
        );
        let see = |term, now: &str| {
            let n = do_next(&c, term, now.parse().unwrap()).unwrap();
            let names = |l: Vec<Assessment>| l.into_iter().map(|a| a.title).collect::<Vec<_>>();
            let ranked = n.ranked.into_iter().map(|r| r.assessment).collect();
            [names(n.overdue), names(n.past), names(ranked)]
        };
        // in the break the first term is still the current one
        assert_eq!(
            see(first, "2027-01-05T09:00:00"),
            [vec!["Late"], vec!["Exam"], vec!["Soon", "Extension"]]
        );
        assert_eq!(
            see(second, "2027-01-12T09:00:00"),
            [vec!["Late"], vec!["Exam"], vec!["Soon", "Extension", "Far"]]
        );
        assert_eq!(
            see(second, "2027-02-25T09:00:00"),
            [vec!["Soon", "Extension"], vec![], vec!["Far"]]
        );
        // a term looked back at shows only its own
        let back = see(first, "2027-01-12T09:00:00");
        assert_eq!(back[2], ["Extension"]);
        assert_eq!(see(old, "2027-01-12T09:00:00")[0], ["Forgotten"]);
    }

    #[test]
    fn work_that_counts_nothing_still_comes_up() {
        let zero = score(LEAST_WEIGHT, 24.0, None);
        assert!(zero > score(50.0, 60.0 * 24.0, None));
    }

    #[test]
    fn importance_levels() {
        assert_eq!(importance(0.0), 1, "old deadlines are Normal");
        assert_eq!(importance(5.0), 0);
        assert_eq!(importance(20.0), 2);
        assert_eq!(importance(40.0), 3);
    }

    #[test]
    fn what_is_handed_in_waits_for_its_mark() {
        let c = crate::db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let course = |code: &str| {
            let input = courses::CourseInput {
                code: code.into(),
                name: "N".into(),
                credits: 3.0,
                ..Default::default()
            };
            courses::add_course(&c, term, &input).unwrap()
        };
        let add = |course, title: &str, weight, due: &str| {
            let input = courses::AssessmentInput {
                kind: "quiz".into(),
                title: title.into(),
                weight,
                due: due.into(),
                max_score: None,
            };
            let id = courses::add_assessment(&c, course, &input).unwrap();
            courses::set_status(&c, id, "submitted").unwrap();
            id
        };
        let (a, b) = (course("AA100"), course("BB100"));
        add(a, "Later", 10.0, "2026-11-01");
        add(a, "Sooner", 10.0, "2026-10-01");
        add(a, "Attendance", 0.0, "2026-10-01");
        let marked = add(a, "Marked", 10.0, "2026-10-01");
        courses::set_score(&c, marked, Some(80.0)).unwrap();
        add(b, "Finished course", 10.0, "2026-10-01");
        courses::set_final_grades(&c, &[(&courses::course(&c, b).unwrap(), "Pass".into())])
            .unwrap();
        let titles: Vec<_> = waiting(&c, term)
            .unwrap()
            .into_iter()
            .map(|a| a.title)
            .collect();
        assert_eq!(titles, ["Sooner", "Later"]);
    }
}
