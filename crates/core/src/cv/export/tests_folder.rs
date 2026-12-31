//! The export's folder and files: one folder per application, the photo, a style around the export,
//! and text that LaTeX would misread.

use super::tests::{temp, today};
use super::*;
use crate::cv::photo::picture;
use crate::cv::{
    ApplicationInput, EntryInput, EntryLink, add_application, add_contact, add_entry, add_section,
    add_skill, set_photo, set_profile,
};
use crate::db;
use image::ImageFormat::Jpeg;

fn named(c: &Connection) {
    set_profile(
        c,
        &Profile {
            name: "Chan Tai Man".into(),
            ..Profile::default()
        },
    )
    .unwrap();
}

fn plain(folder: &Path, application: Option<i64>) -> Export<'_> {
    Export {
        folder,
        format: Format::Latex,
        style: None,
        application,
        today: today(),
        print: Printing::default(),
    }
}

#[test]
fn a_photo_added_after_the_first_export_is_written() {
    let c = db::open_in_memory().unwrap();
    named(&c);
    let dir = temp("late-photo");
    let out = dir.join("out");
    export(&c, &plain(&out, None)).unwrap();
    let file = dir.join("me.jpg");
    std::fs::write(&file, picture(Jpeg, 1)).unwrap();
    set_photo(&c, Some(&file)).unwrap();
    let data = std::fs::read_to_string(export(&c, &plain(&out, None)).unwrap()).unwrap();
    assert!(data.contains(r"\newcommand{\cvphoto}{photo.jpg}"));
    assert!(out.join("photo.jpg").is_file());

    // the other format in the same folder still knows the photo as Bagel's own
    std::fs::write(&file, picture(Jpeg, 2)).unwrap();
    set_photo(&c, Some(&file)).unwrap();
    let typst = Export {
        format: Format::Typst,
        ..plain(&out, None)
    };
    export(&c, &typst).unwrap();
    assert_eq!(
        std::fs::read(out.join("photo.jpg")).unwrap(),
        picture(Jpeg, 2)
    );

    // one Bagel didn't write is kept, and said
    assert_eq!(own_photo(&c, &out).unwrap(), None);
    std::fs::write(out.join("photo.jpg"), picture(Jpeg, 3)).unwrap();
    export(&c, &plain(&out, None)).unwrap();
    assert_eq!(own_photo(&c, &out).unwrap().as_deref(), Some("photo.jpg"));
    std::fs::File::options()
        .write(true)
        .open(&file)
        .and_then(|f| f.set_len(crate::cv::MAX_FILE + 1))
        .unwrap();
    assert!(set_photo(&c, Some(&file)).is_err(), "over 20 MB");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn each_application_gets_its_own_folder() {
    let c = db::open_in_memory().unwrap();
    named(&c);
    let dir = temp("folders");
    let add = |title: &str, org: &str| {
        add_application(
            &c,
            &ApplicationInput {
                kind: "internship".into(),
                title: title.into(),
                organisation: Some(org.into()),
                status: "planning".into(),
                ..ApplicationInput::default()
            },
        )
        .unwrap()
    };
    let name = |id| {
        let f = suggest_folder(&c, id, &dir).unwrap();
        assert_eq!(f.parent(), Some(dir.as_path()));
        f.file_name().unwrap().to_string_lossy().into_owned()
    };
    let a = add("Engineering intern", "Company A");
    let b = add("Engineering intern", "Company B");
    let again = add("Engineering intern", "Company A");
    assert_eq!(name(Some(a)), "engineering-intern-company-a");
    assert_eq!(name(Some(b)), "engineering-intern-company-b");
    assert_eq!(name(Some(add("???", ""))), "application");
    assert!(name(Some(add(&"工程".repeat(100), ""))).len() <= 180);

    let out = suggest_folder(&c, Some(a), &dir).unwrap();
    export(&c, &plain(&out, Some(a))).unwrap();
    std::fs::write(out.join("letter-body.tex"), "Dear Company A").unwrap();
    assert_eq!(suggest_folder(&c, Some(a), &dir).unwrap(), out, "its own");
    assert_eq!(name(Some(again)), "engineering-intern-company-a-2");
    // Chosen by hand, another application's folder is refused, for the full CV too.
    assert!(export(&c, &plain(&out, Some(b))).is_err());
    assert!(export(&c, &plain(&out, None)).is_err());
    // Two that shared a folder before this rule go on working.
    crate::cv::set_application_folder(&c, b, &out).unwrap();
    export(&c, &plain(&out, Some(b))).unwrap();

    // An export that fails leaves nothing behind, or its own folder would count as taken.
    let first = suggest_folder(&c, Some(again), &dir).unwrap();
    let missing = dir.join("no-style");
    let job = Export {
        style: Some(&missing),
        ..plain(&first, Some(again))
    };
    assert!(export(&c, &job).is_err());
    assert_eq!(suggest_folder(&c, Some(again), &dir).unwrap(), first);
    std::fs::create_dir(&first).unwrap();
    assert!(export(&c, &job).is_err());
    assert!(first.is_dir(), "a folder that was there before stays");

    assert_eq!(name(None), "full-cv");
    std::fs::create_dir_all(dir.join("full-cv")).unwrap();
    assert_eq!(name(None), "full-cv-2", "a folder of yours is left alone");
    export(&c, &plain(&dir.join("full-cv-2"), None)).unwrap();
    assert_eq!(name(None), "full-cv-2", "the same one next time");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn exporting_inside_the_style_folder_copies_only_the_style() {
    let c = db::open_in_memory().unwrap();
    named(&c);
    let style = temp("inside");
    std::fs::create_dir_all(style.join("parts")).unwrap();
    std::fs::write(style.join("cv.tex"), "\\input{cv-data}").unwrap();
    std::fs::write(style.join("parts/a.tex"), "a").unwrap();
    for out in [style.join("one"), style.join("parts/two"), style.clone()] {
        let job = Export {
            style: Some(&style),
            ..plain(&out, None)
        };
        export(&c, &job).unwrap();
        assert!(out.join("cv.tex").is_file() && out.join("parts/a.tex").is_file());
        assert!(!out.join("parts/two/parts").join("two").exists());
    }
    assert!(!style.join("parts/two/one").exists(), "an earlier export");
    std::fs::remove_dir_all(style).unwrap();
}

#[test]
fn brackets_skill_notes_and_bare_links() {
    let c = db::open_in_memory().unwrap();
    named(&c);
    add_contact(&c, "link", "example.com/me", None).unwrap();
    add_contact(&c, "email", "me@example.com", None).unwrap();
    let work = add_section(&c, "Work", "entries", false).unwrap();
    add_entry(
        &c,
        work,
        &EntryInput {
            title: "Tutor".into(),
            bullets: vec!["[Remote] taught".into(), "* starred".into()],
            links: vec![EntryLink {
                label: "Site".into(),
                url: "www.example.com".into(),
            }],
            ..EntryInput::default()
        },
    )
    .unwrap();
    let skills = add_section(&c, "Skills", "skills", false).unwrap();
    add_skill(&c, skills, "Python", Some(7), Some("3 years")).unwrap();
    let app = add_application(
        &c,
        &ApplicationInput {
            kind: "job".into(),
            title: "Job".into(),
            recipient: Some("The Office\n[Room 3]\n*Floor 2".into()),
            status: "planning".into(),
            ..ApplicationInput::default()
        },
    )
    .unwrap();
    let mut doc = document(&c, Some(app), today(), Printing::default()).unwrap();
    assert!(doc.sections.iter().all(|s| s.records.is_empty()));
    let letter = doc.letter.take();
    doc = document(&c, None, today(), Printing::default()).unwrap();
    doc.letter = letter;
    let tex = render::latex(&doc, None);
    assert!(tex.contains(r"\item {}[Remote] taught"));
    assert!(tex.contains(r"The Office\\{}[Room 3]\\{}*Floor 2"));
    assert!(tex.contains(r"\href{https://www.example.com}{Site}"));
    assert!(tex.contains(r"{example.com/me}{https://example.com/me}"));
    assert!(tex.contains("mailto:me@example.com"));
    assert!(tex.contains("\\skill{Python}{7}\n  \\skillnote{3 years}"));
    assert!(tex.contains(r"\providecommand{\skillnote}[1]{}"));
    assert!(render::json(&doc, None).contains("https://www.example.com"));
}

#[test]
fn an_earlier_export_as_the_style_brings_only_its_style() {
    let c = db::open_in_memory().unwrap();
    named(&c);
    let dir = temp("reuse");
    let add = |title: &str| {
        add_application(
            &c,
            &ApplicationInput {
                kind: "job".into(),
                title: title.into(),
                status: "planning".into(),
                ..ApplicationInput::default()
            },
        )
        .unwrap()
    };
    let (a, b) = (add("Company A"), add("Company B"));
    let (first, second) = (dir.join("a"), dir.join("b"));
    export(&c, &plain(&first, Some(a))).unwrap();
    std::fs::write(first.join("cv.tex"), "% my style, cv-data").unwrap();
    for (name, text) in [
        ("letter-body.tex", "Dear Company A"),
        ("letter-body.typ", "Dear Company A"),
        ("letter.pdf", "built for Company A"),
        ("cv.json", "{}"),
        ("Photo.jpg", "a sample person"),
    ] {
        std::fs::write(first.join(name), text).unwrap();
    }
    let job = Export {
        style: Some(&first),
        ..plain(&second, Some(b))
    };
    let mut photo = picture(Jpeg, 1);
    let file = dir.join("me.jpg");
    std::fs::write(&file, &photo).unwrap();
    set_photo(&c, Some(&file)).unwrap();
    export(&c, &job).unwrap();
    let read = |name: &str| std::fs::read(second.join(name)).unwrap();
    assert_eq!(read("cv.tex"), b"% my style, cv-data");
    assert_eq!(read("letter-body.tex"), render::body("%", false).as_bytes());
    for name in ["letter-body.typ", "letter.pdf", "cv.json"] {
        assert!(!second.join(name).exists(), "{name}");
    }
    // the photo is the profile's, not the sample's, and goes on following the profile
    assert_eq!(read("photo.jpg"), photo);
    photo = picture(Jpeg, 2);
    std::fs::write(&file, &photo).unwrap();
    set_photo(&c, Some(&file)).unwrap();
    export(&c, &job).unwrap();
    assert_eq!(read("photo.jpg"), photo);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn with_sync_on_each_computer_exports_to_its_own_folder() {
    let (c, dir) = (db::open_in_memory().unwrap(), temp("own-folder"));
    let input = ApplicationInput {
        kind: "job".into(),
        title: "Site engineer".into(),
        status: "planning".into(),
        ..ApplicationInput::default()
    };
    let id = add_application(&c, &input).unwrap();
    std::fs::create_dir_all(dir.join("here")).unwrap();
    crate::sync::turn_on(&c, &dir, "Laptop").unwrap();
    // linked on the other computer, where this one has nothing
    c.execute(
        "INSERT INTO links (id, application_id, kind, path) VALUES (3, ?1, 'spectrum', '/desk/cv/site')",
        [id],
    )
    .unwrap();
    let out = suggest_folder(&c, Some(id), &dir.join("here")).unwrap();
    assert_eq!(out, dir.join("here/site-engineer"));
    std::fs::create_dir_all(&out).unwrap();
    crate::cv::set_application_folder(&c, id, &out).unwrap();
    assert_eq!(suggest_folder(&c, Some(id), &dir).unwrap(), out);
    let shared: String = c
        .query_row("SELECT path FROM links", [], |r| r.get(0))
        .unwrap();
    assert_eq!(shared, "/desk/cv/site");
    std::fs::remove_dir_all(dir).unwrap();
}
