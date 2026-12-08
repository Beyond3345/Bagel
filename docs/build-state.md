# Build state (resume from here; keep under 60 lines)

Resume: read only this file and `git log -n 5 --oneline`. Rules: docs/build-prompt.md. Plan: docs/app-plan.html (grep the part you need).
Owner said (2026-12-09): build Phases 1-5 without stopping; skip the "Later" list; checks I can't run go to docs/manual-checklist.md; pause only for a spec impossibility or an irreversible decision. Commit per step, never push.
End of each phase: cargo fmt --check, clippy -D warnings, cargo test --workspace, launch target/debug/Bagel.app (see manual-checklist bundle one-liner), compare with renders, AND audit spacing/overflow at 860x520 and 1600x1000 (owner asked 9 Dec), add a summary to docs/build-log.md.

## Current phase
Done: Phases 1 to 5 built (9 December 2026). What remains needs the owner or another machine: docs/manual-checklist.md.

## Where things are
- Build log per phase: docs/build-log.md. Packaging: `cargo xtask package-mac|package-win|package-linux|make-manifest|sign-manifest|update-key`.
- Visual checks: scratchpad/run.sh [BAGEL_OPEN] [WxH], DATA= for the data dir.

## Last commit
(see git log)

## Open notes
- Owner allows Opus and Fable subagents (9 Dec). Only one agent commits at a time.
