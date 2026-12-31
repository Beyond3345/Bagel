# Bagel

A desktop app for university students: courses and grades, the files and references you use for
each assessment, and your CV, in one native window. Built in Rust with
[GPUI](https://www.gpui.rs) through gpui-kit. Your data stays on your computer, in a SQLite
database you can encrypt.

**Status:** 1.0.0 beta, used on macOS. The Windows and Linux builds are behind and little tested.
Feedback is welcome in Issues.

## What it does

- **Courses and grades.** Terms (semesters, trimesters or your own), courses, weighted assessments,
  what you've banked so far and what you need on the rest to reach a target (as a percentage,
  a GPA or a grade). 4.0, 4.3, 7-point and WAM scales, pass/fail courses, and weights and
  credits with decimals. Today shows what to do next, upcoming
  exams and today's classes from an imported `.ics` timetable.
- **Files.** Link files and folders to courses and assessments, or let Bagel keep an organised
  University folder (`Y1T1/COMP1080/Lectures…`, in English or 中文).
- **Hand in.** Pick the files, see warnings when one looks like the wrong one, and open the hand-in
  page in a window that can only attach those files (macOS). Elsewhere, your browser opens beside a
  folder holding just those files. Bagel keeps a copy of what you handed in.
- **Library.** References and reading, with BibTeX paste and a project `.bib` that stays in step.
  A reference removed from a `.bib` is never removed from Bagel.
- **CV.** Records, applications and letters, exported through LaTeX or Typst styles.
- **Safety.** A password lock with a recovery key, optional database encryption (SQLCipher),
  Touch ID on macOS, automatic backups, and Undo for what you remove.
- **Updates.** Asks GitHub for a new version when it starts and every six hours, and downloads only
  when you say so. Settings › About turns the asking off. Nothing about you is sent.
- **Sync (beta).** Two or more computers through a folder your sync drive already carries
  (OneDrive, Dropbox, Synology Drive). Everything Bagel writes there is encrypted. Tested between
  data folders on one Mac, not yet between two real computers, so keep a backup.

## Download

Installers for macOS (Apple silicon), Windows (64-bit) and Linux (x86_64) are on the
[Releases](https://github.com/Beyond3345/Bagel/releases) page. The beta isn't notarised or
code-signed yet; the release notes say how to open it.

## Build from source

You need the Rust toolchain named in `rust-toolchain.toml`. On Windows also the MSVC build tools
and Perl (Strawberry Perl), for SQLCipher's bundled OpenSSL; on Linux the usual GPUI libraries
(see `.github/workflows/release.yml`).

```bash
cargo run -p bagel          # run
cargo test --workspace      # tests
cargo xtask check-win       # on a Mac: does it still compile for Windows (needs cargo-xwin)
cargo xtask package-mac     # or package-win / package-linux: installers in dist/
```

## The code

- `crates/core`: everything that isn't drawing: the database and migrations, grades, files,
  the Library, CV export, the lock, backups, the updater and sync. No GPUI.
- `crates/app`: the window and screens.
- `crates/xtask`: packaging and release signing.

## Docs

- [`docs/agent-folder-guide.md`](docs/agent-folder-guide.md): for users: give it to an AI agent, and it prepares your university folder for Bagel's import.
- [`docs/sync-plan.md`](docs/sync-plan.md): the organised folder and sync design, and the plan for phones.
- [`docs/build-log.md`](docs/build-log.md): what each phase built and how it was checked.
- [`docs/manual-checklist.md`](docs/manual-checklist.md): checks a person still has to run.
- [`docs/release-notes.md`](docs/release-notes.md): notes for the current release.

## Licence

Copyright © 2026 Beyond3345.

Bagel is free software under the [GNU General Public License, version 3 or any later
version](LICENSE). You may use, study, change and share it. If you distribute Bagel or anything
built from its code, you must do so under the same licence and make the source available.
