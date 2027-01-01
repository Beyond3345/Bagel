//! The ways people lay out a CV, as text and as Word files. Everybody in it is invented.

use super::tests::docx;
use super::*;
use crate::cv::{entries, sections, skills, update_entry};
use crate::db;

/// Each section as `Title: record | record`, a record as `title [starts/ends] (line; line)`.
fn read(text: &str) -> Vec<String> {
    show(&parse_text(text))
}

fn show(parsed: &[Imported]) -> Vec<String> {
    let record = |r: &ImportedRecord| {
        let ends = r.ends.as_deref().unwrap_or_default();
        let dates = r.starts.as_ref().map(|s| format!(" [{s}/{ends}]"));
        let lines = (!r.lines.is_empty()).then(|| format!(" ({})", r.lines.join("; ")));
        [Some(r.title.clone()), dates, lines]
            .into_iter()
            .flatten()
            .collect::<String>()
    };
    parsed
        .iter()
        .map(|s| {
            let records: Vec<String> = s.records.iter().map(record).collect();
            format!("{}: {}", s.title, records.join(" | "))
        })
        .collect()
}

fn word(body: &str, styles: &str) -> Vec<String> {
    let xml = format!("<w:document><w:body>{body}</w:body></w:document>");
    read(&docx::read(&docx(&xml, styles)).unwrap())
}

fn p(text: &str) -> String {
    format!("<w:p>{}</w:p>", r(text))
}

fn r(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn styled(style: &str, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>{}</w:p>"#,
        r(text)
    )
}

fn item(depth: usize, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{depth}"/><w:numId w:val="1"/></w:numPr></w:pPr>{}</w:p>"#,
        r(text)
    )
}

const TWO_JOBS: &str = "Experience: Tutor, HKU [2025-09/present] (Taught) | \
                        Intern, Lam Ltd [2025-06/2025-08] (Surveyed)";

#[test]
fn dates_before_after_and_beside_a_title() {
    for text in [
        // above the title, with bullets and without
        "# Experience\nSep 2025 – Present\nTutor, HKU\n- Taught\nJun 2025 – Aug 2025\nIntern, Lam Ltd\n- Surveyed",
        // title, place and dates on lines of their own
        "# Experience\nTutor\nHKU\nSep 2025 – Present\n- Taught\n\nIntern\nLam Ltd\nJun 2025 – Aug 2025\n- Surveyed",
        // the dates beside the place, or beside the title
        "# Experience\nTutor\nHKU | Sep 2025 – Present\n- Taught\nIntern\nLam Ltd | Jun 2025 – Aug 2025\n- Surveyed",
        "# Experience\nTutor\tSep 2025 – Present\nHKU\n- Taught\nIntern\tJun 2025 – Aug 2025\nLam Ltd\n- Surveyed",
        // at the start of the line, and in its middle
        "# Experience\nSep 2025 – Present  Tutor, HKU\n- Taught\nJun 2025 – Aug 2025 Intern, Lam Ltd\n- Surveyed",
        "# Experience\nTutor, Sep 2025 – Present, HKU\n- Taught\nIntern, Jun 2025 – Aug 2025, Lam Ltd\n- Surveyed",
    ] {
        assert_eq!(read(text), [TWO_JOBS], "{text}");
    }
    assert_eq!(
        read(
            "# Work\nSep 2025 – Present\nTutor\nJun 2025 – Aug 2025\nIntern\nJan 2024 – May 2024\nHelper"
        ),
        ["Work: Tutor [2025-09/present] | Intern [2025-06/2025-08] | Helper [2024-01/2024-05]"]
    );
    // a job without bullets has the layout of the others in its section
    assert_eq!(
        read(
            "# Education\nBEng\tSep 2024 – Present\nHKU\n- Year 2\nDiploma\tSep 2018 – Jul 2024\nNorth College"
        ),
        [
            "Education: BEng, HKU [2024-09/present] (Year 2) | Diploma, North College [2018-09/2024-07]"
        ]
    );
    // where a job is one line, a line without dates above it is not its title
    assert_eq!(
        read("# Work\nTutor, May 2024\n- Taught\nReference: Dr Wong\nClerk, Jun 2024\n- Filed"),
        ["Work: Tutor [2024-05/] (Taught) | Reference: Dr Wong | Clerk [2024-06/] (Filed)"]
    );
    // dates that are nobody's are kept, and are no record
    assert_eq!(
        read("# Work\nTutor, May 2024\n- Taught\nJun 2025 – Aug 2025"),
        ["Work: Tutor [2024-05/] (Taught; 2025-06 – 2025-08)"]
    );
}

