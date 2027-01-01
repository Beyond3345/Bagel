//! What the student can do on one computer. An action that has nothing to act on does nothing.

use super::super::{COURSES, EMPTY_TERMS, LINKS, TERMS, course, folder, ids, tree, write};
use super::{ALL_COURSES, ASSESSMENTS, CODES, ITEMS, Key, One};
use crate::courses::{self, AssessmentInput};
use crate::files::{self, Folder, adopt};
use crate::library::{self, ItemInput};
use crate::links::{self, Owner};
use crate::{Error, Result};

impl One {
    pub(super) fn add_term(&mut self) -> Result<()> {
        let year = self.dice.of(&["Year 1", "Year 2", "大一"]);
        let name = self.dice.of(&["T1", "T2", "T3", "暑期"]);
        self.say(&format!("{year} {name}"));
        let id = courses::add_term(&self.conn, year, name, None, None)?;
        let _ = files::ensure(&self.conn, Folder::Term(id));
        Ok(())
    }

    pub(super) fn add_course(&mut self) -> Result<()> {
        let Some(term) = self.one(TERMS) else {
            return Ok(());
        };
        let code = self.dice.of(&CODES);
        self.say(code);
        let id = courses::add_course(&self.conn, term, &course(code))?;
        let _ = files::ensure(&self.conn, Folder::Course(id));
        Ok(())
    }

    pub(super) fn change_code(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        let code = self.dice.of(&CODES);
        self.say(code);
        courses::update_course(&self.conn, id, &course(code))
    }

    /// "Rename folder to ...", after the code was changed.
    pub(super) fn rename_folder(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        if folder(&self.conn, id).is_none() {
            return Ok(());
        }
        let name = files::folder_name(&courses::course(&self.conn, id)?.code);
        files::rename_folder(&self.conn, Folder::Course(id), &name).map(drop)
    }

    pub(super) fn move_course(&mut self) -> Result<()> {
        let (Some(id), Some(term)) = (self.one(COURSES), self.one(TERMS)) else {
            return Ok(());
        };
        files::move_course(&self.conn, id, term)?;
        let _ = files::ensure_course(&self.conn, id);
        Ok(())
    }

    pub(super) fn merge_course(&mut self) -> Result<()> {
        let all = ids(&self.conn, COURSES).into_iter();
        let twins: Vec<(i64, i64)> = all
            .filter_map(|id| Some((id, files::twin(&self.conn, Folder::Course(id)).unwrap()?.0)))
            .collect();
        let Some((id, into)) = self.dice.pick(&twins) else {
            return Ok(());
        };
        self.say(&format!("{id} into {into}"));
        self.removal(|c| files::merge_course(c, id, into).map(drop))
    }

    /// "Add file" on the course page: copied or moved in, and linked.
    pub(super) fn add_file(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        let (file, moves) = (self.some_file(), self.dice.below(2) == 0);
        let sub = self.dice.of(&["Lectures", "Labs"]);
        self.say(&format!("{sub}, move: {moves}"));
        let dest = self.place(&file, id, sub, moves)?;
        if dest != file {
            if !moves {
                self.write(&dest); // so that it can be told from the other
            }
            let have = links::links(&self.conn, Owner::Course(id))?;
            if have.iter().any(|l| l.path == dest) {
                return Ok(()); // the link followed the file
            }
        }
        links::add_link(&self.conn, Owner::Course(id), "file", &dest, None)
            .map(drop)
            .map_err(|e| files::undo_place(&self.conn, e, &file, &dest, moves))
    }

    pub(super) fn add_file_not_saved(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        let file = self.some_file();
        let dest = self.place(&file, id, "Labs", true)?;
        let e = Error::Rule("Not saved.".into());
        Err(files::undo_place(&self.conn, e, &file, &dest, true))
    }

