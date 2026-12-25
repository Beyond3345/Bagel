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
    let letter = GpaCourse {
        credits: 3,
        final_grade: Some("A"),
        projected: Some(50.0),
    };
    assert_eq!(wam(&[letter]), None, "not in this system: left out");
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

/// The same mark on every piece of work earns the band that starts there, whatever the weights.
#[test]
fn a_mark_on_a_band_edge_is_in_the_band() {
    for scale in [Scale::Four, Scale::FourThree, Scale::Seven] {
        let bands = scale.preset_bands();
        for b in &bands {
            for w1 in 1..100u32 {
                for w2 in 1..=(100 - w1) {
                    for max_score in [100.0, 50.0, 20.0, 10.0] {
                        let mark = |weight| Mark {
                            weight,
                            score: Some(b.from * max_score / 100.0),
                            max_score,
                        };
                        let so_far = standing(&[mark(w1), mark(w2)], None).so_far.unwrap();
                        assert_eq!(band_at(&bands, so_far).unwrap().grade, b.grade, "{so_far}");
                    }
                }
            }
        }
    }
    let four = Scale::Four.preset_bands();
    assert_eq!(band_at(&four, 89.999_999_999_999_99).unwrap().grade, "A-");
    assert_eq!(band_at(&four, 89.99).unwrap().grade, "B+");
}

#[test]
fn a_target_from_a_grade_reaches_that_grade() {
    let mut bands = Scale::FourThree.preset_bands();
    bands[1].from = 84.4;
    assert_eq!(parse_target("A", &bands).unwrap(), Some(85));
    assert_eq!(parse_target("4.0", &bands).unwrap(), Some(85));
    assert!(target_label(85, &bands).contains("(A ·"));
}

#[test]
fn needed_says_reached_or_out_of_reach() {
    let need = |score, target| standing(&[m(50, Some(score))], Some(target)).need();
    assert_eq!(need(90.0, 40), Some(Need::Reached));
    assert_eq!(need(80.0, 40), Some(Need::Reached), "exactly there");
    assert_eq!(need(40.0, 70), Some(Need::Percent(100.0)));
    assert_eq!(need(20.0, 70), Some(Need::OutOfReach));
    assert_eq!(standing(&[m(50, None)], None).need(), None);
}

#[test]
fn weights_as_typed() {
    for typed in ["15", "15%", "15 %", " 15 % "] {
        assert_eq!(parse_weight(typed).unwrap(), 15, "{typed}");
    }
    for bad in ["", "%", "-5", "15%%", "12.5"] {
        assert!(parse_weight(bad).is_err(), "{bad}");
    }
}

#[test]
fn final_grades_across_a_change_of_scale() {
    use crate::courses::{self, CourseInput, TermInput};
    let conn = crate::db::open_in_memory().unwrap();
    let year = |y: &str| TermInput {
        year: y.into(),
        name: "Semester 1".into(),
        ..TermInput::default()
    };
    crate::study::first_run(&conn, Scale::FourThree, &[year("Year 1"), year("Year 2")]).unwrap();
    let terms = courses::terms(&conn).unwrap();
    let add = |term: usize, code: &str, grade: &str| {
        let input = CourseInput {
            code: code.into(),
            name: code.into(),
            credits: 3,
            ..CourseInput::default()
        };
        let id = courses::add_course(&conn, terms[term].id, &input).unwrap();
        courses::set_final_grade(&conn, id, Some(grade)).unwrap();
    };
    add(0, "AA100", "A+");
    add(0, "BB100", "D");
    add(0, "CC100", "F");
    add(1, "CC100", "B"); // retaken after the fail
    add(1, "AA100", "A"); // passed twice
    let all = || -> Vec<_> {
        terms
            .iter()
            .flat_map(|t| courses::courses(&conn, t.id).unwrap())
            .collect()
    };
    assert_eq!(credits(&conn, &all()).unwrap(), (9, true));

    let changed = scale_change(&conn, Scale::Seven).unwrap();
    let of = |code: &str, grade: &str| {
        let c = changed.iter().find(|c| c.code == code && c.grade == grade);
        c.map(|c| (c.from, c.to))
    };
    assert_eq!(
        of("AA100", "A+"),
        Some((Some(4.3), None)),
        "not in the 7-point scale"
    );
    assert_eq!(of("BB100", "D"), Some((Some(1.0), Some(6.0))), "worth more");
    assert_eq!(of("CC100", "F"), None, "0 points in both");

    crate::study::set_scale(&conn, Scale::Seven).unwrap();
    assert_eq!(
        left_out(&conn, &all()).unwrap(),
        ["AA100", "AA100", "CC100"]
    );
    assert_eq!(
        credits(&conn, &all()).unwrap(),
        (15, false),
        "passes unknown"
    );

    // on WAM too, what is said to be left out is what the average leaves out
    let marked = all().remove(0);
    let quiz = courses::AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz".into(),
        weight: 10,
        due: "2026-10-01".into(),
        ..Default::default()
    };
    let quiz = courses::add_assessment(&conn, marked.id, &quiz).unwrap();
    courses::set_score(&conn, quiz, Some(50.0)).unwrap();
    crate::study::set_scale(&conn, Scale::Wam).unwrap();
    let one = [marked];
    assert_eq!(left_out(&conn, &one).unwrap(), [one[0].code.as_str()]);
    assert_eq!(crate::study::gpa(&conn, &one).unwrap(), None);
}
