//! What of a course's work counts: bonus work, and groups of which only the best few do.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, params};

use super::{Assessment, AssessmentInput, assessment, assessments, course, write_assessment};
use crate::grades::{self, Mark, Standing};
use crate::{Error, Result};

/// How an assessment counts towards its course.
#[derive(Clone, Debug, PartialEq)]
pub enum Counts {
    /// By its weight, like everything until chosen otherwise.
    Each,
    /// On top of the 100%.
    Bonus,
    /// Only among the best `keep` of a group: this one and `with`. Each weighs what one of
    /// them counts.
    Best {
        name: String,
        keep: u32,
        with: Vec<i64>,
    },
}

/// The places in `list` of each group's assessments, and how many count.
fn groups(list: &[Assessment]) -> BTreeMap<&str, (Vec<usize>, usize)> {
    let mut out: BTreeMap<&str, (Vec<usize>, usize)> = BTreeMap::new();
    for (i, a) in list.iter().enumerate() {
        let (Some(name), Some(keep), false) = (&a.best_group, a.keep_best, a.bonus) else {
            continue;
        };
        let (places, most) = out.entry(name).or_default();
        places.push(i);
        // two devices may have saved two numbers: the one that leaves out less
        *most = (*most).max(usize::try_from(keep).unwrap_or(usize::MAX));
    }
    out
}

/// `true` for each of `list`, one course's work, except what a group leaves out: the lowest of
/// its marks by percentage once more are in than count, and until then the work without one.
pub fn counted(list: &[Assessment]) -> Vec<bool> {
    let mut counts = vec![true; list.len()];
    let share = |i: usize| list[i].score.map_or(-1.0, |s| s / list[i].max_score);
    for (mut places, keep) in groups(list).into_values() {
        places.sort_by(|a, b| {
            let weight = |i: usize| list[i].weight;
            (share(*b).total_cmp(&share(*a))).then(weight(*b).total_cmp(&weight(*a)))
        });
        for i in places.into_iter().skip(keep) {
            counts[i] = false;
        }
    }
    counts
}

/// The weights of one course's work together: no bonus, and of a group only as many as count.
pub fn weights(list: &[Assessment]) -> f64 {
    let grouped = groups(list);
    let inside: HashSet<usize> = grouped.values().flat_map(|(p, _)| p.clone()).collect();
    let mut all: Vec<f64> = (list.iter().enumerate())
        .filter(|(i, a)| !a.bonus && !inside.contains(i))
        .map(|(_, a)| a.weight)
        .collect();
    for (places, keep) in grouped.into_values() {
        let mut of: Vec<f64> = places.into_iter().map(|i| list[i].weight).collect();
        of.sort_by(|a, b| b.total_cmp(a));
        all.extend(of.into_iter().take(keep));
    }
    grades::total(all)
}

/// Where a course with this work stands.
pub fn standing_of(list: &[Assessment], target: Option<u32>) -> Standing {
    let marks: Vec<Mark> = (list.iter().zip(counted(list)))
        .filter(|(_, counts)| *counts)
        .map(|(a, _)| a.mark())
        .collect();
    grades::standing(&marks, target)
}

/// Refuses a change to assessment `id` that takes its course past 100%. Two devices can add up
/// to more than that: a change that doesn't add weight is always fine.
pub(super) fn check(
    conn: &Connection,
    before: &[Assessment],
    after: &[Assessment],
    id: i64,
) -> Result<()> {
    let total = weights(after);
    let Some(a) = after.iter().find(|a| a.id == id) else {
        return Ok(());
    };
    if total <= weights(before) || course(conn, a.course_id)?.is_project() {
        return Ok(());
    }
    let others: Vec<Assessment> = after.iter().filter(|a| a.id != id).cloned().collect();
    let have = weights(&others);
    grades::check_weight(&[have], total - have)
}

/// The edit form: an assessment, and how it counts.
pub fn save_assessment(
    conn: &Connection,
    id: i64,
    a: &AssessmentInput,
    counts: &Counts,
) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let old = assessment(&tx, id)?;
    let before = assessments(&tx, old.course_id)?;
    write_assessment(&tx, id, a)?;
    match counts {
        Counts::Each | Counts::Bonus => {
            tx.execute(
                "UPDATE assessments SET bonus = ?2, best_group = NULL, keep_best = NULL WHERE id = ?1",
                params![id, *counts == Counts::Bonus],
            )?;
        }
        Counts::Best { name, keep, with } => group(&tx, &old, name, *keep, with)?,
    }
    check(&tx, &before, &assessments(&tx, old.course_id)?, id)?;
    Ok(tx.commit()?)
}

