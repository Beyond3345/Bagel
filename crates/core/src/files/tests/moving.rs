//! Courses, files and the University folder in another place.

use super::*;

#[test]
fn a_course_moves_to_another_term_with_its_folder() {
    use links::Owner::Course;
    let (dir, c, first, course) = organised("move-course");
    let quiz = quiz(&c, course);
    let next = courses::add_term(&c, "Year 1", "Term 2", None, None).unwrap();
    let home = course_dir(&c, course).unwrap().unwrap();
    let file = home.join("Lectures/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    links::add_link(&c, Course(course), "file", &file, None).unwrap();
    // a folder of the user's own is in the way
    std::fs::create_dir_all(dir.join("uni/Y1T2/COMP1080")).unwrap();

    assert!(courses::remove_term(&c, first).is_err());
    assert_eq!(move_course(&c, course, next).unwrap(), None);
    let now = course_dir(&c, course).unwrap().unwrap();
    assert!(now.ends_with("Y1T2/COMP1080 (2)"), "{}", now.display());
    assert!(now.join("Lectures/w1.pdf").is_file() && !home.exists());
    assert!(!links::links(&c, Course(course)).unwrap()[0].missing);
    assert_eq!(courses::assessments(&c, course).unwrap()[0].id, quiz);
    remove_term(&c, first).unwrap();
    assert!(!dir.join("uni/Y1T1").exists());

    // refused where the code is taken: the folder stays with the course
    let third = courses::add_term(&c, "Year 2", "Term 1", None, None).unwrap();
    add(&c, third, "COMP1080");
    assert!(move_course(&c, course, third).is_err());
    assert_eq!(course_dir(&c, course).unwrap().unwrap(), now);
    assert!(now.join("Lectures/w1.pdf").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_university_folder_that_is_away_is_not_made_again() {
    use links::Owner::Course;
    let (dir, c, term, course) = organised("away");
    let file = dir.join("uni/Y1T1/COMP1080/Labs/n.pdf");
    std::fs::write(&file, b"x").unwrap();
    links::add_link(&c, Course(course), "file", &file, None).unwrap();
    std::fs::rename(dir.join("uni"), dir.join("moved")).unwrap();
    let new = add(&c, term, "COMP2080");
    assert!(ensure_all(&c).is_err() && ensure_course(&c, new).is_err());
    assert!(turn_on(&c, &dir.join("uni"), &[]).is_err());
    assert!(!dir.join("uni").exists());
    turn_on(&c, &dir.join("moved"), &[]).unwrap();
    assert!(!links::links(&c, Course(course)).unwrap()[0].missing);
    assert!(dir.join("moved/Y1T1/COMP2080").is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_in_the_users_own_folders_are_left_alone() {
    let (dir, c, ..) = organised("own-folders");
    for (file, stays) in [
        ("uni/Papers/Hydraulics/x.pdf", true),
        ("uni/Y1T1/COMP1080/x.pdf", false),
    ] {
        let file = dir.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"x").unwrap();
        remove_item(&c, library_file(&c, &file)).unwrap();
        assert_eq!(file.exists(), stays, "{}", file.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn a_folder_that_cannot_be_read_does_not_count_as_empty() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, ..) = organised("unreadable-folder");
    let own = dir.join("uni/Y1T1/COMP1080/Labs");
    let allow = |mode| std::fs::set_permissions(&own, PermissionsExt::from_mode(mode)).unwrap();
    allow(0o000);
    let holds = has_files(&dir.join("uni/Y1T1"));
    allow(0o755);
    assert!(holds && !has_files(&dir.join("uni/Y1T1")));
    assert!(!has_files(&dir.join("none")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn other_links_follow_a_moved_file_and_go_back_with_it() {
    use links::Owner::Course;
    let (dir, c, term, first) = organised("place-links");
    let second = add(&c, term, "COMP2080");
    let file = dir.join("uni/Y1T1/COMP1080/Labs/n.pdf");
    std::fs::write(&file, b"x").unwrap();
    links::add_link(&c, Course(first), "file", &file, None).unwrap();
    let item = library_file(&c, &file);
    let at = || {
        let link = links::links(&c, Course(first)).unwrap().remove(0);
        let item = crate::library::item(&c, item).unwrap();
        assert_eq!(item.file.as_ref(), Some(&link.path));
        link.path
    };
    let dest = place(&c, &file, second, "Labs", true).unwrap();
    assert_eq!(at(), dest);
    let e = undo_place(&c, Error::Rule("Refused.".into()), &file, &dest, true);
    assert_eq!(e.to_string(), "Refused.");
    assert!(at() == file && file.exists() && !dest.exists());
    // Undo: the same, unless another file took the old place
    let dest = place(&c, &file, second, "Labs", true).unwrap();
    std::fs::write(&file, b"new").unwrap();
    assert!(move_back(&c, &file, &dest).is_err());
    assert!(at() == dest && std::fs::read(&file).unwrap() == b"new");
    std::fs::remove_file(&file).unwrap();
    move_back(&c, &file, &dest).unwrap();
    assert!(at() == file && file.exists() && !dest.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
