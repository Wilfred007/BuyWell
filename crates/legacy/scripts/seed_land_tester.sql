-- Seed a known-good vendor for the "Land" keyword, so full enforcement can be
-- proved in production after deployment.
--
-- Why this exists: the eligibility rules require a KYC-verified owner and an
-- available product tagged to the keyword. Production has neither for any
-- vendor (kyc_verifications is empty), so with the rules switched on every
-- keyword screen would be empty and we could not tell "the rule works" apart
-- from "the rule broke the page". This vendor is the positive control: if Land
-- shows exactly this vendor and nothing else, enforcement is working.
--
-- This is a script, not a migration. It seeds data into one environment
-- deliberately; it is not part of the schema every environment must have.
--
-- Safe to re-run: every insert is guarded, so a second run changes nothing.
--
-- The keyword links are written as assignment_type = 'manual' on purpose:
--   * the purge migration only deletes 'automatic' rows, so this vendor
--     survives it;
--   * the auto-link job only overwrites 'automatic' rows, so it will not
--     rewrite or drop this one every 100 seconds.
--
-- To remove it afterwards, see the DELETE block at the end of this file.

DO $$
DECLARE
    v_keyword_id     UUID;
    v_category_id    INT;
    v_user_id        UUID;
    v_store_id       UUID;
    v_user_cat_id    INT;
    v_product_id     INT;
BEGIN
    -- 1. The keyword and the category it belongs to. Both must already exist;
    --    inventing them here would hide a misconfiguration behind a test.
    SELECT id, store_category_id INTO v_keyword_id, v_category_id
    FROM keywords WHERE name = 'Land';

    IF v_keyword_id IS NULL THEN
        RAISE EXCEPTION 'No keyword named "Land" exists — nothing to test against';
    END IF;
    IF v_category_id IS NULL THEN
        RAISE EXCEPTION 'Keyword "Land" has no store_category_id; the auto-link job cannot category-filter it';
    END IF;

    -- 2. The owner.
    SELECT id INTO v_user_id FROM users WHERE phone_number = '+2349000000001';
    IF v_user_id IS NULL THEN
        INSERT INTO users (phone_number, phone_verified)
        VALUES ('+2349000000001', true)
        RETURNING id INTO v_user_id;
    END IF;

    -- 3. KYC. This is the rule that currently excludes every vendor, so the
    --    control needs a genuinely Verified row rather than a fudge elsewhere.
    IF NOT EXISTS (SELECT 1 FROM kyc_verifications WHERE user_id = v_user_id) THEN
        INSERT INTO kyc_verifications (user_id, identifier_type, identifier_hash, status, verified_at)
        VALUES (v_user_id, 'BVN', 'seed-land-tester-not-a-real-identifier', 'Verified', NOW());
    END IF;

    -- 4. The store.
    SELECT id INTO v_store_id FROM stores WHERE name = 'Land Tester';
    IF v_store_id IS NULL THEN
        INSERT INTO stores (owner_id, name, description, logo_url, banner_url,
                            contact_email, store_type, status, is_hidden)
        VALUES (v_user_id,
                'Land Tester',
                'Test vendor for verifying keyword listing rules. Not a real business.',
                '', '', 'land-tester@kudicall.test', 'Product', 'active', false)
        RETURNING id INTO v_store_id;
    END IF;

    -- 5. Put the store in the keyword's category. Without this the corrected
    --    auto-link job would not consider it for the Land keyword at all —
    --    which is the whole point of the category filter.
    IF NOT EXISTS (
        SELECT 1 FROM store_category_assignments
        WHERE store_id = v_store_id AND category_type = 'system' AND category_id = v_category_id
    ) THEN
        INSERT INTO store_category_assignments (store_id, category_type, category_id)
        VALUES (v_store_id, 'system', v_category_id);
    END IF;

    -- 6. A product category owned by this user (products.category_id references
    --    user_categories, which is per-user).
    SELECT id INTO v_user_cat_id FROM user_categories
    WHERE user_id = v_user_id AND name = 'Land';
    IF v_user_cat_id IS NULL THEN
        INSERT INTO user_categories (user_id, name) VALUES (v_user_id, 'Land')
        RETURNING id INTO v_user_cat_id;
    END IF;

    -- 7. An AVAILABLE product. The name contains the keyword so the corrected
    --    auto-link job finds it on an exact, whole-word match.
    SELECT id INTO v_product_id FROM products
    WHERE store_id = v_store_id AND product_name = 'Land';
    IF v_product_id IS NULL THEN
        INSERT INTO products (store_id, product_name, description, price, category_id, status)
        VALUES (v_store_id, 'Land',
                'Test listing for keyword verification. Not for sale.',
                1000000, v_user_cat_id, 'Available')
        RETURNING id INTO v_product_id;
    END IF;

    -- 8. Link both to the keyword as MANUAL assignments (see header).
    INSERT INTO keyword_products (keyword_id, product_id, relevance_score, assignment_type)
    VALUES (v_keyword_id, v_product_id, 1.00, 'manual')
    ON CONFLICT (keyword_id, product_id) DO UPDATE SET assignment_type = 'manual';

    INSERT INTO keyword_stores (keyword_id, store_id, relevance_score, assignment_type)
    VALUES (v_keyword_id, v_store_id, 1.00, 'manual')
    ON CONFLICT (keyword_id, store_id) DO UPDATE SET assignment_type = 'manual';

    RAISE NOTICE 'Land Tester seeded: user=% store=% product=% keyword=% category=%',
        v_user_id, v_store_id, v_product_id, v_keyword_id, v_category_id;
END $$;

-- Confirm the vendor is eligible under FULL enforcement.
SELECT s.name AS vendor,
       EXISTS (SELECT 1 FROM kyc_verifications k WHERE k.user_id = s.owner_id AND k.status = 'Verified') AS kyc_verified,
       EXISTS (SELECT 1 FROM keyword_products kp JOIN products p ON p.id = kp.product_id
               WHERE kp.keyword_id = ks.keyword_id AND p.store_id = s.id AND p.status = 'Available') AS has_keyword_product,
       ks.assignment_type
FROM keyword_stores ks
JOIN stores s ON s.id = ks.store_id
JOIN keywords k ON k.id = ks.keyword_id
WHERE k.name = 'Land' AND s.name = 'Land Tester';

-- ---------------------------------------------------------------------------
-- Removal, when the control is no longer wanted. Order matters (FKs).
--
-- DELETE FROM keyword_products WHERE product_id IN
--     (SELECT id FROM products WHERE store_id = (SELECT id FROM stores WHERE name = 'Land Tester'));
-- DELETE FROM keyword_stores  WHERE store_id = (SELECT id FROM stores WHERE name = 'Land Tester');
-- DELETE FROM products        WHERE store_id = (SELECT id FROM stores WHERE name = 'Land Tester');
-- DELETE FROM store_category_assignments WHERE store_id = (SELECT id FROM stores WHERE name = 'Land Tester');
-- DELETE FROM stores          WHERE name = 'Land Tester';
-- DELETE FROM kyc_verifications WHERE identifier_hash = 'seed-land-tester-not-a-real-identifier';
-- DELETE FROM user_categories WHERE user_id = (SELECT id FROM users WHERE phone_number = '+2349000000001');
-- DELETE FROM users           WHERE phone_number = '+2349000000001';
-- ---------------------------------------------------------------------------
