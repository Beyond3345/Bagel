use super::*;
use crate::courses::{self, CourseInput};
use crate::{db, links};

#[test]
fn names_safe_on_every_os_and_sync_drive() {
    let cases = [
        ("AUX", "AUX_"),
        ("aux", "aux_"),
        ("com1.txt", "com1_.txt"),
        ("LPT9", "LPT9_"),
        ("COM¹", "COM¹_"),
        ("Communication", "Communication"),
        ("Lab 1: Beams?", "Lab 1- Beams-"),
        (" notes. ", "notes"),
        ("~$draft", "draft"),
        (".hidden", "hidden"),
        ("@eaDir", "eaDir"),
        ("_vti_x", "-vti-x"),
        ("A_VTI_b", "A-vti-b"),
        ("desktop.ini", "desktop.ini_"),
        ("Thumbs.db", "Thumbs.db_"),
        ("#recycle", "#recycle_"),
        (".lock", "lock_"),
        ("講義：第一週", "講義：第一週"),
        ("C# & 100%", "C# & 100%"),
        ("...", "Folder"),
        ("", "Folder"),
    ];
    for (raw, want) in cases {
        assert_eq!(folder_name(raw), want, "{raw:?}");
    }
    let long = "結構分析".repeat(10); // 40 characters, 120 bytes
    let cut = folder_name(&long);
    assert!(cut.len() <= 80 && cut.chars().all(|c| "結構分析".contains(c)));
    assert_eq!(folder_name("Cafe\u{301}"), "Caf\u{e9}", "one Unicode form");
    assert_eq!(name_problem("Lab?"), Some("Lab-".into()));
    assert_eq!(name_problem("講義"), None);
}

