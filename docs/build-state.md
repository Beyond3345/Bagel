# Build state (resume from here; keep under 60 lines)

Resume: read only this file and `git log -n 5 --oneline`. Rules: docs/build-prompt.md. Plan: docs/app-plan.html (grep the part you need).
Owner said (2026-12-09): build Phases 1-5 without stopping; skip the "Later" list; checks I can't run go to docs/manual-checklist.md; pause only for a spec impossibility or an irreversible decision. Commit per step, never push.
End of each phase: cargo fmt --check, clippy -D warnings, cargo test --workspace, launch target/debug/Bagel.app (see manual-checklist bundle one-liner), compare with renders, add a summary to docs/build-log.md.

## Current phase
Phase 1 · Core and Courses

## Done
- 1.2+1.3 core import.rs: legacy JSON importer, paste-table parser, kind_from_title.
- 1.1 core courses.rs (terms/courses/assessments, rules, README TC1) + next.rs (Do next).

## Current step
1.4 app: icon assets via build.rs (course icons in assets/icons/course; UI line icons = <symbol>s in plan defs ~lines 210-250, extract to assets/icons/ui), AssetSource, shell (title bar 36px, sidebar 200px, status bar 26px), DB at data dir.

## Next steps (Phase 1)
1.4 app: assets (course + UI icons via build.rs), shell (title bar, sidebar, status bar), DB at data dir
1.5 screens: Today, Courses (term switcher), Course, Assessment; icon + hue picker
1.6 phase check, build-log

## Last commit
(see git log)

## Open notes
- Watch: hourly cron at :23 (session-only). Delete when Phase 5 is done.
