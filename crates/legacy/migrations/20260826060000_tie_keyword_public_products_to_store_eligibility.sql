-- keyword_public_products only ever checked the owner's KYC status
-- (20260811060000's comment: "product eligibility only ever depended on the
-- owner's KYC status, which it already enforces"). Every rule added to
-- keyword_public_stores since then (require_vendor_agreement,
-- require_availability_enabled, require_business_hours, and now
-- require_store_image) never propagated to the products view, so a vendor
-- hidden from keyword/category store listings kept showing every one of
-- their products under the same keyword/category's products tab —
-- confirmed live 2026-08-26 right after require_store_image was flipped on.
--
-- This is the exact "two independent, partially-disabled copies of the same
-- rule" class of bug 20260811060000 already fixed once for keyword vs.
-- category store listings. Fix here the same way: stop duplicating
-- store-eligibility logic in the products view and instead join against
-- keyword_public_stores, so a product can never outlive its own store's
-- eligibility — current or future rules — by construction.

CREATE OR REPLACE VIEW keyword_public_products AS
SELECT
    kp.keyword_id,
    kp.product_id,
    kp.relevance_score,
    p.store_id
FROM keyword_products kp
JOIN products p ON p.id = kp.product_id
JOIN keyword_public_stores ks
    ON ks.keyword_id = kp.keyword_id AND ks.store_id = p.store_id
WHERE p.status = 'Available';
