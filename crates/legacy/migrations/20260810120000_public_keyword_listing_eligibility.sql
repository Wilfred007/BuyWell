-- Public listing eligibility for keyword screens.
--
-- Two views define, in one place, which vendors and products may appear under a
-- keyword. Every read path that serves a public keyword screen selects from
-- these instead of hitting keyword_stores / keyword_products directly, so the
-- rule cannot drift between the store list, the product list, their geo
-- variants, and the counts shown beside them. Before this, each query repeated
-- its own partial version of the rule and they had already diverged.
--
-- The intended rule (owner decision, 2026-08-10):
--   1. The vendor's owner has completed KYC.
--   2. The vendor has at least one AVAILABLE product tagged to THAT keyword —
--      not merely any product. A vendor under "land" must have land to sell.
--   3. The store itself is active and not hidden.
--
-- Rules 1 and 2 ship SWITCHED OFF. Why: measured against production on
-- 2026-08-10, of the 99 vendor-keyword links that existed, 99 were active and
-- unhidden, 0 had an owner with verified KYC (the kyc_verifications table is
-- empty and no user carries a kyc_identifier_hash), and 2 had a product tagged
-- to their own keyword. Enabling either rule that day would have emptied every
-- keyword screen in the app — a larger outage than the defect being fixed.
--
-- They are switches rather than deletions because the rules are right and the
-- data will catch up. Turning one on is an UPDATE, not a deployment:
--
--   UPDATE keyword_listing_rules SET enabled = true WHERE rule = 'require_owner_kyc';
--
-- Check what a rule would cost before enabling it:
--
--   SELECT count(*) FROM keyword_stores ks JOIN stores s ON s.id = ks.store_id
--   WHERE EXISTS (SELECT 1 FROM kyc_verifications v
--                 WHERE v.user_id = s.owner_id AND v.status = 'Verified');
--
-- Note on rule 2: eligibility is judged per keyword, which is why it lives in
-- the view rather than as a boolean column on stores. The same vendor can be
-- eligible under one keyword and not another, and that is the intended meaning.

CREATE TABLE IF NOT EXISTS keyword_listing_rules (
    rule        TEXT PRIMARY KEY,
    enabled     BOOLEAN NOT NULL DEFAULT false,
    note        TEXT,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO keyword_listing_rules (rule, enabled, note) VALUES
    ('require_owner_kyc', false,
     'Vendor owner must have a Verified row in kyc_verifications. Off: that table is empty on production as of 2026-08-10, so enabling it hides every vendor.'),
    ('require_keyword_product', false,
     'Vendor must have an available product tagged to the same keyword. Off: only 2 of 99 links satisfied this on 2026-08-10.')
ON CONFLICT (rule) DO NOTHING;

-- Reading a switch. Defaults to false for an unknown rule rather than NULL:
-- a NULL would propagate through the view's WHERE clause and silently filter
-- every row, turning a missing configuration row into an empty app.
CREATE OR REPLACE FUNCTION keyword_listing_rule_enabled(p_rule TEXT)
RETURNS BOOLEAN
LANGUAGE sql
STABLE
AS $$
    SELECT COALESCE((SELECT enabled FROM keyword_listing_rules WHERE rule = p_rule), false);
$$;

-- Vendors that may be listed under a keyword.
CREATE OR REPLACE VIEW keyword_public_stores AS
SELECT
    ks.keyword_id,
    ks.store_id,
    ks.relevance_score,
    ks.assignment_type
FROM keyword_stores ks
JOIN stores s ON s.id = ks.store_id
WHERE s.status = 'active'
  AND s.is_hidden = false
  AND (
      NOT keyword_listing_rule_enabled('require_owner_kyc')
      OR EXISTS (
          SELECT 1
          FROM kyc_verifications k
          WHERE k.user_id = s.owner_id
            AND k.status = 'Verified'
      )
  )
  AND (
      NOT keyword_listing_rule_enabled('require_keyword_product')
      OR EXISTS (
          SELECT 1
          FROM keyword_products kp
          JOIN products p ON p.id = kp.product_id
          WHERE kp.keyword_id = ks.keyword_id
            AND p.store_id = s.id
            AND p.status = 'Available'
      )
  );

-- Products that may be listed under a keyword.
--
-- Driven by keyword_products, the per-product tag. The keyword screens used to
-- reach products through keyword_stores, which meant a vendor tagged to "land"
-- contributed its entire catalogue to the land keyword, phone cases included.
-- That correction is unconditional — it is a defect fix, not a policy switch.
CREATE OR REPLACE VIEW keyword_public_products AS
SELECT
    kp.keyword_id,
    kp.product_id,
    kp.relevance_score,
    p.store_id
FROM keyword_products kp
JOIN products p ON p.id = kp.product_id
JOIN stores s ON s.id = p.store_id
WHERE p.status = 'Available'
  AND s.status = 'active'
  AND s.is_hidden = false
  AND (
      NOT keyword_listing_rule_enabled('require_owner_kyc')
      OR EXISTS (
          SELECT 1
          FROM kyc_verifications k
          WHERE k.user_id = s.owner_id
            AND k.status = 'Verified'
      )
  );

-- Supporting indexes for the EXISTS probes above.
-- Created without CONCURRENTLY because this migration also creates the views
-- that depend on the tables; the keyword tables are small (99 and 69 rows on
-- production as of 2026-08-10) and this runs in a maintenance window. If they
-- have grown, split the index creation into its own migration and use
-- CONCURRENTLY.
CREATE INDEX IF NOT EXISTS idx_kyc_verifications_user_status
    ON kyc_verifications (user_id, status);

CREATE INDEX IF NOT EXISTS idx_products_store_status
    ON products (store_id, status);

CREATE INDEX IF NOT EXISTS idx_keyword_products_keyword_product
    ON keyword_products (keyword_id, product_id);
