-- Unify vendor eligibility rules across keyword listing screens AND call routing.
--
-- 2026-08-10's migration (public_keyword_listing_eligibility) fixed the keyword
-- LISTING screens only. Call routing (crates/legacy/src/services/call/
-- bulk_dispatch.rs) turned out to have its own, separate copy of the same
-- eligibility idea: the keyword-routing query read raw keyword_stores directly
-- (bypassing keyword_listing_rules entirely), and the category-routing query
-- read raw store_category_assignments with its KYC/agreement/availability/hours
-- checks permanently commented out (`-- TODO: Re-enable for production`). Two
-- independent, partially-disabled copies of the same rule meant the listing
-- screen and the actual call could disagree about who is eligible.
--
-- This migration:
--   1. Renames keyword_listing_rules -> vendor_eligibility_rules (the switch
--      table now governs more than keyword listing).
--   2. Adds three rules alongside 2026-08-10's two, all shipped OFF pending a
--      coverage measurement against real vendor data (same reasoning as
--      2026-08-10 — flipping blind risks emptying every queue):
--        - require_vendor_agreement
--        - require_availability_enabled
--        - require_business_hours
--   3. Rewrites keyword_public_stores to enforce all five rules.
--   4. Adds category_public_stores, giving category-based call routing (and any
--      future category listing screen) the same treatment keyword_public_stores
--      already has.
--
-- keyword_public_products is untouched: product eligibility only ever depended
-- on the owner's KYC status (rule 1), which it already enforces.
--
-- NOTE: renaming via `ALTER FUNCTION ... RENAME` does NOT rewrite the function
-- body — the SQL-language body would still say `FROM keyword_listing_rules`,
-- which no longer exists after the table rename below, breaking every
-- eligibility check on first call. So the table is renamed, the old function
-- is dropped, and the new function is created fresh against the new name.

ALTER TABLE keyword_listing_rules RENAME TO vendor_eligibility_rules;

-- CASCADE: keyword_public_stores and keyword_public_products both call this
-- function in their body, so both views are dropped along with it. Both are
-- recreated below — keyword_public_products unconditionally (it needs no rule
-- changes, but its body still names the old function and must be repointed to
-- the new one), keyword_public_stores with the new rules added.
DROP FUNCTION IF EXISTS keyword_listing_rule_enabled(TEXT) CASCADE;

CREATE OR REPLACE FUNCTION vendor_eligibility_rule_enabled(p_rule TEXT)
RETURNS BOOLEAN
LANGUAGE sql
STABLE
AS $$
    SELECT COALESCE((SELECT enabled FROM vendor_eligibility_rules WHERE rule = p_rule), false);
$$;

INSERT INTO vendor_eligibility_rules (rule, enabled, note) VALUES
    ('require_vendor_agreement', false,
     'User must have accepted_vendor_agreement_at set. Off until coverage is measured — likely near-zero, since no live UI flow is confirmed to drive it yet.'),
    ('require_availability_enabled', false,
     'Owner''s call_settings.availability_mode must not be ''disabled''. Off until coverage is measured.'),
    ('require_business_hours', false,
     'If the store has hours configured and enabled, the current time must fall in a schedule slot. Stores with no hours configured, or hours disabled, pass automatically. Off until coverage is measured.')
ON CONFLICT (rule) DO NOTHING;

-- Products that may be listed under a keyword. Dropped by the CASCADE above
-- because its body called the old function name; recreated here unchanged in
-- logic (still only rules 1/2 apply, per the original 2026-08-10 migration),
-- just repointed at vendor_eligibility_rule_enabled.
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
      NOT vendor_eligibility_rule_enabled('require_owner_kyc')
      OR EXISTS (
          SELECT 1
          FROM kyc_verifications k
          WHERE k.user_id = s.owner_id
            AND k.status = 'Verified'
      )
  );

-- Vendors that may be listed under a keyword — now enforcing all five rules.
CREATE OR REPLACE VIEW keyword_public_stores AS
SELECT
    ks.keyword_id,
    ks.store_id,
    ks.relevance_score,
    ks.assignment_type
FROM keyword_stores ks
JOIN stores s ON s.id = ks.store_id
JOIN users u ON u.id = s.owner_id
LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
LEFT JOIN store_hours_settings shs ON shs.store_id = s.id
WHERE s.status = 'active'
  AND s.is_hidden = false
  AND (
      NOT vendor_eligibility_rule_enabled('require_owner_kyc')
      OR EXISTS (
          SELECT 1
          FROM kyc_verifications k
          WHERE k.user_id = s.owner_id
            AND k.status = 'Verified'
      )
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_keyword_product')
      OR EXISTS (
          SELECT 1
          FROM keyword_products kp
          JOIN products p ON p.id = kp.product_id
          WHERE kp.keyword_id = ks.keyword_id
            AND p.store_id = s.id
            AND p.status = 'Available'
      )
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_vendor_agreement')
      OR u.accepted_vendor_agreement_at IS NOT NULL
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_availability_enabled')
      OR cs.availability_mode IS NULL
      OR cs.availability_mode::text != 'disabled'
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_business_hours')
      OR shs.id IS NULL
      OR shs.hours_enabled = false
      OR EXISTS (
          SELECT 1 FROM store_schedule_slots sss
          WHERE sss.store_hours_settings_id = shs.id
            AND TRIM(TO_CHAR(NOW() AT TIME ZONE COALESCE(shs.timezone, 'UTC'), 'Day')) = sss.day_of_week
            AND (NOW() AT TIME ZONE COALESCE(shs.timezone, 'UTC'))::time
                BETWEEN sss.start_time AND sss.end_time
      )
  );

-- Vendors that may be listed / routed to under a category. New view — category
-- routing previously read store_category_assignments directly with no gate.
CREATE OR REPLACE VIEW category_public_stores AS
SELECT
    sca.category_id,
    sca.store_id
FROM store_category_assignments sca
JOIN stores s ON s.id = sca.store_id
JOIN users u ON u.id = s.owner_id
LEFT JOIN call_settings cs ON cs.user_id = s.owner_id
LEFT JOIN store_hours_settings shs ON shs.store_id = s.id
WHERE sca.category_type = 'system'
  AND s.status = 'active'
  AND s.is_hidden = false
  AND (
      NOT vendor_eligibility_rule_enabled('require_owner_kyc')
      OR EXISTS (
          SELECT 1
          FROM kyc_verifications k
          WHERE k.user_id = s.owner_id
            AND k.status = 'Verified'
      )
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_vendor_agreement')
      OR u.accepted_vendor_agreement_at IS NOT NULL
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_availability_enabled')
      OR cs.availability_mode IS NULL
      OR cs.availability_mode::text != 'disabled'
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_business_hours')
      OR shs.id IS NULL
      OR shs.hours_enabled = false
      OR EXISTS (
          SELECT 1 FROM store_schedule_slots sss
          WHERE sss.store_hours_settings_id = shs.id
            AND TRIM(TO_CHAR(NOW() AT TIME ZONE COALESCE(shs.timezone, 'UTC'), 'Day')) = sss.day_of_week
            AND (NOW() AT TIME ZONE COALESCE(shs.timezone, 'UTC'))::time
                BETWEEN sss.start_time AND sss.end_time
      )
  );

CREATE INDEX IF NOT EXISTS idx_users_accepted_vendor_agreement
    ON users (accepted_vendor_agreement_at);

CREATE INDEX IF NOT EXISTS idx_call_settings_user_availability
    ON call_settings (user_id, availability_mode);

CREATE INDEX IF NOT EXISTS idx_store_hours_settings_store
    ON store_hours_settings (store_id);
