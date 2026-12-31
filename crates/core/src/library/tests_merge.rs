//! Merging two items, adding files together, a free key for a taken one, and what an entry says.
//! Invented data only.

use super::tests::{setup, temp};
use super::*;
use crate::db;

fn paste(c: &Connection, text: &str) -> i64 {
    let p = paste_bibtex(c, text).unwrap();
    p.added[0]
}

fn found(c: &Connection, query: &str) -> Vec<i64> {
    let mut hits: Vec<i64> = matching(c, query).unwrap().unwrap().into_iter().collect();
    hits.sort_unstable();
    hits
}

#[test]
fn two_items_become_one_and_come_apart_again() {
    let c = db::open_in_memory().unwrap();
    let (course, truss, _, slope) = setup(&c);
    let dir = temp("merge");
    let pdf = dir.join("soil.pdf");
    std::fs::write(&pdf, "x").unwrap();
    let typed = ItemInput {
        kind: "book".into(),
        title: "Soil mech".into(),
        notes: Some("typed".into()),
        keywords: vec!["clay".into()],
        ..ItemInput::default()
    };
    let keep = add_item(&c, &typed).unwrap();
    add_use(&c, keep, Owner::Course(course), None).unwrap();
    add_use(&c, keep, Owner::Assessment(truss), None).unwrap();
    let other = paste(
        &c,
        "@book{craig, title={Soil Mechanics}, author={Craig, R}, year={2004}, url={https://example.org/s}, keywords={sand}}",
    );
    set_notes(&c, other, "", "from the shelf").unwrap();
    let mut with_file = input_of(&item(&c, other).unwrap());
    with_file.file = Some(pdf.clone());
    update_item(&c, other, &with_file).unwrap();
    add_use(&c, other, Owner::Course(course), None).unwrap();
    add_use(&c, other, Owner::Assessment(slope), Some("craig")).unwrap();
    let before = (
        items(&c).unwrap(),
        uses(&c, keep).unwrap(),
        uses(&c, other).unwrap(),
    );

    let ((), undo) = crate::undo::record(&c, || merge(&c, keep, other)).unwrap();
    let it = item(&c, keep).unwrap();
    assert_eq!((it.title.as_str(), it.year), ("Soil mech", Some(2004)));
    assert_eq!(it.creators.as_deref(), Some("Craig, R"));
    assert!(it.bibtex.is_some() && it.url.is_some() && it.file.as_ref() == Some(&pdf));
    assert_eq!(it.keywords, ["clay", "sand"]);
    let notes = it.notes.unwrap();
    assert!(notes.contains("typed") && notes.contains("from the shelf"));
    assert_eq!(uses(&c, keep).unwrap().len(), 3, "the course once");
    assert!(item(&c, other).is_err());
    assert_eq!(found(&c, "craig"), [keep]);

    undo.run(&c).unwrap();
    let after = (
        items(&c).unwrap(),
        uses(&c, keep).unwrap(),
        uses(&c, other).unwrap(),
    );
    assert_eq!(after, before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merged_items_stay_one_for_their_projects() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("merge-bib");
    let bib = |name: &str, text: &str| {
        let bib = dir.join(name).join("references.bib");
        std::fs::create_dir_all(bib.parent().unwrap()).unwrap();
        std::fs::write(&bib, text).unwrap();
        bib
    };
    let one = "@book{a, title={Soil Mechanics}, author={Craig, R}, year={2004}}\n";
    let two = "@book{b, title={Craig's Soil Mechanics}, author={Knappett, J}, year={2012}}\n";
    let bibs = [bib("x", one), bib("y", two)];
    let ids = |c: &Connection| items(c).unwrap().iter().map(|i| i.id).collect::<Vec<_>>();
    // two entries of one project stay two
    let both = bib("both", &format!("{one}{two}"));
    sync_project_bib(&c, truss, &both).unwrap();
    let [p, q] = ids(&c)[..] else { panic!() };
    let refused = merge(&c, p, q).unwrap_err().to_string();
    assert!(refused.contains("an entry for each"), "{refused}");

    let c = db::open_in_memory().unwrap();
    let (_, truss, _, slope) = setup(&c);
    sync_project_bib(&c, truss, &bibs[0]).unwrap();
    sync_project_bib(&c, slope, &bibs[1]).unwrap();
    let [p, q] = ids(&c)[..] else { panic!() };
    merge(&c, p, q).unwrap();
    for (work, bib) in [(truss, &bibs[0]), (slope, &bibs[1])] {
        forget_bib_reads(&c, work).unwrap();
        sync_project_bib(&c, work, bib).unwrap();
        assert_eq!(assessment_references(&c, work).unwrap().len(), 1);
    }
    assert_eq!(ids(&c), [p]);
    // and each says how it cites it
    let it = item(&c, p).unwrap();
    let mut said: Vec<_> = uses(&c, p)
        .unwrap()
        .iter()
        .map(|u| cited_as(&it, u))
        .collect();
    said.sort();
    assert_eq!(said[0], None);
    let other = said[1].as_deref().unwrap();
    assert!(other.contains("by ") && other.contains('“'), "{other}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn files_are_added_together_or_not_at_all() {
    let c = db::open_in_memory().unwrap();
    let (course, ..) = setup(&c);
    let dir = temp("many");
    let files: Vec<(PathBuf, String)> = ["2024", "2025"]
        .map(|y| {
            let f = dir.join(format!("exam {y}.pdf"));
            std::fs::write(&f, "x").unwrap();
            (f, format!("Exam {y}"))
        })
        .into();
    let mut bad = files.clone();
    bad.push((dir.join("gone.pdf"), "Gone".into()));
    let e = add_files(&c, &bad, "past_paper", Some(course)).unwrap_err();
    assert!(e.to_string().starts_with("gone.pdf: "), "{e}");
    assert_eq!(items(&c).unwrap().len(), 0);
    let ids = add_files(&c, &files, "past_paper", Some(course)).unwrap();
    assert_eq!(uses(&c, ids[1]).unwrap()[0].course_id, Some(course));
    // by the file's own name
    assert_eq!(found(&c, "exam 2025.pdf").len(), 1);
    remove_item(&c, ids[0]).unwrap();
    remove_added(&c, &ids).unwrap();
    assert!(items(&c).unwrap().is_empty() && files[0].0.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_taken_key_gets_a_number_in_the_project_alone() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("other-key");
    let bib = dir.join("references.bib");
    let old = "@book{Hibbeler2017, title={Statics}, author={Hibbeler, R}, year={2017}}\n\n@misc{hibbeler2017-2, title={X}}\n";
    std::fs::write(&bib, old).unwrap();
    let raw =
        "@book{hibbeler2017, title={Dynamics of hibbeler2017}, author={Hibbeler, R}, year={2017}}";
    let id = paste(&c, raw);
    assert!(add_reference_to_project(&c, id, truss, &bib).is_err());
    let free = other_key(&c, id, truss, &bib).unwrap().unwrap();
    assert_eq!(free, "hibbeler2017-3");
    let r = add_reference_as(&c, id, truss, &bib, Some(&free)).unwrap();
    assert_eq!(r.key, free);
    let text = std::fs::read_to_string(&bib).unwrap();
    assert!(text.starts_with(old));
    assert!(text.contains("@book{hibbeler2017-3, title={Dynamics of hibbeler2017}"));
    assert_eq!(item(&c, id).unwrap().bibtex.as_deref(), Some(raw));
    // reading the file finds it again
    sync_project_bib(&c, truss, &bib).unwrap();
    let refs = assessment_references(&c, truss).unwrap();
    assert!(
        refs.iter()
            .any(|(i, u)| i.id == id && u.cite_key.as_ref() == Some(&free))
    );
    assert_eq!(other_key(&c, id, truss, &bib).unwrap(), None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_leads_to_its_page_and_is_found_by_its_numbers() {
    let c = db::open_in_memory().unwrap();
    let page = |fields: &str| {
        let c = db::open_in_memory().unwrap();
        let id = paste(
            &c,
            &format!("@misc{{k, title={{T}}, year={{2020}}, {fields}}}"),
        );
        web_page(&item(&c, id).unwrap())
    };
    let is = |fields: &str, want: &str| assert_eq!(page(fields).as_deref(), Some(want));
    is(
        "url={https://a.example/x}, doi={10.1000/a}",
        "https://a.example/x",
    );
    is(
        "doi={10.1002/(SICI)1097(199805)49:6<693::AID-ASI4>3.0.CO;2-O}",
        "https://doi.org/10.1002/(sici)1097(199805)49:6%3C693::aid-asi4%3E3.0.co;2-o",
    );
    is(
        "eprint={1706.03762}, archiveprefix={arXiv}",
        "https://arxiv.org/abs/1706.03762",
    );
    is(
        "howpublished={\\url{https://a.example/p\\_1}}",
        "https://a.example/p_1",
    );
    is(
        "note={See https://a.example/p. Read in May}",
        "https://a.example/p",
    );
    assert_eq!(page("note={Lecture notes}"), None);

    let id = paste(
        &c,
        "@book{k, title={T}, isbn={978-0-13-391892-2}, doi={10.1000/abc}}",
    );
    set_notes(&c, id, "", "Über die Brücke").unwrap();
    for q in [
        "9780133918922",
        "978-0-13-391892-2",
        "10.1000/abc",
        "uber brucke",
    ] {
        assert_eq!(found(&c, q), [id], "{q}");
    }
}
