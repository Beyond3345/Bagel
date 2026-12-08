# Build state (resume from here; keep under 60 lines)

Resume: read only this file and `git log -n 5 --oneline`. Rules: docs/build-prompt.md. Plan: docs/app-plan.html (grep the part you need).
Owner said (2026-12-09): build Phases 1-5 without stopping; skip the "Later" list; checks I can't run go to docs/manual-checklist.md; pause only for a spec impossibility or an irreversible decision. Commit per step, never push.
End of each phase: cargo fmt --check, clippy -D warnings, cargo test --workspace, launch target/debug/Bagel.app (see manual-checklist bundle one-liner), compare with renders, AND audit spacing/overflow at 860x520 and 1600x1000 (owner asked 9 Dec), add a summary to docs/build-log.md.

## Current phase
Phase 5 · Ship

## Done
- Phases 1 to 4 complete; build-log has each summary. CV screens merged (7a39735).
- Updater: core `update` (signed latest.json from releases/latest, semver, SHA-256 checked download) and app `update.rs` (6 h check, 30 min retry, status-bar notice, Settings › About). The public key is compiled in from assets/update-key.pub via core build.rs; without it the app says it can't check.
- Visual checks: scratchpad/run.sh [BAGEL_OPEN] [WxH], DATA= for the data dir (bageldata, libdata, lockdata, cvdata).

## Current step
Packaging agent in scratchpad/xtaskwt, branch ship-xtask: crates/xtask (package-mac with DMG + notarytool, package-win, package-linux, make-manifest, sign-manifest, update-key) and the icon from the placeholder logo. When it reports: merge refs/heads/ship-xtask (workspace Cargo.toml may conflict: keep both), lint, test, run cargo xtask package-mac and launch the DMG's app, then Phase 5 log, manual checklist, final report.

## Next steps
5 finish: merge xtask, Phase 5 check + log, delete cron d1280617, final report.

## Last commit
(see git log)

## Open notes
- Watch: hourly cron at :23 (session-only). Delete when Phase 5 is done.
- Owner allows Opus and Fable subagents (9 Dec). Only one agent commits at a time.
