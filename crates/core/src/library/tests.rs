use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::db;

pub(super) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A term with two courses; returns (course 1, its assessment, course 2, its assessment).
pub(super) fn setup(c: &Connection) -> (i64, i64, i64, i64) {
    let term = courses::add_term(c, "Year 2", "Semester 1", None, None).unwrap();
    let course = |code: &str, name: &str| {
        courses::add_course(
            c,
            term,
            &CourseInput {
                code: code.into(),
                name: name.into(),
                credits: 3.0,
                ..CourseInput::default()
            },
        )
        .unwrap()
    };
    let task = |course: i64, title: &str| {
        courses::add_assessment(
            c,
            course,
            &AssessmentInput {
                kind: "assignment".into(),
                title: title.into(),
                weight: 20.0,
                due: "2026-12-11".into(),
                max_score: None,
            },
        )
        .unwrap()
    };
    let structures = course("CIVL2101", "Structural Analysis");
    let soils = course("CIVL2203", "Soil Mechanics");
    (
        structures,
        task(structures, "Truss analysis report"),
        soils,
        task(soils, "Slope stability lab"),
    )
}

const BIB: &str = "% project refs\n@book{sample2017,\n  author = {Sample, Alex and Other, Bea},\n  title = {Structural Analysis},\n  year = {2017},\n  keywords = {trusses, beams}\n}\n\n@article{chen2005,\n  author = {Chen, Wei},\n  title = {Influence lines for indeterminate trusses},\n  year = {2005},\n  doi = {10.1000/example.1}\n}\n";

#[test]
fn items_validate_and_refuse_unknown_kinds() {
    let c = db::open_in_memory().unwrap();
    let input = |kind: &str, title: &str| ItemInput {
        kind: kind.into(),
        title: title.into(),
        keywords: vec!["Steel".into(), "steel, design".into()],
        ..ItemInput::default()
    };
    assert!(add_item(&c, &input("magazine", "X")).is_err());
    assert!(add_item(&c, &input("book", "  ")).is_err());
    let mut bad = input("book", "Y");
    bad.file = Some(PathBuf::from("/no/such/file.pdf"));
    assert!(add_item(&c, &bad).is_err());
    let id = add_item(&c, &input("past_paper", "Exam 2025")).unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(it.keywords, ["Steel", "design"]);
    update_item(&c, id, &input("slides", "Week 7: joints")).unwrap();
    assert_eq!(item(&c, id).unwrap().kind, "slides");
    set_notes(&c, id, "", "  zero-force members  ").unwrap();
    assert_eq!(
        item(&c, id).unwrap().notes.as_deref(),
        Some("zero-force members")
    );
    assert_eq!(references(&c, Filter::All, "zero-force").unwrap().len(), 0);
    assert!(
        search::search(&c, "zero-force")
            .unwrap()
            .iter()
            .any(|h| h.row_id == id)
    );
    remove_item(&c, id).unwrap();
    assert!(item(&c, id).is_err());
}

