-- The signed transaction behind every Stellar payout, saved before it is sent.
--
-- This table is what makes a retry safe. A Stellar payment is identified by the
-- hash of a transaction that includes a sequence number and a time window; build a
-- fresh transaction on each attempt and each one is a *different* payment, so a
-- retry after a timeout can pay twice. Instead the first attempt builds and signs
-- the transaction **once**, writes it here, and only then submits it. Every later
-- attempt — after a timeout, a restart or a crash — finds this row and submits or
-- looks up *the same* transaction, so the same hash is either on the ledger or it
-- is not.
--
-- The row is written BEFORE the network call on purpose. Written after, a crash
-- between the two would leave a transaction on the network that nothing records.
--
-- `status` is what we last learned, not what is true: `built` and `submitted` are
-- both "may be on the network". Only `settled` and `failed` are decisions, and the
-- rule for `failed` is strict: the transaction was seen failing on the ledger, or
-- its time window closed and Horizon's history had passed it without it ever
-- appearing — so it can never apply.
SET lock_timeout = '5s';

CREATE TABLE stellar_payouts (
    -- Our idempotency key for the withdrawal. One transaction per key, ever.
    idempotency_key UUID PRIMARY KEY,
    tx_hash         TEXT NOT NULL UNIQUE CHECK (tx_hash ~ '^[0-9a-f]{64}$'),
    -- The signed envelope, base64 XDR, exactly as submitted.
    envelope_xdr    TEXT NOT NULL CHECK (envelope_xdr <> ''),
    -- The source account's sequence number this transaction uses. Kept so the next
    -- payout can take the one after it while this one is still unresolved.
    sequence        BIGINT NOT NULL CHECK (sequence > 0),
    -- After this ledger close time the transaction can no longer apply.
    max_time        TIMESTAMPTZ NOT NULL,
    status          TEXT NOT NULL CHECK (status IN ('built', 'submitted', 'settled', 'failed')),
    -- Why it failed, for `failed` only.
    failure         TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),

    CONSTRAINT stellar_payouts_failure_matches_status
        CHECK ((status = 'failed') = (failure IS NOT NULL))
);

-- "What is still in flight?" — the next payout's sequence number is taken after
-- the highest of these.
CREATE INDEX stellar_payouts_unresolved
    ON stellar_payouts (sequence)
    WHERE status IN ('built', 'submitted');
