use super::*;
use crate::cv::{entries, sections, skills};
use crate::db;

fn rec(title: &str, lines: &[&str]) -> ImportedRecord {
    ImportedRecord {
        title: title.into(),
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        ..ImportedRecord::default()
    }
}

#[test]
fn markdown_and_plain_text() {
    let md = "Chan Tai Man\n\n# Experience\n\n## President, Civil Engineering Society\n\
              - Ran the bridge competition.\n* Booked six talks.\n\nTutor\n1. Taught maths.\n\n\
              Projects\n--------\n• Truss solver\n";
    // The level of "Experience" is the sections'; a heading below it is a record. Bullets with no
    // titled record above them are records of their own.
    assert_eq!(
        parse_text(md),
        [
            Imported {
                title: "Imported".into(),
                records: vec![rec("Chan Tai Man", &[])],
            },
            Imported {
                title: "Experience".into(),
                records: vec![
                    rec(
                        "President, Civil Engineering Society",
                        &["Ran the bridge competition.", "Booked six talks."]
                    ),
                    rec("Tutor", &["Taught maths."]),
                ],
            },
            Imported {
                title: "Projects".into(),
                records: vec![rec("Truss solver", &[])],
            },
        ]
    );

    let txt =
        "EDUCATION\nBEng Civil Engineering\n- Year 2\n\nLANGUAGES\n·Cantonese\n·English\n\n=====\n";
    let parsed = parse_text(txt);
    assert_eq!(parsed[0].title, "EDUCATION");
    assert_eq!(
        parsed[0].records,
        [rec("BEng Civil Engineering", &["Year 2"])]
    );
    assert_eq!(
        parsed[1].records,
        [rec("Cantonese", &[]), rec("English", &[])]
    );
    assert_eq!(
        parse_text("土木工程學會\n- 主席"),
        [Imported {
            title: "Imported".into(),
            records: vec![rec("土木工程學會", &["主席"])],
        }]
    );
}

#[test]
fn imported_sections_and_records_are_added() {
    let c = db::open_in_memory().unwrap();
    let exp = crate::cv::add_section(&c, "Experience", "entries", false).unwrap();
    let tech = crate::cv::add_section(&c, "Skills", "skills", true).unwrap();
    let parsed = parse_text(
        "# experience\nTutor\n- Taught maths.\n# Skills\nAutoCAD\n# Awards\nDean's list\n\
         # Languages\nEnglish: IELTS 8\nCantonese",
    );
    let report = add_imported(&c, &parsed, false).unwrap();
    assert_eq!((report.sections, report.records, report.skipped), (2, 5, 0));
    let tutor = &entries(&c, exp).unwrap()[0];
    assert_eq!((tutor.title.as_str(), tutor.bullets.len()), ("Tutor", 1));
    let titles: Vec<String> = sections(&c).unwrap().into_iter().map(|s| s.title).collect();
    assert_eq!(titles, ["Experience", "Skills", "Awards", "Languages"]);
    // A skills heading fills a skills section, there already or new.
    assert_eq!(skills(&c, tech).unwrap()[0].name, "AutoCAD");
    let languages = skills(&c, sections(&c).unwrap()[3].id).unwrap();
    assert_eq!(languages[0].name, "English");
    assert_eq!(languages[0].note.as_deref(), Some("IELTS 8"));

    // The same CV again adds nothing; one that changed adds only the change.
    let again = add_imported(&c, &parsed, false).unwrap();
    assert_eq!((again.records, again.skipped, again.sections), (0, 5, 0));
    let changed = parse_text("# Experience\nTutor\n- Taught physics.\n# Skills\nAutoCAD");
    assert_eq!(
        already_there(&c, &changed).unwrap(),
        [vec![There::Changed], vec![There::Same]]
    );
    assert_eq!(add_imported(&c, &changed, false).unwrap().records, 1);
}

