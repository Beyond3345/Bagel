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