fn group(conn: &Connection, old: &Assessment, name: &str, keep: u32, with: &[i64]) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Rule(
            "Enter a name for the group, for example Quizzes.".into(),
        ));
    }
    if keep == 0 {
        return Err(Error::Rule(
            "Enter how many of the group count: a whole number, 1 or more.".into(),
        ));
    }
    let list = assessments(conn, old.course_id)?;
    let inside = |a: &Assessment| a.id == old.id || with.contains(&a.id);
    // work at 0%, as the import leaves what is over 100%, takes the weight of the others
    let weight = (list.iter().filter(|a| inside(a))).fold(0.0, |w: f64, a| w.max(a.weight));
    for a in &list {
        if inside(a) {
            conn.execute(
                "UPDATE assessments SET bonus = 0, best_group = ?2, keep_best = ?3,
                   weight = CASE WHEN weight = 0 THEN ?4 ELSE weight END WHERE id = ?1",
                params![a.id, name, keep, weight],
            )?;
        } else if a.best_group.is_some()
            && (a.best_group == old.best_group || a.best_group.as_deref() == Some(name))
        {
            conn.execute(
                "UPDATE assessments SET best_group = NULL, keep_best = NULL WHERE id = ?1",
                [a.id],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, CourseInput};

    fn input(a: &Assessment) -> AssessmentInput {
        AssessmentInput {
            kind: a.kind.clone(),
            title: a.title.clone(),
            weight: a.weight,
            due: a.due.replace('T', " "),
            max_score: Some(a.max_score),
        }
    }

    #[test]
    fn the_best_few_count_and_a_bonus_comes_on_top() {
        let c = crate::db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
        let course = CourseInput {
            code: "AA100".into(),
            name: "N".into(),
            credits: 3.0,
            target: Some(80),
            ..Default::default()
        };
        let course = courses::add_course(&c, term, &course).unwrap();
        let add = |title: &str, weight: f64| {
            let new = AssessmentInput {
                kind: "quiz".into(),
                title: title.into(),
                weight,
                due: "2026-10-01".into(),
                max_score: Some(10.0),
            };
            courses::add_assessment(&c, course, &new)
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} is not {b}");
        let now = || courses::standing(&c, course).unwrap();
        let total = || weights(&assessments(&c, course).unwrap());

        add("Exam", 80.0).unwrap();
        let first = add("Quiz 1", 10.0).unwrap();
        let second = add("Quiz 2", 10.0).unwrap();
        assert!(add("Quiz 3", 10.0).is_err(), "past 100%");
        let third = add("Quiz 3", 0.0).unwrap();
        let best = |keep, with: &[i64]| Counts::Best {
            name: " Quizzes ".into(),
            keep,
            with: with.to_vec(),
        };
        let save = |id, counts: &Counts| {
            save_assessment(&c, id, &input(&assessment(&c, id).unwrap()), counts)
        };
        assert!(save(first, &best(0, &[second])).is_err());
        assert!(
            save(first, &best(3, &[second, third])).is_err(),
            "all three are 110%"
        );
        assert_eq!(
            assessment(&c, third).unwrap().weight,
            0.0,
            "nothing half saved"
        );
        save(first, &best(2, &[second, third])).unwrap();
        assert_eq!(assessment(&c, third).unwrap().weight, 10.0);
        near(total(), 100.0);

        // two marked count; the third replaces the worst, not the first
        courses::set_score(&c, first, Some(5.0)).unwrap();
        courses::set_score(&c, second, Some(8.0)).unwrap();
        near(now().so_far.unwrap(), 65.0);
        courses::set_score(&c, third, Some(10.0)).unwrap();
        near(now().so_far.unwrap(), 90.0);
        near(now().remaining, 80.0);
        let list = assessments(&c, course).unwrap();
        let out: Vec<_> = (list.iter().zip(counted(&list)))
            .filter(|(_, counts)| !counts)
            .map(|(a, _)| a.id)
            .collect();
        assert_eq!(out, [first]);

        // a bonus needs no room, and lifts what is banked
        let extra = add("Extra", 0.0).unwrap();
        let mut five = input(&assessment(&c, extra).unwrap());
        five.weight = 5.0;
        save_assessment(&c, extra, &five, &Counts::Bonus).unwrap();
        near(total(), 100.0);
        courses::set_score(&c, extra, Some(10.0)).unwrap();
        near(now().banked, 23.0);
        near(now().so_far.unwrap(), 95.0);
        near(now().needed.unwrap(), (80.0 - 23.0) / 80.0 * 100.0);
        // counted like the rest it would be too much
        assert!(save(extra, &Counts::Each).is_err());

        // one leaves the group: that is one more than fits
        assert!(save(third, &best(2, &[second])).is_err());
        let mut none = input(&assessment(&c, first).unwrap());
        none.weight = 0.0;
        save_assessment(&c, first, &none, &Counts::Each).unwrap();
        save(third, &best(2, &[second])).unwrap();
        near(total(), 100.0);
    }
}
