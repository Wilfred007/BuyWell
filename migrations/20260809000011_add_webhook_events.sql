-- Provider webhook events: the claim record that makes redelivery safe.
--
-- Providers redeliver, so the handler must tolerate a duplicate. It claims by
-- `INSERT ... ON CONFLICT DO NOTHING`: zero rows back means somebody else owns
-- this event, with no read-then-write race in between.
--
-- Name collision, recorded rather than discovered later: legacy's
-- `20251204000000_add_paystack_webhook_and_ledger_tables.sql` also creates a
-- `webhook_events` table with a different shape. The two never meet — legacy's
-- migrations are not applied to this database, and under archive-and-rebuild
-- (P0-01) legacy's copy does not survive. If that plan ever changes to a shared
-- database, this table must be renamed before P5-01.
SET lock_timeout = '5s';

CREATE TABLE webhook_events (
    id           UUID PRIMARY KEY,
    provider     TEXT NOT NULL CHECK (provider IN ('paystack', 'monnify')),
    -- The provider's own reference for the event being reported.
    reference    TEXT NOT NULL,
    event_type   TEXT NOT NULL,
    payload      JSONB NOT NULL,
    -- Whether the constant-time signature check passed. Recorded, never
    -- trusted from the request itself.
    signature_ok BOOLEAN NOT NULL,
    status       webhook_status NOT NULL DEFAULT 'received',
    last_error   TEXT,
    received_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    processed_at TIMESTAMPTZ,

    CONSTRAINT webhook_events_processed_at_matches_status
        CHECK ((status = 'processed') = (processed_at IS NOT NULL)),

    -- The claim. One row per provider event, ever.
    CONSTRAINT webhook_events_unique_per_provider_reference
        UNIQUE (provider, reference)
);
