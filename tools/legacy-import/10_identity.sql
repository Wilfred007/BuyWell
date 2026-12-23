-- Tier 1: identity. Run with: psql -v ON_ERROR_STOP=1 --single-transaction -f
-- Source: schema legacy_src (snapshot of the legacy prod DB). Target: public.
-- Every statement is re-runnable (ON CONFLICT DO NOTHING). A value the mapping
-- does not recognise yields NULL into a NOT NULL column and aborts the whole
-- transaction on purpose: an unmapped status must be looked at, not guessed.

-- users ---------------------------------------------------------------------
-- Dropped (no target column, tracked in the plan): email_verified, gender,
-- device_token, device_info, settings, suspension_reason, profile_image_file_id,
-- accepted_vendor_agreement_at. loyalty_points and wallets go to holding tables.
INSERT INTO users (
    id, phone_number, phone_verified, status, role, created_at, updated_at,
    first_name, last_name, email, country, state, city, website,
    date_of_birth, profile_image_id, kyc_identifier_hash, transaction_pin_hash
)
SELECT
    u.id,
    u.phone_number,
    u.phone_verified,
    CASE
        WHEN NOT u.is_active THEN 'inactive'
        WHEN lower(u.status) = 'active' THEN 'active'
        -- 'deleted' has no target status. Kept as inactive (not skipped) so the
        -- user's orders, messages and stores keep a valid owner row.
        WHEN lower(u.status) IN ('inactive', 'deleted') THEN 'inactive'
        WHEN lower(u.status) IN ('blocked', 'suspended', 'banned') THEN 'blocked'
    END,
    CASE lower(u.role::text) WHEN 'buyer' THEN 'buyer' WHEN 'seller' THEN 'seller' END,
    u.created_at,
    u.updated_at,
    COALESCE(NULLIF(btrim(u.first_name), ''), NULLIF(split_part(btrim(u.name), ' ', 1), '')),
    COALESCE(
        NULLIF(btrim(u.last_name), ''),
        NULLIF(btrim(substr(btrim(u.name), length(split_part(btrim(u.name), ' ', 1)) + 1)), '')
    ),
    u.email,
    u.country,
    u.state,
    u.city,
    u.website,
    u.date_of_birth,
    u.profile_image_id,
    u.kyc_identifier_hash,
    u.transaction_pin_hash
FROM legacy_src.users u
ON CONFLICT (id) DO NOTHING;

-- device_tokens -------------------------------------------------------------
-- Legacy keeps up to three tokens per device; the new table keeps one regular
-- push token. Tokens are re-registered by the app on next launch, so a
-- best-effort pick is enough: fcm, else apns. The voip token is not a fallback:
-- a PushKit token is not accepted by regular APNs, so a row holding only a voip
-- token would be a dead token that looks alive. It goes to voip_device_tokens.
INSERT INTO device_tokens (id, user_id, platform, token, device_identifier, created_at, updated_at)
SELECT d.id, d.user_id, d.platform,
       COALESCE(d.fcm_token, d.apns_token),
       d.device_identifier, d.created_at, d.updated_at
FROM legacy_src.user_devices d
WHERE COALESCE(d.fcm_token, d.apns_token) IS NOT NULL
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = d.user_id)
ON CONFLICT DO NOTHING;

-- voip_device_tokens --------------------------------------------------------
-- PushKit tokens, one per (user, device). Needs the voip_device_tokens
-- migration (20260930010000). The id is derived from the legacy row id so a
-- re-run does not duplicate. Legacy has no unique key on (user_id,
-- device_identifier), so the newest row wins if a device appears twice.
INSERT INTO voip_device_tokens (id, user_id, token, device_identifier, created_at, updated_at)
SELECT DISTINCT ON (d.user_id, d.device_identifier)
       md5('legacy_voip:' || d.id)::uuid, d.user_id, d.voip_token,
       d.device_identifier, d.created_at, d.updated_at
FROM legacy_src.user_devices d
WHERE d.voip_token IS NOT NULL
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = d.user_id)
ORDER BY d.user_id, d.device_identifier, d.updated_at DESC, d.id
ON CONFLICT DO NOTHING;

