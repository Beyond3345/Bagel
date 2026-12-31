use super::*;
use crate::links::Owner;
use crate::{db, files, sync};

/// AA100 in the first of two terms of an organised folder, with one linked file.
fn setup(name: &str) -> (PathBuf, Connection, [i64; 2], i64, i64) {
    let dir = std::env::temp_dir().join(format!("bagel-home-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let c = db::open_in_memory().unwrap();
    let terms =
        ["Term 1", "Term 2"].map(|t| courses::add_term(&c, "Year 1", t, None, None).unwrap());
    let course = add(&c, terms[0], "AA100");
    files::turn_on(&c, &dir, &["Lectures".into()]).unwrap();
    let file = dir.join("Y1T1/AA100/Lectures/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let link = links::add_link(&c, Owner::Course(course), "file", &file, None).unwrap();
    (dir, c, terms, course, link)
}

fn add(c: &Connection, term: i64, code: &str) -> i64 {
    let input = courses::CourseInput {
        code: code.into(),
        name: "Hydraulics".into(),
        credits: 3.0,
        ..Default::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

#[test]
fn a_folder_renamed_or_moved_outside_bagel_is_chosen_again() {
    let (dir, c, terms, course, link) = setup("choose");
    let other = add(&c, terms[0], "BB200");
    files::ensure_course(&c, other).unwrap();
    assert_eq!(gone(&c, course).unwrap(), None);

    // renamed in the same term: used as it is
    let renamed = dir.join("Y1T1/AA100 notes");
    std::fs::rename(dir.join("Y1T1/AA100"), &renamed).unwrap();
    assert_eq!(gone(&c, course).unwrap(), Some(dir.join("Y1T1/AA100")));
    assert_eq!(
        stray_folders(&c, course).unwrap(),
        std::slice::from_ref(&renamed)
    );
    choose_folder(&c, course, &renamed).unwrap();
    assert_eq!(
        files::course_dir(&c, course).unwrap(),
        Some(renamed.clone())
    );
    assert!(!links::link(&c, link).unwrap().missing);

    // moved to another term's folder: it comes back to the course's own
    let away = dir.join("Y1T2/AA100 (2)");
    std::fs::rename(&renamed, &away).unwrap();
    assert_eq!(
        stray_folders(&c, course).unwrap(),
        std::slice::from_ref(&away)
    );
    choose_folder(&c, course, &away).unwrap();
    assert!(!away.exists() && gone(&c, course).unwrap().is_none());
    assert!(!links::link(&c, link).unwrap().missing);

    // not a term's folder, another course's, the University folder itself or one outside it
    for bad in ["Y1T1", "Y1T1/BB200", "Y1T1/BB200/Lectures", "", ".."] {
        assert!(choose_folder(&c, course, &dir.join(bad)).is_err(), "{bad}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_course_changed_on_two_computers_gets_its_folder_back() {
    let (dir, c, terms, course, link) = setup("both");
    // the other computer's new name and this one's new term: a place neither made
    std::fs::rename(dir.join("Y1T1/AA100"), dir.join("Y1T1/CC300")).unwrap();
    c.execute_batch(&format!(
        "UPDATE courses SET code = 'CC300', folder = 'CC300', term_id = {};
         UPDATE links SET path = 'Y1T2/AA100/Lectures/w1.pdf';",
        terms[1]
    ))
    .unwrap();
    let found = stray_folders(&c, course).unwrap();
    assert_eq!(found, [dir.join("Y1T1/CC300")]);
    choose_folder(&c, course, &found[0]).unwrap();
    let l = links::link(&c, link).unwrap();
    assert_eq!(l.path, dir.join("Y1T2/CC300/Lectures/w1.pdf"));
    assert!(!l.missing);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn with_sync_on_a_folder_on_its_way_is_waited_for() {
    let (dir, c, terms, course, _) = setup("wait");
    sync::turn_on(&c, &dir, "Laptop").unwrap();
    c.execute_batch(
        "UPDATE courses SET folder = 'BB200';
         UPDATE links SET path = 'Y1T1/BB200/Lectures/w1.pdf';",
    )
    .unwrap();
    let place = |c: &Connection| files::course_dir(c, course).unwrap().unwrap();
    assert!(files::rename_folder(&c, files::Folder::Course(course), "DD400").is_err());
    assert!(files::move_course(&c, course, terms[1]).is_err());
    assert_eq!(place(&c), dir.join("Y1T1/BB200"));
    // it won't come: made again, the course is free to change
    files::ensure_course(&c, course).unwrap();
    files::move_course(&c, course, terms[1]).unwrap();
    assert!(place(&c).is_dir());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn no_name_is_chosen_while_the_university_folder_is_away() {
    let (dir, c, terms, ..) = setup("away");
    let new = add(&c, terms[0], "DD400");
    std::fs::create_dir_all(dir.join("Y1T1/DD 400")).unwrap();
    let off = dir.with_extension("off");
    std::fs::rename(&dir, &off).unwrap();
    assert!(files::course_dir(&c, new).is_err());
    std::fs::rename(&off, &dir).unwrap();
    assert_eq!(
        files::course_dir(&c, new).unwrap(),
        Some(dir.join("Y1T1/DD 400"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_number_after_the_name_is_no_new_code() {
    assert_eq!(plain_name("COMP1080 (2)"), "COMP1080");
    assert_eq!(plain_name("COMP1080 (lab)"), "COMP1080 (lab)");
    assert_eq!(plain_name("COMP1080"), "COMP1080");
}
