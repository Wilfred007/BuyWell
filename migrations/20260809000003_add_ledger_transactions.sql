-- Ledger transactions: the unit of atomic, balanced money movement.
--
-- A row here is only meaningful together with its entries; the deferred
-- constraint triggers added later in this series are what make that true at
-- COMMIT rather than by convention.
SET lock_timeout = '5s';

CREATE TABLE ledger_transactions (
    id              UUID PRIMARY KEY,
    kind            ledger_tx_kind NOT NULL,
    status          ledger_tx_status NOT NULL,
    currency        VARCHAR(3) NOT NULL CHECK (currency IN ('NGN', 'USD')),
    -- The application-level idempotency guard lives in `idempotency_keys`.
    -- This column is the second guard: the safety net if that layer has a bug.
    idempotency_key TEXT,
    initiated_by    UUID REFERENCES users (id) ON DELETE RESTRICT,
    initiated_via   initiated_via NOT NULL,
    -- Set by `LedgerTransaction::reverse`; points at the transaction undone.
    reverses        UUID REFERENCES ledger_transactions (id) ON DELETE RESTRICT,
    description     TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    posted_at       TIMESTAMPTZ,

    -- `posted_at` is present exactly when the status is `posted` — the domain
    -- sets the two together in `post()` and nowhere else.
    CONSTRAINT ledger_transactions_posted_at_matches_status
        CHECK ((status = 'posted') = (posted_at IS NOT NULL)),

    -- `reverse()` sets `kind = reversal` and `reverses = Some(id)` together, so
    -- neither can appear without the other.
    CONSTRAINT ledger_transactions_reverses_matches_kind
        CHECK ((kind = 'reversal') = (reverses IS NOT NULL))
);

-- One transaction per idempotency key, when a key was supplied. Scheduler- and
-- webhook-initiated transactions may legitimately have none, so the index is
-- partial rather than a plain UNIQUE (which would collapse every NULL row
-- together on some engines and read as if it did here).
CREATE UNIQUE INDEX ledger_transactions_idempotency_key
    ON ledger_transactions (idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX ledger_transactions_created_at
    ON ledger_transactions (created_at DESC);