    pub(super) fn add_item(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        let mut file = self.some_file();
        if self.dice.below(2) == 0 {
            file = self.place(&file, id, "Labs", true)?;
        }
        let input = ItemInput {
            kind: "book".into(),
            title: "Beams".into(),
            file: Some(file),
            ..Default::default()
        };
        let item = library::add_item(&self.conn, &input)?;
        library::add_use(&self.conn, item, Owner::Course(id), None).map(drop)
    }

    pub(super) fn item_into_course(&mut self) -> Result<()> {
        let (Some(item), Some(id)) = (self.one(ITEMS), self.one(COURSES)) else {
            return Ok(());
        };
        let Some(file) = library::item(&self.conn, item)?.file else {
            return Ok(());
        };
        let dest = self.place(&file, id, "Lectures", true)?;
        let mut input = library::input_of(&library::item(&self.conn, item)?);
        input.file = Some(dest);
        library::update_item(&self.conn, item, &input)
    }

    pub(super) fn link_file(&mut self) -> Result<()> {
        let Some(owner) = self.owner() else {
            return Ok(());
        };
        let file = self.some_file();
        links::add_link(&self.conn, owner, "file", &file, None).map(drop)
    }

    pub(super) fn link_folder(&mut self) -> Result<()> {
        let Some(owner) = self.owner() else {
            return Ok(());
        };
        let dir = self.some_folder();
        links::add_link(&self.conn, owner, "folder", &dir, None).map(drop)
    }

    pub(super) fn relink(&mut self) -> Result<()> {
        let Some(id) = self.one(LINKS) else {
            return Ok(());
        };
        let to = if links::link(&self.conn, id)?.kind == "file" {
            self.some_file()
        } else {
            self.some_folder()
        };
        self.step.changed.insert(Key::Link(id));
        links::relink(&self.conn, id, &to)
    }

    pub(super) fn label(&mut self) -> Result<()> {
        let Some(id) = self.one(LINKS) else {
            return Ok(());
        };
        links::set_label(&self.conn, id, Some("Week"), &["notes".into()])
    }

    pub(super) fn add_assessment(&mut self) -> Result<()> {
        let Some(id) = self.one(ALL_COURSES) else {
            return Ok(());
        };
        let input = AssessmentInput {
            kind: "quiz".into(),
            title: "Quiz".into(),
            weight: 1.0,
            due: "2027-03-01".into(),
            ..Default::default()
        };
        courses::add_assessment(&self.conn, id, &input).map(drop)
    }

    pub(super) fn add_project(&mut self) -> Result<()> {
        courses::add_project(&self.conn, "society", "Robocon", None, None).map(drop)
    }

    pub(super) fn remove_link(&mut self) -> Result<()> {
        let Some(id) = self.one(LINKS) else {
            return Ok(());
        };
        self.step.trashes = self.dice.below(2) == 0;
        let with_file = self.step.trashes;
        self.say(&format!("with its file: {with_file}"));
        self.removal(|c| files::remove_link(c, id, with_file))
    }

    pub(super) fn remove_item(&mut self) -> Result<()> {
        let Some(id) = self.one(ITEMS) else {
            return Ok(());
        };
        self.step.trashes = true;
        self.removal(|c| files::remove_item(c, id))
    }

    pub(super) fn remove_assessment(&mut self) -> Result<()> {
        let Some(id) = self.one(ASSESSMENTS) else {
            return Ok(());
        };
        self.removal(|c| courses::remove_assessment(c, id))
    }

    pub(super) fn remove_course(&mut self) -> Result<()> {
        let Some(id) = self.one(ALL_COURSES) else {
            return Ok(());
        };
        self.step.trashes = self.dice.below(3) > 0;
        if self.step.trashes {
            return self.removal(|c| files::remove_course(c, id, true).map(drop));
        }
        self.say("but not its folder");
        self.removal(|c| courses::remove_course(c, id, true))
    }

    pub(super) fn remove_term(&mut self) -> Result<()> {
        let Some(id) = self.one(EMPTY_TERMS) else {
            return Ok(());
        };
        self.step.trashes = true;
        self.removal(|c| files::remove_term(c, id))
    }

