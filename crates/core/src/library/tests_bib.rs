//! Following a project's `.bib`: which item an entry belongs to, and what happens to its uses.

use super::tests::{setup, temp};
use super::*;
use crate::db;
use std::path::Path;

/// Writes the file with a new modified time and reads it.
fn put(c: &Connection, work: i64, file: &Path, text: &str) -> Synced {
    std::thread::sleep(std::time::Duration::from_millis(15));
    std::fs::write(file, text).unwrap();
    sync_project_bib(c, work, file).unwrap()
}

fn titles(c: &Connection) -> Vec<String> {
    items(c).unwrap().into_iter().map(|i| i.title).collect()
}

/// The References card: (title, `.bib`, still in it).
fn card(c: &Connection, work: i64) -> Vec<(String, Option<String>, bool)> {
    assessment_references(c, work)
        .unwrap()
        .into_iter()
        .map(|(i, u)| (i.title, u.bib_file, u.in_bib))
        .collect()
}

#[test]
fn a_reused_key_keeps_the_old_reference_and_its_notes() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("reused");
    let bib = dir.join("references.bib");
    put(
        &c,
        truss,
        &bib,
        "@article{ref1, title={Alpha beems}, author={Aa, B}, year={2001}}",
    );
    let old = items(&c).unwrap()[0].id;
    set_notes(&c, old, "", "my notes on Alpha").unwrap();

    // a typo corrected under the same key: the same item
    let s = put(
        &c,
        truss,
        &bib,
        "@article{ref1, title={Alpha beams}, author={Aa, B}, year={2002}}",
    );
    assert_eq!((s.added, s.matched, s.removed), (0, 1, 0));
    assert_eq!(items(&c).unwrap()[0].id, old);

    // the key given to another work
    let s = put(
        &c,
        truss,
        &bib,
        "@article{ref1, title={Omega soils}, author={Zz, Y}, year={2020}}",
    );
    assert_eq!((s.added, s.matched, s.removed), (1, 0, 1));
    assert_eq!(titles(&c), ["Alpha beams", "Omega soils"]);
    let kept = item(&c, old).unwrap();
    assert_eq!(kept.notes.as_deref(), Some("my notes on Alpha"));
    assert!(!uses(&c, old).unwrap()[0].in_bib);

    // two volumes that swap keys: each keeps its own notes
    let two = |a: &str, b: &str| {
        format!(
            "@book{{x, title={{Soil mechanics {a}}}, author={{Aa, B}}, year=2001}}\n@book{{y, title={{Soil mechanics {b}}}, author={{Aa, B}}, year=2001}}"
        )
    };
    put(&c, truss, &bib, &two("1", "2"));
    let first = items(&c)
        .unwrap()
        .into_iter()
        .find(|i| i.title.ends_with('1'))
        .unwrap();
    put(&c, truss, &bib, &two("2", "1"));
    assert_eq!(item(&c, first.id).unwrap().title, "Soil mechanics 1");
    assert_eq!(titles(&c).len(), 4);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn two_books_with_one_title_stay_two() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("one-title");
    let bib = dir.join("references.bib");
    put(
        &c,
        truss,
        &bib,
        "@book{h, title={Structural Analysis}, author={Aa, R}, year={2015}, isbn={9780306406157}}\n@book{k, title={Structural Analysis}, author={Bb, A}, year={2015}, isbn={9781133943891}}",
    );
    assert_eq!(titles(&c).len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unlinked_reference_still_in_the_bib_comes_back_once() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("unlink");
    let bib = dir.join("references.bib");
    // no year: only the entry itself says it is the same work
    put(&c, truss, &bib, "@misc{r, title={Alpha beams}}");
    let id = items(&c).unwrap()[0].id;
    remove_use(&c, id, Owner::Assessment(truss)).unwrap();
    assert_eq!(card(&c, truss), []);
    // linked by hand meanwhile: the read takes that use over
    add_use(&c, id, Owner::Assessment(truss), None).unwrap();
    assert!(sync_project_bib(&c, truss, &bib).unwrap().changed);
    let from = Some("references.bib".to_owned());
    assert_eq!(card(&c, truss), [("Alpha beams".to_owned(), from, true)]);
    assert_eq!(titles(&c).len(), 1);

    assert!(!sync_project_bib(&c, truss, &bib).unwrap().changed);
    forget_bib_reads(&c, truss).unwrap();
    assert!(
        sync_project_bib(&c, truss, &bib).unwrap().changed,
        "Sync now"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_renamed_bib_takes_its_references_along() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("renamed");
    let (old, new) = (dir.join("references.bib"), dir.join("sources.bib"));
    let (r, s) = (
        "@article{r, title={Alpha beams}, year={2001}}",
        "@article{s, title={Beta slabs}, year={2002}}",
    );
    put(&c, truss, &old, &format!("{r}\n{s}"));
    std::fs::remove_file(&old).unwrap();
    assert_eq!(put(&c, truss, &new, r).removed, 1);
    let row = |t: &str, f: &str, on| (t.to_owned(), Some(f.to_owned()), on);
    assert_eq!(
        card(&c, truss),
        [
            row("Alpha beams", "sources.bib", true),
            row("Beta slabs", "references.bib", false)
        ]
    );

    // renamed again, with "Sync now" before the new name is read
    let newer = dir.join("works.bib");
    std::fs::rename(&new, &newer).unwrap();
    forget_bib_reads(&c, truss).unwrap();
    sync_project_bib(&c, truss, &newer).unwrap();
    assert_eq!(card(&c, truss)[0], row("Alpha beams", "works.bib", true));
    assert_eq!(card(&c, truss).len(), 2);
    // and emptied: the item can go, as no file has it
    let gone = items(&c).unwrap()[0].id;
    std::fs::rename(&newer, &new).unwrap();
    forget_bib_reads(&c, truss).unwrap();
    put(&c, truss, &new, "");
    c.execute_batch("SAVEPOINT s").unwrap();
    remove_item(&c, gone).unwrap();
    c.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
    put(&c, truss, &new, r);

    // a second .bib of the same project is read beside the first, and both stay
    put(
        &c,
        truss,
        &old,
        "@article{t, title={Gamma walls}, year={2003}}",
    );
    assert!(card(&c, truss).contains(&row("Alpha beams", "sources.bib", true)));
    assert!(card(&c, truss).contains(&row("Gamma walls", "references.bib", true)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_second_bib_in_the_project_never_goes_stale() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("second");
    let (old, new) = (dir.join("references.bib"), dir.join("sources.bib"));
    let (a, b) = (
        "@article{a, title={Alpha beams}, year={2001}}",
        "@article{b, title={Beta slabs}, year={2002}}",
    );
    let row = |t: &str, f: &str, on| (t.to_owned(), Some(f.to_owned()), on);
    put(&c, truss, &old, &format!("{a}\n{b}"));
    // the project moves to another .bib and the old one stays: a shared entry is listed once
    put(&c, truss, &new, a);
    assert_eq!(
        card(&c, truss),
        [
            row("Alpha beams", "sources.bib", true),
            row("Beta slabs", "references.bib", true)
        ]
    );
    assert!(!sync_project_bib(&c, truss, &new).unwrap().changed);

    // an entry deleted from the old file is noticed, and its item can go; a new one isn't added
    std::thread::sleep(std::time::Duration::from_millis(15));
    std::fs::write(&old, format!("{a}\n@misc{{z, title={{Zeta}}}}")).unwrap();
    let s = sync_project_bib(&c, truss, &new).unwrap();
    assert_eq!((s.added, s.matched, s.removed), (0, 1, 1));
    assert_eq!(
        card(&c, truss)[1],
        row("Beta slabs", "references.bib", false)
    );
    let beta = items(&c)
        .unwrap()
        .into_iter()
        .find(|i| i.title == "Beta slabs")
        .unwrap();
    remove_item(&c, beta.id).unwrap();
    assert_eq!(titles(&c), ["Alpha beams"]);

    // followed again, the old file is read in full
    let s = sync_project_bib(&c, truss, &old).unwrap();
    assert_eq!((s.added, s.matched, s.removed), (1, 1, 0));
    assert_eq!(
        card(&c, truss)[0],
        row("Alpha beams", "references.bib", true)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bib_renamed_and_corrected_keeps_its_items() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("renamed-corrected");
    let (old, new) = (dir.join("references.bib"), dir.join("sources.bib"));
    let entry = |t: &str| format!("@article{{r, title={{{t}}}, author={{Aa, B}}, year={{2001}}}}");
    put(&c, truss, &old, &entry("Alpha beems"));
    let id = items(&c).unwrap()[0].id;
    set_notes(&c, id, "", "mine").unwrap();
    std::fs::remove_file(&old).unwrap();
    let s = put(&c, truss, &new, &entry("Alpha beams"));
    assert_eq!((s.added, s.matched, s.removed), (0, 1, 0));
    let it = item(&c, id).unwrap();
    assert_eq!(
        (it.title.as_str(), it.notes.as_deref()),
        ("Alpha beams", Some("mine"))
    );
    assert_eq!(card(&c, truss).len(), 1);

    // renamed again, with the key given to another work: a new item
    std::fs::remove_file(&new).unwrap();
    let s = put(&c, truss, &old, &entry("Omega soils"));
    assert_eq!((s.added, s.matched, s.removed), (1, 0, 1));
    assert_eq!(item(&c, id).unwrap().title, "Alpha beams");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_bad_byte_in_a_bib_changes_no_other_entry() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("bad-byte");
    let bib = dir.join("references.bib");
    let good = "@article{g, title={Gödel – beams}, author={Müller, A}, year={2001}}\n@book{z, title={钢筋混凝土结构}}\n";
    put(&c, truss, &bib, good);
    let before = titles(&c);
    std::thread::sleep(std::time::Duration::from_millis(15));
    std::fs::write(&bib, [good.as_bytes(), b"% caf\xe9\n"].concat()).unwrap();
    let s = sync_project_bib(&c, truss, &bib).unwrap();
    assert_eq!((s.added, s.matched, s.removed), (0, 2, 0));
    assert_eq!(titles(&c), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_can_be_edited_by_hand_unless_a_bib_has_it() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let id = add_item(
        &c,
        &ItemInput {
            kind: "book".into(),
            title: "Beams".into(),
            url: Some("example.com/beams".into()),
            ..ItemInput::default()
        },
    )
    .unwrap();
    assert_eq!(
        item(&c, id).unwrap().url.as_deref(),
        Some("https://example.com/beams")
    );
    set_bibtex(
        &c,
        id,
        "@book{title = {Beams and slabs}, author = {G{\\\"o}del, K}, year = 1999}",
    )
    .unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(
        (it.title.as_str(), it.creators.as_deref(), it.year),
        ("Beams and slabs", Some("Gödel, K"), Some(1999))
    );
    assert!(it.bibtex.unwrap().starts_with("@book{godel1999, title"));
    for q in ["Gödel", "godel", "godel1999"] {
        assert_eq!(references(&c, Filter::All, q).unwrap().len(), 1, "{q}");
    }
    for bad in [
        "@book{x, title = {open",
        "@misc{a, title={A}} @misc{b, title={B}}",
    ] {
        assert!(set_bibtex(&c, id, bad).is_err());
    }
    let dir = temp("by-hand");
    let bib = dir.join("references.bib");
    add_reference_to_project(&c, id, truss, &bib).unwrap();
    assert!(
        set_bibtex(&c, id, "")
            .unwrap_err()
            .to_string()
            .contains("references.bib")
    );
    remove_use(&c, id, Owner::Assessment(truss)).unwrap();
    set_bibtex(&c, id, "").unwrap();
    assert_eq!(item(&c, id).unwrap().bibtex, None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_that_says_little_keeps_what_was_typed() {
    let c = db::open_in_memory().unwrap();
    let id = add_item(
        &c,
        &ItemInput {
            kind: "other".into(),
            title: "My typed title".into(),
            creators: Some("Typed, Author".into()),
            year: Some(2001),
            ..ItemInput::default()
        },
    )
    .unwrap();
    set_bibtex(&c, id, "@misc{k, url={https://example.com}}").unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(
        (it.title.as_str(), it.creators.as_deref(), it.year),
        ("My typed title", Some("Typed, Author"), Some(2001))
    );
    assert_eq!(it.url.as_deref(), Some("https://example.com"));
}

#[test]
fn a_form_left_open_never_puts_an_old_entry_back() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("left-open");
    let bib = dir.join("references.bib");
    put(&c, truss, &bib, "@misc{r, title={Alpha}, year=2001}");
    let id = items(&c).unwrap()[0].id;
    let was = item(&c, id).unwrap().bibtex.unwrap();
    let input = |title: &str| ItemInput {
        kind: "paper".into(),
        title: title.into(),
        notes: Some("typed".into()),
        ..ItemInput::default()
    };
    let opened = ItemInput {
        notes: None,
        ..input("Alpha")
    };
    // the .bib was read meanwhile
    put(&c, truss, &bib, "@misc{r, title={Alpha}, year=2002}");
    let followed = Some("references.bib".to_owned());
    let mine = "@misc{r, title={Mine}}";
    assert_eq!(
        save_item(&c, Some((id, &opened)), &input("Alpha"), &was, &was).unwrap(),
        (id, None)
    );
    assert_eq!(
        save_item(&c, Some((id, &opened)), &input("Alpha"), &was, mine).unwrap(),
        (id, followed)
    );
    let it = item(&c, id).unwrap();
    assert_eq!(it.notes.as_deref(), Some("typed"));
    assert!(it.bibtex.unwrap().contains("2002"));

    // no .bib has it any more, and it changed: only a change made in the form is written
    put(&c, truss, &bib, "");
    save_item(&c, Some((id, &opened)), &input("Alpha"), &was, &was).unwrap();
    assert!(item(&c, id).unwrap().bibtex.unwrap().contains("2002"));
    save_item(&c, Some((id, &opened)), &input("Alpha"), &was, mine).unwrap();
    assert_eq!(item(&c, id).unwrap().title, "Mine");

    // deleted meanwhile: added again with its entry, and the typed title wins over an unchanged one
    remove_item(&c, id).unwrap();
    let (again, _) = save_item(&c, None, &input("Typed"), &was, &was).unwrap();
    let it = item(&c, again).unwrap();
    assert_eq!((it.title.as_str(), it.bibtex), ("Typed", Some(was)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_item_whose_file_has_gone_can_still_be_edited() {
    let c = db::open_in_memory().unwrap();
    let dir = temp("gone").canonicalize().unwrap();
    let file = dir.join("week1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let mut input = ItemInput {
        kind: "slides".into(),
        title: "Week 1".into(),
        file: Some(file.clone()),
        ..ItemInput::default()
    };
    let id = add_item(&c, &input).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    input.title = "Week 1: loads".into();
    update_item(&c, id, &input).unwrap();
    let it = item(&c, id).unwrap();
    assert_eq!(
        (it.title.as_str(), it.file, it.file_missing),
        ("Week 1: loads", Some(file), true)
    );
    input.file = Some(dir.join("other.pdf"));
    assert!(
        update_item(&c, id, &input).is_err(),
        "another missing file is still refused"
    );
}

#[test]
fn typed_links_open_in_a_browser() {
    let url = |s: &str| with_scheme(s).unwrap_or_default();
    assert_eq!(url(" example.com/a "), "https://example.com/a");
    assert_eq!(url("http://example.com"), "http://example.com");
    assert_eq!(url("mailto:a@example.com"), "mailto:a@example.com");
    assert_eq!(url("doi:10.1000/x"), "https://doi.org/10.1000/x");
    assert_eq!(url("DOI: 10.1000/x"), "https://doi.org/10.1000/x");
    assert_eq!(
        url("ezproxy.example.edu/login?url=https://doi.org/10.1000/x"),
        "https://ezproxy.example.edu/login?url=https://doi.org/10.1000/x"
    );
    assert_eq!(with_scheme("  "), None);
}

#[test]
fn an_entry_two_computers_read_becomes_one_item() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let dir = temp("twins");
    let bib = dir.join("references.bib");
    let entry = "@misc{r, title={Alpha beams}, author={Ann Lee}, year=2001}";
    put(&c, truss, &bib, entry);
    // the other computer's own copy of it arrives with sync
    let twin = paste_twin(&c, truss, entry);
    let typed =
        "UPDATE library_items SET keywords = 'mine', url = 'https://example.org' WHERE id = ?1";
    c.execute(typed, [twin]).unwrap();
    assert_eq!(items(&c).unwrap().len(), 2);
    let read = put(&c, truss, &bib, &format!("{entry}\n"));
    assert_eq!(read.removed, 0);
    let left = items(&c).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].keywords, ["mine"]);
    assert_eq!(left[0].url.as_deref(), Some("https://example.org"));

    // what is written on either stays, on the older one, at the next look and with no other change
    let first = left[0].id;
    set_notes(&c, first, "", "First").unwrap();
    let twin_2 = paste_twin(&c, truss, entry);
    set_notes(&c, twin_2, "", "Mine").unwrap();
    assert!(sync_project_bib(&c, truss, &bib).unwrap().changed);
    let left = items(&c).unwrap();
    assert_eq!((left.len(), left[0].id), (1, first));
    let notes = left[0].notes.clone().unwrap();
    assert!(notes.contains("First") && notes.contains("Mine"));
    assert!(!sync_project_bib(&c, truss, &bib).unwrap().changed);

    // two that have a file each are kept
    let twin_3 = paste_twin(&c, truss, entry);
    c.execute(
        "UPDATE library_items SET file_path = '/x/' || id || '.pdf'",
        [],
    )
    .unwrap();
    assert!(!sync_project_bib(&c, truss, &bib).unwrap().changed);
    put(&c, truss, &bib, &format!("{entry}\n\n"));
    assert!(items(&c).unwrap().iter().any(|i| i.id == twin_3));
    std::fs::remove_dir_all(dir).unwrap();
}

fn paste_twin(c: &Connection, work: i64, entry: &str) -> i64 {
    let e = crate::bibtex::parse(entry).remove(0);
    let id = bib::save_entry(c, &e, None).unwrap();
    c.execute(
        "INSERT INTO library_uses (id, item_id, assessment_id, cite_key, bib_file, in_bib) \
         VALUES (?1, ?2, ?3, 'r', 'references.bib', 1)",
        params![db::new_id(), id, work],
    )
    .unwrap();
    id
}

/// The project's folder has arrived on this computer, its `.bib` not yet.
#[test]
fn a_bib_never_read_here_and_missing_marks_nothing() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let bib = temp("awaited").join("references.bib");
    let text = "@article{ref1, title={Alpha beams}, author={Aa, B}, year={2001}}";
    put(&c, truss, &bib, text);
    // as on another computer: the uses synced, the read stamps did not
    c.execute("DELETE FROM settings WHERE key LIKE 'bib_read.%'", [])
        .unwrap();
    std::fs::remove_file(&bib).unwrap();
    assert!(!sync_project_bib(&c, truss, &bib).unwrap().changed);
    assert!(card(&c, truss)[0].2, "still in the file");
    // once it has been read here, a file that goes missing is empty
    put(&c, truss, &bib, text);
    std::fs::remove_file(&bib).unwrap();
    assert_eq!(sync_project_bib(&c, truss, &bib).unwrap().removed, 1);
}
