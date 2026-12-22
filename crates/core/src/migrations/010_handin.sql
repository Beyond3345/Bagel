-- Handing in (owner request, 23 December 2026): the page an assessment is handed in on, and what
-- was handed in: the file's name, when (local time), and its SHA-256.
ALTER TABLE assessments ADD COLUMN submit_url TEXT;
ALTER TABLE assessments ADD COLUMN handed_file TEXT;
ALTER TABLE assessments ADD COLUMN handed_at TEXT;
ALTER TABLE assessments ADD COLUMN handed_sha TEXT;
