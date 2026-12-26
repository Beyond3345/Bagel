# Preparing a University folder for Bagel's import: a guide for AI coding agents

This guide is written for an AI agent that can read and move files on the user's computer: Claude
Code, Codex, Antigravity or similar. The user gives it to you so you can tidy their university
folder before they run **Settings › Files › Import a folder** in Bagel.

You have three jobs:

1. Restructure the folder into the layout Bagel reads. Move folders, but only after the user has
   approved a plan.
2. Write a `bagel-course.txt` in each course folder. It holds the course's credits, target,
   assessments, weights, due dates and any scores. Take these from the course guide where you can,
   and ask the user for the rest.
3. Find each assessment's working files (LaTeX, Word, PDFs, code) in the course folder and list
   them next to it. After the import, every assessment opens with its files already linked.

Bagel does the import itself. Do not edit Bagel's data folder or database.

A user can start you with something like:

> Read docs/agent-folder-guide.md from the Bagel repository (or the copy I attached), then help me
> prepare my university folder at `<path>` for Bagel's import.

---

## Rules (follow all of them)

- **Plan, ask, then act.** First look without changing anything. Then show the full list of moves
  as a table and wait for the user to say yes. Do not delete, rename inside a file or overwrite
  anything.
- **Never delete.** If something looks like rubbish or a duplicate, list it and leave it alone.
- **Move whole folders.** Keep files with their folder. Do not rename the user's files. Renaming
  a folder is allowed only when it is part of the approved plan.
- **Keep a log you can undo.** Write every move to `bagel-restructure-log.md` at the top of the
  folder, as `from → to` lines. That way the user, or you, can move everything back.
- **Cloud folders.** OneDrive, iCloud, Google Drive and Dropbox may keep files online only.
  Moving a folder within the same drive is fine. Do not copy files out of the drive and back in.
  If a file isn't downloaded, don't open it: ask the user to make it available offline, or skip it.
- **Scores are private.** `bagel-course.txt` is plain text in a folder that may sync to the
  cloud. Before you write any scores, tell the user. Offer to leave scores out so they can enter
  them in Bagel, where grades stay in its encrypted data. Once the import has worked, the user can
  delete the `bagel-course.txt` files. Bagel only needs one again to read what was added to it.
- **Ask, don't guess.** Whenever a weight, date, credit value or term is unclear, ask the user.
  Never invent a score.

---

## The layout Bagel reads

```
University/                       the folder the user will choose in Bagel (any name, e.g. 大學)
  Y1T1/                           one per term: Y<year>T<term>
    ELEC 1010SEF/                 one per course: its code; spaces and letter case don't matter
      bagel-course.txt            written by you, see below
      Lectures/                   optional; feeds the course page's Lectures tab
      Tutorials/                  optional; feeds the Tutorials tab
      (anything else the user keeps: assignments, notes, past papers)
    Kickstart/                    not a course code: Bagel asks what it is
  Y1T2/
  Y2T1/
  Robocon/                        top level: societies, projects, competitions, other folders
  粵語/
```

### Term folders

- Name them `Y<year>T<term>`, for example `Y1T1`, `Y1T2` or `Y2T1`. Bagel also accepts `y1 t1` and
  `Y1-T1`.
- The year is the year of study (1, 2, 3…), not the calendar year.
- The term is its place in that year.
- Ask the user how their university numbers terms (two semesters, three trimesters, or something
  else) before naming any folder.

### Course folders

- These sit directly inside a term folder.
- Bagel treats a folder as a course when its name, with spaces removed, is:
  - 2–6 letters,
  - then 3–4 digits,
  - then up to 4 letters or digits.
- Examples:
  - These are courses: `COMP1080SEF`, `ELEC 1010SEF`, `LC E007F`, `GEN1025`, `MATH 2150`,
    `MATH10560`.
  - These are not: `ENGL`, `Kickstart`, `CTF`, `Notes`.
- If a course folder has a name without its code (`English`), suggest renaming it to the code
  (`ENGL 1101AEF`). Ask the user for the code if it isn't in the course guide.
