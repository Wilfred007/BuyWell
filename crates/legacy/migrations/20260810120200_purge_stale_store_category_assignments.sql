-- Remove vendor category choices that predate the category-table rewrite.
--
-- What happened
--
-- `store_category_mappings` ids were reused for different names. Rows 1-15 have
-- existed since 2025-10-07, but they no longer carry the names the
-- 20251007095428 migration seeded onto them, and ids 22-66 were bulk-inserted on
-- 2025-11-21. Any store_category_assignments row written before that point now
-- names a category the vendor never chose.
--
-- The evidence, measured on production 2026-08-10:
--
--   * Three separate laundries and a cleaning company sit in "Real Estate" —
--     which is why laundries appeared under the "Land" keyword.
--   * "Crunchies Fast food and Bakery" sits in "Books & Literature".
--   * "Kento Cosmetics & Salon" sits in "Bathroom essentials".
--   * Vendors that chose a category AFTER the rewrite are filed correctly:
--     "Lawrence Gadgets" in "Laptops & Computers" and "Phone & Accessories".
--
-- Why delete rather than repair
--
-- What these vendors originally chose is unrecoverable — the old category table
-- was dropped, not migrated. Anything we put back would be our guess at their
-- intent, wearing the appearance of their choice. An absent category is honest
-- and the vendor fixes it in the app in one action; a wrong category is
-- invisible to everyone and silently mis-files them forever.
--
-- What this costs today: nothing visible. Every affected vendor is already
-- excluded from keyword screens by the KYC rule, because no vendor on
-- production has completed KYC. Doing it now stops these categories resurfacing
-- as vendors get verified.
--
-- Rows are copied to a backup table first, so this is reversible:
--   INSERT INTO store_category_assignments
--   SELECT * FROM store_category_assignments_stale_backup_20260810;

CREATE TABLE store_category_assignments_stale_backup_20260810 AS
SELECT * FROM store_category_assignments
WHERE created_at < TIMESTAMPTZ '2025-11-21 00:00:00+00';

DELETE FROM store_category_assignments
WHERE created_at < TIMESTAMPTZ '2025-11-21 00:00:00+00';
