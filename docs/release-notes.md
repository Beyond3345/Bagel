**Bagel 1.0.0 beta 2.** A test release for a few people, for Mac only: Windows and Linux stay on beta 1 for now. Please report anything odd.

**New in beta 2**
- **Projects:** societies, projects and competitions that run across terms and years. They live in their own Projects section, with deadlines that carry an importance (Low to Critical) instead of a weight; a deadline climbs on Today as it nears, faster in its last three days.
- **Import a folder** (Settings › Files): Bagel reads a folder laid out as `Y1T1`, `Y1T2`… with course-code folders inside, and asks you, step by step, what each term, course and other folder is. Nothing on disk is moved or renamed.
- **Prepare your folder with an AI agent:** `docs/agent-folder-guide.md` in the repository tells Claude Code, Codex or a similar agent how to tidy the folder and write a `bagel-course.txt` per course (assessments, weights, dates, scores and each assessment's files) that the import reads.
- **Course page:** Course guide and Course notes slots, and Lectures and Tutorials tabs listing the files in those folders.
- **Final grade only:** a course can have just its final grade (a letter or its grade points) and no marks; its unmarked work no longer shows as overdue.
- **Run setup again** (Settings › Courses and grades), without losing anything.
- **Fixed:** removing a course that still had assessments showed an error once, then did nothing. It now asks first.

**Before you start**
- Your data stays on your computer. Settings › Backup makes a copy: make one before updating, and before importing a folder.
- Sync between computers: both computers need beta 2 before they sync again (the older one waits with "Update Bagel").

**Installing**
- **Mac** (Apple silicon): open the .dmg and drag Bagel to Applications. This beta isn't notarised yet, so the first time, right-click Bagel › Open, then Open.

**Updating from beta 1.** Download the .dmg below and drag Bagel to Applications, replacing the old one; your data stays where it is. Betas don't offer each other as updates: Bagel's update check only sees full releases, and will offer 1.0.0 when it's out.
