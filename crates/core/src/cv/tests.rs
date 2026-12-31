use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::{db, search};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-cv-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn record(title: &str, starts: &str, ends: Option<&str>) -> EntryInput {
    EntryInput {
        title: title.into(),
        starts: Some(starts.into()),
        ends: ends.map(Into::into),
        ..EntryInput::default()
    }
}

#[test]
fn profile_and_contacts() {
    let c = db::open_in_memory().unwrap();
    assert_eq!(profile(&c).unwrap(), None);
    assert!(set_photo(&c, None).is_err(), "photo before a name");
    assert!(set_profile(&c, &Profile::default()).is_err());
    set_profile(
        &c,
        &Profile {
            name: " Chan Tai Man ".into(),
            name_alt: Some("陳大文".into()),
            headline: Some("Civil Engineering".into()),
            summary: Some("  ".into()),
            has_photo: true, // ignored: only set_photo changes it
        },
    )
    .unwrap();
    let p = profile(&c).unwrap().unwrap();
    assert_eq!(
        (
            p.name.as_str(),
            p.name_alt.as_deref(),
            p.summary.as_deref(),
            p.has_photo
        ),
        ("Chan Tai Man", Some("陳大文"), None, false)
    );

    let dir = temp("photo");
    let jpg = dir.join("me.jpg");
    let picture = super::photo::picture(image::ImageFormat::Jpeg, 90);
    std::fs::write(&jpg, &picture).unwrap();
    let txt = dir.join("me.txt");
    std::fs::write(&txt, "not a photo").unwrap();
    assert!(set_photo(&c, Some(&txt)).is_err());
    set_photo(&c, Some(&jpg)).unwrap();
    assert!(profile(&c).unwrap().unwrap().has_photo);
    assert_eq!(photo(&c).unwrap().unwrap(), picture);
    set_profile(&c, &p).unwrap();
    assert!(
        profile(&c).unwrap().unwrap().has_photo,
        "saving text keeps the photo"
    );

    let mail = add_contact(&c, "email", "taiman@example.com", None).unwrap();
    let phone = add_contact(&c, "phone", "+852 5555 0000", None).unwrap();
    let web = add_contact(
        &c,
        "link",
        "github.com/taiman",
        Some("https://github.com/taiman"),
    )
    .unwrap();
    assert!(add_contact(&c, "fax", "123", None).is_err());
    assert!(add_contact(&c, "email", " ", None).is_err());
    reorder_contacts(&c, &[web, mail, phone]).unwrap();
    let list = contacts(&c).unwrap();
    assert_eq!(
        list.iter().map(Contact::href).collect::<Vec<_>>(),
        [
            "https://github.com/taiman",
            "mailto:taiman@example.com",
            "tel:+85255550000"
        ]
    );
    remove_contact(&c, phone).unwrap();
    assert!(remove_contact(&c, phone).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn where_a_contact_line_points() {
    let href = |kind: &str, url: &str| {
        let label = "shown".to_owned();
        let (kind, url) = (kind.to_owned(), Some(url.to_owned()));
        Contact {
            id: 1,
            kind,
            label,
            url,
        }
        .href()
    };
    for (kind, url, want) in [
        ("email", "me@example.com", "mailto:me@example.com"),
        ("email", "mailto:me@example.com", "mailto:me@example.com"),
        (
            "email",
            "example.com/contact",
            "https://example.com/contact",
        ),
        ("phone", "+852 5555 0000", "tel:+85255550000"),
        ("phone", "tel:999", "tel:999"),
        ("phone", "sms:+85255550000", "sms:+85255550000"),
        ("phone", "wa.me/85255550000", "https://wa.me/85255550000"),
        ("link", "example.com/me", "https://example.com/me"),
        ("link", "localhost:8080/cv", "https://localhost:8080/cv"),
        ("link", "http://example.com", "http://example.com"),
    ] {
        assert_eq!(href(kind, url), want, "{kind} {url}");
    }
}

#[test]
fn sections_skills_and_languages() {
    let c = db::open_in_memory().unwrap();
    let exp = add_section(&c, "Experience", "entries", false).unwrap();
    let langs = add_section(&c, "Languages", "skills", true).unwrap();
    let tech = add_section(&c, "Technical skills", "skills", true).unwrap();
    assert!(
        add_section(&c, "Experience", "entries", false).is_err(),
        "same title"
    );
    assert!(add_section(&c, "Hobbies", "list", false).is_err());
    reorder_sections(&c, &[exp, tech, langs]).unwrap();
    let titles: Vec<String> = sections(&c).unwrap().into_iter().map(|s| s.title).collect();
    assert_eq!(titles[..3], ["Experience", "Technical skills", "Languages"]);

    // Skills: a rating out of ten, or a note for a language.
    assert!(
        add_skill(&c, exp, "AutoCAD", Some(8), None).is_err(),
        "not a skills section"
    );
    assert!(add_skill(&c, tech, "AutoCAD", Some(11), None).is_err());
    let cad = add_skill(&c, tech, "AutoCAD", Some(8), None).unwrap();
    let py = add_skill(&c, tech, "Python", Some(7), None).unwrap();
    add_skill(&c, langs, "Cantonese", None, Some("Mother tongue")).unwrap();
    reorder_skills(&c, &[py, cad]).unwrap();
    assert_eq!(skills(&c, tech).unwrap()[0].name, "Python");
    update_skill(&c, cad, "AutoCAD Civil 3D", Some(9), None).unwrap();
    assert_eq!(skills(&c, tech).unwrap()[1].rating, Some(9));
    assert_eq!(
        skills(&c, langs).unwrap()[0].note.as_deref(),
        Some("Mother tongue")
    );

    assert!(remove_section(&c, tech).is_err(), "still holds skills");
    remove_skill(&c, cad).unwrap();
    remove_skill(&c, py).unwrap();
    remove_section(&c, tech).unwrap();
    update_section(&c, exp, "Work experience", false).unwrap();
    assert!(update_section(&c, exp, "Languages", false).is_err());
}

#[test]
fn records_with_earlier_roles_and_links() {
    let c = db::open_in_memory().unwrap();
    let exp = add_section(&c, "Experience", "entries", false).unwrap();
    let tech = add_section(&c, "Technical skills", "skills", true).unwrap();

    // Dates are checked.
    assert!(add_entry(&c, exp, &record("Tutor", "2025-13", None)).is_err());
    assert!(add_entry(&c, exp, &record("Tutor", "2025-13", None)).is_err());
    assert!(add_entry(&c, exp, &record("Tutor", "2025-09", Some("2025-08"))).is_err());
    assert!(
        add_entry(
            &c,
            exp,
            &EntryInput {
                title: "Tutor".into(),
                ends: Some("present".into()),
                ..EntryInput::default()
            }
        )
        .is_err()
    );
    assert!(
        add_entry(&c, tech, &record("Tutor", "2025-09", None)).is_err(),
        "records go in a records section"
    );

    let president = add_entry(
        &c,
        exp,
        &EntryInput {
            title: "President".into(),
            place: Some("Civil Engineering Society, Hong Kong SAR".into()),
            starts: Some("2026-09".into()),
            ends: Some("Present".into()),
            bullets: vec![
                "Ran the annual bridge-building competition for 14 teams.".into(),
                "  ".into(),
                "Arranged two site visits.".into(),
            ],
            ..EntryInput::default()
        },
    )
    .unwrap();
    let intern = add_entry(
        &c,
        exp,
        &record("Site engineering intern", "2026-06", Some("2026-08")),
    )
    .unwrap();
    let officer = add_role(
        &c,
        president,
        &record("Events officer", "2025-09", Some("2026-08")),
    )
    .unwrap();
    assert!(
        add_role(&c, officer, &record("Member", "2024-09", None)).is_err(),
        "one level only"
    );

    let e = entry(&c, president).unwrap();
    assert!(e.present());
    assert_eq!(e.bullets.len(), 2);
    assert_eq!(
        entries(&c, exp)
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect::<Vec<_>>(),
        [president, intern],
        "newest first, roles not listed"
    );
    let r = roles(&c, president).unwrap();
    assert_eq!((r.len(), r[0].section_id), (1, exp));

    assert_eq!(
        search::search(&c, "bridge-building").unwrap()[0].row_id,
        president
    );
    update_entry(&c, president, &record("Chair", "2026-09", Some("present"))).unwrap();
    assert_eq!(search::search(&c, "bridge-building").unwrap().len(), 0);

    remove_entry(&c, president).unwrap();
    assert!(
        entry(&c, officer).is_err(),
        "earlier roles go with the record"
    );
}

#[test]
fn a_project_shows_links_where_the_dates_would_be() {
    let c = db::open_in_memory().unwrap();
    let exp = add_section(&c, "Projects", "entries", false).unwrap();
    let project = add_entry(
        &c,
        exp,
        &EntryInput {
            title: "Truss solver".into(),
            links: vec![
                EntryLink {
                    label: "Source code".into(),
                    url: "https://example.com/truss".into(),
                },
                EntryLink {
                    label: String::new(),
                    url: "https://example.com/demo".into(),
                },
            ],
            ..EntryInput::default()
        },
    )
    .unwrap();
    let links = entry(&c, project).unwrap().links;
    assert_eq!(
        links[0],
        EntryLink {
            label: "Source code".into(),
            url: "https://example.com/truss".into()
        }
    );
    assert_eq!(links[1].url, "https://example.com/demo");
    assert!(
        update_entry(
            &c,
            project,
            &EntryInput {
                title: "Truss solver".into(),
                links: vec![EntryLink {
                    label: "x".into(),
                    url: "not a url".into()
                }],
                ..EntryInput::default()
            }
        )
        .is_err()
    );
}

#[test]
fn files_kept_inside_the_database() {
    let c = db::open_in_memory().unwrap();
    let exp = add_section(&c, "Awards", "entries", false).unwrap();
    let award = add_entry(&c, exp, &record("Dean's list", "2026-06", None)).unwrap();
    let dir = temp("files");
    let file = dir.join("Certificate.pdf");
    std::fs::write(&file, b"%PDF-1.7 sample").unwrap();

    let id = attach_file(&c, FileOwner::Entry(award), &file).unwrap();
    assert!(attach_file(&c, FileOwner::Entry(999), &file).is_err());
    assert!(attach_file(&c, FileOwner::Entry(award), &dir.join("gone.pdf")).is_err());
    std::fs::remove_file(&file).unwrap(); // the copy inside Bagel survives
    let list = attachments(&c, FileOwner::Entry(award)).unwrap();
    assert_eq!(
        counts(&c).unwrap().get(&award),
        Some(&(0, u32::try_from(list.len()).unwrap()))
    );
    assert_eq!(
        (list[0].name.as_str(), list[0].size),
        ("Certificate.pdf", 15)
    );
    // Opening writes a read-only copy only this user can reach, cleared on lock and quit.
    let open = dir.join("open");
    let out = write_attachment(&c, id, &open).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"%PDF-1.7 sample");
    assert!(std::fs::metadata(&out).unwrap().permissions().readonly());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for d in [open.as_path(), out.parent().unwrap()] {
            let mode = std::fs::metadata(d).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }
    assert_eq!(write_attachment(&c, id, &open).unwrap(), out, "twice");
    // saved copies are ordinary files and replace nothing
    assert_eq!(
        save_attachments(&c, FileOwner::Entry(award), &dir).unwrap(),
        1
    );
    save_attachments(&c, FileOwner::Entry(award), &dir).unwrap();
    for name in ["Certificate.pdf", "Certificate 2.pdf"] {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), b"%PDF-1.7 sample");
    }
    clear_copies(&open).unwrap();
    assert!(!open.exists());
    clear_copies(&open).unwrap();

    remove_entry(&c, award).unwrap();
    assert_eq!(attachments(&c, FileOwner::Entry(award)).unwrap().len(), 0);
    assert!(remove_attachment(&c, id).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn several_files_with_one_failure() {
    let c = db::open_in_memory().unwrap();
    let exp = add_section(&c, "Awards", "entries", false).unwrap();
    let award = FileOwner::Entry(add_entry(&c, exp, &record("Prize", "2026-06", None)).unwrap());
    let dir = temp("several");
    let file = |n: &str| dir.join(n);
    std::fs::write(file("a.pdf"), "a").unwrap();
    std::fs::write(file("b.pdf"), "b").unwrap();
    let big = std::fs::File::create(file("big.mov")).unwrap();
    big.set_len(MAX_FILE + 1).unwrap();
    let all = ["a.pdf", "gone.pdf", "big.mov", "b.pdf"].map(file);
    let e = attach_files(&c, award, &all).unwrap_err().to_string();
    assert!(e.contains("gone.pdf") && e.contains("big.mov is larger than 20 MB"));
    assert!(e.ends_with("The other files were added."), "{e}");
    let names = || -> Vec<String> {
        let list = attachments(&c, award).unwrap();
        list.into_iter().map(|a| a.name).collect()
    };
    assert_eq!(names().len(), 2);
    // Choosing them all again adds only what was missing.
    std::fs::write(file("gone.pdf"), "found").unwrap();
    assert!(attach_files(&c, award, &all).is_err());
    assert_eq!(names().len(), 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn records_move_with_their_roles_and_dates_are_flexible() {
    let c = db::open_in_memory().unwrap();
    let work = add_section(&c, "Work", "entries", false).unwrap();
    let service = add_section(&c, "Service", "entries", false).unwrap();
    let skills = add_section(&c, "Skills", "skills", false).unwrap();
    let chair = add_entry(&c, work, &record("Chair", "Sep 2026", Some("now"))).unwrap();
    let e = entry(&c, chair).unwrap();
    assert_eq!(
        (e.starts.as_deref(), e.ends.as_deref()),
        (Some("2026-09"), Some("present"))
    );
    assert!(add_entry(&c, work, &record("Chair", "Autumn 2026", None)).is_err());
    let role = add_role(&c, chair, &record("Member", "2025/9", Some("Aug 2026"))).unwrap();
    assert!(move_entry(&c, chair, skills).is_err());
    assert!(move_entry(&c, role, service).is_err());
    move_entry(&c, chair, service).unwrap();
    assert_eq!(entries(&c, work).unwrap(), []);
    assert_eq!(entries(&c, service).unwrap()[0].id, chair);
    assert_eq!(entry(&c, role).unwrap().section_id, service);
    remove_section(&c, work).unwrap();
}

#[test]
fn save_a_graded_assessment_as_a_record() {
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let course = courses::add_course(
        &c,
        term,
        &CourseInput {
            code: "CIVL2101".into(),
            name: "Structures".into(),
            credits: 3.0,
            ..CourseInput::default()
        },
    )
    .unwrap();
    let report = courses::add_assessment(
        &c,
        course,
        &AssessmentInput {
            kind: "assignment".into(),
            title: "Truss analysis report".into(),
            weight: 30.0,
            due: "2026-12-11".into(),
            max_score: None,
        },
    )
    .unwrap();
    let projects = add_section(&c, "Projects", "entries", false).unwrap();
    assert!(
        save_assessment(&c, report, projects).is_err(),
        "not graded yet"
    );
    courses::set_score(&c, report, Some(82.0)).unwrap();
    courses::set_status(&c, report, "graded").unwrap();
    let id = save_assessment(&c, report, projects).unwrap();
    let e = entry(&c, id).unwrap();
    assert_eq!(e.title, "Truss analysis report");
    assert_eq!(e.place.as_deref(), Some("CIVL2101 Structures"));
    assert_eq!((e.starts.as_deref(), e.ends), (Some("2026-12"), None));
    assert_eq!(e.assessment_id, Some(report));
    assert!(save_assessment(&c, report, projects).is_err(), "saved once");
}

#[test]
fn records_of_one_month_keep_your_order() {
    let c = db::open_in_memory().unwrap();
    let awards = add_section(&c, "Awards", "entries", false).unwrap();
    let [old, a, b, d] = [
        ("Old", "2025-01"),
        ("A", "2026-06"),
        ("B", "2026-06"),
        ("D", "2026-06"),
    ]
    .map(|(title, starts)| add_entry(&c, awards, &record(title, starts, None)).unwrap());
    let shown = || -> Vec<i64> { entries(&c, awards).unwrap().iter().map(|e| e.id).collect() };
    let first = shown();
    assert_eq!(first[3], old);
    let mut june = vec![a, b, d];
    june.sort_unstable_by(|x, y| y.cmp(x));
    assert_eq!(first[..3], june);
    shift_entry(&c, june[2], true).unwrap();
    assert_eq!(shown()[..3], [june[0], june[2], june[1]]);
    // never past another month, whichever way
    shift_entry(&c, june[1], false).unwrap();
    shift_entry(&c, old, true).unwrap();
    assert_eq!(shown(), [june[0], june[2], june[1], old]);
}

#[test]
fn a_successful_application_becomes_a_record() {
    let c = db::open_in_memory().unwrap();
    let awards = add_section(&c, "\u{734e}\u{9805}", "entries", false).unwrap();
    let mut input = ApplicationInput {
        kind: "scholarship".into(),
        title: "Faculty Scholarship".into(),
        organisation: Some("Example University".into()),
        due: Some("2025-10-01 17:00".into()),
        status: "submitted".into(),
        ..ApplicationInput::default()
    };
    let id = add_application(&c, &input).unwrap();
    assert!(save_application(&c, id).is_err(), "not won yet");
    set_application_status(&c, id, "successful").unwrap();
    save_application(&c, id).unwrap();
    assert!(save_application(&c, id).is_err(), "once is enough");
    let won = entries(&c, awards).unwrap();
    assert_eq!(won[0].starts.as_deref(), Some("2025-10"));
    assert_eq!(won[0].place.as_deref(), Some("Example University"));
    // no section for jobs yet: it gets one, and the start is left to you
    (input.kind, input.status) = ("job".into(), "successful".into());
    let job = add_application(&c, &input).unwrap();
    save_application(&c, job).unwrap();
    let all = sections(&c).unwrap();
    let work = all.iter().find(|s| s.title == "Experience").unwrap();
    assert!(entries(&c, work.id).unwrap()[0].starts.is_none());
}
