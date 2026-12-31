//! Which `.bib` files a project's document loads, and adding to one.

use super::*;

#[test]
fn reads_which_bib_a_source_names() {
    let t = |file: &str, src: &str| target::Doc::new(file, "", src).named;
    assert_eq!(
        t("a.tex", "\\bibliography{refs,references}"),
        ["refs", "references"]
    );
    assert_eq!(
        t(
            "a.tex",
            "\\addbibresource[location=local]{bib/references.bib}"
        ),
        ["bib/references.bib"]
    );
    let none: [&str; 0] = [];
    assert_eq!(t("a.tex", "% \\bibliography{references}"), none);
    assert_eq!(t("a.tex", "\\bibliographystyle{references}"), none);
    assert_eq!(
        t(
            "a.typ",
            "#bibliography((\"a.bib\", \"b.bib\"), style: \"apa\")"
        ),
        ["a.bib", "b.bib"]
    );
    // given to a template, beside an address, between comments
    assert_eq!(
        t(
            "a.typ",
            "/* bibliography(\"old.bib\") */ #link(\"https://example.org\") #show: paper.with(\n  bibliography: bibliography(\"r.bib\"))"
        ),
        ["r.bib"]
    );
    assert_eq!(t("a.typ", "// #bibliography(\"references.bib\")"), none);
    assert_eq!(t("a.typ", "#let my-bibliography(\"x.bib\")"), none);
    assert_eq!(
        t("a.md", "---\ntitle: T\nbibliography: references.bib\n---\n"),
        ["references.bib"]
    );
    assert_eq!(
        t(
            "a.md",
            "---\nbibliography:\n  - a.bib\n  - \"refs/references.bib\"\n---\n"
        ),
        ["a.bib", "refs/references.bib"]
    );
}

#[test]
fn picks_the_bibs_the_document_loads() {
    let pick = |files: &[&str], src: &str, typst| {
        let files: Vec<String> = files.iter().map(|s| (*s).to_owned()).collect();
        let name = if typst { "main.typ" } else { "main.tex" };
        target::pick_bibs(&files, &[target::Doc::new(name, "", src)], typst)
    };
    assert_eq!(
        pick(&["a.bib", "references.bib"], "", false),
        ["references.bib"]
    );
    assert_eq!(pick(&["sub/z.bib", "b.bib", "a.tex"], "", false), ["b.bib"]);
    assert_eq!(pick(&["main.tex"], "", false), ["references.bib"]);
    assert_eq!(pick(&["main.typ"], "", true), ["refs.bib"]);
    assert_eq!(pick(&["main.typ", "a.bib"], "", true), ["a.bib"]);
    let two = ["references.bib", "chapters/references.bib", "thesis.bib"];
    for (src, typst) in [
        ("\\bibliography{chapters/references}", false),
        ("\\addbibresource{./chapters/references.bib}", false),
        ("#bibliography(\"/chapters/references.bib\")", true),
    ] {
        assert_eq!(pick(&two, src, typst), ["chapters/references.bib"], "{src}");
    }
    assert_eq!(
        pick(
            &two,
            "\\bibliography{thesis, references,not-there}% \\bibliography{x}",
            false
        ),
        ["references.bib", "thesis.bib"]
    );
    // one of that name somewhere is the one; of two it can't be told
    assert_eq!(
        pick(&["a/x.bib", "b.bib"], "\\bibliography{x}", false),
        ["a/x.bib"]
    );
    assert_eq!(
        pick(&["a/x.bib", "b/x.bib", "z.bib"], "\\bibliography{x}", false),
        ["z.bib"]
    );
}

#[test]
fn only_the_main_document_and_its_parts_say_which_bibs() {
    let dir = std::env::temp_dir().join(format!("bagel-main-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let put = |f: &str, text: &str| {
        let f = dir.join(f);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, text).unwrap();
    };
    put(
        ".spectrum/project.json",
        r#"{"id":"x","mainFile":"src/main.tex"}"#,
    );
    put("src/main.tex", "\\input{parts/one}\\input{main}");
    put("src/parts/one.tex", "\\addbibresource{sources.bib}");
    put("draft.tex", "\\bibliography{old}");
    for f in ["old.bib", "src/sources.bib", "references.bib"] {
        put(f, "");
    }
    assert_eq!(project_bibs(&dir), [dir.join("src/sources.bib")]);
    // without a main document every one counts
    std::fs::remove_dir_all(dir.join(".spectrum")).unwrap();
    assert_eq!(
        project_bibs(&dir),
        [dir.join("old.bib"), dir.join("src/sources.bib")]
    );
    // a link to a file elsewhere, and a folder where programs build
    #[cfg(unix)]
    {
        std::fs::remove_file(dir.join("old.bib")).unwrap();
        put("build/refs.bib", "");
        std::os::unix::fs::symlink(dir.join("build/refs.bib"), dir.join("old.bib")).unwrap();
        assert!(project_bibs(&dir).contains(&dir.join("old.bib")));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn choose_and_append_keep_every_byte() {
    let dir = std::env::temp_dir().join(format!("bagel-bib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bib")).unwrap();
    std::fs::write(dir.join("main.tex"), "\\addbibresource{bib/sources.bib}").unwrap();
    std::fs::write(dir.join("references.bib"), "").unwrap();
    std::fs::write(dir.join("bib/sources.bib"), "@misc{a, title={A}}").unwrap();
    let bib = project_bibs(&dir).remove(0);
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
