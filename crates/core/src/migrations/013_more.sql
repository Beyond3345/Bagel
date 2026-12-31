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

-- The entry a project's `.bib` has for the item: another project may cite the same work differently.
-- Empty until that file is read again.
ALTER TABLE library_uses ADD COLUMN entry TEXT;

-- 1 once the work was marked submitted again without a file from Bagel: the hand-in record is then
-- of an earlier time.
ALTER TABLE assessments ADD COLUMN handed_before INTEGER NOT NULL DEFAULT 0;