#[test]
fn organised_folders_are_made_named_and_renamed() {
    let c = db::open_in_memory().unwrap();
    let dir = std::env::temp_dir()
        .join(format!("bagel-files-{}", std::process::id()))
        .join("大學");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2027, m, day);
    let t1 = courses::add_term(&c, "Year 1", "Term 1", d(2, 1), d(5, 30)).unwrap();
    let t2 = courses::add_term(&c, "Year 1", "Term 2", d(6, 1), d(9, 30)).unwrap();
    let input = |code: &str| CourseInput {
        code: code.into(),
        name: "Course".into(),
        credits: 3,
        ..Default::default()
    };
    let comp = courses::add_course(&c, t2, &input("COMP1080ABC")).unwrap();
    courses::add_course(&c, t1, &input("AUX101")).unwrap();
    assert_eq!(course_dir(&c, comp).unwrap(), None, "not organising yet");

    let subs = CHINESE.map(String::from).to_vec();
    turn_on(&c, &dir, &subs).unwrap();
    assert!(dir.join("Y1T1").join("AUX101").join("講義").is_dir());
    let comp_dir = dir.join("Y1T2").join("COMP1080ABC");
    assert!(comp_dir.join("實驗").is_dir());
    assert_eq!(term_folder(&c, t1).unwrap(), "Y1T1");

    // a file copied in keeps its name; a second copy gets (2); moving leaves no original
    let src = dir.join("lecture 1.pdf");
    std::fs::write(&src, b"slides").unwrap();
    let a = place(&c, &src, comp, "講義", false).unwrap();
    let b = place(&c, &src, comp, "講義", true).unwrap();
    assert_eq!(a, comp_dir.join("講義").join("lecture 1.pdf"));
    assert_eq!(b, comp_dir.join("講義").join("lecture 1 (2).pdf"));
    assert!(!src.exists());
    assert_eq!(
        place(&c, &a, comp, "講義", true).unwrap(),
        a,
        "already there"
    );

    // rename the folder too: files move with it; a taken name is refused
    let new = rename_folder(&c, Folder::Course(comp), "Programming: 1").unwrap();
    assert_eq!(new, "Programming- 1");
    assert!(
        dir.join("Y1T2")
            .join("Programming- 1")
            .join("講義")
            .join("lecture 1.pdf")
            .is_file()
    );
    assert!(rename_folder(&c, Folder::Term(t2), "y1t1").is_err());
    rename_folder(&c, Folder::Term(t2), "大一下").unwrap();
    assert_eq!(
        course_dir(&c, comp).unwrap(),
        Some(dir.join("大一下").join("Programming- 1"))
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn deleting_clears_only_inside_course_folders() {
    let c = db::open_in_memory().unwrap();
    let dir = std::env::temp_dir().join(format!("bagel-clean-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let uni = dir.join("大學");
    std::fs::create_dir_all(&uni).unwrap();
    let t = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
    let input = CourseInput {
        code: "COMP1080ABC".into(),
        name: "Course".into(),
        credits: 3,
        ..Default::default()
    };
    let comp = courses::add_course(&c, t, &input).unwrap();
    turn_on(&c, &uni, &ENGLISH.map(String::from)).unwrap();
    let inside = uni
        .join("Y1T1")
        .join("COMP1080ABC")
        .join("Lectures")
        .join("w1.pdf");
    let outside = dir.join("w1.pdf");
    for f in [&inside, &outside] {
        std::fs::write(f, b"x").unwrap();
    }
    assert!(in_course_folder(&c, &inside).unwrap());
    assert!(
        !in_course_folder(&c, &outside).unwrap(),
        "never outside the organised folder"
    );
    assert!(
        !in_course_folder(&c, &uni.join("Y1T1").join("notes.pdf")).unwrap(),
        "term level isn't a course"
    );

    // an outside file is only unlinked
    let l = links::add_link(&c, links::Owner::Course(comp), "file", &outside, None).unwrap();
    assert!(!link_takes_file(&c, &links::link(&c, l).unwrap()));
    remove_link(&c, l).unwrap();
    assert!(outside.is_file());
    let l = links::add_link(&c, links::Owner::Course(comp), "file", &inside, None).unwrap();
    assert!(link_takes_file(&c, &links::link(&c, l).unwrap()));

    // a term folder with a file left in it is kept; .DS_Store doesn't count
    assert!(has_files(&uni.join("Y1T1")));
    std::fs::remove_file(&inside).unwrap();
    std::fs::write(uni.join("Y1T1").join(".DS_Store"), b"").unwrap();
    assert!(!has_files(&uni.join("Y1T1")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)] // one folder, imported end to end
fn import_an_existing_university_folder() {
    use super::adopt::{self, Plan, PlanCourse, PlanProject, PlanTerm};
    let root = std::env::temp_dir().join(format!("bagel-adopt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in [
        "Y1T1/ELEC 1010SEF/Lectures",
        "Y1T1/ELEC 1010SEF/Tutorial Notes",
        "Y1T1/LC E007F",
        "Y1T1/Kickstart",
        "Y2T1/COMP1080SEF",
        "Robocon",
        "粵語",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("Y1T1/Exam List.pdf"), b"x").unwrap();
    std::fs::create_dir_all(root.join("Y1T1/ELEC 1010SEF/Labs")).unwrap();
    std::fs::write(root.join("Y1T1/ELEC 1010SEF/Labs/report.tex"), b"x").unwrap();
    std::fs::write(
        root.join("Y1T1/ELEC 1010SEF/bagel-course.txt"),
        "# written by an agent\nname: Electronics\ncredits: 3\ntarget: 80%\ngrade: b+\n\n\
         | Assessment | Weight | Due | Score |\n\
         | Quiz 1 | 10% | 2025-10-01 | 8/10 |\n\
         | Lab report | 30% | 2025-11-05 | 52.5/60 | Labs/report.tex; Labs |\n\
         | Final exam | 60% | 2025-12-15 | |\n\
         | Bonus quiz | 5% | 2025-12-01 | |\n\
         | Total | 100% | | |\n",
    )
    .unwrap();

    let scan = adopt::scan(&root);
    assert_eq!(scan.others, ["Robocon", "粵語"]);
    assert_eq!(scan.terms.len(), 2);
    let y1 = &scan.terms[0];
    assert_eq!((y1.year, y1.term), (1, 1));
    let codes: Vec<_> = y1.inside.iter().map(|f| f.code.as_deref()).collect();
    assert_eq!(codes, [Some("ELEC1010SEF"), None, Some("LCE007F")]);
    assert_eq!(adopt::course_code("ENGL"), None);
    assert_eq!(adopt::course_code("GEN1025").as_deref(), Some("GEN1025"));
    assert_eq!(adopt::term_name("y2 t1"), Some((2, 1)));

    let c = db::open_in_memory().unwrap();
    for b in crate::grades::Scale::FourThree.preset_bands() {
        c.execute(
            "INSERT INTO grade_bands (grade, from_percent, points) VALUES (?1, ?2, ?3)",
            crate::rusqlite::params![b.grade, b.from, b.points],
        )
        .unwrap();
    }
    let plan = Plan {
        root: root.clone(),
        organise: true,
        subfolders: vec!["Lectures".into(), "Tutorials".into()],
        terms: vec![PlanTerm {
            folder: "Y1T1".into(),
            year: "Year 1".into(),
            name: "Semester 1".into(),
            courses: vec![PlanCourse {
                folder: "ELEC 1010SEF".into(),
                code: "ELEC1010SEF".into(),
                name: "Electronics".into(),
                credits: 3,
            }],
        }],
        projects: vec![PlanProject {
            kind: "competition".into(),
            name: "Kickstart".into(),
            folders: vec!["Y1T1/Kickstart".into()],
        }],
    };
    let added = adopt::import(&c, &plan).unwrap();
    assert_eq!((added.terms, added.courses, added.projects), (1, 1, 1));
    let term = courses::terms(&c).unwrap()[0].id;
    let course = courses::courses(&c, term).unwrap()[0].id;
    assert_eq!(
        course_dir(&c, course).unwrap().unwrap(),
        root.join("Y1T1/ELEC 1010SEF"),
        "the course uses the folder that was there, not a new ELEC1010SEF"
    );
    assert!(!root.join("Y1T1/ELEC1010SEF").exists());
    assert!(
        root.join("Y1T1/ELEC 1010SEF/Tutorials").is_dir(),
        "missing subfolders are made"
    );
    let tagged = links::links(&c, links::Owner::Course(course)).unwrap();
    assert_eq!(
        tagged.len(),
        1,
        "Tutorial Notes is linked; Lectures is already the subfolder"
    );
    assert_eq!(tagged[0].tags, [links::TUTORIALS]);
    assert_eq!(added.assessments, 3);
    assert_eq!(
        added.problems.len(),
        1,
        "the 5% bonus takes it over 100%: {:?}",
        added.problems
    );
    let marked = courses::assessments(&c, course).unwrap();
    let lab = marked.iter().find(|a| a.title == "Lab report").unwrap();
    assert_eq!(
        (lab.score, lab.max_score, lab.status.as_str()),
        (Some(52.5), 60.0, "graded")
    );
    let lab_links = crate::links::links(&c, crate::links::Owner::Assessment(lab.id))
        .unwrap()
        .into_iter()
        .map(|l| l.kind)
        .collect::<Vec<_>>();
    assert_eq!(lab_links, vec!["file", "folder"]);
    let exam = marked.iter().find(|a| a.title == "Final exam").unwrap();
    assert_eq!(
        exam.status, "submitted",
        "a final grade closes unmarked work"
    );
    let row = courses::course(&c, course).unwrap();
    assert_eq!((row.target, row.grade.as_deref()), (Some(80), Some("B+")));
    let kickstart = courses::projects(&c).unwrap()[0].id;
    assert_eq!(
        links::links(&c, links::Owner::Course(kickstart))
            .unwrap()
            .len(),
        1
    );

    let again = adopt::import(&c, &plan).unwrap();
    assert_eq!(
        (again.terms, again.courses, again.projects, again.matched),
        (0, 0, 0, 2)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_time_in_a_course_file_is_not_a_linked_file() {
    let f = adopt::parse_course_file("Exam | 50% | 2027-12-14 | 17:00 | notes.pdf");
    assert_eq!(f.rows[0].assessment.due, "2027-12-14T17:00");
    assert_eq!(f.rows[0].files, ["notes.pdf"]);
}
