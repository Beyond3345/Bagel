//! Random orders of ordinary actions on courses and their files, with real folders in a temporary
//! one, and what must hold after each: on one computer (`one`) and on two that sync (`two`).
//! Every seed always does the same. `MODEL_SEED=7 cargo test -p bagel-core tests_model` runs one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::courses::CourseInput;
use crate::files;

mod check;
mod one;
mod two;

const SEEDS: u64 = 20;
const THREADS: u64 = 4;

/// What a run did, and what was wrong.
struct Run {
    log: Vec<String>,
    bad: Vec<String>,
}

/// Runs every seed, some at the same time, and fails with the steps of the ones that went wrong.
fn run_seeds(run: fn(u64) -> Run) {
    let only: Option<u64> = std::env::var("MODEL_SEED").ok().map(|s| s.parse().unwrap());
    std::thread::scope(|threads| {
        for first in 0..THREADS {
            threads.spawn(move || {
                let mine = |s: &u64| only.map_or(s % THREADS == first, |o| o == *s && first == 0);
                for seed in (0..SEEDS.max(only.map_or(0, |o| o + 1))).filter(mine) {
                    let Run { log, bad } = run(seed);
                    assert!(
                        bad.is_empty(),
                        "seed {seed}:\n{}\n\n{}",
                        log.join("\n"),
                        bad.join("\n")
                    );
                }
            });
        }
    });
}

/// Numbers that look random and are the same for a seed each time.
struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        let mut dice = Self((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        dice.below(1);
        dice
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from((self.0 >> 11) % u64::try_from(n).unwrap()).unwrap()
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> Option<T> {
        (!of.is_empty()).then(|| of[self.below(of.len())].clone())
    }

    fn of<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len())]
    }
}

/// A new folder for one run, with the Trash of this thread in it.
fn home(name: &str, seed: u64) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("bagel-model-{name}-{}-{seed}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("trash")).unwrap();
    let dir = dir.canonicalize().unwrap();
    files::TEST_TRASH.set(dir.join("trash"));
    dir
}

/// Everything in a folder, the folder itself left out.
fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut all = BTreeSet::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(tree(&path));
        }
        all.insert(path);
    }
    all
}

/// Where each text is: every file made here has one of its own.
fn texts(tree: &BTreeSet<PathBuf>) -> BTreeMap<String, Vec<PathBuf>> {
    let mut all: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for path in tree.iter().filter(|p| p.is_file()) {
        let text = std::fs::read_to_string(path).unwrap();
        all.entry(text).or_default().push(path.clone());
    }
    all
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn ids(conn: &Connection, sql: &str) -> Vec<i64> {
    let mut st = conn.prepare(sql).unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.map(std::result::Result::unwrap).collect()
}

fn course(code: &str) -> CourseInput {
    CourseInput {
        code: code.into(),
        name: "Hydraulics".into(),
        credits: 3.0,
        ..Default::default()
    }
}

/// The courses, not the projects.
const COURSES: &str = "SELECT id FROM courses WHERE term_id IS NOT NULL ORDER BY id";
const TERMS: &str = "SELECT id FROM terms ORDER BY id";
const EMPTY_TERMS: &str = "SELECT id FROM terms t WHERE NOT EXISTS
    (SELECT 1 FROM courses c WHERE c.term_id = t.id) ORDER BY id";
const LINKS: &str = "SELECT id FROM links ORDER BY id";

/// Where a course's folder should be, as `<term>/<course>`, without choosing a name for it.
fn folder(conn: &Connection, course: i64) -> Option<PathBuf> {
    let sql = "SELECT t.folder || '/' || c.folder FROM courses c JOIN terms t ON t.id = c.term_id
                WHERE c.id = ?1";
    let name: Option<String> = conn.query_row(sql, [course], |r| r.get(0)).ok()?;
    name.map(PathBuf::from)
}