    pub(super) fn organise_off(&mut self) -> Result<()> {
        files::turn_off(&self.conn)
    }

    pub(super) fn organise_on(&mut self) -> Result<()> {
        let subfolders = files::subfolders(&self.conn)?;
        files::turn_on(&self.conn, &self.base(), &subfolders)
    }

    /// Renamed outside Bagel, then chosen again in Settings.
    pub(super) fn base_moved(&mut self) -> Result<()> {
        self.made += 1;
        let (old, on) = (self.base(), files::organising(&self.conn)?);
        let new = old.with_file_name(format!("大學{}", self.made));
        std::fs::rename(&old, &new).unwrap();
        links::set_base(&self.conn, &new, true)?;
        if on { self.organise_on() } else { Ok(()) }
    }

    /// The import's questions, answered with what it suggests.
    pub(super) fn import(&mut self) -> Result<()> {
        let mut root = self.base();
        if self.dice.below(6) == 0 {
            root = self.dir.join("other");
            self.step.other_base = true;
            // what is undone goes back into the folder it was in
            self.offer = None;
            self.say("another folder");
        }
        let mut plan = adopt::Plan {
            organise: files::organising(&self.conn)? || self.dice.below(2) == 0,
            ..Default::default()
        };
        for found in adopt::scan(&root).terms {
            let known = adopt::known_term(&self.conn, &root, &found, false)?;
            let new = || (format!("Year {}", found.year), format!("T{}", found.term));
            let (year, name) = known
                .as_ref()
                .map_or_else(new, |t| (t.year.clone(), t.name.clone()));
            let courses = found.inside.into_iter().filter_map(|f| {
                let chinese = f.folder.starts_with("結構").then(|| f.folder.clone());
                Some(adopt::PlanCourse {
                    code: f.code.or(chinese)?,
                    folder: f.folder,
                    name: "Hydraulics".into(),
                    credits: 3.0,
                    file: f.file,
                })
            });
            plan.terms.push(adopt::PlanTerm {
                folder: found.folder,
                term: known.map_or(adopt::Which::Named, |t| adopt::Which::Is(t.id)),
                year,
                name,
                courses: courses.collect(),
                ..Default::default()
            });
        }
        plan.root = root;
        adopt::import(&self.conn, &plan).map(drop)
    }

    /// The student writes a course's `bagel-course.txt`, with a quiz and a working file.
    pub(super) fn course_file(&mut self) {
        let id = self.one(COURSES);
        let Some(dir) = id.and_then(|id| folder(&self.conn, id)) else {
            return;
        };
        let dir = self.base().join(dir);
        let file = dir.join(adopt::COURSE_FILE);
        if dir.is_dir() && !file.exists() {
            let inside = tree(&dir).into_iter().next().unwrap_or_else(|| dir.clone());
            let inside = inside.strip_prefix(&dir).unwrap().to_string_lossy();
            self.made += 1;
            let text = format!(
                "# file {0}\nQuiz {0} | 1% | 2027-03-01 | {inside}\n",
                self.made
            );
            write(&file, &text);
        }
    }

    pub(super) fn read_course_file(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        adopt::reread(&self.conn, id).map(drop)
    }

    /// A folder the student makes, which a course added later may take as its own.
    pub(super) fn own_folder(&mut self) {
        let term = self.dice.of(&["Y1T1", "Y1T2", "Y2T1"]);
        let code = self
            .dice
            .of(&["AA 100", "BB200", "結構101", "AA100", "aa100"]);
        self.say(&format!("{term}/{code}"));
        let file = self.base().join(term).join(code).join("mine.txt");
        if !file.exists() {
            self.write(&file);
        }
    }

    pub(super) fn make_all(&mut self) -> Result<()> {
        files::ensure_all(&self.conn).map(drop)
    }

    pub(super) fn open_page(&mut self) -> Result<()> {
        let Some(id) = self.one(COURSES) else {
            return Ok(());
        };
        files::course_dir(&self.conn, id).map(drop)
    }
}
