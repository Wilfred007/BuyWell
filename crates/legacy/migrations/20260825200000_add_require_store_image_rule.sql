-- Frontend flagged vendors with no storefront image showing up in browse
-- (keyword listing + category listing). Same rules-engine pattern as every
-- other vendor_eligibility_rules gate: new switch, shipped OFF so the two
-- accounts currently used for manual testing (both imageless) keep showing
-- while the feature is verified end-to-end, then flipped on:
--
--   UPDATE vendor_eligibility_rules SET enabled = true WHERE rule = 'require_store_image';
--
-- Checks stores.logo_image_id (the storefront image set via
-- 20250511140507_add_store_image_id_columns.sql), not users.profile_image_id
-- — a vendor's own headshot has never gated listing eligibility, only the
-- store's public-facing image.

INSERT INTO vendor_eligibility_rules (rule, enabled, note) VALUES
    ('require_store_image', false,
     'Store must have logo_image_id set. Off until the two manual-test accounts (both imageless) get real storefront images, then flip to true.')
ON CONFLICT (rule) DO NOTHING;

-- Vendors that may be listed under a keyword — rewritten from
-- 20260811060000's definition, adding the require_store_image gate.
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
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_store_image')
      OR s.logo_image_id IS NOT NULL
  );

-- Vendors that may be listed / routed to under a category — rewritten from
-- 20260823060000's definition, adding the same gate.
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
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_available_product')
      OR EXISTS (
          SELECT 1 FROM products p
          WHERE p.store_id = s.id
            AND p.status = 'Available'
      )
  )
  AND (
      NOT vendor_eligibility_rule_enabled('require_store_image')
      OR s.logo_image_id IS NOT NULL
  );
