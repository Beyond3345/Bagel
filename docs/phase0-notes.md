# Phase 0 notes (scratch summaries, not spec)

## Python original (uniToolkit)
- NO grade/GPA/letter/term-sum formulas exist. score/max_score stored, unused. credits int>0, target int 0..100.
  => grade maths must come from the plan; if the plan doesn't define them, report.
- Weight check: weight int > 0; course sum + weight <= 100 (exactly 100 ok).
  Error: "Assignment weights for {course} would total {n}%, maximum is 100%".
- Course code: strip, upper, remove spaces; empty/duplicate rejected; can't delete course with assignments.
- Due date: Python only checks length (10 -> +T23:59; 16 with space -> T). Bagel: strict parse of YYYY-MM-DD or YYYY-MM-DD HH:MM (validate digits/calendar).
- CV categoriser: keywords per category; priority competition, scholarship, work, academic; default activity.
  Match lowercased `\bkw(s|es)?\b`. First category in priority with a hit wins.
  competition: competition contest hackathon challenge tournament championship race olympiad "coding challenge" "programming contest"
  scholarship: scholarship award grant funding bursary fellowship "financial aid" prize "dean list" "dean's list" honor honour honors honours
  activity: volunteer club society activity program workshop seminar conference "community service" event
  academic: course project research thesis publication presentation paper study academic grade
  work: internship work job employment position experience company intern part-time full-time
- Three-tier search: split on comma (incl. U+FF0C) if any, else whitespace; lowercase, dedupe.
  score = distinct keywords hitting (description+' '+category).lower(); ASCII: (?<!\w)kw(s|es)?(?!\w); non-ASCII: substring.
  most if score >= max(1,min(3,n)); semi if >=1; else not. Sort (score, date string) desc.
- README TC3: "First Place at University Hackathon 2026 - Built Python study assistant" -> competition;
  search "hackathon python software" over that + "Software Engineering Intern at Tech Co - Python backend development"(work, 2026_07_01)
  -> 0 most, 2 semi (both score 2), intern first (newer date).
  (most_threshold = 3 for 3 keywords; intern hits python+software=2, hackathon rec hits hackathon+python=2.)

## CV templates (structure only; no personal data here)
- XeLaTeX, fontspec; macros: \cvsection{t}, \monthyear{Mon}{YYYY}, \daterange{Mon}{YYYY}{Present|\monthyear..},
  \dated{l}{r}, \entry{title}{dateOrLinks}{subtitle}, \contact{icon1-4}{text}, \skill{name}{0-10}, \cvlanguage{lang}{level}, \letterhead.
- Data needed: person (latin_name, cjk_name, discipline, contacts[icon,text,url]); education[]; experience[] (+sub_roles);
  projects[] (dates or links); sidebar (portrait, profile, skills[name,rating], languages[], extra_sections[]); updated_date;
  letter (recipient, address lines, date, subject, salutation, paragraphs[], closing, signature, enclosure).
- Escape: \ { } _ & % # $ ^ ~ (minimum _ & % # $).

## Plan (app-plan.html) essentials
- Schema: 16 tables, verbatim in plan section "schema" (no FTS/trigger DDL; FTS5 trigram described in prose). Copy into core migration 1.
- SQLCipher: set v4 settings explicitly. Encryption toggle via sqlcipher_export into new file, verify, swap. Raw 32-byte key.
- Lock: random 32-byte key; password unwraps via Argon2id; keychain copy if fingerprint on; recovery key. robius-authentication 0.3.1 for Touch ID/Hello.
- Rules: Banked = sum(score/max*weight); So far = banked / marked weight *100; Needed = (target-banked)/remaining weight *100.
  e.g. marked 35%, banked 26.5 -> so far 75.7%; target 80, remaining 65 -> needed 82.3%.
  Do-next = weight * gap to target / days left. Weight 0 allowed; sum <=100.
  Weight error: "The weights would add up to 105%. This course already has 100% entered. Lower another assessment first, or enter 0 if this quiz does not count toward the grade."
  Dates strict (chrono): "2026-99-99" -> "That date doesn't exist". Stored '2026-12-11T23:59'. Legacy '2026_12_05_T22:05' fixed on import.
  GPA: final grade else projected; scale in Settings (scale not defined in plan!). Current term = dates contain today.
  Search: FTS5 trigram for >=3 chars; LIKE for 1-2 chars.
  CV match: 3 tiers at 60% / 20% of best score (CONFLICTS with Python thresholds; plan wins).
- Palette (slot: light text, dark text, fill light, fill dark):
  red #ac4a42 #d78076 #fee7e4 #422825 | orange #955a29 #c68d62 #fee8d8 #3e2c1f | amber #876416 #b9944d #f8ebd5 #3a2e19
  olive #656f37 #93a05f #ebefdd #2f331f | green #44763e #72a76d #e1f3df #253523 | emerald #35765b #5faa89 #def3e8 #1f362c
  teal #267573 #55a7a3 #dcf2f1 #1d3534 | cyan #2c7185 #5ba4ba #dcf1f8 #1e343b | blue #406aa9 #739bd7 #e3eefe #243144
  purple #755d9d #a58dd0 #f0e9ff #332c41 | magenta #8f5777 #c485a8 #fbe6f1 #3d2934 | grey #616a73 #929ba5 #eaedf1 #2e3134
  Surfaces light/dark: bg #f6f5f1/#14161a panel #fffefb/#1c1f24 subtle #f1efe9/#252930 text #16181c/#eef0f2 mute #50545b/#a3a8b0 faint #6b6f77/#868b94 lines rgba(0,0,0,.1)/rgba(255,255,255,.1)
