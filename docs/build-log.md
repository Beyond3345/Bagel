# Build log

One short summary per phase: what was built, what was checked, what was seen in the app.

## Phase 0 · Decide and spike (8–9 December 2026)
A spike of the window, SQLCipher, the Spectrum link and the course icons on macOS. Decisions since: Bagel separate from Spectrum's crates and packaging; updater kept; Do next ranking revised; 4.0/4.3/7-point/WAM and semester/trimester calendars; CV match tiers 60/20%; 36 px title bar.

## Phase 1 · Core and Courses (9 December 2026)
Built: terms, courses and assessments in core with the plan's rules (weights to 100%, strict dates, "not yet" as NULL, retakes as separate courses); the Do next ranking; the importer for the Python app's JSON and for pasted outline tables; first-run setup (semester or trimester, Term 1 in February or September, 4.0 / 4.3 / 7-point / WAM); term and cumulative GPA, projected where final grades are missing; icon suggestions from course names. App: 36 px title bar, 200 px sidebar with the term switcher, 26 px status bar; Today, Courses, Course (what-if score on any "not yet" cell, paste a table, edit, final grade) and Assessment (status, steps, mark card that shows the effect before saving); icon and colour picker as an overlay that swallows clicks.
Deviation: the plan's schema has no table for an assessment's steps, which render 4 shows; migration 002 adds `steps`.
Checked: cargo fmt, clippy -D warnings (pedantic), 29 tests. Launched Bagel.app in dark mode on invented sample data: first-run screen, Today, Courses, Course and Assessment each match renders 1-4 in layout and wording. Clicking Start on the first-run screen in the background worked; later clicks could not be seen because the window was on another Space, so screens were opened with `BAGEL_OPEN` instead.
Not yet: working files and references on the Assessment screen, the Course page's other two tabs, Library and CV in the sidebar (Phases 2 and 3).