/// A minimal zip: `[Content_Types].xml` stored, the document and its styles deflated.
pub(super) fn docx(document: &str, styles: &str) -> Vec<u8> {
    let deflate = |s: &str| miniz_oxide::deflate::compress_to_vec(s.as_bytes(), 6);
    let files: [(&str, u16, Vec<u8>); 3] = [
        ("[Content_Types].xml", 0, b"<Types/>".to_vec()),
        ("word/styles.xml", 8, deflate(styles)),
        ("word/document.xml", 8, deflate(document)),
    ];
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, method, data) in &files {
        let offset = u32::try_from(out.len()).unwrap();
        let size = u32::try_from(data.len()).unwrap();
        let name_len = u16::try_from(name.len()).unwrap();
        out.extend(0x0403_4b50_u32.to_le_bytes());
        out.extend([20, 0, 0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0; 8]); // time, date, crc
        out.extend(size.to_le_bytes());
        out.extend(size.to_le_bytes()); // the reader uses only the compressed size
        out.extend(name_len.to_le_bytes());
        out.extend([0, 0]);
        out.extend(name.as_bytes());
        out.extend(data);
        central.extend(0x0201_4b50_u32.to_le_bytes());
        central.extend([20, 0, 20, 0, 0, 0]);
        central.extend(method.to_le_bytes());
        central.extend([0; 8]);
        central.extend(size.to_le_bytes());
        central.extend(size.to_le_bytes());
        central.extend(name_len.to_le_bytes());
        central.extend([0; 12]); // extra, comment, disk, attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let at = u32::try_from(out.len()).unwrap();
    let len = u32::try_from(central.len()).unwrap();
    out.extend(central);
    out.extend(0x0605_4b50_u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(3u16.to_le_bytes());
    out.extend(3u16.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[test]
fn word_documents() {
    let xml = r#"<?xml version="1.0"?><w:document><w:body>
      <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Chan Tai Man</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Experience</w:t></w:r></w:p>
      <w:p><w:r><w:t xml:space="preserve">President, </w:t></w:r><w:r><w:t>R&amp;D Society</w:t></w:r></w:p>
      <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Ran the &lt;bridge&gt; contest &#x2013; 14 teams.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>主持</w:t><w:tab/><w:t>會議</w:t></w:r></w:p>
      <w:p/><w:p><w:r><w:t></w:t></w:r></w:p>
    </w:body></w:document>"#;
    let dir = std::env::temp_dir().join(format!("bagel-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("CV.docx");
    std::fs::write(&file, docx(xml, "")).unwrap();
    let parsed = parse_file(&file).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].records, [rec("Chan Tai Man", &[])]);
    assert_eq!(parsed[1].title, "Experience");
    assert_eq!(
        parsed[1].records,
        [rec(
            "President, R&D Society",
            &["Ran the <bridge> contest – 14 teams.", "主持\t會議"]
        )]
    );

    std::fs::write(&file, b"not a zip").unwrap();
    assert!(parse_file(&file).is_err());
    let md = dir.join("cv.MD");
    std::fs::write(&md, "# Awards\nDean's list").unwrap();
    assert_eq!(parse_file(&md).unwrap()[0].title, "Awards");
    assert!(parse_file(&dir.join("cv.pdf")).is_err());
    assert!(parse_file(&dir.join("missing.txt")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capital_lines_dates_and_encodings() {
    let text = "\u{feff}CHAN TAI MAN\nEDUCATION\nBEng Civil Engineering, Sep 2024 – present\n\
                GPA 3.85/4.30\nWORK\nSite intern\nJun 2026 - Aug 2026\n- Surveyed.\nHKU";
    let parsed = parse_text(text);
    let dated = |title: &str, starts: &str, ends: &str, lines: &[&str]| ImportedRecord {
        starts: Some(starts.into()),
        ends: Some(ends.into()),
        ..rec(title, lines)
    };
    let section = |title: &str, records| Imported {
        title: title.into(),
        records,
    };
    // Nothing is lost: a line in capitals with nothing under it stays as a record.
    let want = [
        section("Imported", vec![rec("CHAN TAI MAN", &[])]),
        section(
            "EDUCATION",
            vec![
                dated("BEng Civil Engineering", "2024-09", "present", &[]),
                rec("GPA 3.85/4.30", &[]),
            ],
        ),
        section(
            "WORK",
            vec![
                dated("Site intern", "2026-06", "2026-08", &["Surveyed."]),
                rec("HKU", &[]),
            ],
        ),
    ];
    assert_eq!(parsed, want);

    let wide: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("技能\nAI".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    assert_eq!(decode(&wide).unwrap(), "技能\nAI");
    assert!(decode(b"caf\xe9").is_none());
}

#[test]
fn marks_on_lines_of_their_own() {
    let records = |text: &str| parse_text(text).swap_remove(0).records;
    assert_eq!(
        records("SKILLS\n•\nWelding\n•\nCAD\n•"),
        [rec("Welding", &[]), rec("CAD", &[])]
    );
    assert_eq!(records("# Work\n•\nTutor"), [rec("Tutor", &[])]);
    let text = "# Work\nTutor\n•\n•did x\n•\ndid y\n•\n# Awards\nPrize";
    let parsed = parse_text(text);
    assert_eq!(parsed[0].records, [rec("Tutor", &["did x", "did y"])]);
    assert_eq!(parsed[1].title, "Awards");
    let c = db::open_in_memory().unwrap();
    add_imported(&c, &parsed, false).unwrap();
    assert_eq!(
        already_there(&c, &parsed).unwrap(),
        [[There::Same], [There::Same]]
    );
}

#[test]
fn dates_in_a_section_of_skills_go_in_the_note() {
    let c = db::open_in_memory().unwrap();
    let id = crate::cv::add_section(&c, "Certificates", "skills", false).unwrap();
    let parsed = parse_text(
        "# Certificates\nFirst aid, Sep 2025 – Jun 2026\nWelding: level 2, May 2026 - now",
    );
    add_imported(&c, &parsed, false).unwrap();
    let saved = skills(&c, id).unwrap();
    assert_eq!(saved[0].name, "First aid");
    assert_eq!(saved[0].note.as_deref(), Some("Sep 2025 – Jun 2026"));
    assert_eq!(
        saved[1].note.as_deref(),
        Some("level 2, May 2026 – Present")
    );
    assert_eq!(
        already_there(&c, &parsed).unwrap(),
        [[There::Same, There::Same]]
    );
}

#[test]
fn word_text_boxes_and_chinese_headings() {
    let boxed = r"<w:txbxContent><w:p><w:r><w:t>me@example.com</w:t></w:r></w:p></w:txbxContent>";
    let xml = format!(
        r#"<w:document><w:body>
      <w:p><w:r><w:t>Chan </w:t></w:r><w:r><mc:AlternateContent>
        <mc:Choice Requires="wps">{boxed}</mc:Choice><mc:Fallback>{boxed}</mc:Fallback>
      </mc:AlternateContent></w:r><w:r><w:t>Tai Man</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:t>工作經驗</w:t></w:r></w:p>
      <w:p><w:r><w:t>實習生</w:t></w:r><w:r><mc:AlternateContent>
        <mc:Choice Requires="wpg"><w:drawing/></mc:Choice>
        <mc:Fallback><w:p><w:r><w:t>Only here</w:t></w:r></w:p></mc:Fallback>
      </mc:AlternateContent></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="a5"/></w:pPr><w:r><w:t>獎項</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="a"/></w:pPr><w:r><w:t>獎學金</w:t></w:r></w:p>
    </w:body></w:document>"#
    );
    let styles = r#"<w:styles>
      <w:style w:type="paragraph" w:styleId="a"><w:name w:val="Normal"/></w:style>
      <w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:basedOn w:val="a"/></w:style>
      <w:style w:type="paragraph" w:styleId="a5"><w:name w:val="我的標題"/><w:basedOn w:val="1"/></w:style>
    </w:styles>"#;
    let text = docx::read(&docx(&xml, styles)).unwrap();
    assert_eq!(
        text,
        "me@example.com\nChan Tai Man\n# 工作經驗\nOnly here\n實習生\n# 獎項\n獎學金\n"
    );
}

#[test]
fn skills_in_capitals_stay_under_their_heading() {
    let titles = |text: &str| {
        parse_text(text)
            .into_iter()
            .map(|s| {
                let records: Vec<_> = s.records.into_iter().map(|r| r.title).collect();
                (s.title, records.join(", "))
            })
            .collect::<Vec<_>>()
    };
    let is = |title: &str, records: &str| (title.to_owned(), records.to_owned());
    assert_eq!(
        titles(
            "EXPERIENCE\nTutor, Sep 2025 – Present\n- a\nSKILLS\nAUTOCAD\nSQL\nPython\n\
             LANGUAGES\nENGLISH\nAWARDS AND PRIZES\nPrize"
        ),
        [
            is("EXPERIENCE", "Tutor"),
            is("SKILLS", "AUTOCAD, SQL, Python"),
            is("LANGUAGES", "ENGLISH"),
            is("AWARDS AND PRIZES", "Prize"),
        ]
    );
    // an unknown heading shows by the dates after it, and a marked one always counts
    assert_eq!(
        titles("SKILLS\nSQL\nSOCIETIES\nChair, Sep 2025 – Present\n# SKILLS\nCAD\n# MISC\nX"),
        [
            is("SKILLS", "SQL"),
            is("SOCIETIES", "Chair"),
            is("SKILLS", "CAD"),
            is("MISC", "X"),
        ]
    );
}

#[test]
fn an_import_can_be_taken_back() {
    let c = crate::db::open_in_memory().unwrap();
    let text = "# Experience\nIntern, Firm Jun 2024 - Aug 2024\n- Drew plans\nTutor Sep 2023 - Jan 2024\n- Taught\n\n# Skills\n- AutoCAD\n- Python\n";
    let parsed = parse_text(text);
    let report = add_imported(&c, &parsed, false).unwrap();
    assert_eq!((report.sections, report.records), (2, 4));
    // one was edited since: it stays, and its section with it
    let kept = &report.added.entries[0];
    crate::cv::update_entry(
        &c,
        kept.id,
        &EntryInput {
            title: "Edited".into(),
            ..EntryInput::default()
        },
    )
    .unwrap();
    assert_eq!(remove_imported(&c, &report.added).unwrap(), 1);
    let left = sections(&c).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(entries(&c, left[0].id).unwrap().len(), 1);
}

#[test]
fn doubtful_records_are_pointed_out() {
    let record = |title: &str, starts: Option<&str>, lines: &[&str]| ImportedRecord {
        title: title.into(),
        starts: starts.map(str::to_owned),
        ends: None,
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        ..ImportedRecord::default()
    };
    let s = Imported {
        title: "Experience".into(),
        records: vec![
            record("Intern", Some("2024-06"), &[]),
            record("Tutor since 2023", None, &["Taught"]),
            record("> Tutor", Some("2023-01"), &[]),
            record("Mong Kok", None, &[]),
            record("(Part-time) tutor", None, &["Taught"]),
            record("學生會幹事", Some("2023-01"), &[]),
        ],
    };
    let seen: Vec<bool> = s.records.iter().map(|r| doubtful(r, &s)).collect();
    assert_eq!(seen, [false, true, true, true, false, false]);
}