- One folder per course in a term. If two folders spell the same code (`ELEC1010`, `ELEC 1010`),
  Bagel makes one course and links the second folder to it; offer to merge them first.
- A course retaken in a later term gets its own folder in that term.
- Loose files in a term folder, such as `Exam Timetable.pdf`, can stay where they are; Bagel ignores
  them. Offer to move a file into the course it belongs to when that course is obvious.

### Lectures and Tutorials

Bagel lists, newest first, the files in any course subfolder whose name contains:

- `lect`, `講義` or `讲义`, for the **Lectures** tab;
- `tut`, `習題` or `习题`, for the **Tutorials** tab.

So `Lectures`, `Lecture Notes`, `Tutorial Sheets` and `講義` all work. If the user's lecture slides
are scattered across a course folder, offer to gather them into a `Lectures` folder. Move them only
if the user says yes.

### Everything else

- **Societies, projects and competitions** (Robocon, a society, a hackathon): keep them at the top
  level, or inside the term they belong to.
- **A folder in several terms:** if the same name appears in more than one term (`Y1T1/Kickstart`
  and `Y1T2/Kickstart`), Bagel offers to make it one project linked to all of them.
- **Folders Bagel should ignore** (CV, personal folders, apps): leave them where they are. The user
  picks Skip for them during the import.

---

## `bagel-course.txt`

Write one in each course folder, saved as UTF-8 text. (UTF-16 with its mark, as Windows Notepad
can save, is read too. A file in another encoding is listed as unreadable and not used.) Here is an example:

```
# ELEC 1010SEF, from the course guide (Course Outline.pdf, page 3)
name: Digital Electronics
credits: 3
target: 85%
# grade: B+          only once the course is over and the final grade is out

| Assessment   | Weight | Due        | Score   | Files                                  |
| Quiz 1       | 10%    | 2025-10-01 | 8/10    |                                        |
| Lab report 1 | 15%    | 2025-10-20 | 52.5/60 | Labs/Lab 1; Labs/Lab 1/report.tex      |
| Midterm test | 25%    | 2025-11-03 |         | Past papers                            |
| Final exam   | 50%    | 2025-12-15 |         |                                        |
```

### Field lines (all optional)

| Line | Meaning |
|---|---|
| `name:` | The course's full name. Without it, the code is used. |
| `credits:` | A number above 0, such as `3` or `7.5`. Without it, the course gets 3. |
| `target:` | The grade the user is aiming for: `85`, `85%`, a GPA such as `3.7`, or a letter such as `A-`. Ask the user. |
| `grade:` | The final grade of a finished course, as the university gave it: a letter (`B+`, any case) or its grade points (`3.3`); on WAM, the mark (`78`). `Pass`, `Fail` and `Withdrawn` work too, for a course without a grade. |

### Rules for the table

- **One assessment per line.** Cells are separated by `|` or tabs. The header line, a
  Markdown rule (`|---|---|`) and any "Total" line are skipped.
- **Order:** write the title first and the files last, as above.
- **Title:** the first cell that isn't a weight, date or score. Bagel picks the kind from words in
  the title:
  - quiz;
  - exam or examination;
  - lab or laboratory;
  - project;
  - presentation;
  - test or midterm;
  - anything else is an assignment.
- **Weight:** a number followed by `%`, such as `15%` or `12.5%`. It is required; use `0%` for work that doesn't count.
  A course's weights must add up to 100% or less, and any row that would take the total past 100%
  is skipped.
- **Due:** `YYYY-MM-DD`, also required. Always write the year: without one, Bagel has to guess it from the term. Bagel sets the time to 23:59. If the guide gives only a week
  ("Week 7"), work out the date from the term's start date, which you ask the user for. Mention every
  date you worked out this way.
- **Score:** `score/out of`, for example `8/10` or `52.5/60`. Leave the cell empty when the
  assessment hasn't been marked, or when its mark was never released. A row with a score is
  imported as graded.
- **Files:** paths relative to the course folder, separated by `;`. A folder or a single file both
  work. Each one is linked to the assessment, and a path that doesn't exist is skipped and listed
  after the import. Write paths exactly as they are on disk, including spaces and capitals. Don't
  use `|` in a path.

