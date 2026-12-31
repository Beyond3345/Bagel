use super::*;

fn m(weight: f64, score: Option<f64>) -> Mark {
    Mark {
        bonus: false,
        weight,
        score,
        max_score: 100.0,
    }
}

#[test]
fn standing_matches_the_plan_example() {
    // Plan: 75.7% on 35% marked, 26.5 banked, 82.3% needed on the remaining 65% for 80.
    let marks = [
        m(15.0, Some(70.0)),
        m(20.0, Some(80.0)),
        m(25.0, None),
        m(40.0, None),
    ];
    let s = standing(&marks, Some(80));
    assert!((s.banked - 26.5).abs() < 1e-9);
    assert_eq!(s.remaining, 65.0);
    assert!((s.so_far.unwrap() - 75.714).abs() < 1e-3);
    assert!((s.needed.unwrap() - 82.307).abs() < 1e-3);
}

#[test]
fn unmarked_work_is_not_zero() {
    let s = standing(&[m(30.0, None)], None);
    assert_eq!(s.so_far, None);
    assert!(s.banked.abs() < f64::EPSILON);
    assert_eq!(s.needed, None);
    let out_of_20 = standing(
        &[Mark {
            bonus: false,
            weight: 10.0,
            score: Some(15.0),
            max_score: 20.0,
        }],
        None,
    );
    assert!((out_of_20.banked - 7.5).abs() < 1e-9);
}

