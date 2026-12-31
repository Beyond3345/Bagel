-- The second round of ideas (beta 4). Everything here is optional or has a default, so that data
-- from before it means the same.

-- The portal's page, notes to yourself, the advert's words that don't count (one a line), and what
-- the export prints: Chinese dates and wording, and the referees of its letters.
ALTER TABLE applications ADD COLUMN url TEXT;
ALTER TABLE applications ADD COLUMN notes TEXT;
ALTER TABLE applications ADD COLUMN left_out TEXT;
ALTER TABLE applications ADD COLUMN language TEXT CHECK (language IN ('en', 'zh'));
ALTER TABLE applications ADD COLUMN referees INTEGER NOT NULL DEFAULT 0 CHECK (referees IN (0, 1));

-- Your own order among records without dates, or of one month.
ALTER TABLE cv_entries ADD COLUMN sort INTEGER NOT NULL DEFAULT 0;

-- Notes on an assessment.
ALTER TABLE assessments ADD COLUMN notes TEXT;

-- Bonus work, which adds to the marks without being part of the 100%; and work of which only the
-- best few count: the group's name, the same on each of its assessments, and how many.
ALTER TABLE assessments ADD COLUMN bonus INTEGER NOT NULL DEFAULT 0 CHECK (bonus IN (0, 1));
ALTER TABLE assessments ADD COLUMN best_group TEXT;
ALTER TABLE assessments ADD COLUMN keep_best INTEGER CHECK (keep_best > 0);
-- What was removed on this computer, kept 30 days to put back: the rows as JSON, as Undo has them.
CREATE TABLE recently_removed (id INTEGER PRIMARY KEY, what TEXT NOT NULL, name TEXT NOT NULL,
  at TEXT NOT NULL, data TEXT NOT NULL);

-- The event of a learning site's calendar file an assessment came from, so that reading the file
-- again moves it instead of adding it twice.
ALTER TABLE assessments ADD COLUMN calendar_uid TEXT;

-- A hand-in of several files: all of them, the first included, as JSON pairs of name and SHA-256.
-- The columns of 010 keep the first.
ALTER TABLE assessments ADD COLUMN handed_files TEXT;

-- The entry a project's `.bib` has for the item: another project may cite the same work differently.
-- Empty until that file is read again.
ALTER TABLE library_uses ADD COLUMN entry TEXT;

-- 1 once the work was marked submitted again without a file from Bagel: the hand-in record is then
-- of an earlier time.
ALTER TABLE assessments ADD COLUMN handed_before INTEGER NOT NULL DEFAULT 0;