- Title bar 40px: traffic lights, Home ghost button, breadcrumb, centred 340px command field "Search or run a command ⌘K", sidebar toggle. Non-drag regions.
- Fonts: system UI; PingFang HK, Microsoft JhengHei first for TC.
- Icons: `var SETS=[...]` in page script (~line 1320): [group, hue, [[id,label,innerSVG]]]; helpers p,c,r,e,W. 109 icons. Extract by evaluating JS.
- Spectrum open: `open -b com.beyond3345.spectrum <folder>` (mac), `spectrum <folder>` (win/linux). registry.json in Spectrum data folder, version 1, read-only.
- Plan Phase 0 also says: no tokio/reqwest in v1 — conflicts with spectrum-ui -> spectrum-core.
- Plan Phase 0 item "Ask five teammates; credit + licence" is the owner's, not mine.

## Spectrum essentials
- Lints: rust unsafe_code deny, unused_must_use deny; clippy all+pedantic warn, unwrap/expect/dbg/print_stdout deny, todo warn; allow module_name_repetitions, must_use_candidate, missing_errors_doc. rustfmt edition 2024 max_width 100. release: codegen-units 1, lto thin, strip.
- Standard: thiserror in core, anyhow only app/tests; no unwrap outside tests; tracing not println; foo.rs + foo/bar.rs (no mod.rs); files <500 lines; no hex colours outside theme; 4px spacing; radii 16/12/10; Australian English; PathBuf; Windows child procs CREATE_NO_WINDOW; ids use beyond3345. `cargo tree -d -i gpui-pre` one version.
- Fonts: name explicitly (.AppleSystemUIFont / Segoe UI) else 120ms enumeration; body 14px.
- spectrum-theme: init(cx) then SpectrumTheme::apply(ThemeMode, ColourStyle, cx). new() hardcodes Tokens::LIGHT/DARK; colours private, kit::sync pub(crate). => CANNOT take Bagel's values without an upstream addition (e.g. SpectrumTheme::with_tokens + pub sync). STOP-and-report item #2.
  Tokens: bg_canvas bg_app bg_panel bg_subtle bg_hover bg_selected bg_code bg_code_border text text_secondary text_tertiary border border_strong accent accent_soft; hues red orange amber green teal purple magenta (+_soft) — only 7, not 12. AreaHue 12 = Spectrum areas (Projects, Writing...), not colour names.
- spectrum-ui: no init; needs SpectrumTheme global. Has TitleBar, titlebar_options, PaletteView, Input re-export, Assets (rust-embed icons).
- Spectrum link: DATA_DIR = ~/Library/Application Support/com.beyond3345.spectrum (mac), %APPDATA%\com.beyond3345.spectrum (win).
  registry.json {version:1, projects:[{id,path,name,tags,archived,addedAt}]}.
  Running instance: mac unix socket DATA_DIR/instance.sock; win pipe \\.\pipe\com.beyond3345.spectrum.<USERNAME alnum-_>; write "abs path\n", empty = front. Not running: `open -b com.beyond3345.spectrum <folder>` / `spectrum <folder>`.
- main.rs pattern: gpui_kit::Application::with_platform(gpui_kit::platform::current_platform(false)).with_assets(..).run(|cx| { spectrum_theme::init(cx); SpectrumTheme::apply(..); gpui_kit::open_window(WindowOptions{titlebar: TitlebarOptions{appears_transparent:true, traffic_light_position: point(12,11)}, app_owns_titlebar_drag: true, ..}, cx, |w,cx| cx.new(..)) })
- No Touch ID or SQLCipher code in Spectrum.

## Do-next audit (owner asked, 2026-12-08)
Plan line 739 only: "weight × gap to target ÷ days left". Gap is never defined. Problems:
1. Gap is per course, so it can't order work within a course, and courses with no target (nullable) get no score.
2. Course on or above target: gap <= 0 -> a 40% exam due tomorrow scores 0 or negative and sinks to the bottom. Missing it still costs 40 marks.
3. Days left 0 (due today) divides by zero; overdue gives negative days and flips the sign.
4. Whole days are too coarse: due 09:00 and 23:59 today rank the same.
5. Submitted/graded items must be excluded; formula doesn't say.
Recommendation: overdue first (own group); then rank pending by weight ÷ max(hours_left/24, 0.5);
course risk only as a boost >= 1: × (1 + max(0, needed − target)/100), so being ahead never hides work.
Print the formula in the header as before. Needs owner OK -> plan change before Phase 1 (do-next is not Phase 0).
