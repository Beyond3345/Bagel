# A more colourful Bagel: plan

Spectrum feels colourful, and Bagel feels grey. The palette is the same in both apps: Bagel has had
twelve pastel hues since Phase 1 (`crates/app/src/theme.rs`), each a `(text, fill)` pair with a
light and a dark value and a contrast test. The difference is how much of the screen uses them.

**Where Bagel uses colour now:**
- the course identity badge;
- status tags (Graded, Pending, Overdue);
- the week strip on Today;
- the selected sidebar item, in blue.

**What is still grey:**
- the sidebar's section icons;
- the tabs;
- file icons;
- assessment kinds;
- link tags;
- the selected row in lists.

**What Spectrum colours:**
- every sidebar icon has its own hue;
- folders take their project's colour;
- tags have coloured dots;
- each tab's text has its own colour;
- file icons are coloured by type, for example `.tex` red and `.bib` green;
- the selected row is tinted with its own hue.

The goal is Spectrum's level of colour, inside the rules already written down for Bagel:
- calm pastels;
- colour shows where you are and what something is, never decoration;
- primary buttons stay neutral;
- the Simple style still turns everything grey.

Preview: the before/after drawing in the conversation of 18 December 2026 (sidebar and course page).

## Rules (decided)

1. **Colour only through `t.hue(..)`.** No new colour values in screens. The twelve slots and
   their contrast test stay the single source. Simple style keeps working for free, because `hue()`
   returns grey there.
2. **Small marks, not big fills.**
   - Colour goes on icons, tab text, tag dots and the selected row's tint.
   - Panels, page backgrounds and buttons stay neutral.
   - A hue's fill only appears behind its own text: tags, the selected row and badges.
3. **One meaning per hue on a screen.**
   - A colour stands for one thing: a section, a course, a file type or a kind.
   - Status keeps its fixed colours, which none of the four uses above take: green Graded, blue
     Pending, red Overdue, purple Submitted.
4. **The same thing has the same colour everywhere.** A course's hue is used in the sidebar, its
   header, Today, the week strip and palette hits. A file type's colour is the same in every list.
5. **Hover stays grey, and selected takes the hue.** Hover gives quick feedback with no colour
   change. The selected row gets the hue's fill and text. This follows the "frequency of use"
   principle: navigation is used constantly, so it shouldn't flash.
6. **Contrast is checked by the test, not by eye.** Any new text-on-fill pair has to pass the
   existing 4.6:1 test in both light and dark.

## Colour assignments (decided)

| Thing | Hue | Notes |
|---|---|---|
| Today | amber | sun icon |
| Courses (section) | blue | each course below keeps its own hue |
| Projects (section) | purple | each project keeps its own hue |
| Library | green | |
| CV | magenta | |
| Settings | grey | stays quiet |
| Tab: Assessments / Deadlines | blue | the selected tab's text takes the colour; unselected tabs are muted text with a small coloured icon |
| Tab: Lectures | amber | |
| Tab: Tutorials | green | |
| Tab: Notes and files | purple | |
| Tab: Library | teal | |
| Kind: quiz | amber | the kind icon, and its tag on the assessment page |
| Kind: test / midterm | orange | |
| Kind: exam | red | |
| Kind: lab | teal | |
| Kind: assignment | blue | |
| Kind: project / deadline | purple | |
| Kind: presentation | magenta | |
| File: PDF | red | by extension |
| File: Word, Pages, Markdown, text | blue | |
| File: LaTeX, Typst | olive | |
| File: BibTeX, references | green | |
| File: slides, Keynote, PowerPoint | orange | |
| File: spreadsheets, CSV | emerald | |
| File: code, notebooks | cyan | |
| File: images | magenta | |
| Folder | the owner's hue | a course's folder in its course hue; otherwise grey |
| Spectrum project link | Spectrum's project colour if it is stored, else the course hue | |
| Link tags (`course guide`, `lectures`…) | a dot in a hue picked from the tag name, so each tag keeps the same colour | like Spectrum's tag dots |
| New course / project | the next unused hue | instead of always blue, so neighbours differ |

## Steps

Each step is one commit with screenshots at 860×520 and 1600×1000, in light and dark, and in
Simple style.

1. **Sidebar.**
   - Section icons get their hue (`chrome.rs`, `nav_item`).
   - The selected course or project row is tinted with its own hue instead of blue.
   - Courses and projects in the sidebar show their own hue icon. Today they are mostly blue,
     because the hue is only chosen when a course is made.
   - New courses and projects pick the next unused hue.
2. **Tabs.**
   - `ui::seg` gets an optional hue per option.
   - The course and project tabs pass theirs.
   - The other segmented controls (kind picker, importance) stay neutral, because they are
     choices, not places.
3. **File and folder icons.**
   - One `ui::file_hue(path)` maps an extension to a hue.
   - Used by the shelves (Lectures and Tutorials), working files, Notes and files, and Continue
     working.
4. **Assessment kinds.**
   - `ui::kind_hue(kind)` sits beside `kind_icon`.
   - Kind icons are coloured in the course table, on Today and on the assessment page header.
5. **Tags.**
   - Link tags get a coloured dot, using a hue derived from the tag name with a small fixed table.
   - Library tags work the same way.
6. **Check and tune.**
   - Look at a real-sized term (six courses and two projects) side by side with Spectrum.
   - If it reads too busy, the first thing to cut is step 3's per-type colours: folders stay hued
     and files go grey.

## Left out, on purpose

- **Coloured page or panel backgrounds per course.** This is louder than the brief, and fights
  the cards.
- **Gradients, glows and coloured shadows.** Not in the house style.
- **A per-section accent on primary buttons.** Buttons stay neutral, which is a standing
  preference.
- **New hues.** Twelve are enough. A thirteenth would need its own contrast work in both modes.

## Decided and built (31 December 2026)

- The owner chose the section hues above as they are, and file icons coloured by type.
- Built: steps 1 to 5. Tabs are `ui::tabs`, kinds `ui::kind_hue`, tags `ui::dot_tag`, files
  `glyph` in `screens/files/facts.rs`, and a new course's or project's hue `courses::colour_new`.
- Library items use the section's green and CV badges its magenta. Green ticks and status tags stay.
- Not built: a folder in its owner's hue, and a Spectrum project's own colour. Bagel's folders stay
  grey, or show what is in them, and Spectrum links stay orange.
- Still to do: step 6, a look at a real-sized term. If it is too busy, files go grey first.
