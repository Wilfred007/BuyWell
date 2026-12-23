-- Category browse screens were showing vendors with an empty storefront: a
-- store can carry a category tag (store_category_assignments) without ever
-- having listed a single product. Unlike keywords, categories have no
-- per-product tag (products are not linked to store_category_mappings at
-- all — category membership lives on the store, not the product) so the
-- only meaningful check is "does this store have at least one Available
-- product", not "is a product tagged to this category".
--
-- New rule, shipped off like every other rule added since 2026-08-10: flip it
-- once coverage is measured.
--
--   UPDATE vendor_eligibility_rules SET enabled = true WHERE rule = 'require_available_product';

INSERT INTO vendor_eligibility_rules (rule, enabled, note) VALUES
    ('require_available_product', false,
     'Store must have at least one product with status = ''Available''. Categories have no per-product tag, so this checks the store''s catalogue as a whole, not a category-specific tag. Off until coverage is measured.')
ON CONFLICT (rule) DO NOTHING;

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
  );

-- No new index: idx_products_store_status (store_id, status) already exists,
-- created by 20260810120000_public_keyword_listing_eligibility.sql.
