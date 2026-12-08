# Phase 0 progress (resume notes)

Read this first after a context restart; do not re-read the full plan or Spectrum unless a step needs it.

- Prompt followed: `docs/build-prompt.md` in this repo (the uniToolkit copy is older).
- Scope: Phase 0 spikes only. Commit per working step, no push.

## Done
- Step 1: summaries in docs/phase0-notes.md (read that, not the plan).
- STOP items for report: (1) spectrum-ui drags spectrum-core (reqwest/tokio/sqlite...). (2) spectrum-theme can't take Wenyuan values (hardcoded tokens; only 7 hues). (3) Python has no grade formulas; plan's GPA scale undefined. (4) Plan CV match 60/20% vs Python thresholds. (5) Plan names 'Colour' style, Spectrum enum calls it 'Spectrum'.
- Decision for Phase 0: spike window uses spectrum-theme with Spectrum's own values, flagged; no spectrum-ui.

## Next

1. Summaries of plan / Spectrum / Python original -> `docs/phase0-notes.md` (scratch, not spec).
2. Cargo workspace (`core`, `app`) on Spectrum's pins; themed empty window.
3. Core rules + tests.
4. Spikes: CJK text field, Spectrum project list + open, SQLCipher plain<->encrypted, fingerprint prompt, spectrum-ui footprint.
5. `docs/windows-checklist.md`, final report.

## Findings so far

- Toolchain 1.99.0 installed. Spectrum pins: gpui-kit =0.11.0, gpui = gpui-pre =0.3.14, gpui_platform = gpui-pre-platform =0.3.14, rusqlite 0.43.0.
- spectrum-ui footprint spike: spectrum-theme alone = ~519 crates (mostly GPUI). spectrum-ui = ~623, adding via spectrum-core: reqwest/hyper/rustls/tokio (HTTP), ed25519 (updater), rusqlite bundled (macOS), rusty-leveldb, tar, zip, notify.
  spectrum-ui uses from spectrum-core only: UserNotice, set_notice_locale, folders::FOLDER_SYMBOLS.
  => STOP condition from prompt: report options. Phase 0 uses spectrum-theme only until owner picks.
