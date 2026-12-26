//! A course in another term.

use super::*;
use crate::library;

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
fn a_moved_file_takes_everything_that_uses_it_along() {
    let (dir, c, _, course) = organised("place-shared");
    let file = dir.join("notes.pdf");
    std::fs::write(&file, b"x").unwrap();
    let item = |title: &str| {
        let input = library::ItemInput {
            kind: "paper".into(),
            title: title.into(),
            file: Some(file.clone()),
            ..library::ItemInput::default()
        };
        library::add_item(&c, &input).unwrap()
    };
    let (one, two) = (item("One"), item("Two"));
    links::add_link(&c, links::Owner::Course(course), "file", &file, None).unwrap();
    let at = |id| library::item(&c, id).unwrap().file.unwrap();

    let dest = place(&c, &file, course, "Lectures", true).unwrap();
    assert!(!file.exists() && at(one) == dest && at(two) == dest);
    let linked = links::links(&c, links::Owner::Course(course)).unwrap();
    assert_eq!(linked[0].path, dest);

    // saving failed after it: all of it back
    let e = crate::Error::Rule("No.".into());
    assert_eq!(unplace(&c, e, &file, &dest, true).to_string(), "No.");
    assert!(file.is_file() && at(one) == file && at(two) == file);
    let _ = std::fs::remove_dir_all(&dir);
}
