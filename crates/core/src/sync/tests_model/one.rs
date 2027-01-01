//! One computer: every action of the course, files and Library pages, in any order.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::check::{Key, Snap};
use super::{Dice, Run, home, ids, run_seeds, texts, tree, write};
use crate::links::Owner;
use crate::{Result, courses, db, files, settings, undo};

mod actions;

const STEPS: usize = 40;
const CODES: [&str; 5] = ["AA100", "結構101", "BB200", "aa 100", "AA100 (2)"];
const NAMES: [&str; 4] = ["w1.pdf", "講義.pdf", "W1.pdf", "w1 (2).pdf"];
const ASSESSMENTS: &str = "SELECT id FROM assessments ORDER BY id";
const ITEMS: &str = "SELECT id FROM library_items ORDER BY id";
const ALL_COURSES: &str = "SELECT id FROM courses ORDER BY id";

type Action = fn(&mut One) -> Result<()>;

/// The actions, each with how often it is done.
const ACTIONS: [(usize, &str, Action); 31] = [
    (1, "add term", One::add_term),
    (3, "add course", One::add_course),
    (2, "change code", One::change_code),
    (2, "rename folder", One::rename_folder),
    (3, "move course", One::move_course),
    (1, "merge course", One::merge_course),
    (5, "add file", One::add_file),
    (1, "add file, not saved", One::add_file_not_saved),
    (2, "add Library item", One::add_item),
    (1, "Library file into course", One::item_into_course),
    (2, "link file", One::link_file),
    (2, "link folder", One::link_folder),
    (1, "relink", One::relink),
    (1, "label link", One::label),
    (2, "add assessment", One::add_assessment),
    (1, "add project", One::add_project),
    (2, "remove link", One::remove_link),
    (1, "remove Library item", One::remove_item),
    (1, "remove assessment", One::remove_assessment),
    (1, "remove course", One::remove_course),
    (1, "remove term", One::remove_term),
    (1, "stop organising", One::organise_off),
    (4, "organise", One::organise_on),
    (1, "University folder moved", One::base_moved),
    (1, "import", One::import),
    (1, "write course file", |one| {
        one.course_file();
        Ok(())
    }),
    (1, "read course file", One::read_course_file),
    (1, "folder made by hand", |one| {
        one.own_folder();
        Ok(())
    }),
    (1, "make all folders", One::make_all),
    (1, "open course page", One::open_page),
    (0, "undo", One::undo),
];

/// A removal that can still be undone.
pub(super) struct Offer {
    undo: undo::Undo,
    pub before: Snap,
    /// Counted with the one that undoes it.
    pub steps_since: usize,
    /// The texts of files moved since: Undo doesn't know where they went.
    pub moved: BTreeSet<String>,
}

/// What the step being done is allowed to do.
#[derive(Default)]
pub(super) struct Step {
    pub says: String,
    /// It may move files to the Trash.
    pub trashes: bool,
    /// Another University folder may have been chosen.
    pub other_base: bool,
    /// Links that were meant to change.
    pub changed: BTreeSet<Key>,
    /// What this step has undone.
    pub undone: Option<Offer>,
}

pub(super) struct One {
    pub conn: Connection,
    pub dir: PathBuf,
    dice: Dice,
    made: usize,
    offer: Option<Offer>,
    step: Step,
}

/// Each step leaves every link at its file and loses nothing.
#[test]
fn one_computer() {
    run_seeds(|seed| {
        let mut one = One::new(seed);
        let (mut log, mut bad) = (Vec::new(), Vec::new());
        let mut before = Snap::of(&one.conn, &one.dir);
        for n in 1..=STEPS {
            let organised = files::organising(&one.conn).unwrap();
            let result = one.act();
            let after = Snap::of(&one.conn, &one.dir);
            let step = std::mem::take(&mut one.step);
            let error = result.as_ref().err().map(|e| format!(" ({e})"));
            log.push(format!("{n:3} {}{}", step.says, error.unwrap_or_default()));
            let wrong = super::check::wrong(&before, &after, &step, organised, result.is_err());
            bad.extend(wrong.into_iter().map(|w| format!("step {n}: {w}")));
            before = after;
        }
        std::fs::remove_dir_all(&one.dir).unwrap();
        Run { log, bad }
    });
}

