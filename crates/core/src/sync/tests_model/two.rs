//! Two computers that both organise the University folder. Their changes travel two ways, each in
//! its own time: the rows through sync, the files through a drive that only knows paths.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{COURSES, Dice, EMPTY_TERMS, LINKS, Run, TERMS, course, folder, home, ids, run_seeds};
use super::{texts, tree, write};
use crate::courses;
use crate::files::{self, Folder};
use crate::links::{self, Owner};
use crate::sync::tests::dump;
use crate::sync::{DEVICE, Op, apply, flush, history, install, set_state};
use crate::{Result, db};

const STEPS: usize = 8;
const NAMES: [&str; 2] = ["desk", "laptop"];
/// Their ids in sync.
const IDS: [&str; 2] = ["aaaa", "bbbb"];
const CODES: [&str; 3] = ["AA100", "BB200", "結構101"];

/// What a folder holds: a file's text, or `None` for a folder.
type Disk = BTreeMap<PathBuf, Option<String>>;

fn disk(dir: &Path) -> Disk {
    let text = |p: &Path| p.is_file().then(|| std::fs::read_to_string(p).unwrap());
    let all = tree(dir).into_iter();
    all.map(|p| (p.strip_prefix(dir).unwrap().to_path_buf(), text(&p)))
        .collect()
}

struct Two {
    conns: [Connection; 2],
    unis: [PathBuf; 2],
    dir: PathBuf,
    cloud: Disk,
    /// Each computer's folder as it was when its drive last ran.
    seen: [Disk; 2],
    /// Changes sent to each computer that it hasn't read.
    post: [Vec<Op>; 2],
    /// The clock, in milliseconds.
    now: u64,
    dice: Dice,
    /// The text of each link's file.
    linked: BTreeMap<i64, String>,
    /// The names of files that were removed. None is used again: this drive knows only names.
    removed: Vec<String>,
    /// The texts of files the drive gave another name: their links can't be right.
    renamed: BTreeSet<String>,
    log: Vec<String>,
}

/// Everything arrives after each step: both computers are as one.
#[test]
fn two_computers_in_step() {
    run_seeds(|seed| {
        let mut two = Two::new("step", seed);
        let mut bad = Vec::new();
        for _ in 0..STEPS {
            let i = two.dice.below(2);
            two.act(i);
            two.settle();
            bad.extend(two.wrong());
            bad.extend(two.untidy());
            if !bad.is_empty() {
                break;
            }
        }
        two.end(bad)
    });
}

/// Changes cross: rows and files arrive late, and in any order.
#[test]
fn two_computers_out_of_step() {
    run_seeds(|seed| {
        let mut two = Two::new("cross", seed);
        for _ in 0..STEPS {
            let i = two.dice.below(2);
            two.act(i);
            for _ in 0..two.dice.below(3) {
                let i = two.dice.below(2);
                let (what, part): (_, fn(&mut Two, usize)) = match two.dice.below(3) {
                    0 => ("sends its rows", Two::send),
                    1 => ("reads rows", Two::read),
                    _ => ("syncs its files", Two::drive),
                };
                two.log.push(format!("  {} {what}", NAMES[i]));
                part(&mut two, i);
            }
        }
        two.settle();
        for i in 0..2 {
            two.find_folders(i);
            two.settle();
        }
        let bad = two.wrong();
        two.end(bad)
    });
}

