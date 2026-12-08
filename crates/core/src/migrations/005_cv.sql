-- Phase 3 (CV). The cover letter's subject line (render 9): not in the plan's schema. NULL prints
-- "Application for <title>".
ALTER TABLE applications ADD COLUMN subject TEXT;
