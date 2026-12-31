//! Following `.bib` files over time: two projects, two files, two computers.

use std::path::Path;

use super::tests::{setup, temp};
use super::*;
use crate::{db, sync};

const FULL: &str = "@article{chen2005, title={Influence lines for trusses}, author={Chen, Wei}, year={2005}, doi={10.1000/example.1}, volume={12}}";
const POOR: &str = "@misc{chen, title={Influence lines for trusses}, author={Chen, Wei}, year={2005}, keywords={bridges}}";
const ZETA: &str = "@misc{z, title={Zeta}, year=2001}";

/// Writes the file with a new modified time.
fn write(file: &Path, text: &str) {
    std::thread::sleep(std::time::Duration::from_millis(3));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn put(c: &Connection, work: i64, file: &Path, text: &str) -> Synced {
    write(file, text);
    sync_project_bib(c, work, file).unwrap()
}

/// The References card: title, key, `.bib`, still in it.
fn card(c: &Connection, work: i64) -> Vec<(String, String, String, bool)> {
    let of = |s: Option<String>| s.unwrap_or_default();
    let all = assessment_references(c, work).unwrap().into_iter();
    all.map(|(i, u)| (i.title, of(u.cite_key), of(u.bib_file), u.in_bib))
        .collect()
}

fn pair() -> (Connection, Connection) {
    let (a, b) = (db::open_in_memory().unwrap(), db::open_in_memory().unwrap());
    sync::install(&a).unwrap();
    sync::install(&b).unwrap();
    (a, b)
}

fn send(from: &Connection, id: &str, to: &Connection, to_id: &str, ms: u64) -> usize {
    let ops = sync::flush(from, id, ms).unwrap();
    sync::apply(to, &ops, to_id).unwrap();
    ops.len()
}

#[test]
fn each_project_keeps_its_own_version_of_a_work() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, _, slope) = setup(&c);
    let dir = temp("two-projects");
    let (a, b) = (dir.join("a/references.bib"), dir.join("b/references.bib"));
    put(&c, truss, &a, FULL);
    put(&c, slope, &b, POOR);
    let it = items(&c).unwrap().remove(0);
    assert!(it.bibtex.unwrap().contains("10.1000/example.1"));
    assert_eq!(it.keywords, ["bridges"], "keywords are merged");
    set_notes(&c, it.id, "", "mine").unwrap();
    // corrected in one; the other changes for another reason
    let new = FULL.replace("lines for trusses", "lines for indeterminate trusses");
    put(&c, truss, &a, &new);
    put(&c, slope, &b, &format!("{POOR}\n{ZETA}"));
    assert_eq!(
        card(&c, truss)[0].0,
        "Influence lines for indeterminate trusses"
    );
    assert_eq!(card(&c, slope)[0].0, "Influence lines for trusses");
    let it = item(&c, it.id).unwrap();
    assert_eq!(it.title, "Influence lines for indeterminate trusses");
    assert_eq!(it.notes.as_deref(), Some("mine"));
    // the key goes to a longer-titled work in one project only
    let part = "@techreport{ec2, title={Eurocode 2: Design of concrete structures}, year={2004}}";
    put(&c, truss, &a, part);
    put(&c, slope, &b, part);
    let fire = part.replace("structures}", "structures: Structural fire design}");
    put(&c, truss, &a, &fire);
    assert!(!sync_project_bib(&c, slope, &b).unwrap().changed);
    let still = &card(&c, slope);
    assert!(
        still
            .iter()
            .any(|r| r.3 && r.0 == "Eurocode 2: Design of concrete structures")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_was_typed_stays_until_the_entry_itself_changes() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("typed");
    let bib = dir.join("references.bib");
    put(&c, truss, &bib, FULL);
    let id = items(&c).unwrap()[0].id;
    let typed = ItemInput {
        kind: "paper".into(),
        title: "Influence Lines (Chen)".into(),
        ..ItemInput::default()
    };
    update_item(&c, id, &typed).unwrap();
    put(&c, truss, &bib, &format!("{ZETA}\n{FULL}"));
    assert_eq!(item(&c, id).unwrap().title, "Influence Lines (Chen)");
    put(&c, truss, &bib, &FULL.replace("lines for", "lines of"));
    assert_eq!(item(&c, id).unwrap().title, "Influence lines of trusses");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_broken_for_a_while_is_said_and_keeps_its_item() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("broken");
    let bib = dir.join("references.bib");
    put(&c, truss, &bib, &format!("{ZETA}\n{FULL}"));
    let paper = items(&c).unwrap().into_iter().find(|i| i.title != "Zeta");
    let paper = paper.unwrap().id;
    let s = put(
        &c,
        truss,
        &bib,
        &format!("{ZETA}\n{}", &FULL[..FULL.len() - 1]),
    );
    assert_eq!(s.removed, 0);
    assert!(s.notes[0].contains("(chen2005, line 2)"), "{:?}", s.notes);
    assert!(card(&c, truss).iter().all(|r| r.3));
    // said again although the file hasn't changed
    assert_eq!(sync_project_bib(&c, truss, &bib).unwrap().notes, s.notes);
    // cut out, then back with a new title: the same item
    put(&c, truss, &bib, ZETA);
    put(
        &c,
        truss,
        &bib,
        &format!(
            "{ZETA}\n@article{{chen2005, title={{Influence line for trusses}}, year={{2005}}}}"
        ),
    );
    assert_eq!(items(&c).unwrap().len(), 2);
    assert_eq!(item(&c, paper).unwrap().title, "Influence line for trusses");
    // an old Chinese encoding
    write(&bib, "");
    std::fs::write(&bib, b"@book{w, title={\xb8\xd6\xbd\xee}}").unwrap();
    let s = sync_project_bib(&c, truss, &bib).unwrap();
    assert!(s.notes[0].contains("isn't saved as UTF-8"), "{:?}", s.notes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_file_the_document_loads_is_followed() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("two-files");
    let project = dir.join("report");
    let (one, two) = (
        project.join("references.bib"),
        project.join("chapters/references.bib"),
    );
    write(&one, FULL);
    write(&two, &format!("{POOR}\n{ZETA}"));
    crate::links::add_link(&c, Owner::Assessment(truss), "spectrum", &project, None).unwrap();
    let both = [one.clone(), two.clone()];
    let s = sync_project_bibs(&c, truss, &both).unwrap();
    assert_eq!((s.added, s.removed), (2, 0));
    let names = |c: &Connection| -> Vec<(String, String, bool)> {
        card(c, truss)
            .into_iter()
            .map(|r| (r.1, r.2, r.3))
            .collect()
    };
    let row = |k: &str, f: &str| (k.to_owned(), f.to_owned(), true);
    // in both: listed once, under the first
    let chapter = "chapters/references.bib";
    assert_eq!(
        names(&c),
        [row("chen2005", "references.bib"), row("z", chapter)]
    );
    assert!(!sync_project_bibs(&c, truss, &both).unwrap().changed);
    // gone from the first: the other still has it
    write(&one, "");
    let s = sync_project_bibs(&c, truss, &both).unwrap();
    assert_eq!((s.added, s.removed), (0, 0));
    assert_eq!(names(&c), [row("chen", chapter), row("z", chapter)]);
    // the document loads only the first now: what is in the other isn't called removed
    write(&one, FULL);
    sync_project_bibs(&c, truss, &both[..1]).unwrap();
    assert_eq!(
        names(&c),
        [row("chen2005", "references.bib"), row("z", chapter)]
    );
    write(&two, "");
    let s = sync_project_bibs(&c, truss, &both[..1]).unwrap();
    assert_eq!(s.removed, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_reference_followed_by_an_older_bagel_stays_one() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("older");
    let project = dir.join("report");
    let bib = project.join("bib/sources.bib");
    crate::links::add_link(&c, Owner::Assessment(truss), "spectrum", &dir, None).unwrap();
    put(&c, truss, &bib, FULL);
    c.execute_batch(
        "UPDATE library_uses SET bib_file = 'sources.bib', entry = NULL;
         UPDATE settings SET value = '3:1' WHERE key LIKE 'bib_read.%';",
    )
    .unwrap();
    put(&c, truss, &bib, ZETA);
    let gone: Vec<bool> = card(&c, truss).into_iter().map(|r| r.3).collect();
    assert_eq!(gone, [false, true]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_project_that_goes_leaves_its_references_free() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("unlinked");
    put(&c, truss, &dir.join("references.bib"), FULL);
    let owner = Owner::Assessment(truss);
    let link = crate::links::add_link(&c, owner, "spectrum", &dir, None).unwrap();
    let id = items(&c).unwrap()[0].id;
    assert!(remove_item(&c, id).is_err());
    let ((), undo) = crate::undo::record(&c, || crate::links::remove_link(&c, link)).unwrap();
    assert_eq!(card(&c, truss)[0].2, "", "kept in Bagel");
    assert!(card(&c, truss)[0].3);
    undo.run(&c).unwrap();
    assert_eq!(card(&c, truss)[0].2, "references.bib");
    crate::links::remove_link(&c, link).unwrap();
    remove_item(&c, id).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unlinked_on_a_computer_without_the_project() {
    let (d, l) = pair();
    let (_, truss, ..) = setup(&d);
    let dir = temp("without");
    let bib = dir.join("references.bib");
    put(&d, truss, &bib, FULL);
    send(&d, "dddd", &l, "llll", 1_000);
    remove_use(&l, items(&l).unwrap()[0].id, Owner::Assessment(truss)).unwrap();
    send(&l, "llll", &d, "dddd", 2_000);
    sync_project_bib(&d, truss, &bib).unwrap();
    assert_eq!(card(&d, truss).len(), 1, "it is still in references.bib");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Each computer has its own version of the project. They must come to rest, not answer each other.
#[test]
fn two_versions_of_a_project_do_not_argue() {
    let (d, l) = pair();
    let (_, truss, ..) = setup(&d);
    let dir = temp("turns");
    let (new, old) = (
        dir.join("desk/references.bib"),
        dir.join("lap/references.bib"),
    );
    write(
        &old,
        "@book{h, title={Structral Analysis}, author={Hill, R}, year={2016}}",
    );
    write(
        &new,
        &format!(
            "@book{{h, title={{Structural Analysis}}, author={{Hill, R}}, year={{2017}}}}\n{ZETA}"
        ),
    );
    let mut sent = 0;
    for i in 0..5_u64 {
        sent = 0;
        for (c, id, o, oid, f) in [
            (&d, "dddd", &l, "llll", &new),
            (&l, "llll", &d, "dddd", &old),
        ] {
            sync_project_bib(c, truss, f).unwrap();
            sent += send(c, id, o, oid, 1_000 + i * 100);
        }
    }
    assert_eq!(sent, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_takes_the_one_it_depends_on_along() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("parent");
    let child = "@inproceedings{p, title={Paper}, author={Example, A}, crossref={conf}}";
    let id = paste_bibtex(&c, child).unwrap().added[0];
    let bib = dir.join("references.bib");
    let r = add_reference_to_project(&c, id, truss, &bib).unwrap();
    assert_eq!((r.key.as_str(), r.lacks.as_deref()), ("p", Some("conf")));
    std::fs::remove_file(&bib).unwrap();
    paste_bibtex(&c, "@proceedings{conf, title={Proceedings}, year={2020}}").unwrap();
    let r = add_reference_to_project(&c, id, truss, &bib).unwrap();
    assert_eq!(r.lacks, None);
    let text = std::fs::read_to_string(&bib).unwrap();
    assert!(text.find("@inproceedings").unwrap() < text.find("@proceedings").unwrap());
    // a moved project's old folder isn't made again
    let old = dir.join("old/references.bib");
    assert!(add_reference_to_project(&c, id, truss, &old).is_err());
    assert!(!dir.join("old").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_paste_names_what_it_could_not_read() {
    let c = db::open_in_memory().unwrap();
    let p = paste_bibtex(
        &c,
        &format!("{ZETA}\n@book{{b, title={{B, year=2002}}\n{POOR}"),
    )
    .unwrap();
    assert_eq!((p.added.len(), p.broken.len()), (2, 1));
    assert_eq!(p.broken[0].to_string(), "b, line 2");
    let e = paste_bibtex(&c, "@book{b, title={B, year=2002}").unwrap_err();
    assert!(e.to_string().contains("b, line 1"), "{e}");
    let id = p.added[0];
    let e = set_bibtex(&c, id, &format!("{ZETA}\n@misc{{y, title={{Y")).unwrap_err();
    assert!(e.to_string().contains("y, line 2"), "{e}");
}

#[test]
fn what_an_older_bagel_misread_is_put_right_once() {
    let c = db::open_in_memory().unwrap();
    let title = "Fluid{\\textendash}Structure Interaction";
    let entry = format!(
        "@misc{{f, title={{{title}}}, keywords={{Poincar{{\\'e}} map}}, url={{\\url{{https://example.org/a\\_b}}}}}}"
    );
    let id = paste_bibtex(&c, &entry).unwrap().added[0];
    let own = paste_bibtex(&c, ZETA).unwrap().added[0];
    c.execute_batch(&format!(
        "UPDATE library_items SET title = 'FluidStructure Interaction',
           keywords = 'Poincar{{\\''e}} map', url = 'https://\\url{{https://example.org/a\\_b}}' WHERE id = {id};
         UPDATE library_items SET title = 'My own title' WHERE id = {own};
         DELETE FROM settings WHERE key = 'ui.library_read';"
    ))
    .unwrap();
    super::renew_old(&c).unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(it.title, "Fluid–Structure Interaction");
    assert_eq!(it.keywords, ["Poincaré map"]);
    assert_eq!(it.url.as_deref(), Some("https://example.org/a_b"));
    assert_eq!(item(&c, own).unwrap().title, "My own title");
    assert!(
        matching(&c, "fluid-structure")
            .unwrap()
            .unwrap()
            .contains(&id)
    );
}
