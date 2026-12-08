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
2.2 done except the launch check (computer use was held by another session; retry). Linking takes any folder or file, several at once, with nicknames and tags (owner asked 9 Dec; migration 004).

## Next steps (Phase 2)
2.2b launch check: assessment:4 has 5 seeded links in scratch data (python folder, .step, .xlsx, .docx, a missing pdf); course tab; Today Continue working; palette "solver"
2.3 Library agent (worktree libwt, branch library-screens) is doing Library + References card: merge its branch, then Course "Library · N" tab
2.5 phase check, build-log

## Last commit
(see git log)

## Open notes
- Watch: hourly cron at :23 (session-only). Delete when Phase 5 is done.
- Owner allows Opus and Fable subagents (9 Dec). Only one agent commits at a time.