### Where the data comes from

1. **Look in the course folder for the course guide.** It may be called "course outline", "course
   guide", "syllabus", "handbook" or "course information", and is usually a PDF or Word file. The
   assessment table is usually titled "Assessment", "Assessment scheme" or "Weighting".
2. **Copy the titles, weights and dates from it.** Keep the titles short and recognisable, for
   example "Quiz 1" or "Lab report 2".
3. **If there's no guide,** ask the user to paste the assessment table, or to tell you the
   weightings.
4. **Ask the user for scores** of marked work, course by course. Only do this after the privacy
   question above. Accept "skip" for any score.

   Many universities release only the final grade, with no marks for the course or for each
   assessment. That is fine:
   - Write just `grade:` with the letter or grade points from the transcript, and leave every
     Score cell empty. Bagel counts the grade in the GPA, shows it on the course page, and treats
     the unmarked assessments as handed in rather than overdue.
   - Never work backwards from a grade to invent marks, and don't guess a grade from marks either.
   - If only a term GPA is known and no grade for each course, leave `grade:` out and tell the
     user. Bagel works out the GPA from each course's grade, so it can't store a term GPA by itself.
5. **Ask for the target**, or let the user skip it; they can set it in Bagel later.
6. **Find each assessment's files.** Look through the course folder for files that belong to
   an assessment:
   - `.tex`, `.docx`, `.doc`, `.pages`, `.md`, `.ipynb`, `.py` and similar working files;
   - the submitted PDF, the brief or instructions, and the marked copy returned by the teacher.

   Match them by name ("A1", "Assignment 1", "Lab 2", "Project proposal") and, for LaTeX and Word,
   by the title or heading inside the file. You may read the files to do this, but don't change
   them. When one folder holds everything for an assessment, list the folder rather than each file.
   When a match is a guess, ask the user. Offer to gather one assessment's scattered files into its
   own folder (`Assignments/A1`), and move them only if the user says yes.
7. **Show the user the finished file** and fix anything they correct.

Before importing, Bagel shows the assessments it read from each file and any line it can't use.

Bagel can read a `bagel-course.txt` again, by importing the folder again or with **Read
bagel-course.txt** on the page of a course in an organised folder (Notes and files). It only adds what the course doesn't have:

- assessments whose title isn't there yet;
- a score for an assessment that has none;
- files that aren't linked, and a target or final grade when the course has none. A final grade
  also marks the course's unfinished assessments as handed in.

The button lists what is new and asks first. An assessment the user renamed in Bagel counts as
new, so keep titles the same.

It never changes a mark, weight, date or grade that is already in Bagel. Keep the titles the same,
or an assessment is added a second time. The course page's "Paste a table" accepts the same table,
without the scores.

---

## Order of work

1. **Ask where the folder is.** Then list its first three levels without changing anything.
2. **Ask how the university counts terms.** Also ask which year and term each existing folder
   belongs to, if that isn't obvious from the names.
3. **Propose the new layout as a table** with columns for the current path, the new path and the
   reason. Wait for the user's yes.
4. **Make the approved moves,** logging each one in `bagel-restructure-log.md`.
5. **Ask the privacy question,** then go through the courses one at a time:
   1. find the guide;
   2. draft `bagel-course.txt`;
   3. match each assessment's files;
   4. ask for scores and the target;
   5. write the file.
6. **Finish with a short summary:**
   - the terms and courses that are ready;
   - every `bagel-course.txt` with its assessment count and how many assessments have files;
   - folders the user should mark as Project, Society, Competition or Skip in the import;
   - anything you couldn't find.
7. **Tell the user the next step.** If they haven't used Bagel before, first-run setup asks for the
   terms and grading system. Then they open **Settings › Files › Import a folder**, choose this
   folder and answer its questions. If Bagel already has their data, they should make a backup
   first in **Settings › Backup**.

## What the import doesn't read

- **Term dates.** The user sets these on Bagel's Courses page.
- **Deadlines of projects and societies.** These are added in Bagel, with an importance level.
- **Library items and references.**
- **The contents of any other file.** Bagel links files and folders; it doesn't read them.