-- addresses -----------------------------------------------------------------
-- Legacy id is a serial integer; derive a stable uuid from it so a re-run does
-- not duplicate rows. Two legacy defaults for one user would violate the
-- one-default-per-user index, so only the most recently updated stays default.
INSERT INTO addresses (id, user_id, full_name, phone_number, address_line, state, city, is_default, created_at, updated_at)
SELECT md5('legacy_preferred_address:' || p.id)::uuid, p.user_id, p.full_name, p.phone_number,
       p.address, p.state, p.city,
       p.is_default
           AND row_number() OVER (PARTITION BY p.user_id ORDER BY p.is_default DESC, p.updated_at DESC, p.id DESC) = 1,
       p.created_at, p.updated_at
FROM legacy_src.preferred_addresses p
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = p.user_id)
ON CONFLICT DO NOTHING;

-- contact_discovery_profiles ------------------------------------------------
-- One row per user (newest hash wins); phone_hash is unique across users.
INSERT INTO contact_discovery_profiles (
    user_id, phone_hash, discoverable_by_phone, contact_sync_enabled, last_synced_at, created_at, updated_at
)
SELECT h.user_id, h.phone_hash, lu.discoverable_by_phone, lu.contact_sync_enabled,
       lu.last_contact_sync_at, h.created_at, h.updated_at
FROM (
    SELECT DISTINCT ON (user_id) user_id, phone_hash, created_at, updated_at
    FROM legacy_src.user_phone_hashes
    ORDER BY user_id, updated_at DESC
) h
JOIN legacy_src.users lu ON lu.id = h.user_id
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = h.user_id)
ON CONFLICT DO NOTHING;

-- kyc_verifications ---------------------------------------------------------
-- The target CHECK requires identifier_hash and verified_at once verified; a
-- legacy verified row without verified_at is stamped with its last update.
INSERT INTO kyc_verifications (id, user_id, identifier_type, identifier_hash, status, verification_data, verified_at, created_at, updated_at)
SELECT DISTINCT ON (k.user_id, k.identifier_type)
       k.id, k.user_id, k.identifier_type, k.identifier_hash,
       lower(k.status::text)::kyc_status,
       COALESCE(k.verification_data, '{}'::jsonb),
       CASE WHEN lower(k.status::text) = 'verified' THEN COALESCE(k.verified_at, k.updated_at) ELSE k.verified_at END,
       k.created_at, k.updated_at
FROM legacy_src.kyc_verifications k
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = k.user_id)
ORDER BY k.user_id, k.identifier_type, k.updated_at DESC
ON CONFLICT DO NOTHING;

-- holding tables (wallets, wallet history, loyalty points) -------------------
-- float8 -> text -> numeric keeps the shortest round-trip decimal of the float
-- instead of a binary expansion; round(..., 4) is half-away-from-zero.
INSERT INTO legacy_wallets (
    id, user_id, account_number, bank_name, account_name, bank_code, account_reference,
    balance, balance_raw, status, id_type, id_number, created_at, updated_at
)
SELECT w.id, w.user_id, w.account_number, w.bank_name, w.account_name, w.bank_code, w.account_reference,
       round(w.balance::text::numeric, 4), w.balance::text, w.status, w.id_type, w.id_number,
       w.created_at, w.updated_at
FROM legacy_src.wallets w
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = w.user_id)
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_wallet_transactions (
    id, user_id, type, amount, amount_raw, fee_amount, fee_amount_raw, gross_amount, net_amount,
    currency, status, reference, source, metadata, created_at
)
SELECT t.id, t.user_id, t.type, round(t.amount::text::numeric, 4), t.amount::text,
       round(t.fee_amount::text::numeric, 4), t.fee_amount::text,
       round(t.gross_amount::text::numeric, 4), round(t.net_amount::text::numeric, 4),
       t.currency, t.status, t.reference, t.source, t.metadata, t.created_at
FROM legacy_src.wallet_transactions t
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = t.user_id)
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_user_loyalty_points (user_id, points)
SELECT id, loyalty_points FROM legacy_src.users WHERE loyalty_points <> 0
ON CONFLICT (user_id) DO NOTHING;