impl Two {
    /// Two terms, and a course with a file in the first, the same on both.
    fn new(name: &str, seed: u64) -> Self {
        let dir = home(name, seed);
        let unis = NAMES.map(|n| dir.join(n).join("大學"));
        let conns = [0, 1].map(|i| {
            std::fs::create_dir_all(&unis[i]).unwrap();
            let conn = db::open_in_memory().unwrap();
            install(&conn).unwrap();
            set_state(&conn, DEVICE, IDS[i]).unwrap();
            files::turn_on(&conn, &unis[i], &["Lectures".into()]).unwrap();
            conn
        });
        let mut two = Self {
            conns,
            unis,
            dir,
            cloud: Disk::new(),
            seen: [Disk::new(), Disk::new()],
            post: [Vec::new(), Vec::new()],
            now: 1_000,
            dice: Dice::new(seed),
            linked: BTreeMap::new(),
            removed: Vec::new(),
            renamed: BTreeSet::new(),
            log: Vec::new(),
        };
        let [term, _] = ["T1", "T2"].map(|name| two.add_term(0, name).unwrap());
        let id = two.add_course(0, term, "AA100").unwrap();
        two.add_file(0, id, "w1.pdf").unwrap();
        two.settle();
        assert_eq!(two.wrong(), Vec::<String>::new());
        two
    }

    fn end(self, bad: Vec<String>) -> Run {
        std::fs::remove_dir_all(&self.dir).unwrap();
        Run { log: self.log, bad }
    }

    fn send(&mut self, i: usize) {
        self.now += 1_000;
        let ops = flush(&self.conns[i], IDS[i], self.now).unwrap();
        self.post[1 - i].extend(ops);
    }

    /// As one round of sync does it (`round::run`), without the files of the sync folder.
    fn read(&mut self, i: usize) {
        let (conn, ops) = (&self.conns[i], std::mem::take(&mut self.post[i]));
        if !ops.is_empty() {
            apply(conn, &ops, IDS[i]).unwrap();
            let twins = history::same_file(conn, &ops).unwrap();
            apply::list(conn, &twins).unwrap();
        }
        links::follow_courses(conn).unwrap();
    }

    /// The drive of computer `i`: path by path, what changed here or in the cloud since it last
    /// ran is so on both. Of two files with one name, the one here gets another name.
    fn drive(&mut self, i: usize) {
        let here = disk(&self.unis[i]);
        let (seen, cloud) = (&self.seen[i], &self.cloud);
        let paths: BTreeSet<&PathBuf> = here.keys().chain(cloud.keys()).collect();
        let mut all = Disk::new();
        for path in paths {
            let (mine, old, theirs) = (here.get(path), seen.get(path), cloud.get(path));
            let keep = if mine == old {
                theirs
            } else if theirs == old || mine == theirs {
                mine
            } else {
                if let (Some(Some(text)), Some(_)) = (mine, theirs) {
                    let stem = path.file_stem().unwrap().to_string_lossy();
                    let name = format!("{stem}-{}.pdf", NAMES[i]);
                    all.insert(path.with_file_name(name), Some(text.clone()));
                    self.renamed.insert(text.clone());
                }
                theirs.or(mine)
            };
            if let Some(keep) = keep {
                all.insert(path.clone(), keep.clone());
            }
        }
        // a file that stays keeps the folders it is in
        for path in all.keys().cloned().collect::<Vec<_>>() {
            for dir in path.ancestors().skip(1).filter(|d| *d != Path::new("")) {
                all.entry(dir.to_path_buf()).or_insert(None);
            }
        }
        for (path, was) in here.iter().rev().filter(|(p, _)| !all.contains_key(*p)) {
            let path = self.unis[i].join(path);
            if was.is_some() {
                std::fs::remove_file(path).unwrap();
            } else {
                std::fs::remove_dir(path).unwrap();
            }
        }
        for (path, is) in all.iter().filter(|(p, is)| here.get(*p) != Some(is)) {
            let path = self.unis[i].join(path);
            match is {
                Some(text) => write(&path, text),
                None => std::fs::create_dir_all(path).unwrap(),
            }
        }
        self.seen[i].clone_from(&all);
        self.cloud = all;
    }

    /// Everything arrives everywhere.
    fn settle(&mut self) {
        for i in [0, 1, 0, 1, 0, 1] {
            self.send(i);
            self.read(i);
            self.drive(i);
            self.read(i);
        }
    }