#[test]
fn headings_people_write() {
    for heading in [
        "Work Experience",
        "WORK EXPERIENCE",
        "Work Experience:",
        "**Work Experience**",
        "1. Work Experience",
        "【Work Experience】",
        "Work Experience\n----------",
        "Work Experience\n──────────",
        "## Work Experience ##",
    ] {
        let found = read(&format!(
            "Chan Tai Man\n{heading}\nTutor, May 2025\n- Taught"
        ));
        assert_eq!(found.len(), 2, "{heading}: {found:?}");
        assert_eq!(
            found[1].to_lowercase(),
            "work experience: tutor [2025-05/] (taught)"
        );
    }
    assert_eq!(
        read("一、學歷\n土木工程學士　2024年9月至今\n二、技能\nPython"),
        ["學歷: 土木工程學士 [2024-09/present]", "技能: Python"]
    );
    // under skills, a skill that is also a heading's word stays one
    assert_eq!(
        read("Skills\nLeadership\nWelding\nLeadership\nChair, Sep 2025 – Present"),
        [
            "Skills: Leadership | Welding",
            "Leadership: Chair [2025-09/present]"
        ]
    );
}

#[test]
fn names_in_capitals_and_headings_below_headings() {
    assert_eq!(
        read("# Experience\nHKU\nTutor, May 2025\n- Taught\nIBM\n- Coded\n# Awards\nPrize"),
        [
            "Experience: HKU, Tutor [2025-05/] (Taught) | IBM (Coded)",
            "Awards: Prize"
        ]
    );
    assert_eq!(
        read("EXPERIENCE\nABC LIMITED\nTutor, May 2025\n- Taught"),
        ["EXPERIENCE: ABC LIMITED, Tutor [2025-05/] (Taught)"]
    );
    assert_eq!(
        read(
            "# Chan Tai Man\n## Experience\n### Tutor, HKU\n*Sep 2025 – Present*\n- Taught\n### Intern | Jun 2025\nI surveyed two long slopes.\n## Awards\n### Prize"
        ),
        [
            "Imported: Chan Tai Man",
            "Experience: Tutor, HKU [2025-09/present] (Taught) | Intern [2025-06/] (I surveyed two long slopes.)",
            "Awards: Prize",
        ]
    );
}

#[test]
fn lines_across_the_page_wrapped_bullets_and_page_numbers() {
    // a rule is an underline only right under its line, and never of a job
    assert_eq!(
        read("# Awards\nDean's list\n\n---\n\n# Work\nTutor, May 2025\n---\nClerk, Jun 2024"),
        [
            "Awards: Dean's list",
            "Work: Tutor [2025-05/] | Clerk [2024-06/]"
        ]
    );
    assert_eq!(
        read(
            "Experience\nTutor, May 2025\n- Taught maths to\n  twelve pupils\n- 教導\n  數學\n\nClerk, Jun 2024"
        ),
        [
            "Experience: Tutor [2025-05/] (Taught maths to twelve pupils; 教導數學) | Clerk [2024-06/]"
        ]
    );
    for page in [
        "Page 1 of 2",
        "2 / 3",
        "- 2 of 3 -",
        "Curriculum Vitae - Chan Tai Man - 2",
        "Chan Tai Man 2",
    ] {
        assert_eq!(
            read(&format!(
                "Chan Tai Man\nExperience\nTutor, May 2025\n- a\n{page}\n- b"
            )),
            [
                "Imported: Chan Tai Man",
                "Experience: Tutor [2025-05/] (a; b)"
            ],
            "{page}"
        );
    }
    assert_eq!(
        read("Awards\nPrize 1\nPrize 2"),
        ["Awards: Prize 1 | Prize 2"]
    );
    assert_eq!(
        read("# Work\rTutor, May 2025\r- Taught"),
        ["Work: Tutor [2025-05/] (Taught)"]
    );
    assert_eq!(
        read("# Work\n| Role | Place |\n|---|---|\n| Tutor | HKU | May 2025 |"),
        ["Work: Role, Place | Tutor, HKU [2025-05/]"]
    );
}