impl One {
    /// Two terms in an organised folder; every fourth computer has sync on.
    fn new(seed: u64) -> Self {
        let dir = home("one", seed);
        for d in ["大學", "other", "downloads"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let conn = db::open_in_memory().unwrap();
        crate::sync::install(&conn).unwrap();
        if seed.is_multiple_of(4) {
            crate::sync::set_state(&conn, crate::sync::DEVICE, "aaaa").unwrap();
        }
        files::turn_on(
            &conn,
            &dir.join("大學"),
            &["Lectures".into(), "Labs".into()],
        )
        .unwrap();
        for name in ["T1", "T2"] {
            courses::add_term(&conn, "Year 1", name, None, None).unwrap();
        }
        files::ensure_all(&conn).unwrap();
        Self {
            conn,
            dir,
            dice: Dice::new(seed),
            made: 0,
            offer: None,
            step: Step::default(),
        }
    }

    fn act(&mut self) -> Result<()> {
        self.offer = self.offer.take().filter(|o| o.steps_since < 3);
        let (name, action) = if self.offer.is_some() && self.dice.below(3) == 0 {
            ("undo", One::undo as Action)
        } else {
            let mut at = self.dice.below(ACTIONS.iter().map(|a| a.0).sum());
            let chosen = ACTIONS.iter().find(|(often, ..)| {
                let here = at < *often;
                at = at.saturating_sub(*often);
                here
            });
            chosen.map(|(_, name, action)| (*name, *action)).unwrap()
        };
        self.step.says = name.into();
        if let Some(o) = &mut self.offer {
            o.steps_since += 1;
        }
        action(self)
    }

    fn say(&mut self, more: &str) {
        self.step.says += " ";
        self.step.says += more;
    }

    fn one(&mut self, sql: &str) -> Option<i64> {
        let id = self.dice.pick(&ids(&self.conn, sql))?;
        self.say(&format!("{id}"));
        Some(id)
    }

    fn base(&self) -> PathBuf {
        let base = settings::get(&self.conn, settings::BASE_FOLDER).unwrap();
        base.unwrap().into()
    }

    fn write(&mut self, path: &Path) {
        self.made += 1;
        write(path, &format!("# file {}", self.made));
    }

    /// A downloaded file, or one that is in the University folder already.
    fn some_file(&mut self) -> PathBuf {
        let there: Vec<PathBuf> = texts(&tree(&self.base())).into_values().flatten().collect();
        let old = (self.dice.below(3) == 0).then(|| self.dice.pick(&there));
        let file = old.flatten().unwrap_or_else(|| {
            let dir = self.dir.join("downloads").join(self.made.to_string());
            let file = dir.join(self.dice.of(&NAMES));
            self.write(&file);
            file
        });
        self.say(&file.strip_prefix(&self.dir).unwrap().to_string_lossy());
        file
    }

    fn some_folder(&mut self) -> PathBuf {
        let mut all: Vec<PathBuf> = tree(&self.base()).into_iter().collect();
        all.retain(|p| p.is_dir());
        all.push(self.base());
        let dir = self.dice.pick(&all).unwrap();
        self.say(&dir.strip_prefix(&self.dir).unwrap().to_string_lossy());
        dir
    }

    fn owner(&mut self) -> Option<Owner> {
        if self.dice.below(3) == 0
            && let Some(id) = self.one(ASSESSMENTS)
        {
            return Some(Owner::Assessment(id));
        }
        self.one(ALL_COURSES).map(Owner::Course)
    }

    /// Puts a file into a course's folder.
    fn place(&mut self, file: &Path, course: i64, sub: &str, moves: bool) -> Result<PathBuf> {
        let dest = files::place(&self.conn, file, course, sub, moves)?;
        if let Some(offer) = self.offer.as_mut().filter(|_| moves) {
            offer.moved.insert(std::fs::read_to_string(&dest).unwrap());
        }
        Ok(dest)
    }

    /// As the app does it: one offer to undo, for the last removal.
    fn removal(&mut self, remove: impl Fn(&Connection) -> Result<()>) -> Result<()> {
        let before = Snap::of(&self.conn, &self.dir);
        let ((), undo) = undo::record(&self.conn, || remove(&self.conn))?;
        self.offer = Some(Offer {
            undo,
            before,
            steps_since: 0,
            moved: BTreeSet::new(),
        });
        Ok(())
    }

    fn undo(&mut self) -> Result<()> {
        let Some(offer) = self.offer.take() else {
            return Ok(());
        };
        let note = offer.undo.run(&self.conn)?;
        self.say(&format!("{note:?}"));
        self.step.undone = note.is_none().then_some(offer);
        Ok(())
    }
}