#[test]
fn sync_follows_the_bib_and_marks_removed_entries() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, _, slope) = setup(&c);
    let dir = temp("sync");
    let bib = dir.join("references.bib");
    std::fs::write(&bib, BIB).unwrap();

    let s = sync_project_bib(&c, truss, &bib).unwrap();
    assert_eq!((s.changed, s.added, s.matched, s.removed), (true, 2, 0, 0));
    assert!(
        !sync_project_bib(&c, truss, &bib).unwrap().changed,
        "unchanged file skipped"
    );
    let refs = assessment_references(&c, truss).unwrap();
    assert_eq!(refs.len(), 2);
    let (book, used) = &refs[1];
    assert_eq!(used.cite_key.as_deref(), Some("sample2017"));
    assert_eq!(used.bib_file.as_deref(), Some("references.bib"));
    assert_eq!(used.course_code.as_deref(), Some("CIVL2101"));
    assert_eq!((book.kind.as_str(), book.year), ("book", Some(2017)));
    assert_eq!(
        book.creators.as_deref(),
        Some("Sample, Alex and Other, Bea")
    );

    // the same work in a second project, under another key: one item, two uses
    let other = dir.join("other.bib");
    std::fs::write(&other, "@article{wchen05, author = {Chen, W.}, title = {Influence Lines for Indeterminate Trusses}, year = 2005, keywords = {influence lines}}").unwrap();
    let s = sync_project_bib(&c, slope, &other).unwrap();
    assert_eq!((s.added, s.matched), (0, 1));
    assert_eq!(items(&c).unwrap().len(), 2);
    let paper = refs[0].0.id;
    assert_eq!(uses(&c, paper).unwrap().len(), 2);
    let paper_now = item(&c, paper).unwrap();
    assert_eq!(paper_now.keywords, ["influence lines"]);
    assert_eq!(
        paper_now.title, refs[0].0.title,
        "another project's file only fills what is missing"
    );
    let there = assessment_references(&c, slope).unwrap();
    assert_eq!(
        there[0].0.title, "Influence Lines for Indeterminate Trusses",
        "its own card shows its own file's title"
    );

    // the entry is deleted in Spectrum: the use is marked, the item stays, deleting it is refused
    std::fs::write(&bib, &BIB[..BIB.find("@article").unwrap()]).unwrap();
    let f = std::fs::File::options().write(true).open(&bib).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
    let s = sync_project_bib(&c, truss, &bib).unwrap();
    assert_eq!((s.matched, s.removed), (1, 1));
    let gone = uses(&c, paper)
        .unwrap()
        .into_iter()
        .find(|u| u.assessment_id == Some(truss))
        .unwrap();
    assert!(!gone.in_bib);
    let err = remove_item(&c, paper).unwrap_err().to_string();
    assert!(
        err.contains("is still in other.bib of Slope stability lab. Delete the entry there"),
        "{err}"
    );
    remove_use(&c, paper, Owner::Assessment(slope)).unwrap();
    remove_item(&c, paper).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn adding_to_a_project_appends_once() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, _, slope) = setup(&c);
    let dir = temp("add");
    let pasted = paste_bibtex(&c, BIB).unwrap();
    assert_eq!((pasted.added.len(), pasted.already.len()), (2, 0));
    assert_eq!(paste_bibtex(&c, BIB).unwrap().already.len(), 2);
    assert!(paste_bibtex(&c, "not bibtex").is_err());
    let book = pasted.added[0];

    let bib = dir.join("references.bib");
    std::fs::write(&bib, "@misc{keep, title = {Keep me}}").unwrap();
    assert_eq!(
        add_reference_to_project(&c, book, truss, &bib).unwrap().key,
        "sample2017"
    );
    let text = std::fs::read_to_string(&bib).unwrap();
    assert!(text.starts_with("@misc{keep, title = {Keep me}}\n\n@book{sample2017,"));
    assert_eq!(
        add_reference_to_project(&c, book, slope, &bib).unwrap().key,
        "sample2017"
    );
    assert_eq!(
        std::fs::read_to_string(&bib).unwrap(),
        text,
        "already there: nothing written"
    );

    let clash = dir.join("clash.bib");
    std::fs::write(&clash, "@misc{chen2005, title = {Something else}}").unwrap();
    assert!(add_reference_to_project(&c, pasted.added[1], truss, &clash).is_err());
    let plain = add_item(
        &c,
        &ItemInput {
            kind: "slides".into(),
            title: "Week 7".into(),
            ..ItemInput::default()
        },
    )
    .unwrap();
    assert!(add_reference_to_project(&c, plain, truss, &bib).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn library_screens_group_filter_and_search() {
    let c = db::open_in_memory().unwrap();
    let (structures, truss, soils, slope) = setup(&c);
    let pasted = paste_bibtex(&c, BIB).unwrap();
    let (book, paper) = (pasted.added[0], pasted.added[1]);
    let reading = paste_bibtex(
        &c,
        "@article{rk1992, title = {Space frame optimisation}, year = 1992}",
    )
    .unwrap()
    .added[0];
    let slides = add_item(
        &c,
        &ItemInput {
            kind: "slides".into(),
            title: "Week 7: joints".into(),
            notes: Some("zero-force members".into()),
            ..ItemInput::default()
        },
    )
    .unwrap();
    add_use(&c, book, Owner::Assessment(truss), Some("sample2017")).unwrap();
    add_use(&c, book, Owner::Assessment(slope), None).unwrap();
    add_use(&c, slides, Owner::Course(structures), None).unwrap();
    add_use(&c, paper, Owner::Course(soils), None).unwrap();
    assert!(add_use(&c, paper, Owner::Course(soils), None).is_err());

    let groups = by_course(&c).unwrap();
    for g in &groups {
        let Some(id) = g.course_id else { continue };
        assert_eq!(
            of_course(&c, id).unwrap(),
            g.items,
            "the same without the others"
        );
    }
    let names: Vec<(Option<&str>, Vec<i64>)> = groups
        .iter()
        .map(|g| (g.code.as_deref(), g.items.iter().map(|i| i.id).collect()))
        .collect();
    assert_eq!(
        names,
        [
            (Some("CIVL2101"), vec![book, slides]),
            (Some("CIVL2203"), vec![paper, book]),
            (None, vec![reading]),
        ]
    );

    let ids = |f: Filter, q: &str| {
        references(&c, f, q)
            .unwrap()
            .into_iter()
            .map(|r| r.item.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(Filter::All, ""), [paper, reading, book]);
    assert_eq!(ids(Filter::Cited, ""), [paper, book]);
    assert_eq!(ids(Filter::Unlinked, ""), [reading]);
    assert_eq!(
        ids(Filter::All, "truss"),
        [paper, book],
        "title or where it is used"
    );
    assert_eq!(ids(Filter::All, "beams"), [book], "keyword");
    assert_eq!(ids(Filter::All, "rk1992"), [reading], "citation key");
    assert_eq!(
        ids(Filter::All, "Soil Mechanics"),
        [paper, book],
        "course name"
    );
    assert_eq!(
        references(&c, Filter::All, "rk1992").unwrap()[0].key,
        "rk1992"
    );
    assert_eq!(search::search(&c, "zero-force").unwrap()[0].row_id, slides);

    // renaming an assessment re-indexes what it uses
    courses::update_assessment(
        &c,
        slope,
        &AssessmentInput {
            kind: "lab".into(),
            title: "Retaining wall lab".into(),
            weight: 20.0,
            due: "2026-12-11".into(),
            max_score: None,
        },
    )
    .unwrap();
    assert_eq!(ids(Filter::All, "retaining"), [book]);
}

#[test]
fn a_form_saves_only_what_was_changed_in_it() {
    let c = db::open_in_memory().unwrap();
    let slides = ItemInput {
        kind: "slides".into(),
        title: "Week 7".into(),
        ..ItemInput::default()
    };
    let id = add_item(&c, &slides).unwrap();
    let opened = input_of(&item(&c, id).unwrap());
    // another computer's notes arrive while the form is open
    set_notes(&c, id, "", "Long new notes").unwrap();
    let typed = ItemInput {
        title: "Week 7: joints".into(),
        ..opened.clone()
    };
    save_item(&c, Some((id, &opened)), &typed, "", "").unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(it.title, "Week 7: joints");
    assert_eq!(it.notes.as_deref(), Some("Long new notes"));
}

#[test]
fn removed_work_no_longer_finds_its_items() {
    let c = db::open_in_memory().unwrap();
    let (course, truss, ..) = setup(&c);
    let slides = ItemInput {
        kind: "slides".into(),
        title: "Week 7".into(),
        ..ItemInput::default()
    };
    let id = add_item(&c, &slides).unwrap();
    add_use(&c, id, Owner::Assessment(truss), None).unwrap();
    let title = courses::assessment(&c, truss).unwrap().title;
    let finds = |q: &str| matching(&c, q).unwrap().unwrap().contains(&id);
    assert!(finds(&title));
    courses::remove_assessment(&c, truss).unwrap();
    assert!(!finds(&title));
    add_use(&c, id, Owner::Course(course), None).unwrap();
    let code = courses::course(&c, course).unwrap().code;
    assert!(finds(&code));
    courses::remove_course(&c, course, true).unwrap();
    assert!(!finds(&code));
}

#[test]
fn notes_typed_on_two_computers_are_both_kept() {
    // only one side changed: that one
    assert_eq!(merge_notes("a", "a", "a b"), "a b");
    assert_eq!(merge_notes("a c", "a", "a "), "a c");
    // one holds the other: nothing twice
    assert_eq!(merge_notes("a b c", "a", "a b"), "a b c");
    assert_eq!(merge_notes("a", "", "a b"), "a b");
    let both = merge_notes("theirs", "a", "mine");
    assert!(
        both.starts_with("mine\n") && both.ends_with("\ntheirs"),
        "{both}"
    );
    // typing goes on from both
    assert_eq!(
        merge_notes(&both, &both, &format!("{both}!")),
        format!("{both}!")
    );
}

#[test]
fn adding_to_something_removed_meanwhile_says_so() {
    let c = db::open_in_memory().unwrap();
    let id = add_item(
        &c,
        &ItemInput {
            title: "Soil".into(),
            kind: "book".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let said = |r: Result<()>| r.unwrap_err().to_string();
    let gone = "no longer exists";
    assert!(said(add_use(&c, id, Owner::Course(7), None)).contains(gone));
    assert!(said(crate::steps::add_step(&c, 7, "Read").map(|_| ())).contains(gone));
    let dir = std::env::temp_dir();
    let link = crate::links::add_link(&c, Owner::Assessment(7), "folder", &dir, None);
    assert!(said(link.map(|_| ())).contains(gone));
    let course = crate::courses::CourseInput {
        code: "AA100".into(),
        name: "Statics".into(),
        credits: 3.0,
        ..Default::default()
    };
    assert!(said(crate::courses::add_course(&c, 7, &course).map(|_| ())).contains("term"));
}
