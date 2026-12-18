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
