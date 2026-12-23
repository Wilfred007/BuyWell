-- Funding intents: what a user asked to pay, recorded *before* any money moves.
--
-- A provider webhook arrives signed but otherwise unattributed — it names a
-- reference, not one of our users. Binding the reference to a user and an
-- expected amount up front is what stops a webhook from naming a user, or an
-- amount, that we never agreed to. Without it the only alternative is trusting
-- whatever the payload echoes back, which is a smaller thing to get wrong but
-- still a thing to get wrong.
--
-- The reference is **ours**: we generate it and hand it to the provider at
-- initiation, so the provider echoes it rather than inventing it.
SET lock_timeout = '5s';

CREATE TYPE funding_intent_status AS ENUM ('pending', 'fulfilled', 'abandoned');

CREATE TABLE funding_intents (
    reference    TEXT PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    -- What the user asked to pay. A webhook reporting a different figure is not
    -- this intent being fulfilled, whatever it claims.
    amount       NUMERIC(20, 4) NOT NULL CHECK (amount > 0),
    currency     VARCHAR(3) NOT NULL CHECK (currency IN ('NGN', 'USD')),
    status       funding_intent_status NOT NULL DEFAULT 'pending',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- After this, a payment against the reference is late enough to want a
    -- human's eyes rather than an automatic credit.
    expires_at   TIMESTAMPTZ NOT NULL,
    fulfilled_at TIMESTAMPTZ,

    CONSTRAINT funding_intents_fulfilled_at_matches_status
        CHECK ((status = 'fulfilled') = (fulfilled_at IS NOT NULL))
);

-- "What is this user waiting to pay?" — the account-screen query.
CREATE INDEX funding_intents_user_pending
    ON funding_intents (user_id, created_at DESC)
    WHERE status = 'pending';