## Phase 2 · Working files and Library (9 December 2026)
Decision (owner, 9 Dec): a link can be any folder or file, not only a Spectrum project: a Word report, a spreadsheet, a Python or CAD folder. An assessment or course takes several links, each with an optional nickname and comma-separated tags (migration 004 adds `links.label` and `links.tags`). Rows show the nickname, else Spectrum's project name, else the file name; icons follow the file type (code, CAD, spreadsheet, plain file, folder); a folder takes the class of its first recognised file. Choosing several files at once links them under their own names; choosing one asks for the nickname and tags. Continue working on Today lists linked files as well as folders. The palette finds links by nickname, tag or file name.
Built: links relative to a base folder with freshness and Relink; the link sheet (Spectrum projects by likely match, any folder or file, a naming step, rename and retag); Working files on Assessment, a Notes and folders tab and a Library tab on Course, Continue working on Today; the Library (Material and References views, Paste BibTeX, item form, notes); the References card on Assessment, which follows the linked project's .bib (Sync now, amber "removed" rows with Unlink, add from Library or pasted BibTeX, naming the file first); palette results for links and Library items.
Checked: fmt, clippy -D warnings, workspace tests. Launched Bagel.app on invented sample data at 1030x660, 860x520 and 1600x1000: Assessment (five links of different types, one missing), the rename sheet, the add-reference sheet, Course's three tabs, Today, Library and References all match renders 4, 5, 6 and 10 in layout. Fixed after looking: the "/ 100" beside the score wrapped into a column; tag chips squeezed a row's detail line (moved beside the name); "+ +" on the add rows; the Course tab bar stretched full width; the add-reference sheet was blank with an empty Library.
Not checked here: typing into fields (background typing does not reach GPUI's text inputs), the system file dialog, and opening a folder in Spectrum: added to the manual checklist.

## Phase 3 · CV core (9 December 2026)
Built in core (`cv`): profile with photo, contact lines, sections in a main or side column, records with stacked earlier roles and project links, skills and languages, files kept inside the database, people, reference letters, applications with deadlines for Today, the 60/20 three-tier match, export (cv-data.tex or cv.json, a plain built-in style per format, cover letter parts and a body file created once), Save as CV record, and import from .txt, .md and .docx.
Deviations: migration 005 adds `applications.subject` (the cover letter's subject line; blank prints "Application for <title>"). The data file defines four macros beyond the contract, `\cvsummary`, `\letterrecipient`, `\letterdate`, `\lettersubject`, and `\cvphoto` when there is a photo; project links print as `\href` in `\entry`'s date slot. An application's folder is a `links` row with `application_id`; `links::Owner` keeps its two variants. Contact kinds are checked in code, not by the schema. The .docx reader is a small zip and XML scan on `miniz_oxide`, already in the tree, instead of `zip` and `quick-xml`.
Checked: cargo fmt, clippy -D warnings (pedantic), workspace tests. The built-in LaTeX style compiled with XeLaTeX and the Typst style with typst on invented data, Chinese name included.

## Phase 3 · CV screens (9 December 2026)
Built in the app: the CV with four tabs (renders 7 to 9). Records: profile and contact lines, folding sections (main or side column), records with stacked earlier roles, files kept inside Bagel and "Used in", skills with a rating or a note. Letters, Applications, People. One application: the advert's keywords (remove one and the match reruns), records ranked by score with a tick to include, letters, files and its Spectrum folder. The export sheet (LaTeX or Typst, built-in or your style folder, the target folder) and an import sheet. "Save as CV record" on a graded assessment, applications due on Today, CV hits in the palette.
Deviations: the export always writes the CV, the cover letter and the letter-and-CV, so the sheet has no choice between them; styles come from a folder you choose (no reader for Spectrum's template list yet); bullet lines and links are one per line in a text area; records keep date order and can't be moved between sections; a few deletes are one click, as in the Library.
Checked: cargo fmt, clippy -D warnings, workspace tests; launched on invented CV data at 860x520 and 1600x1000 (records, one application, the export sheet). Not checked: the real CV giving the same page as the owner's cv.tex, and one real application end to end (manual checklist).

## Phase 4 · Safety core (9 December 2026)
Built in core: `lock` (a `bagel-lock.json` beside the database holding the Argon2id cost and the key wrapped by the password and by the recovery key with XChaCha20-Poly1305, plus encrypted, touch_id and idle_minutes; a sealed empty message tells whether a key belongs to the file), the keychain copy through security-framework on macOS, `encrypt_db` / `decrypt_db` over the Phase 0 `sqlcipher_export` switch (the check now compares `user_version` too), and `backup` (backup to a folder with the lock file beside it, restore that keeps `bagel.db.before-restore`). `db::open` turns "file is not a database" into plain words. Dependencies added: argon2, chacha20poly1305, getrandom, zeroize, security-framework (macOS); argon2 is built optimised in debug builds.
Deviations: `db::open(path, Option<&Key>)` already did what `open_with_key` was to do, so it kept its name; `db::Key` is now `Zeroizing<[u8; 32]>`. `change_password` takes the unlocked key rather than the old password, so the forgotten-password path (recovery key, then a new password) uses the same call. Added `new_recovery_key` (Settings' "Save recovery key" when encryption is turned on later), `set_touch_id` and `unlock_backup` (a backup's own lock file, for a second computer). Restoring an encrypted backup whose key is not the current lock's installs the backup's lock file (the old one kept as `.before-restore`), so the password is the one from when the backup was made. Recovery keys are 160 random bits in Crockford base32, eight groups of four. `main.rs` is unchanged: a plain, unlocked install opens as before.
Checked: cargo fmt, clippy -D warnings (pedantic), workspace tests (lock, both encryption directions, plain and encrypted backup round trips, a second-computer restore, a newer `user_version` refused). Not checked: the keychain itself and the Touch ID prompt (manual checklist).

## Phase 4 · Settings, lock screen and backup in the app (9 December 2026)
Built in the app: the lock screen (render 12: password, the recovery key path, a Touch ID prompt that then reads the key from the keychain, an empty title bar so nothing behind it shows), a `Root` view that opens the database only after unlock and locks on idle or on Lock now, and Settings (render 11) with search across six panes: Appearance (theme, colour style and error style, all saved and applied at launch), Courses and grades (calendar, year start, grade scale with a confirm, bands), Spectrum (base folder), Security (lock, password, recovery key, encryption, Touch ID, idle minutes), Backup (folder, back up now, restore) and About. The status bar shows the lock state.
Deviations: turning encryption on or off and restoring need the database closed, so Settings writes `bagel-pending.txt` and quits; the next open finishes the step before opening the database. Argon2 runs on a background task so the window keeps drawing.
Checked: cargo fmt, clippy -D warnings, workspace tests; launched on scratch data, plain and encrypted, at 860×520 and 1600×1000 (lock screen, every Settings pane, the security sheets, band fields stacked under their label when narrow). Not checked: typing a password (the test driver cannot type into password fields), idle lock timing, the keychain and Touch ID (manual checklist).

## Phase 5 · Ship (9 December 2026)
Built: the updater, which makes Bagel's only network calls (since December 2026 the hand-in window also goes online, only when opened). Core `update` reads the latest release's `latest.json` only if its Ed25519 signature matches the key compiled in from `assets/update-key.pub`, compares versions (a pre-release is offered only to a pre-release), and downloads the installer, keeping it only when its size and SHA-256 match. The app checks at launch and every 6 hours (a failure retries after 30 minutes) and shows a status-bar notice and an Updates row in Settings › About. Download opens the verified installer. Packaging is `crates/xtask`: `package-mac` (release build, bundle with icon, codesign with hardened runtime, DMG, notarytool and stapler), `package-win` (an Inno Setup script, built and signed on Windows), `package-linux` (tar.gz and .deb), `make-manifest`, `sign-manifest` and `update-key`. The icon comes from the logo (`assets/logo`; the final design replaced the placeholder and now also shows on the lock screen).
Deviations: the updater opens the downloaded installer rather than swapping the running app, so the user finishes the install. A build without the key says it can't check and links to the release page. The release key is not created: where it is kept is the owner's decision.
Checked: cargo fmt, clippy -D warnings, workspace tests (signature accepted and refused, version order, a download kept or deleted by its hash over a local server). A live check against GitHub with a throwaway key reached it: no release exists yet, and the 404 now reads as "no update file yet". `cargo xtask package-mac` made a 14.3 MB DMG signed ad hoc. The DMG mounted, and its app opened on Today. Not checked: Developer ID signing, notarisation, Windows and Linux packages, a real update (manual checklist).

## Custom terms, exam periods and the timetable (owner request, 9 December 2026)
Built: first run asks for the year's terms directly: Semesters (2), Trimesters (3) or My own (1 to 6), each row with a name, start and end date, and an optional exam period, prefilled back to back from a start date the user can change ("Space out from the first start" refills from row 1). Migration 006 drops the stored calendar and Term 1 month (they no longer drive anything), adds `exam_starts`/`exam_ends` to terms and a `classes` table. Terms can be edited on Courses (Edit on each term), which shows the exam dates; Today shows an amber "Exams start in N days" / "Exam period until …" tag from four weeks out. Courses › Import timetable reads an .ics file (core `timetable`, no new crate): folded lines, quoted TZIDs, weekly RRULE with BYDAY/INTERVAL/UNTIL/COUNT and EXDATE, written out to the end of the last term; each class is linked to the course whose code is in its title, and a new import replaces the old timetable. Today lists today's classes. Planned with a Fable subagent.
Deviations: dates are typed YYYY-MM-DD (the kit's date picker uses another date library). Settings no longer has the calendar choice, only a pointer to Courses. The .ics reader takes a TZID time as local time, skips all-day events, cancelled events and moved single meetings, and keeps only the first meeting of non-weekly repeats.
Checked: fmt, clippy -D warnings, workspace tests (default terms never overlap, the exam notice before/during/after, exams outside a term refused, first run with three custom terms, an .ics with a folded line, quoted TZID, BYDAY+COUNT, EXDATE and an all-day event, import linking and replacing). Launched: a v5 scratch database migrated; first run with My own × 6 at 860×520 (one-sided exam dates refused, then saved; Today showed the exam period); Courses with the edit form, Today with classes at 860×520 and 1600×1000; Settings › Courses and grades. The file dialog for Import timetable was not driven.

## Organised University folder (sync plan steps 1–4), 9 December 2026
- Paths: Windows paths read as absolute on any OS; base folder matched case-insensitively on Windows and macOS; NFC; non-Unicode paths refused.
- Migration 007 (`terms.folder`, `courses.folder`); `core::files` with the safe-name rules (AUX, `_vti_`, `~$`, desktop.ini, `@eaDir`, 80-byte cap), folder creation, rename, copy/move into a subfolder.
- App: first-run "Your files" choice, Settings › Files (folder, mode, English/中文 subfolders), course folder bar (Open folder, Add file, Rename folder), Library "Move into <course>/<subfolder>".
- Owner's addition: deleting a course, an emptied term, a link or a Library item moves what it had inside the course folders to the Trash (`trash` crate), never outside them and never permanently.
- A failed save after a move now moves the file back (found while testing with a bad seed row).
- Checked at 860×520 and 860×900 with a `OneDrive - 個人/大學` folder: folders made, file moved, course removed to Trash, outside file untouched. Native pickers: manual checklist.

## Sync between computers (sync plan steps 5–15), 9 December 2026
- Ids: every insert now takes `db::new_id()` (time-ordered, unique across devices, below 2^53 so JSON keeps them exact). Migration 008 gives `library_uses` and `application_items` real integer keys and adds the sync tables.
- Core `sync`: TEMP triggers capture changes per field (installed at every open while sync is on), a hybrid clock stamps them, `apply` merges per field (newer stamp wins; a conflict is listed only when both sides changed the field before syncing), deletes win and keep what was removed for 30 days, children that arrive before their parent wait, and clashing names get " (2)".
- `sync::vault`: `<folder>/.bagelSync` with `bagel-sync.json`, `devices/`, `log/<device>/<seq>.ops` and `snap/`, every file sealed with XChaCha20-Poly1305 under the sync key with its name bound in. Each device writes only files named with its own id; stray copies and half-arrived files are skipped; batches are applied in order per peer and deleted once every registered device has read them. A batch from a newer Bagel waits with "Update Bagel".
- App: Settings › Sync (Turn on, Join with a sync code (backs up first, then replaces), Add a device (snapshot + code), Devices with Remove and a 60-day tag, Conflicts, "Changed by sync" with Restore), status bar "Synced HH:MM", sync at launch, 5 s after a change, every 60 s and on quit, paused while locked. Changes that arrive reload the open screen unless a field is being typed in.
- References (owner's rule, already true, now written down): reading a `.bib` never deletes from the Library (an entry gone from the file only marks that use), and Bagel only appends to a `.bib`. Since 31 December 2026 every `.bib` the document loads is followed, not one (see `docs/sync-plan.md`).
- Deviations: attachments and the CV photo travel inside the change files (no separate blob files yet); the sync code is the key itself (13 groups of Crockford base32) and stays viewable in Settings; sync runs on the main thread (fine for small files; a slow online-only drive could stall it a moment).
- Checked: fmt, clippy, tests (two devices merging, delete vs edit, child before parent, name clash, two devices through a folder with a wrong code, stray copies, cleanup, the newer-version gate and Remove device, the sync code round trip). In the app on two scratch data folders sharing `OneDrive - 個人/大學/.bagelSync`: turned on, added a device, joined (data replaced, backup made), renamed a term on one and saw it on the other; Settings › Sync at 860×520 and 1600×1000. Not checked: two real computers over OneDrive (manual checklist).

## Target GPA, due times and Library–course linking (owner, 9 December 2026)
- Built by the owner (commit ce2f52f): a course target can be typed as a percentage (`80`, `80%`), a GPA (`3.7`) or a grade letter (`B+`) and is stored as a percentage, shown with its grade and GPA (`grades::parse_target`, `target_label`). Assessments have a due time beside the date, with a month-grid calendar picker (`app/calendar.rs`). Library items can be linked to and unlinked from a course, from the course's Library tab (with a search picker) and from the Library item's form.
- The release update key is in `assets/update-key.pub` (commit 7780ebe).
- Afterwards: the course's Library tab and picker moved to `screens/course/material.rs` to keep `course.rs` under 500 lines; no behaviour change.
- Checked: fmt, clippy -D warnings, workspace tests (including `parse_target_accepts_percent_gpa_and_grade`); the course page launched at 860×520 after the split.

## 1.0.0-beta.1 release setup (9 December 2026)
- Windows, checked against the list of problems Spectrum hit: release builds open no console window (`windows_subsystem`); Settings › Sync reads the computer name from `COMPUTERNAME` instead of running `hostname`; the C runtime is linked statically (no Visual C++ redistributable needed); the icon is embedded in `bagel.exe` as resource 1, which GPUI uses for the window and taskbar (`embed-resource`, Windows build only); the installer closes a running Bagel before replacing it and refuses a second copy of itself (`SetupMutex`), and the Windows file version is numeric. Already fine: no `canonicalize` (so no `\\?\` paths), title-bar controls and overlays occlude and stop propagation, Microsoft JhengHei UI for Traditional Chinese, data in `%APPDATA%` apart from the install folder.
- Linux: the .deb version uses `~` (`1.0.0~beta.1`) so 1.0.0 upgrades it. macOS: `CFBundleVersion` is the numeric part.
- `.github/workflows/release.yml`: on a `v*` tag, tests and packages on macOS 14, Windows and Ubuntu 22.04, then signs `latest.json` with the `BAGEL_UPDATE_KEY` secret and makes a draft pre-release with `docs/release-notes.md`.
- Checked: fmt, clippy, tests; `package-mac` made a 15.5 MB DMG whose app opened showing 1.0.0-beta.1. Windows and Linux are built and tested only in CI.
- Known: the repository is private, so the downloads and the updater's `latest.json` aren't reachable by others until it (or a releases-only repository) is public. The updater reads `releases/latest`, which skips pre-releases: beta users are offered 1.0.0, not later betas.

## Projects, folder import, course guide and lecture tabs (owner, 10 December 2026)
- Projects, societies and competitions: migration 009 rebuilds `courses` so `term_id` may be NULL and adds `kind` (`course`, `project`, `society`, `competition`); the migration runs with foreign keys off and checks them before committing. A project is a course row with no term, credits or grade; its deadlines are weight-0 assessments with a Mark done toggle, they rank on Today with a fixed weight of 10, and Continue working includes its links. New Projects page and sidebar section.
- Removing a course or project that still has assessments now asks inline ("Remove with 3 assessments" / "Keep it") instead of an error that only showed once.
- Settings › Courses and grades › Run setup again: the first-run screen filled with the latest year's terms, the grading system and the folder. A term with the same year and name gets new dates, nothing is deleted, and the bands reset only when the grading system changes.
- Settings › Files › Import a folder (`files::adopt`): reads `Y<year>T<term>` folders and asks, step by step, what each term is called, which course-code folders to add (with names and credits), what every other folder is (skip, course, project, society, competition; one name across terms is one project), and whether to organise the folder. Nothing is moved or renamed; terms and projects already in Bagel are matched. Setup offers the import when the chosen folder already has term folders.
- A course now adopts an existing folder whose name is its code once spaces and case are ignored (`ELEC 1010SEF`), instead of making a second one.
- Course page: Course guide and Course notes slots (links tagged `course guide` / `course notes`, Spectrum projects included) and Lectures and Tutorials tabs listing the files in the matching organised subfolder and any folder linked with that tag, newest first. Notes and files shows the remaining links.
- Split for the 500-line rule: `courses/projects.rs`, `course/standing.rs`, `import_folder/steps.rs`, the sidebar row into `shell/chrome.rs`.
- Checked: fmt, clippy, tests (migration with old rows and children, projects across terms, remove with assessments, importing a sample University folder twice). In the app on scratch data and a sample folder: the import end to end (2 terms added, 1 matched, 5 courses, 4 projects, no duplicate folders), the Lectures tab, a project's deadlines and Mark done, the remove question, Today with project deadlines, Setup again; the course page at 860×520.

## Importance on project deadlines (owner, 10 December 2026)
- A project deadline gets an importance when it is set or edited: Low, Normal, High or Critical, stored in its weight column as 5, 10, 20 or 40 (project deadlines have no 100% cap). Deadlines made before this count as Normal.
- Ranking: importance ÷ days left (the same formula as assessments, so a deadline climbs as it nears), doubled in the last 3 days (`next::URGENT_DAYS`).
- The deadline table and Today show the level; a deadline's page says Mark done and Remove deadline.
- Checked: fmt, clippy, tests (no cap, Critical above Low on the same day, the 3-day doubling); in the app: picked Critical on the add row and in the edit panel, and Today put it above a 10% quiz due sooner.

## Agent folder guide and `bagel-course.txt` (owner, 10 December 2026)
- `docs/agent-folder-guide.md`: instructions for an AI coding agent (Claude Code, Codex, Antigravity) to restructure a University folder into the `Y<y>T<t>/<course code>` layout before the import. The agent plans first, asks before each move, never deletes anything, and logs each move so it can be undone. It writes a `bagel-course.txt` per course from the course guide and the user's answers, and matches each assessment's working files (tex, docx, pdf…) to it.
- `bagel-course.txt` (`files::adopt::parse_course_file`): `name:`, `credits:`, `target:` and `grade:` lines, then the paste-table rows with an optional `8/10` score and a `;`-separated list of files relative to the course folder. When the import adds a course, it reads the file: name and credits pre-fill the courses step, assessments are added with their scores, and each listed file or folder is linked to its assessment. Rows Bagel refuses (over 100%, no date, a missing path) are skipped and listed on the Done screen.
- Checked: clippy, tests (import with a course file: 3 of 4 rows added, a 5% bonus over 100% skipped, a score marked graded, the target and grade set, a file and a folder linked); in the app, a scratch course with a file: name and credits pre-filled, "3 assessments from bagel-course.txt", Assignment 1 graded 17/20 with its folder linked, the missing folder listed as skipped.

## Courses with only a final grade (owner, 10 December 2026)
- Many universities release only a final grade: no course mark, no assessment marks. `grades::parse_final` reads the grade as a letter in any case (`b+` → `B+`) or as its grade points (`3.3` → `B+`), and on WAM as a mark from 0 to 100; anything else is refused with the list of grades. It is used everywhere a final grade is set (the course edit panel and `bagel-course.txt`), so the GPA always finds the band.
- Once a course has a final grade, its pending assessments become submitted, so Today doesn't flag them as overdue. The course page replaces the three standing tiles with one Final grade tile (grade and points), and unmarked rows show "–" instead of "not yet".
- An import with a bad `grade:` line lists it as skipped instead of stopping the import.
- The agent guide says to write only `grade:` when marks were never released, never to invent marks, and that a term GPA alone can't be stored.
- Checked: clippy, tests (letter, points, WAM, a refused grade; an import where the final grade closes unmarked work); in the app at 860×520, a course with a final grade and one marked assessment.

## 1.0.0-beta.2, Mac only, built locally (owner, 10 December 2026)
- Built on the owner's Mac with `cargo xtask package-mac` (ad hoc signed, not notarised), published as a pre-release by hand with the release workflow turned off during the tag push, so it used no GitHub Actions minutes. Windows and Linux stay on beta 1 until the features are finished (the owner's call).
- No `latest.json`: the Keychain entry "Bagel update signing key" holds the placeholder `<seed>`, not the seed, and the real seed is only in the Actions secret. The updater reads `releases/latest`, which skips pre-releases, so no beta is offered a beta anyway.

## GPUI 0.3.0 and GPUI Kit 1.0.0 (owner, 18 December 2026)
- `gpui-kit` 0.11.0 → 1.0.0. Its default backend is now the official `gpui` 0.3.0 from zed-industries (0.11 used the `gpui-pre` 0.3.14 fork). This moves Bagel off Spectrum's GPUI pins.
- Rust 1.99.0 → 1.100.1 (`gpui-macros` 0.3.0 uses `str::trim_prefix`).
- The one API change: `open_window` now returns a task, since GPUI 0.3 opens windows asynchronously; `main` awaits it and quits if the window can't open.
- Clippy 1.100's `map_unwrap_or` now covers `map(..).unwrap_or_default()`, rewritten as `map_or_default`/`map_or_else` with `clippy --fix`. `grades.rs` tests moved to `grades/tests.rs` (it was 520 lines).
- Checked: fmt, clippy, tests; in the app on fresh scratch data: Today at 1600×1000, Settings and Projects at 860×520, typing into a field, adding a project, the deadline row, the command palette. Not checked: Windows and Linux builds.

## Design principles (owner, 18 December 2026)
- The owner's UI principles are weighed one by one in `docs/design-principles.md`: which Bagel uses, where, and which it leaves out (icon blur, classic animation principles) and why.
- `motion.rs`: one duration (180 ms, ease-out), an icon pop and a clipped reveal, all through GPUI's animation APIs, so the system's reduced-motion switch turns them off.
- Pops confirm Mark done / Undo on deadlines, the newly added row, Mark submitted (the header badge) and ticking a step. Edit and paste panels open with a reveal, as do Library groups and CV sections opened by hand.
- Rubber band and overlay scrollbars on the main pages (`overflow_y_scrollbar`).
- Fitts: buttons are 28 pt tall and icon-only ones at least 28 pt wide; row actions ("Mark done", "not yet") and step boxes get padded hit areas.
- Jakob: ⌘, (Ctrl+,) opens Settings; section labels lost their chevron, since they don't fold.
- Postel: due dates take `11 Dec`, `Dec 11, 2026`, `2026/12/11`, `2026-1-5` and a time like `9:30`; day/month slashes stay refused as ambiguous. Placeholders say so.
- The due-date calendar is now a popover (owner's report: it opened as a big empty block in the form).
- Checked: fmt, clippy, tests (date forms and refusals, the pop curve); in the app at 1600×1000 and 860×520: labels without chevrons, a deadline typed as "20 Dec" saved as 20 Dec, the calendar floating over the page and filling the field.

## Hand in with the right file (owner, 23 December 2026)
- Why: students got 0 because the wrong file was attached. An assessment (or project deadline) now has **Hand in**: choose the file, see its folder, size, age and warnings (named for another assessment or course, already handed in elsewhere, a newer version beside it, a source edited after its PDF), open it to check, and paste the hand-in page's link, which is kept per assessment. Warnings never block; a missing or empty file does.
- **Open hand-in page** copies the file alone into `hand-in/<assessment>/` in Bagel's data folder and opens Bagel's own window (macOS, `WKWebView`, new crate `objc2-web-kit`). WebKit asks the app what a page's "choose file" button returns, and the answer is always that copy (since 1 January 2027 a hand-in can hold several files, see below); dropped and pasted files are refused. **Use my own browser** opens the system browser and shows the copy's folder, for sign-ins that refuse embedded browsers, and for Windows and Linux.
- Network: this window goes online, only when opened, and only to https pages. Bagel itself sends nothing and never reads or stores a password; WebKit keeps the sign-in cookies, as a browser does. The window always shows the page's host.
- Bagel never decides that a file was handed in. The student checks the page, then marks it submitted; Bagel records the name, time and SHA-256 and keeps that copy as proof (**Show the copy**) until a newer one is marked submitted. Every "Mark submitted" (the panel, the header, Today, a project's table) records the copy that is out. "I didn't hand it in" forgets it.
- Found in the running app and fixed the same day: while the panel is open, a problem shows at its top and the page scrolls to it (it was below the fold at 860×520); coming back to the page chooses the file the copy was made from again, or shows the list if that file is gone. Both checked in the app at 860×520.
- The name, time, hash and link sync; the copy stays on this device as a plain file, even with the database lock on, and stays on disk when the assessment is removed. Locking Bagel closes the window.
- Checked: fmt, clippy, tests (the file checks, staging, keeping and recording, links, migration of an old database, the scheme and pasteboard rules); a test program drove the window against a local page (file button, alerts, keys, links, a pop-up).
- Not checked: a real university site, any real sign-in, Windows and Linux builds. The panel had not been looked at in the running app when this was written.
- Known gaps: a page's own Paste button can still read a copied picture (never a file) after macOS asks. Some script-filled sign-in pop-ups need the student's own browser.

## No idle lock during a hand-in (23 December 2026)
- The idle lock counted only input in Bagel's main window, so a long upload could lock Bagel and close the hand-in window part-way. While that window is open the idle lock now waits; once it closes, the full idle time starts again (to within the 30 s check). Lock now still locks and closes it.
- Checked: fmt, clippy, tests. Not checked: the timing in the running app (manual checklist).

## Sleep counts for the idle lock (23 December 2026)
- Rust's `Instant` stops while a Mac sleeps, so Bagel could wake unlocked after hours, and the first click then started the idle time afresh. The idle time now also reads the wall clock and takes the longer of the two. A clock set back leaves the time awake; one set forward locks early at worst.
- Bagel checks as the Mac wakes (GPUI's `on_system_wake`), not up to 30 s later. A click or key that arrives after the idle time has passed locks Bagel and does nothing else. (Keyboard shortcuts run before that check, as before: they neither lock nor count as activity.)
- Decided, for a hand-in: if the Mac sleeps past the idle time with the hand-in window open, Bagel locks on wake and closes that window, since the person walked away. The copy in `hand-in/` stays; anything typed on the page is lost. Time awake with the window open still doesn't count, and a shorter sleep starts the idle time again on wake.
- macOS wakes briefly by itself while asleep; a check that runs then no longer forgets the sleep so far.
- Checked: fmt, clippy, tests (the time sums). Not checked: a real sleep and wake (manual checklist).

## 1.0.0-beta.3, Mac only, built locally (owner, 23 December 2026)
- Same recipe as beta 2: `cargo xtask package-mac` (ad hoc signed, not notarised), a pre-release made by hand with the release workflow turned off during the tag push. No `latest.json`, since the updater skips pre-releases.
- Not checked before release: handing in on a real university site, and a real sleep and wake (both in the manual checklist).

## Audit fixes and improvements (owner, 26 December 2026)
"Fix the bugs and build the improvements." An audit of 1.0.0-beta.3 found 16 ways to lose data or be locked out, 44 important faults and a list of smaller ones and improvements. Eight lanes fixed the faults, each reviewed and repaired; they were merged with a full gate after each; two lanes then built the improvements; five reviews of the whole branch found one blocker (a course moved out of a term was lost when the emptied term was removed) and about 50 smaller faults, which were repaired and reviewed once more. Branch `audit-fixes`, 120 commits before this entry, nothing released yet. The reasons for single choices are in the commit messages.

**Data file, lock and backups**
- **Restore** checks the chosen backup first (whole, Bagel's, not from a newer Bagel, its own password when encrypted), shows its date, version, terms and courses, then closes the data, restores and opens it again without a restart. `bagel-pending.txt` is gone. The current data is kept as `bagel-before-restore-<time>.db`; an interrupted restore is finished or undone at the next start (`backup::recover`). A restore turns sync off, and this computer joins again under a new identity.
- **Before an update** changes the data file, a checked copy `Bagel-before-update-<time>.db` goes to the backup folder, or to Backups beside the data when that folder is away. No copy, no update, and Bagel says why.
- **Automatic backups**: weekly by default (Off, Daily, Weekly), the last five kept (and since 1 January 2027 the last of each of the six months before), never of damaged data. Names carry a tag, so two computers can share a folder.
- **Data that can't be opened** gets its own screen with the reason, Try again, Restore a backup and Show data folder, instead of "Bagel is locked".
- **The recovery key** works wherever the password is asked for. A new one is shown over any page, and saving it to a file reports the result. After encrypting, Bagel lists the copies that are still readable; it deletes none.
- Migrations: 011 (`sync_safety`) and 012 (`courses.archived`).

**Sync**
- Changes are numbered into `sync_outbox` in one transaction and leave it only when their file is written and flushed, so a full drive, a missing folder or a crash sends the same batch again. Batches are not deleted while a computer may still be joining.
- A computer that missed something knows it and is told to join again. A removed computer finds a mark in the folder and stops. Joining is all or nothing.
- A row brought back (Restore, grade bands, settings) keeps its id. What was moved out of a term, section or person survives its removal. Swapped names are no conflict. The rules are in `docs/sync-plan.md`.
- Settings › Sync asks before joining and before Remove, and shows for each computer when it last synced and when its changes last arrived. Turning sync on where a `.bagelSync` already is offers to start a new one; the old folder is renamed beside it, never deleted.
- The data file is newer than beta.3's, so a computer on beta.3 shows "Update Bagel" and waits. Fixed data written by beta.3 (`core/src/sync/beta3/`) is opened and read in the tests.

**Files, folder import and timetable**
- Links and Library files follow a renamed or moved term or course folder. A file or folder something else uses is only unlinked; otherwise Remove asks between Unlink only and Move to Trash. Bagel doesn't make a missing University folder again.
- With sync on, a relink outside the University folder is kept for that computer (`link_local_paths`).
- The import uses the user's own folders, shows what it read from each `bagel-course.txt` and lists what it can't read. The file can be read again: that asks first and only adds.
- **Changed decision:** a moved class now shows at its new time (it used to be left out). Classes given in UTC land on the right local day.

**Courses and grades**
- **Decimals** in weights and credits, with a point or a comma, to two places. No schema change: SQLite keeps 12.5 in the same column. Sums from 99.8 to 100.2 count as 100.
- **Pass, Fail and Withdrawn** as final grades. A pass earns credits. Fail is the scale's failing grade when it has one; on WAM it is left out. A withdrawal counts nowhere.
- Several what-if scores at once, and a panel with what each grade needs. Scores can be typed as 17, 17,5, 8/10 or 85%.
- Changing the grading system first lists the final grades it would drop or change. A course and its final grade save together. Clearing a final grade puts back only the work that setting it had marked submitted.
- **Dates without a year** follow the course's term, else the nearest date in an outline or the next one in a form. Dates outside this year show the year. More forms are read (`5pm`, `Fri 11 Dec 2026`, `2026年12月11日`).
- A pasted table is added whole or not at all, with every wrong row listed, and cells that weren't used are named.
- Archive a project, move a course to another term (folder and links too), remove an empty term, change an assessment's kind.

**Library and CV**
- A reused citation key makes a new item instead of overwriting another work; in doubt both are kept. A renamed `.bib` keeps its items and notes. `@string` names are written out, accents and Greek are kept.
- CV forms save only the fields that were typed. An opened attachment is a private read-only copy, deleted on lock and quit. Each application has its own export folder, and a style folder never brings a letter, a photo or data of its own.
- Full CV export without an application, records moved between sections, applications duplicated, better matching of Chinese adverts.

**Undo and unsaved work**
- **Undo** in the status bar for ten seconds, and with ⌘Z outside text fields, for removals and Mark submitted or Mark done. Core notes the rows an action deletes or changes with temporary triggers and puts them back under their own ids; files come back from the Trash. On macOS Bagel moves files to the Trash itself, so on some systems Finder's Put Back is missing for them.
- Every form has the keyboard in its first field, saves with Enter and closes with Escape. Leaving a page or quitting asks when typed text would be lost; Library notes and CV forms save by themselves.
- A change from another computer no longer rebuilds a page with an open form: the status bar offers Reload.

**Window, keyboard and updater**
- A Mac menu bar; closing the window quits. Buttons and rows take Tab, Return and Space and have a role and a name; Tab stays inside a sheet. Greys meet 4.5:1 in both themes (a test checks it). The window's place is remembered. Search matches words in any order.
- An update download that stalls gives up after 30 seconds, can be cancelled and tried again. The installer waits in Bagel's own data folder and is checked again before it opens. In the release workflow the signing key reaches only the signing step.
- The hand-in window asks before closing while a file may be uploading; Settings › Security can forget its sign-ins.
- Setup can be run again without doubling terms, and first run offers "I already use Bagel".

**Checked** on macOS only: fmt, clippy with warnings as errors, 304 tests (30 app, 272 core, 2 xtask). They include three databases making random edits, deletes and restores with files arriving late and in any order. Of the audit's 27 proof tests, 23 pass as written; the other four (a04, a11, a13, a23) describe behaviour that was changed on purpose, and each has its own test.

**Not tested:**
- **Parts of the running app.** The main screens were opened on macOS with made-up data at 860×520 (some at 1600×1000 and in dark), Mark submitted and Undo were tried, and a data file made by beta 3 was opened. Typing, the lock, encryption, restore, file pickers and the hand-in window were not tried there; the rest was judged from the code and headless tests.
- **Windows and Linux.** Not compiled and not run.
- **A real Moodle**, Canvas or Blackboard hand-in.
- **Two real computers** over a real sync drive, and a computer still on beta.3 sharing a folder with this version.
- The release workflow, a real update, and a screen reader.

What to try is in `docs/manual-checklist.md`, most important first.

**Known gaps**
- Quitting from the Dock, logging out, or quitting while locked doesn't ask about an open form. From the Dock and at log-out, what saves by itself (Library notes, CV forms, a renamed step) is still saved; any other open form, or a CV form with a wrong field, is lost.
- Three computers: one moves a course, a second then removes the emptied term, and the drive brings the removal to the third a round before the move. The third then removes the course everywhere. Restore under "Changed by sync" there brings it back (`docs/sync-plan.md`, risks).
- An update of the data file that keeps failing leaves one more `Bagel-before-update-…` copy at each try. Bagel never deletes these copies.
- If two computers change the grading scale before they sync, one scale wins whole. Turning sync off doesn't send changes that were still waiting.
- A time zone name in an `.ics` is read as local time, and "this and all following" moves only one class.
- Once an update is on offer, Bagel doesn't look for a newer one until it is opened again. With every notice showing at once, the status bar may be too wide at 860×520. Both come from reading the code.
- Left out on purpose: tests on every push, because they would use GitHub Actions minutes.

## The import reads the whole folder (owner, 27 December 2026)
`docs/agent-folder-guide.md` is now one complete guide for an agent that prepares a university folder: what to look up, what to ask, the layout, how links work, and a final check. It is kept current by a rule in `CLAUDE.md` and the test `the_agent_guide_matches_bagel`.
- New `bagel-setup.txt` at the top of the folder: grading system, changed bands, and each term's name, dates and exam period. New lines in `bagel-course.txt`: `icon`, `colour`, `guide`, `notes`, `lectures`, `tutorials`.
- The import only fills in what is missing. Another grading system, or other bands, is a choice on the Terms step, preselected when no course has a final grade.
- A path outside the course folder is refused (audit FIL-1, for new imports). `lectures` and `./Lectures` are one link to `Lectures`.
- Bands taken from a folder go through sync as one choice with their system, so two computers can't end with a mix.

**Checked** on macOS: fmt, clippy, 320 tests (34 app, 284 core, 2 xtask), one of which clicks through the whole import in a headless window. The import was also looked at in the running app with made-up data, at 1030×660, and its first two steps at 860×520. That showed place tags covering the names in the Course guide and Course notes cards: the tags are left out where the place says it already, and the two cards stack in a narrow window. **Not tested:** Windows and Linux, and a real agent on a real folder.

## Handing in several files (owner, 1 January 2027)
- This replaces the rule of 23 December that the answer to a page's "choose file" button is always the one file. A hand-in can hold several files. All are checked, then copied alone into `hand-in/<assessment>/`. A page that takes several files gets all of them; a page that takes one at a time makes Bagel ask which, with the next one chosen. Nothing but the chosen files can ever be given.
- Two files with the same name (capitals aside) are refused with a message, so one can't replace the other.
- `assessments.handed_files` (migration 013) lists every name and SHA-256 and syncs. `handed_file` and `handed_sha` keep the first, so earlier records read as before, and a list that doesn't start with that file (an older Bagel wrote the record) is left aside.
- All kept copies are in place before the record changes, and older ones go only after it, so a hand-in that fails part way keeps the earlier proof. Undo goes back to the whole earlier list.
- Which copies are out is remembered on this computer (`ui.handin_out.<assessment>`), so an unfinished hand-in shows again after a restart with the day the copies were made. "I didn't hand it in" deletes them.
- **Keep this page** (or ⌘S in the window) saves the hand-in page as a PDF beside the kept copies, in `hand-in/kept/<assessment>/receipt <time>.pdf`, with "Show the receipt of …" on the handed-in line. It is a plain file on this device, as the copies are, and is never deleted by a later hand-in. The window also has ⌘[ ⌘] for back and forward and ⌘+ ⌘− ⌘0 for the size.
- Not checked: a real university page with one or several file places, and what the PDF of a real receipt looks like.

## Around handing in (owner, 1 January 2027)
- **Notes on an assessment** sit beside its mark, sync, are searched and show in the hand-in panel. **Exams ahead** on Today lists pending exams and tests within 14 days, or all of them from two weeks before the exam period, with the first line of their notes for the room and seat.
- **Hand in** also starts from Today's overdue rows and from a course's rows due within 7 days. The reference sheet stays open, so several go in one after another.
- **Web pages are links too**: on a course, its Lectures and Tutorials tabs, a project or an assessment, opened in the browser. Only `http` and `https` addresses count, since one can arrive by sync. A page is stored in `links` as a `file` whose path is its address, not as a new kind: that would mean rebuilding the table, and an older Bagel would hold the link back as a change it can't apply. As it is, that one shows the page as a file not found. Pages are left out of Continue working and are never offered for a hand-in.

## References follow the project (31 December 2026)
- Bagel reads which `.bib` files a project's main document loads, as Spectrum does (`mainFile` in `.spectrum/project.json`, then its `\input` and `include` files), and follows all of them. An add goes into the first.
- `library_uses.entry` keeps the entry as each project has it. What each computer needs to look at again is a mark on its own `bib_read.` setting.
- A link follows its Spectrum project when Spectrum moves it. A link made with Choose folder learns its project only where Spectrum's list agrees, so a copied folder stays what it is.
- `library/tests_model.rs` is a random student who edits files and items on one or two computers. `BAGEL_SEEDS=1000` runs more of it.

## Library: merge, several files, sort and copy (1 January 2027)
- "Same as another item…" under an item's notes makes two items one: uses, notes and keywords move, and what the open one lacks. Undo takes them apart. It is refused while one project has an entry for each, because the next read would bring the second back.
- Several files chosen in Add, or files dropped on the list, open a short list with their titles, one kind and one course. They are linked where they are.
- Kind chips above the list show only the kinds the Library has. References sort by title, author, year or newest; the key under a title copies it, and "Copy all shown" copies every entry found.
- An item without a link opens its DOI, arXiv number, or the address under `howpublished` or `note`. That link is read from the entry each time and not saved, so a corrected DOI is followed.
- When a project uses the key for another work, "Add as smith2020-2" adds the entry under a free key there. The Library keeps its own key.
- `crates/core/src/bibtex/bib-cases.json` holds cases that every program writing to the same `.bib` should read alike: pairs of entries with the answer a person would give, and how authors and DOIs are read.

## After an independent review (1 January 2027)
- Undoing "Marked submitted" never replaces newer copies made for the hand-in page since. Removing an assessment keeps the note of what is out, so putting it back is complete.
- Two deadlines of one title in a calendar file stay two. A deadline of another event is matched by its title only at the same time.
- Merging two terms that can't finish leaves the course's code as it was, and the next try goes on.
- An export replaces a `cv.json` or `cv-data.tex` only if Bagel wrote it (`cv::exported`).
- In the course spreadsheet a name that starts like a formula gets a `'` before it.
- A list pasted into "Add a step" becomes as many steps. A linked file says when it was last changed. The hand-in panel says when the chosen file already went in here. Conflicts in Settings have "Open". Markdown links in an imported CV become the record's links. The folder import says which course has no `bagel-course.txt` when others have one.
- Seen in the running app with made-up data: on the Sync page the buttons for joining go below the code field, and the sidebar shows its chosen row in a small window. In the folder import, `CIVL3110 Steel Structures` answered "Course" gives a code and a name.
- `sync/tests_model.rs` is a random student with courses, files and Undo, on one computer and on two whose files arrive late. `MODEL_SEED=7` replays one run. It led to three changes: Undo finds a file whose course has moved meanwhile, an added file keeps clear of a name another computer's file is still to arrive under, and two courses with one folder list a file name both use.
- Known gaps it leaves out: the same file name removed and added again on one computer while the other moves the course; a course renamed before the drive has brought its new file ("File not found", with Relink); Undo of a removed link after choosing another University folder.

## 1.0.0-beta.4 released for Mac (1 January 2027)
- Same recipe as beta 2 and 3: `cargo xtask package-mac` (ad hoc signed, not notarised), a pre-release made by hand with the release workflow turned off during the tag push. Windows and Linux stay on beta 1. No `latest.json`, and the `beta-channel` pre-release isn't made yet.
- Checked: the packaged app starts with empty and with made-up data, and the published DMG is the one built here. Dependencies looked up in OSV: no known fault in those the Mac app uses; the D-Bus ones for Linux (`zbus`, `zvariant`, `zgvariant`) need an update before a Linux build. The data file goes to migration 013, so beta 3 can't open it afterwards.
- Betas are offered inside Bagel from this version on, once the pre-release `beta-channel` exists (`docs/manual-checklist.md`, part 12).
