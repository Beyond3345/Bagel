# Build state (resume from here; keep under 60 lines)

Resume: read only this file and `git log -n 5 --oneline`. Rules: docs/build-prompt.md. Plan: docs/app-plan.html (grep the part you need).
Owner said (2026-12-09): build Phases 1-5 without stopping; skip the "Later" list; checks I can't run go to docs/manual-checklist.md; pause only for a spec impossibility or an irreversible decision. Commit per step, never push.
End of each phase: cargo fmt --check, clippy -D warnings, cargo test --workspace, launch target/debug/Bagel.app (see manual-checklist bundle one-liner), compare with renders, add a summary to docs/build-log.md.

## Current phase
Phase 1 · Core and Courses

## Done
- 1.1 core courses.rs (terms/courses/assessments, rules, README TC1) + next.rs (Do next).

## Current step
1.2 legacy importer (core/import.rs).

## Next steps (Phase 1)
1.2 legacy importer for uniToolkit data/*.json ({version,next_id,records}; course id=code, name, credits, target; assignment course_id, title, weight, due, score, max_score, status) into one term
1.3 paste-table parser (course outline rows -> AssessmentInput, confirm)
1.4 app: assets (course + UI icons via build.rs), shell (title bar, sidebar, status bar), DB at data dir
1.5 screens: Today, Courses (term switcher), Course, Assessment; icon + hue picker
1.6 phase check, build-log

## Last commit
(see git log)

## Open notes
- Watch: hourly cron at :23 (session-only). Delete when Phase 5 is done.
