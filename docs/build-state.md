# Build state (resume from here; keep under 60 lines)

Resume: read only this file and `git log -n 5 --oneline`. Rules: docs/build-prompt.md. Plan: docs/app-plan.html (grep the part you need).
Owner said (2026-12-09): build Phases 1-5 without stopping; skip the "Later" list; checks I can't run go to docs/manual-checklist.md; pause only for a spec impossibility or an irreversible decision. Commit per step, never push.
End of each phase: cargo fmt --check, clippy -D warnings, cargo test --workspace, launch target/debug/Bagel.app (see manual-checklist bundle one-liner), compare with renders, AND audit spacing/overflow at 860x520 and 1600x1000 (owner asked 9 Dec), add a summary to docs/build-log.md.

## Current phase
Phase 2 · Working files and Library

## Done
- Phase 1 complete (build-log has the summary). Screens: Today, Courses, Course (+picker), Assessment.
- Visual checks: /private/tmp/claude-501/s/017059481194/scratchpad/run.sh [BAGEL_OPEN] relaunches Bagel.app on scratch sample data (BAGEL_DATA_DIR). BAGEL_OPEN = courses | course:N | assessment:N | palette; 2nd arg = size, e.g. 860x520. wtbuild.sh builds the app against HEAD's core while an agent edits core.

## Current step
Phase 2 code complete (Library merged f5407d6, References card d5ea83b, Course Library tab cd804f0). Phase 2 launch check PENDING: computer use held by another session since ~1 h; owner granted full computer use (9 Dec, afk). Retry app_screenshot com.beyond3345.bagel; then check assessment:4, course:1 (3 tabs), Today, library, references, palette, at 860x520 and 1600x1000; then the Phase 2 build-log entry.
Meanwhile: Phase 3 (CV) started.

## Next steps
3.1 core: CV profile, sections, records, skills, people, letters, applications, match 60/20, export LaTeX then Typst, import docx/txt/md
3.2 app: CV screens per renders
3.3 Phase 3 check
4 Settings, lock, encryption, backup · 5 Ship

## Last commit
(see git log)

## Open notes
- Watch: hourly cron at :23 (session-only). Delete when Phase 5 is done.
- Owner allows Opus and Fable subagents (9 Dec). Only one agent commits at a time.
