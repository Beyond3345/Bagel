# Build log

One short summary per phase: what was built, what was checked, what was seen in the app.

## Phase 0 · Decide and spike (8–9 December 2026)
See docs/phase0-report.md. Decisions since: Bagel separate from Spectrum's crates and packaging; updater kept; Do next ranking revised; 4.0/4.3/7-point/WAM and semester/trimester calendars; CV match tiers 60/20%; 36 px title bar.

## Phase 1 · Core and Courses (9 December 2026)
Built: terms, courses and assessments in core with the plan's rules (weights to 100%, strict dates, "not yet" as NULL, retakes as separate courses); the Do next ranking; the importer for the Python app's JSON and for pasted outline tables; first-run setup (semester or trimester, Term 1 in February or September, 4.0 / 4.3 / 7-point / WAM); term and cumulative GPA, projected where final grades are missing; icon suggestions from course names. App: 36 px title bar, 200 px sidebar with the term switcher, 26 px status bar; Today, Courses, Course (what-if score on any "not yet" cell, paste a table, edit, final grade) and Assessment (status, steps, mark card that shows the effect before saving); icon and colour picker as an overlay that swallows clicks.
Deviation: the plan's schema has no table for an assessment's steps, which render 4 shows; migration 002 adds `steps`.
Checked: cargo fmt, clippy -D warnings (pedantic), 29 tests. Launched Bagel.app in dark mode on invented sample data: first-run screen, Today, Courses, Course and Assessment each match renders 1-4 in layout and wording. Clicking Start on the first-run screen in the background worked; later clicks could not be seen because the window was on another Space, so screens were opened with `BAGEL_OPEN` instead.
Not yet: working files and references on the Assessment screen, the Course page's other two tabs, Library and CV in the sidebar (Phases 2 and 3).

## Phase 2 · Working files and Library (in progress)
Decision (owner, 9 Dec): a link can be any folder or file, not only a Spectrum project: a Word report, a spreadsheet, a Python or CAD folder. An assessment or course takes several links, each with an optional nickname and comma-separated tags (migration 004 adds `links.label` and `links.tags`). Rows show the nickname, else Spectrum's project name, else the file name; icons follow the file type (code, CAD, spreadsheet, plain file, folder); a folder takes the class of its first recognised file. Choosing several files at once links them under their own names; choosing one asks for the nickname and tags. Continue working on Today lists linked files as well as folders. The palette finds links by nickname, tag or file name.
