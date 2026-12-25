-- A project that is over: kept with everything in it, but out of the sidebar, Today and Next.
ALTER TABLE courses ADD COLUMN archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1));
