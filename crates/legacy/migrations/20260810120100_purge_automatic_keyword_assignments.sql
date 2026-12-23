-- Purge automatically-assigned keyword links (owner decision, 2026-08-10).
--
-- Why these rows cannot be repaired in place
--
-- They were written by the auto-link job from a fuzzy Typesense search with no
-- category filter on the store leg and no relevance threshold, and their
-- relevance_score was computed as `text_match.min(1.0)`. Typesense text_match
-- is an int64 in the order of 10^18, so EVERY row stored exactly 1.00. There is
-- therefore no surviving signal that distinguishes a correct automatic
-- assignment from a wrong one — the evidence needed to keep "the good ones"
-- was destroyed on write. Deleting and letting the corrected job rebuild is the
-- only option that ends with a trustworthy table.
--
-- Manual assignments (assignment_type = 'manual') are a human decision and are
-- left untouched.
--
-- Recovery
--
-- The rows are copied to backup tables before deletion, so this is reversible
-- without a database restore:
--   INSERT INTO keyword_stores SELECT * FROM keyword_stores_automatic_backup_20260810;
-- Drop the backup tables once the rebuilt assignments have been reviewed and
-- the corrected auto-link job has run at least once.

-- Fail rather than silently double-run if this migration is somehow applied
-- twice; the backup tables are the record and must not be overwritten with
-- post-purge (empty) contents.
CREATE TABLE keyword_stores_automatic_backup_20260810 AS
SELECT * FROM keyword_stores WHERE assignment_type = 'automatic';

CREATE TABLE keyword_products_automatic_backup_20260810 AS
SELECT * FROM keyword_products WHERE assignment_type = 'automatic';

DELETE FROM keyword_stores WHERE assignment_type = 'automatic';

-- keyword_products is purged for the same reason and, since the new public
-- listing rule makes a vendor's eligibility depend on having an available
-- product tagged to that keyword, leaving these rows polluted would readmit
-- exactly the vendors this change is meant to exclude.
DELETE FROM keyword_products WHERE assignment_type = 'automatic';