#[test]
fn weight_check() {
    assert!(check_weight(&[20.0, 50.0], 30.0).is_ok());
    assert!(check_weight(&[100.0], 0.0).is_ok());
    let e = check_weight(&[60.0, 40.0], 5.0).unwrap_err().to_string();
    assert!(e.starts_with("The weights would add up to 105%. This course already has 100%"));
    assert!(check_weight(&[], 101.0).is_err());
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
            credits: 3.0,
            final_grade: Some("A"),
            projected: None,
        },
        GpaCourse {
            credits: 5.0,
            final_grade: Some("C"),
            projected: None,
        },
    ];
    let g = gpa(&term, &scale).unwrap();
    assert!((g.value - 2.75).abs() < 1e-9);
    assert!(!g.projected);

    let with_projection = [
        GpaCourse {
            credits: 3.0,
            final_grade: Some("A"),
            projected: Some(10.0),
        },
        GpaCourse {
            credits: 3.0,
            final_grade: None,
            projected: Some(72.0),
        },
        GpaCourse {
            credits: 3.0,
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
            credits: 3.0,
            final_grade: Some("A+"),
            projected: None,
        },
        GpaCourse {
            credits: 3.0,
            final_grade: None,
            projected: Some(71.0),
        },
    ];
    let g = gpa(&courses, &Scale::FourThree.preset_bands()).unwrap();
    assert!((g.value - 3.65).abs() < 1e-9);
    let g = gpa(
        &[GpaCourse {
            credits: 6.0,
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
            credits: 3.0,
            final_grade: Some("78"),
            projected: None,
        },
        GpaCourse {
            credits: 6.0,
            final_grade: None,
            projected: Some(70.0),
        },
        GpaCourse {
            credits: 3.0,
            final_grade: None,
            projected: None,
        },
    ];
    let w = wam(&courses).unwrap();
    assert!((w.value - 72.666_666).abs() < 1e-5);
    assert!(w.projected);
    assert_eq!(wam(&courses[2..]), None);
    let letter = GpaCourse {
        credits: 3.0,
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
    assert_eq!(parse_final("3,3", &bands).unwrap(), "B+");
    assert_eq!(parse_final("78", &[]).unwrap(), "78", "WAM keeps the mark");
    assert_eq!(parse_final("78,5", &[]).unwrap(), "78.5");
    assert!(parse_final("B+", &[]).is_err());
}

#[test]
fn pass_fail_and_withdrawn() {
    let (four, seven) = (Scale::Four.preset_bands(), Scale::Seven.preset_bands());
    for (typed, bands, stored) in [
        ("pass", &four[..], PASS),
        ("P", &four, PASS),
        ("p", &seven, "P"),
        ("Pass", &seven, PASS),
        ("failed", &four, "F"),
        ("fail", &[], FAIL),
        ("W", &four, WITHDRAWN),
        ("withdrawn", &[], WITHDRAWN),
    ] {
        assert_eq!(parse_final(typed, bands).unwrap(), stored, "{typed}");
    }
    let course = |grade| GpaCourse {
        credits: 3.0,
        final_grade: Some(grade),
        projected: Some(90.0),
    };
    let without = [course("A"), course(PASS), course(WITHDRAWN)];
    let g = gpa(&without, &four).unwrap();
    assert_eq!((g.value, g.projected), (4.0, false));
    // a fail entered on WAM, then a scale that has a failing grade
    assert_eq!(gpa(&[course("A"), course(FAIL)], &four).unwrap().value, 2.0);
    let marks = [course("70"), course(PASS), course(FAIL), course(WITHDRAWN)];
    assert_eq!(wam(&marks).unwrap().value, 70.0);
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
                        let mark = |weight: u32| Mark {
                            bonus: false,
                            weight: f64::from(weight),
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
    let need = |score, target| standing(&[m(50.0, Some(score))], Some(target)).need();
    assert_eq!(need(90.0, 40), Some(Need::Reached));
    assert_eq!(need(80.0, 40), Some(Need::Reached), "exactly there");
    assert_eq!(need(40.0, 70), Some(Need::Percent(100.0)));
    assert_eq!(need(20.0, 70), Some(Need::OutOfReach));
    assert_eq!(standing(&[m(50.0, None)], None).need(), None);
}

#[test]
fn weights_as_typed() {
    for typed in ["15", "15%", "15 %", " 15 % "] {
        assert_eq!(parse_weight(typed).unwrap(), 15.0, "{typed}");
    }
    for bad in ["", "%", "-5", "15%%", "101", "nan", "x"] {
        assert!(parse_weight(bad).is_err(), "{bad}");
    }
    for typed in ["12.5", "12.5%", "12,5 %", "12.499999"] {
        assert_eq!(parse_weight(typed).unwrap(), 12.5, "{typed}");
    }
    assert_eq!(parse_credits(" 7,5 ").unwrap(), 7.5);
    for bad in ["", "0", "-3", "0.001", "inf", "three"] {
        assert!(parse_credits(bad).is_err(), "{bad}");
    }
}

/// Weights as outlines round them, and sums that binary fractions get slightly wrong.
#[test]
fn decimal_weights_add_up() {
    assert_eq!(total([0.1, 0.2]), 0.3);
    for (weight, times) in [(33.3, 3), (33.33, 3), (14.3, 7), (16.67, 6), (12.5, 8)] {
        let mut have = Vec::new();
        for _ in 0..times {
            check_weight(&have, weight).unwrap();
            have.push(weight);
        }
        let marks: Vec<_> = have.iter().map(|w| m(*w, Some(70.0))).collect();
        let s = standing(&marks, Some(80));
        assert_eq!((s.remaining, s.needed), (0.0, None), "{weight}");
        assert!((s.so_far.unwrap() - 70.0).abs() < 1e-9);
        assert!(check_weight(&have, 0.5).is_err());
    }
    assert!(check_weight(&[], -1.0).is_err() && check_weight(&[], f64::NAN).is_err());
    let s = standing(&[m(12.5, Some(80.0)), m(87.5, None)], Some(80));
    assert_eq!((s.banked, s.remaining), (10.0, 87.5));
    let course = |credits, grade| GpaCourse {
        credits,
        final_grade: Some(grade),
        projected: None,
    };
    let g = gpa(
        &[course(7.5, "A"), course(2.5, "F")],
        &Scale::Four.preset_bands(),
    );
    assert_eq!(g.unwrap().value, 3.0);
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
            credits: 3.0,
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
    add(1, "DD100", "pass");
    add(1, "EE100", "withdrawn");
    let all = || -> Vec<_> {
        terms
            .iter()
            .flat_map(|t| courses::courses(&conn, t.id).unwrap())
            .collect()
    };
    assert_eq!(credits(&conn, &all()).unwrap(), (12.0, true));

    let changed = scale_change(&conn, &Scale::Seven.preset_bands()).unwrap();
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
    assert_eq!(of("DD100", PASS), None, "left out in both");

    crate::study::set_scale(&conn, Scale::Seven).unwrap();
    assert_eq!(
        left_out(&conn, &all()).unwrap(),
        ["AA100", "AA100", "CC100"]
    );
    assert_eq!(
        credits(&conn, &all()).unwrap(),
        (18.0, false),
        "passes unknown"
    );

    // on WAM too, what is said to be left out is what the average leaves out
    let marked = all().remove(0);
    let quiz = courses::AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz".into(),
        weight: 10.0,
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

#[test]
fn scores_as_typed() {
    for (typed, max, score) in [
        ("17", 20.0, 17.0),
        (" 17,5 ", 20.0, 17.5),
        ("8/10", 10.0, 8.0),
        ("8 / 10", 100.0, 80.0),
        ("85%", 20.0, 17.0),
        ("85 ％", 100.0, 85.0),
        ("2/3", 100.0, 66.67),
        ("100%", 33.336, 33.336),
    ] {
        assert_eq!(parse_score(typed, max).unwrap(), score, "{typed}");
    }
    for typed in [
        "", "21", "-1", "11/10", "101%", "8/0", "8/", "/", "%", "1/2/3", "NaN",
    ] {
        assert!(parse_score(typed, 20.0).is_err(), "{typed}");
    }
}

#[test]
fn what_each_grade_needs() {
    let scale = Scale::Seven.preset_bands();
    // 54 of 60 banked: a P is safe, an HD needs 31 of the last 40
    let s = standing(&[m(60.0, Some(90.0)), m(40.0, None)], None);
    let needs = each_grade(&s, &scale);
    let grades: Vec<_> = needs.iter().map(|(b, _)| b.grade.as_str()).collect();
    assert_eq!(grades, ["HD", "D", "C", "P"]);
    assert!(matches!(needs[0].1, Need::Percent(n) if (n - 77.5).abs() < 1e-9));
    assert_eq!(needs[3].1, Need::Reached);
    let s = standing(&[m(60.0, Some(50.0)), m(40.0, None)], None);
    let needs = each_grade(&s, &scale);
    assert_eq!(needs[0].1, Need::OutOfReach);
    // F is not on the list, though it is "reached" from the start
    assert_eq!(needs.last().unwrap().0.grade, "P");
    assert_eq!(
        each_grade(&standing(&[m(100.0, Some(90.0))], None), &scale),
        []
    );
}

#[test]
fn targets_with_a_comma_or_decimals() {
    let mut bands = Scale::FourThree.preset_bands();
    for (typed, pct) in [
        ("3,7", 80),
        ("75.5", 76),
        ("80,5", 81),
        ("80.5%", 81),
        ("80,0 %", 80),
        ("100%", 100),
        ("0", 0),
    ] {
        assert_eq!(parse_target(typed, &bands).unwrap(), Some(pct), "{typed}");
    }
    assert_eq!(parse_target("75,5", &[]).unwrap(), Some(76));
    for bad in ["4.5", "100.5", "100.5%", "-1", "-0.5%", "nan"] {
        assert!(parse_target(bad, &bands).is_err(), "{bad}");
    }
    // A- is worth 3.67: shown so, and 3.7 still means it
    bands[2].points = 3.67;
    assert_eq!(target_label(80, &bands), "80% (A- · 3.67)");
    assert_eq!(parse_target("3.7", &bands).unwrap(), Some(80));
    assert_eq!(parse_target("3.67", &bands).unwrap(), Some(80));
}

#[test]
fn a_mark_below_every_band_earns_the_lowest() {
    let mut bands = Scale::FourThree.preset_bands();
    bands.last_mut().unwrap().from = 40.0;
    let course = |projected| GpaCourse {
        credits: 3.0,
        final_grade: None,
        projected: Some(projected),
    };
    let g = gpa(&[course(86.0), course(30.0)], &bands).unwrap();
    assert!((g.value - 2.0).abs() < 1e-9, "{}", g.value);
}
