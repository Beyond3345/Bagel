# Phase 0 progress (resume notes)

Read this first after a context restart; do not re-read the full plan or Spectrum unless a step needs it.

- Prompt followed: `docs/build-prompt.md` in this repo (the uniToolkit copy is older).
- Scope: Phase 0 spikes only. Commit per working step, no push.

## Done
- Step 3: core rules + SQLCipher spike + Spectrum link module, 12 tests green (commit "Add core rules").
- Step 1: summaries in docs/phase0-notes.md (read that, not the plan).
- STOP items for report: (1) spectrum-ui drags spectrum-core (reqwest/tokio/sqlite...). (2) spectrum-theme can't take Wenyuan values (hardcoded tokens; only 7 hues). (3) Python has no grade formulas; plan's GPA scale undefined. (4) Plan CV match 60/20% vs Python thresholds. (5) Plan names 'Colour' style, Spectrum enum calls it 'Spectrum'.
- Decision for Phase 0: spike window uses spectrum-theme with Spectrum's own values, flagged; no spectrum-ui.

## Stop-and-report rules (from docs/build-prompt.md)
- Phase 0 only. Commit after each working step (path-limited `git add`), never push.
- Gate before each commit: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (pipe through tail).
- Stop items already found are listed above; they go in the report, they do not block the unblocked spikes.
- Stop the watch for good when: the Phase 0 report is written, a gate stays red after one fix attempt, or a new plan-is-wrong point blocks every remaining step.

## Next exact step
Step 4 (app): write crates/app/src/main.rs: gpui_kit Application, spectrum_theme::init + SpectrumTheme::apply(System, default style), window with transparent titlebar (traffic lights at 12,11), title bar row 40px: Home button, breadcrumb, centred clickable 340px "Search or run a command ⌘K" field, sidebar toggle; body with a gpui-kit Input (CJK test), "Open in Spectrum" test button listing registry projects, fingerprint test button. Read gpui-kit 0.11.0 source in ~/.cargo/registry for signatures; copy Spectrum's crates/spectrum-ui/src/title_bar.rs pattern for drag/non-drag.

## Remaining after that
4. app crate: themed empty window (spectrum-theme with Spectrum values, flagged), title bar (Home + palette field), CJK text field (gpui-kit Input), Spectrum test button, fingerprint test button (robius-authentication 0.3.1). Launch, screenshot, compare to render 1.
5. Course icons: evaluate `var SETS` in docs/app-plan.html -> assets/icons/course/*.svg.
6. docs/windows-checklist.md; docs/phase0-report.md (works / failed / untested / plan changes incl. do-next audit in notes).
