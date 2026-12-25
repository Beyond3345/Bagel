use super::*;

// Ported from spectrum-references (bibtex/tests.rs and dedupe/tests.rs), invented entries.
const EXISTING_BIB: &str = r#"% my refs
@string{jt = "Journal of Tests"}
@Article{Smith2020,
  author = {Smith, Jane},
  title = {{Deep} Learning for \&-Things},
  journal = jt,
  year = 2020,
  doi = {10.9999/EXISTING}
}

@misc{Vaswani2017,
  title = "Attention Is {All} You Need",
  author = "Vaswani, Ashish",
  eprint = {1706.03762v5},
  archivePrefix = {arXiv},
  year = {2017}
}
@inproceedings{Lee2019, title={Schr{\"o}dinger's Widgets}, year={2019}, note={arXiv:1901.00001}}"#;

#[test]
fn parses_existing_bib_files() {
    let entries = parse(EXISTING_BIB);
    let keys: Vec<_> = entries.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["Smith2020", "Vaswani2017", "Lee2019"]);
    assert_eq!(entries[0].kind, "article");
    assert_eq!(entries[0].get("year"), "2020");
    assert_eq!(entries[0].get("journal"), "Journal of Tests");
    assert_eq!(entries[1].get("title"), "Attention Is {All} You Need");
    assert_eq!(entries[1].get("archiveprefix"), "arXiv");
    assert_eq!(entries[2].get("title"), "Schr{\\\"o}dinger's Widgets");
    assert!(
        entries[0].raw.starts_with("@Article{Smith2020,")
            && entries[0].raw.ends_with("EXISTING}\n}")
    );
    assert!(EXISTING_BIB.contains(&entries[2].raw));
}

#[test]
fn broken_text_is_passed_over() {
    for text in [
        "@article{x, title = {open",
        "email@example.com",
        "@ { }",
        "@comment{ x { y } }",
    ] {
        assert!(parse(text).is_empty(), "{text}");
    }
    let e = parse("@misc(k, a = \"b\" # {c})\n@comment{ x { y } }");
    assert_eq!((e[0].key.as_str(), e[0].get("a")), ("k", "bc"));
}

#[test]
fn identities_follow_spectrum() {
    let ids: Vec<Identity> = parse(EXISTING_BIB).iter().map(identity).collect();
    assert_eq!(ids[0].doi, "10.9999/existing");
    assert_eq!(ids[0].first_author, "smith");
    assert_eq!(ids[0].title, "deep learning for things");
    assert_eq!(ids[1].arxiv, "1706.03762");
    assert_eq!(ids[2].arxiv, "1901.00001");
    assert_eq!(ids[2].title, "schrodinger s widgets");
    let one = |bib: &str| identity(&parse(bib)[0]);
    assert_eq!(
        one("@misc{a, url = {https://doi.org/10.1234/ABC.def/full}}").doi,
        "10.1234/abc.def"
    );
    assert_eq!(
        one("@misc{a, doi = {10.48550/arXiv.2101.00001}}").arxiv,
        "2101.00001"
    );
    assert_eq!(
        one("@misc{a, url = {https://arxiv.org/abs/hep-th/9901001v2}}").arxiv,
        "hep-th/9901001"
    );
    assert_eq!(
        one("@misc{a, eprint = {2113.00001}}").arxiv,
        "",
        "no month 13"
    );
    assert_eq!(
        one("@book{a, isbn = {0-306-40615-2}}").isbn,
        "9780306406157"
    );
    assert_eq!(
        one("@article{a, isbn = {0-306-40615-2}}").isbn,
        "",
        "ISBN counts for books only"
    );
    assert_eq!(
        one("@book{a, isbn = {0-306-40615-3}}").isbn,
        "",
        "bad check digit"
    );
    assert_eq!(
        one("@misc{a, author = {Jane Q. Sample and Other, A}, date = {2021-03}}").first_author,
        "sample"
    );
    assert_eq!(one("@misc{a, date = {2021-03}}").year, "2021");
}

fn id(f: impl FnOnce(&mut Identity)) -> Identity {
    let mut i = Identity::default();
    f(&mut i);
    i
}

#[test]
fn finds_duplicates_by_doi_arxiv_id_or_title_and_year() {
    let index: Vec<Identity> = parse(EXISTING_BIB).iter().map(identity).collect();
    let keys = ["Smith2020", "Vaswani2017", "Lee2019"];
    let key = |i: Identity| index.iter().position(|e| same_work(e, &i)).map(|k| keys[k]);
    assert_eq!(
        key(id(|i| i.doi = "10.9999/existing".into())),
        Some("Smith2020")
    );
    assert_eq!(
        key(id(|i| i.arxiv = "1706.03762".into())),
        Some("Vaswani2017")
    );
    assert_eq!(key(id(|i| i.arxiv = "1901.00001".into())), Some("Lee2019"));
    let titled = |t: &str, y: &str| {
        id(|i| {
            i.title = normalise_title(t);
            i.year = y.into();
        })
    };
    assert_eq!(
        key(titled("Attention is all you need!", "2017")),
        Some("Vaswani2017")
    );
    assert_eq!(
        key(titled("Schrödinger’s widgets", "2019")),
        Some("Lee2019")
    );
    assert_eq!(key(titled("Attention is all you need", "2018")), None);
    assert_eq!(key(id(|i| i.doi = "10.9999/other".into())), None);

    let generic = identity(
        &parse(
            "@article{LeCun2015, author = {LeCun, Yann and Bengio, Yoshua}, title = {Deep learning}, year = {2015}, doi = {10.1038/nature14539}}",
        )[0],
    );
    let deep = |doi: &str, first: &str| {
        same_work(
            &generic,
            &Identity {
                doi: doi.into(),
                title: normalise_title("Deep Learning"),
                year: "2015".into(),
                first_author: first.into(),
                ..Identity::default()
            },
        )
    };
    assert!(!deep("10.4249/scholarpedia.32832", "schmidhuber"));
    assert!(!deep("10.4249/scholarpedia.32832", ""));
    assert!(deep("10.1101/preprint.1", "lecun"));
    // stricter than Spectrum: another first author is another work, with or without a DOI
    assert!(!deep("", "someone"));
    assert!(deep("", ""));
}

#[test]
fn title_and_year_are_not_enough_for_two_books() {
    let one = |bib: &str| identity(&parse(bib)[0]);
    let book = |author: &str, isbn: &str, year: &str| {
        one(&format!(
            "@book{{k, title={{Structural Analysis}}, author={{{author}}}, year={{{year}}}, isbn={{{isbn}}}}}"
        ))
    };
    let (first, second) = ("9780306406157", "9781133943891");
    let base = book("Sample, A", first, "2015");
    assert!(same_work(&base, &book("Sample, Alex", "", "2015")));
    assert!(!same_work(&base, &book("Sample, A", second, "2015")));
    assert!(!same_work(&base, &book("Other, B", "", "2015")));
    // no year on either side proves nothing, unless a DOI or ISBN says more
    let undated = one("@misc{a, title = {Introduction}}");
    assert!(!same_work(&undated, &undated));
    assert!(same_work(
        &book("Sample, A", first, ""),
        &book("Sample, A", "", "")
    ));
}

#[test]
fn a_key_is_reused_or_its_entry_corrected() {
    let work = |title: &str, author: &str, doi: &str| {
        identity(
            &parse(&format!(
                "@article{{k, title={{{title}}}, author={{{author}}}, doi={{{doi}}}}}"
            ))[0],
        )
    };
    let old = work("Steal beam design", "Hibeler, R", "10.1000/one");
    for same in [
        work("Steel beam design", "Hibbeler, R", ""),
        work("Steal beam design: a guide for practice", "Hibeler, R", ""),
        work("Steal beam design", "Hibeler, R", "10.1000/two"),
        work("Another title", "Other, B", "10.1000/one"),
        work("Steal beam design", "Sample, A and Hibeler, R", ""),
    ] {
        assert!(!key_reused(&old, &same), "{same:?}");
    }
    for other in [
        work("Omega soils", "Sample, A", ""),
        work("Omega soils", "Hibeler, R", ""),
        work("Steel beam design", "Hibeler, R", "10.1000/two"),
    ] {
        assert!(key_reused(&old, &other), "{other:?}");
    }
    let dated = |title: &str, author: &str, year: &str| {
        identity(
            &parse(&format!(
                "@book{{k, title={{{title}}}, author={{{author}}}, year={{{year}}}}}"
            ))[0],
        )
    };
    let reused = |a: (&str, &str, &str), b: (&str, &str, &str)| {
        key_reused(&dated(a.0, a.1, a.2), &dated(b.0, b.1, b.2))
    };
    let (statics, dynamics) = (
        "Engineering Mechanics: Statics",
        "Engineering Mechanics: Dynamics",
    );
    let a = "Sample, A";
    assert!(reused((statics, a, "2015"), (dynamics, a, "2016")));
    assert!(reused((statics, a, "2015"), (dynamics, a, "2015")));
    assert!(!reused(
        (statics, a, "2015"),
        ("Enginering Mechanics: Statics", a, "2016")
    ));
    assert!(reused(("Soils 1", a, "2015"), ("Soils 2", a, "2015")));
    let longer = "Concrete bridges in cold regions";
    assert!(reused(("Concrete", a, "2015"), (longer, a, "2021")));
    assert!(!reused(("Concrete", a, "2015"), (longer, a, "2015")));
    // one title, two authors: the year tells a corrected name from another book
    let fluid = "Fluid Mechanics";
    assert!(reused(
        (fluid, "White, A", "2015"),
        (fluid, "Munson, B", "1998")
    ));
    assert!(!reused(
        (fluid, "White, A", "2015"),
        (fluid, "Munson, B", "2015")
    ));
    assert!(!reused(
        (fluid, "White, A", "2015"),
        (fluid, "Whyte, A", "2016")
    ));
    assert!(reused(("量子力学", "", ""), ("量子化学", "", "")));
    assert!(key_reused(
        &work("结构分析", "", ""),
        &work("土力学", "", "")
    ));
}

#[test]
fn tex_reads_as_people_write_it() {
    for (tex, text) in [
        ("G{\\\"o}del and Erd{\\H{o}}s", "Gödel and Erdős"),
        (
            "Fran\\c{c}ois \\v Capek, \\'{\\i}, \\'{\\^e}",
            "François Čapek, í, ế",
        ),
        ("Stra\\ss e {\\O}rsted \\'{} x", "Straße Ørsted x"),
        (
            "The $\\alpha$ phase at 10\\,kV \\& 5\\% \\emph{only}",
            "The α phase at 10 kV & 5% only",
        ),
        ("Go\u{308}del", "Gödel"),
    ] {
        assert_eq!(latex_to_text(tex), text);
    }
    for same in ["G{\\\"o}del", "Go\u{308}del", "Gödel", "GODEL"] {
        assert_eq!(normalise_title(same), "godel");
    }
    assert_eq!(normalise_title("Łódź, Øre & が"), "lodz ore が");
}

#[test]
fn string_names_are_written_out_in_the_stored_entry() {
    let e = parse(
        "@string{jt = \"J. \"}\n@string(odd = \"a } b\")\n\
         @article{a, journal = jt # {Tests}, month = jan, note = odd, year = 2020}",
    );
    assert_eq!(e[0].get("journal"), "J. Tests");
    assert_eq!(
        e[0].raw,
        "@article{a, journal = {J. } # {Tests}, month = jan, note = odd, year = 2020}"
    );
    assert_eq!(parse(&e[0].raw)[0].get("journal"), "J. Tests");
}

#[test]
fn a_pasted_entry_without_a_key_gets_one() {
    let text = "@book{, author = {Sample, Alex}, title = {Beams}, year = 2017}\n\
                @book{title = {Beams II}, author={Sample, Alex}, year = 2017}\n\
                @misc{title={结构}}\n@misc{}\n@misc{keep, title = {K}}";
    let keys = |e: &[Entry]| e.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
    let made = parse_typed(text, &["Sample2017".into()]);
    assert_eq!(keys(&made), ["sample2017-2", "sample2017-3", "ref", "keep"]);
    // each reads back with its key and fields
    for e in &made {
        assert_eq!(parse(&e.raw), std::slice::from_ref(e));
    }
    assert_eq!(
        keys(&parse(text)),
        ["keep"],
        "a file's keyless entry can't be cited"
    );
    // whatever its first field is
    for first in [
        "note = {n}",
        "publisher={P}",
        "isbn = \"1\"",
        "\n  abstract={a, b}",
        "volume=3",
        "series=\"S, T\"",
        "month = jan",
        "note= {n}",
    ] {
        let made = parse_typed(&format!("@book{{{first}, title={{Beta}}, year=2001}}"), &[]);
        assert_eq!(keys(&made), ["beta2001"], "{first}");
        assert_eq!(parse(&made[0].raw), made, "{first}");
    }
    // a key with a = in it is still a key
    assert_eq!(
        keys(&parse("@misc{x=1, title={X}}\n@misc{y=, title={Y}}")),
        ["x=1", "y="]
    );
}

#[test]
fn detects_whether_a_source_loads_the_bib() {
    let t = |src: &str, bib: &str| loads_bib(&[src.to_owned()], bib);
    assert!(t("\\bibliography{refs, references}", "references.bib"));
    assert!(t(
        "\\addbibresource[location=local]{bib/references.bib}",
        "references.bib"
    ));
    assert!(!t("% \\bibliography{references}", "references.bib"));
    assert!(!t("\\bibliographystyle{references}", "references.bib"));
    assert!(!t("\\bibliography{other}", "refs/references.bib"));
    assert!(t(
        "#bibliography(\"refs/references.bib\")",
        "references.bib"
    ));
    assert!(t(
        "#bibliography((\"a.bib\", \"references.bib\"), style: \"apa\")",
        "references.bib"
    ));
    assert!(!t("// #bibliography(\"references.bib\")", "references.bib"));
    assert!(t(
        "---\ntitle: T\nbibliography: references.bib\n---\n",
        "references.bib"
    ));
    assert!(t(
        "---\nbibliography:\n  - a.bib\n  - \"refs/references.bib\"\n---\n",
        "references.bib"
    ));
    assert!(!t("---\nbibliography: a.bib\n---\n", "references.bib"));
}

#[test]
fn picks_the_target_bib() {
    let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        pick_bib(&v(&["a.bib", "references.bib"]), &[], false),
        "references.bib"
    );
    assert_eq!(
        pick_bib(&v(&["sub/z.bib", "b.bib", "a.tex"]), &[], false),
        "b.bib"
    );
    assert_eq!(pick_bib(&v(&["main.tex"]), &[], false), "references.bib");
    assert_eq!(pick_bib(&v(&["main.typ"]), &[], true), "refs.bib");
    assert_eq!(pick_bib(&v(&["main.typ", "a.bib"]), &[], true), "a.bib");
    assert_eq!(
        pick_bib(
            &v(&["references.bib", "a.bib", "chapters/thesis.bib"]),
            &v(&["\\bibliography{chapters/thesis}"]),
            false
        ),
        "chapters/thesis.bib"
    );
    assert_eq!(
        pick_bib(
            &v(&["a.bib", "references.bib"]),
            &v(&["% \\bibliography{a}"]),
            false
        ),
        "references.bib"
    );
}

#[test]
fn choose_and_append_keep_every_byte() {
    let dir = std::env::temp_dir().join(format!("bagel-bib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bib")).unwrap();
    std::fs::write(dir.join("main.tex"), "\\addbibresource{bib/sources.bib}").unwrap();
    std::fs::write(dir.join("references.bib"), "").unwrap();
    std::fs::write(dir.join("bib/sources.bib"), "@misc{a, title={A}}").unwrap();
    let bib = choose_bib(&dir);
    assert_eq!(bib, dir.join("bib/sources.bib"));
    append(&bib, "@misc{b,\n  title = {B},\n}").unwrap();
    assert_eq!(
        std::fs::read_to_string(&bib).unwrap(),
        "@misc{a, title={A}}\n\n@misc{b,\n  title = {B},\n}\n"
    );
    let crlf = dir.join("crlf.bib");
    std::fs::write(&crlf, "@misc{a, title={A}}\r\n").unwrap();
    append(&crlf, "@misc{b,\n  title = {B}}").unwrap();
    assert_eq!(
        std::fs::read_to_string(&crlf).unwrap(),
        "@misc{a, title={A}}\r\n\r\n@misc{b,\r\n  title = {B}}\r\n"
    );
    let new = dir.join("new/refs.bib");
    append(&new, "@misc{c, title={C}}").unwrap();
    assert_eq!(
        std::fs::read_to_string(&new).unwrap(),
        "@misc{c, title={C}}\n"
    );
    // Latin-1 and UTF-16 are read, but never added to
    let latin = dir.join("latin.bib");
    let bytes = b"@misc{a, title={Caf\xe9}}";
    std::fs::write(&latin, bytes).unwrap();
    assert_eq!(parse(&read(&latin).unwrap())[0].get("title"), "Café");
    let refused = append(&latin, "@misc{b, title={B}}").unwrap_err();
    assert!(refused.to_string().contains("isn't saved as UTF-8"));
    assert_eq!(std::fs::read(&latin).unwrap(), bytes);
    // one bad byte leaves the other letters alone
    let mixed = [
        "@misc{a, title={Gödel 钢筋}}\n% caf".as_bytes(),
        b"\xe9\n@misc{b, title={B\xe9ton \xe9}}",
    ];
    std::fs::write(&latin, mixed.concat()).unwrap();
    let both = parse(&read(&latin).unwrap());
    assert_eq!(
        [both[0].get("title"), both[1].get("title")],
        ["Gödel 钢筋", "Béton é"]
    );
    let wide: Vec<u8> = "\u{feff}@misc{a, title={Café}}"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&latin, wide).unwrap();
    assert_eq!(parse(&read(&latin).unwrap())[0].get("title"), "Café");
    std::fs::remove_dir_all(&dir).unwrap();
}
