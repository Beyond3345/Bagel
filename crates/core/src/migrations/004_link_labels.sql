-- A nickname and tags on each link (owner request, 9 December 2026): any file or folder can be
-- linked, several per assessment, each named and tagged by the user. Tags are comma-separated.
ALTER TABLE links ADD COLUMN label TEXT;
ALTER TABLE links ADD COLUMN tags TEXT;
