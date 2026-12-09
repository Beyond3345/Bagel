-- The organised University folder (owner request, 9 December 2026): each term and course keeps
-- the name of its folder, so renaming one in Bagel never moves files unless the user asks, and
-- the same names are used on every device.
ALTER TABLE terms ADD COLUMN folder TEXT;
ALTER TABLE courses ADD COLUMN folder TEXT;
