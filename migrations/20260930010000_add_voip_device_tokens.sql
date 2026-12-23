SET lock_timeout = '5s';

-- PushKit (VoIP) tokens, one per (user, device). Kept apart from device_tokens
-- on purpose: an iPhone holds a regular APNs token AND a VoIP token under the
-- same device_identifier, and the deployed code upserts device_tokens with
-- ON CONFLICT (user_id, device_identifier). Adding a kind column to that table
-- would force a different unique key and break registration on the old binary
-- during rollout. A new table is purely additive.
--
-- No platform column: a VoIP token is iOS by definition, and the register use
-- case refuses any other platform.
CREATE TABLE voip_device_tokens (
    id                UUID PRIMARY KEY,
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token             TEXT NOT NULL,
    device_identifier TEXT NOT NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, device_identifier)
);