#[test]
fn a_very_long_line_is_read_at_once() {
    let started = std::time::Instant::now();
    assert_eq!(parse_text(&"Sep 2025 – word, ".repeat(4000)).len(), 1);
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn marks_of_lists() {
    for mark in [
        "●",
        "■ ",
        "➢ ",
        "✓ ",
        "◦ ",
        "– ",
        "— ",
        "\u{f0b7} ",
        "o\t",
        "-\t",
        "(1) ",
        "1.\t",
    ] {
        assert_eq!(
            read(&format!("# Work\nTutor\n{mark}Taught\n{mark}Marked")),
            ["Work: Tutor (Taught; Marked)"],
            "{mark:?}"
        );
    }
    // jobs and their lines as bullets of two levels
    assert_eq!(
        read("# Work\n- Tutor, May 2025\n  - Taught\n- Clerk\n  - Filed"),
        ["Work: Tutor [2025-05/] (Taught) | Clerk (Filed)"]
    );
    assert_eq!(
        read("# Work\n**Tutor**, *HKU*, May 2025\n- 5 * 3 * 2 snake_case"),
        ["Work: Tutor, HKU [2025-05/] (5 * 3 * 2 snake_case)"]
    );
    assert_eq!(
        read("# Work\n_Tutor_, May 2025\n- See https://example.com/_a_/b"),
        ["Work: Tutor [2025-05/] (See https://example.com/_a_/b)"]
    );
}

#[test]
fn markdown_links_become_the_records_own() {
    let text = "# Projects\n## [Truss solver](https://example.com/truss)\n- Wrote the [manual](https://example.com/m) alone\n- [Code](https://example.com/c) | [Demo](https://example.com/d)\n- Used [brackets] (and these)";
    let r = &parse_text(text)[0].records[0];
    assert_eq!(r.title, "Truss solver");
    assert_eq!(
        r.lines,
        ["Wrote the manual alone", "Used [brackets] (and these)"]
    );
    let links: Vec<_> = r
        .links
        .iter()
        .map(|l| (&*l.label, l.url.rsplit('/').next().unwrap()))
        .collect();
    assert_eq!(
        links,
        [
            ("Truss solver", "truss"),
            ("manual", "m"),
            ("Code", "c"),
            ("Demo", "d")
        ]
    );
}

#[test]
fn word_tables_and_boxes() {
    let row = |cells: &[String]| {
        let cells = cells.join("</w:tc><w:tc>");
        format!("<w:tr><w:tc>{cells}</w:tc></w:tr>")
    };
    let heading = styled("Heading1", "Experience");
    let when = ["Sep 2025 – Present", "Jun 2025 – Aug 2025"];
    let right = [
        row(&[p("Tutor, HKU") + &item(0, "Taught"), p(when[0])]),
        row(&[p("Intern, Lam Ltd") + &item(0, "Surveyed"), p(when[1])]),
    ];
    let left = [
        row(&[p(when[0]), p("Tutor") + &p("HKU") + &item(0, "Taught")]),
        row(&[
            p(when[1]),
            p("Intern") + &p("Lam Ltd") + &item(0, "Surveyed"),
        ]),
    ];
    let cells = [
        row(&[p("Tutor"), p("HKU"), p(when[0])]) + &row(&[item(0, "Taught")]),
        row(&[p("Intern"), p("Lam Ltd"), p(when[1])]) + &row(&[item(0, "Surveyed")]),
    ];
    for rows in [right, left, cells] {
        let body = format!("{heading}<w:tbl>{}</w:tbl>", rows.concat());
        assert_eq!(word(&body, ""), [TWO_JOBS]);
    }
    // a page in two columns stays as it is
    let columns = row(&[
        p("Skills") + &p("CAD"),
        heading.clone() + &p("Tutor, May 2025") + &item(0, "Taught"),
    ]);
    assert_eq!(
        word(&columns, ""),
        ["Skills: CAD", "Experience: Tutor [2025-05/] (Taught)"]
    );

    let boxed = |inner: &str| {
        format!(
            "<w:p><w:r><w:txbxContent>{inner}</w:txbxContent></w:r>{}</w:p>",
            r("Clerk, May 2024")
        )
    };
    let skills = boxed(&(p("SKILLS") + &p("CAD")));
    assert_eq!(
        word(
            &(heading + &p("Tutor, May 2025") + &skills + &p("Helper, May 2023")),
            ""
        ),
        [
            "Experience: Tutor [2025-05/] | Clerk [2024-05/] | Helper [2023-05/]",
            "SKILLS: CAD",
        ]
    );
}

#[test]
fn word_styles_breaks_and_what_is_not_printed() {
    let styles = r#"<w:styles>
      <w:style w:styleId="Dot"><w:name w:val="CV bullet"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>
      <w:style w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:pPr><w:numPr><w:ilvl w:val="1"/></w:numPr></w:pPr></w:style>
      <w:style w:styleId="H2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
    </w:styles>"#;
    let heading = styled("Heading1", "Experience");
    let body = heading.clone()
        + &styled("Subtitle", "Tutor, May 2025")
        + &styled("Dot", "Taught")
        + &styled("Subtitle", "Clerk")
        + &styled("H2", "Intern")
        + &p("Jun 2024")
        + &item(0, "Surveyed");
    assert_eq!(
        word(&body, styles),
        ["Experience: Tutor [2025-05/] (Taught) | Clerk | Intern [2024-06/] (Surveyed)"]
    );
    let levels =
        heading.clone() + &item(0, "Tutor, May 2025") + &item(1, "Taught") + &item(0, "Clerk");
    assert_eq!(
        word(&levels, ""),
        ["Experience: Tutor [2025-05/] (Taught) | Clerk"]
    );

    // Shift+Enter
    let br = "<w:r><w:br/></w:r>";
    let broken = format!(
        "{heading}<w:p>{}{br}{}{br}{}{br}{}</w:p>{}<w:p>{}{br}{}</w:p>",
        r("Tutor, HKU"),
        r("May 2025"),
        r("• Taught"),
        r("• Marked"),
        styled("Heading1", "Skills"),
        r("CAD"),
        r("Python"),
    );
    assert_eq!(
        word(&broken, ""),
        [
            "Experience: Tutor, HKU [2025-05/] (Taught; Marked)",
            "Skills: CAD | Python"
        ]
    );

    let symbol = |code: &str, rest: &str| {
        format!(r#"<w:p><w:r><w:sym w:font="Wingdings" w:char="{code}"/></w:r>{rest}</w:p>"#)
    };
    let unprinted = [
        format!("<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>a note</w:t></w:r></w:p>{heading}"),
        format!(
            r#"<w:p><w:moveFrom w:id="1">{}</w:moveFrom></w:p>"#,
            r("Tutor, May 2025")
        ),
        format!(
            "<w:sdt><w:sdtPr><w:showingPlcHdr/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>",
            p("[Type here]")
        ),
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Normal"/><w:pPrChange w:id="2"><w:pPr><w:pStyle w:val="Heading1"/><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:pPrChange></w:pPr>{}<w:r><w:ptab w:alignment="right"/></w:r>{}</w:p>"#,
            r("Tutor"),
            r("May 2025")
        ),
        symbol("F0A7", &format!("<w:r><w:tab/></w:r>{}", r("Taught"))),
        symbol("F028", &r(" 5555 0000")),
    ];
    assert_eq!(
        word(&unprinted.concat(), ""),
        ["Experience: Tutor [2025-05/] (Taught) | 5555 0000"]
    );
}

#[test]
fn an_import_keeps_the_files_order() {
    let c = db::open_in_memory().unwrap();
    add_imported(
        &c,
        &parse_text("# Awards\nFirst\nSecond\nThird\nA, May 2025\nB, May 2025"),
        false,
    )
    .unwrap();
    let id = sections(&c).unwrap()[0].id;
    let titles: Vec<String> = entries(&c, id)
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(titles, ["A", "B", "First", "Second", "Third"]);
}

#[test]
fn a_changed_record_is_known_again() {
    use There::{Changed, No, Same};
    let c = db::open_in_memory().unwrap();
    let file = "# Work\nTutor, HKU, May 2025\n- Taught\n\nHelper\n- a\n\nHelper\n- b\n# Skills\nEnglish: IELTS 7";
    add_imported(&c, &parse_text(file), false).unwrap();
    // the place goes into its own field
    let id = sections(&c).unwrap()[0].id;
    let tutor = entries(&c, id).unwrap().remove(0);
    let tidied = EntryInput {
        title: "Tutor".into(),
        place: Some("HKU".into()),
        starts: tutor.starts,
        bullets: tutor.bullets,
        ..EntryInput::default()
    };
    update_entry(&c, tutor.id, &tidied).unwrap();
    let there = |text: &str| already_there(&c, &parse_text(text)).unwrap();
    assert_eq!(there(file), [vec![Same, Same, Same], vec![Same]]);
    let changed = file
        .replace("Taught", "Taught maths")
        .replace("IELTS 7", "IELTS 8");
    assert_eq!(there(&changed), [vec![Changed, Same, Same], vec![Changed]]);
    // another job of the same title is a new one
    let more = file.replace("# Skills", "\nHelper\n- c\n# Skills");
    assert_eq!(there(&more), [vec![Same, Same, Same, No], vec![Same]]);
    // one that differs can still be added
    assert_eq!(
        add_imported(&c, &parse_text(&changed), false)
            .unwrap()
            .records,
        2
    );
    assert_eq!(skills(&c, sections(&c).unwrap()[1].id).unwrap().len(), 2);
}