    /// The student opens each course whose folder isn't there and chooses the one with its files,
    /// or has a new one made, as the page offers.
    fn find_folders(&mut self, i: usize) {
        let conn = &self.conns[i];
        for id in ids(conn, COURSES) {
            if files::gone(conn, id).unwrap().is_none() {
                continue;
            }
            let wanted: Vec<&String> = links::links(conn, Owner::Course(id))
                .unwrap()
                .iter()
                .filter(|l| l.missing)
                .filter_map(|l| self.linked.get(&l.id))
                .collect();
            let holds = |dir: &PathBuf| {
                let inside = texts(&tree(dir));
                wanted.iter().any(|text| inside.contains_key(*text))
            };
            let offered = files::stray_folders(conn, id).unwrap();
            let r = if let Some(dir) = offered.iter().find(|d| holds(d)) {
                files::choose_folder(conn, id, dir)
            } else {
                files::ensure_course(conn, id).map(drop)
            };
            let r = r.map_err(|e| e.to_string());
            self.log
                .push(format!("{} finds the folder of {id}: {r:?}", NAMES[i]));
        }
    }
}

/// What the student does on computer `i`.
impl Two {
    fn act(&mut self, i: usize) {
        let kind = self.dice.below(15);
        let code = self.dice.of(&CODES);
        let (course, term) = (self.one(i, COURSES), self.one(i, TERMS));
        // the student waits for a course's files before changing its folder
        if (6..=9).contains(&kind) && course.is_some_and(|c| self.awaits_files(i, c)) {
            return;
        }
        let (says, result) = match (kind, course, term) {
            (0 | 1, _, Some(t)) => (
                format!("add course {code} to {t}"),
                self.add_course(i, t, code).map(drop),
            ),
            (2..=5, Some(c), _) => {
                let mut names = vec!["w1", "w2", "講義"];
                names.retain(|n| !self.removed.iter().any(|r| r.starts_with(n)));
                let Some(name) = self.dice.pick(&names) else {
                    return;
                };
                let name = &format!("{name}.pdf");
                (format!("add {name} to {c}"), self.add_file(i, c, name))
            }
            (6 | 7, Some(c), _) => (
                format!("rename {c} and its folder to {code}"),
                self.rename(i, c, code),
            ),
            (8 | 9, Some(c), Some(t)) => (format!("move {c} to {t}"), self.move_course(i, c, t)),
            (10, Some(c), _) => (
                format!("remove course {c}"),
                files::remove_course(&self.conns[i], c, true).map(drop),
            ),
            (11 | 12, ..) => {
                let Some(link) = self.one(i, LINKS) else {
                    return;
                };
                let path = links::link(&self.conns[i], link).unwrap().path;
                let name = path.file_name().unwrap().to_string_lossy();
                self.removed.push(name.into_owned());
                (
                    format!("remove link {link} and its file"),
                    files::remove_link(&self.conns[i], link, true),
                )
            }
            (13, ..) => {
                let Some(t) = self.one(i, EMPTY_TERMS) else {
                    return;
                };
                (
                    format!("remove term {t}"),
                    files::remove_term(&self.conns[i], t),
                )
            }
            (14, ..) => {
                let name = self.dice.of(&["T1", "T2", "T3"]);
                (format!("add term {name}"), self.add_term(i, name).map(drop))
            }
            _ => return,
        };
        let error = result.err().map_or_default(|e| format!(" ({e})"));
        self.log.push(format!("{} {says}{error}", NAMES[i]));
    }

    fn one(&mut self, i: usize, sql: &str) -> Option<i64> {
        self.dice.pick(&ids(&self.conns[i], sql))
    }

    fn awaits_files(&self, i: usize, course: i64) -> bool {
        let links = links::links(&self.conns[i], Owner::Course(course)).unwrap();
        links.iter().any(|l| l.missing)
    }

    fn add_term(&self, i: usize, name: &str) -> Result<i64> {
        let id = courses::add_term(&self.conns[i], "Year 1", name, None, None)?;
        files::ensure(&self.conns[i], Folder::Term(id))?;
        Ok(id)
    }

