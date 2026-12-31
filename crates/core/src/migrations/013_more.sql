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

-- What was removed on this computer, kept 30 days to put back: the rows as JSON, as Undo has them.
CREATE TABLE recently_removed (id INTEGER PRIMARY KEY, what TEXT NOT NULL, name TEXT NOT NULL,
  at TEXT NOT NULL, data TEXT NOT NULL);

-- A hand-in of several files: all of them, the first included, as JSON pairs of name and SHA-256.
-- The columns of 010 keep the first.
ALTER TABLE assessments ADD COLUMN handed_files TEXT;
