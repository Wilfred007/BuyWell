-- Turn on full enforcement of the public keyword listing rules.
--
-- Run this ONLY after seed_land_tester.sql has succeeded and the verification
-- at the bottom of that script showed the vendor as kyc_verified = t and
-- has_keyword_product = t.
--
-- Order matters. With both rules on and no eligible vendor seeded, every
-- keyword screen is empty and there is no way to tell "enforcement works" from
-- "enforcement broke the page". The seeded vendor is the positive control: if
-- Land shows exactly Land Tester and nothing else, the rules are working.
--
-- To roll back instantly, without a deployment:
--   UPDATE keyword_listing_rules SET enabled = false;

UPDATE keyword_listing_rules
SET enabled = true, updated_at = NOW()
WHERE rule IN ('require_owner_kyc', 'require_keyword_product');

SELECT rule, enabled, updated_at FROM keyword_listing_rules ORDER BY rule;

-- What the app will now show under every keyword that has any vendor at all.
-- Expect Land -> Land Tester, and other keywords to be empty until their
-- vendors complete KYC and hold a product tagged to that keyword.
SELECT k.name AS keyword, count(*) AS vendors_visible
FROM keyword_public_stores ks
JOIN keywords k ON k.id = ks.keyword_id
GROUP BY k.name
ORDER BY vendors_visible DESC, k.name;