    fn add_course(&self, i: usize, term: i64, code: &str) -> Result<i64> {
        let id = courses::add_course(&self.conns[i], term, &course(code))?;
        files::ensure(&self.conns[i], Folder::Course(id))?;
        Ok(id)
    }

    fn add_file(&mut self, i: usize, course: i64, name: &str) -> Result<()> {
        let n = self.linked.len() + 1;
        let (text, file) = (
            format!("file {n}"),
            self.dir.join(format!("downloads/{n}")).join(name),
        );
        write(&file, &text);
        let conn = &self.conns[i];
        let dest = files::place(conn, &file, course, "Lectures", true)?;
        let link = links::add_link(conn, Owner::Course(course), "file", &dest, None)
            .map_err(|e| files::undo_place(conn, e, &file, &dest, true))?;
        self.linked.insert(link, text);
        Ok(())
    }

    /// A new code, then "Rename folder to ...".
    fn rename(&self, i: usize, id: i64, code: &str) -> Result<()> {
        courses::update_course(&self.conns[i], id, &course(code))?;
        files::rename_folder(&self.conns[i], Folder::Course(id), code).map(drop)
    }

    fn move_course(&self, i: usize, id: i64, term: i64) -> Result<()> {
        files::move_course(&self.conns[i], id, term)?;
        let _ = files::ensure_course(&self.conns[i], id);
        Ok(())
    }
}

/// What must hold once everything has arrived.
impl Two {
    fn wrong(&self) -> Vec<String> {
        let mut bad = Vec::new();
        if dump(&self.conns[0]) != dump(&self.conns[1]) {
            bad.push("the rows differ".into());
        }
        let trash = texts(&tree(&self.dir.join("trash")));
        for (i, name) in NAMES.iter().enumerate() {
            let here = texts(&tree(&self.unis[i]));
            for text in self.linked.values() {
                if !here.contains_key(text) && !trash.contains_key(text) {
                    bad.push(format!("{text} is lost on {name}"));
                }
            }
            for id in ids(&self.conns[i], LINKS) {
                let path = links::link(&self.conns[i], id).unwrap().path;
                let (want, is) = (&self.linked[&id], std::fs::read_to_string(&path).ok());
                let fine = match &is {
                    Some(is) => is == want || self.told(&path),
                    // removed on one computer while the other changed its course: in the Trash
                    None => !here.contains_key(want) || self.renamed.contains(want),
                };
                if !fine {
                    let (path, at) = (path.display(), here.get(want));
                    bad.push(format!(
                        "link {id} on {name}: {path} is {is:?}, not {want} at {at:?}"
                    ));
                }
            }
        }
        bad
    }

    /// Whether sync lists that two files with this name were added on two computers.
    fn told(&self, path: &Path) -> bool {
        let name = path.file_name().unwrap().to_string_lossy();
        let sql = "SELECT 1 FROM sync_conflicts WHERE tbl = 'links' AND col = 'path'
                    AND kept = lost AND kept LIKE '%/' || ?1 || '\"'";
        let listed = |c: &Connection| c.prepare(sql).unwrap().exists([&name]).unwrap();
        self.conns.iter().any(listed)
    }

    /// Each course has a folder of its own, and there are no others.
    fn untidy(&self) -> Vec<String> {
        let mut bad = Vec::new();
        for (conn, uni) in self.conns.iter().zip(&self.unis) {
            let mut have = BTreeSet::new();
            for dir in ids(conn, COURSES)
                .into_iter()
                .filter_map(|id| folder(conn, id))
            {
                if !uni.join(&dir).is_dir() {
                    bad.push(format!("{} isn't there", dir.display()));
                }
                if !have.insert(dir.clone()) {
                    bad.push(format!("{} is two courses'", dir.display()));
                }
            }
            for dir in disk(uni).into_keys().filter(|p| p.iter().count() == 2) {
                if !have.contains(&dir) {
                    bad.push(format!("{} is left", dir.display()));
                }
            }
        }
        bad
    }
}
