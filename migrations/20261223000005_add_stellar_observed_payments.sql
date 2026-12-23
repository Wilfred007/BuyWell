-- Every payment the watcher has seen on the platform account, and what became
-- of it.
--
-- This is the audit trail for the Stellar rail. A Paystack event is stored
-- verbatim in `webhook_events`; an on-chain payment has no signed envelope, so
-- the facts the decision was made on are recorded here instead. "Why was this
-- deposit not credited?" must be answerable from this table alone.
--
-- One row per operation, ever: `(tx_hash, op_index)` is the identity of a
-- payment on Stellar, since one transaction can carry several payments. That
-- UNIQUE is also the first of two guards against a double credit — the second
-- is the ledger's own unique index on the idempotency key derived from the
-- same pair.
--
-- Amounts are NUMERIC(20, 7): Stellar's native precision, finer than the
-- cent-scale `Money` the ledger holds. What was observed is recorded exactly;
-- rounding to ledger scale happens once, at credit time, in application code.
SET lock_timeout = '5s';

CREATE TABLE stellar_observed_payments (
    id                    UUID PRIMARY KEY,
    tx_hash               TEXT NOT NULL CHECK (tx_hash ~ '^[0-9a-f]{64}$'),
    op_index              INTEGER NOT NULL CHECK (op_index >= 0),
    -- Horizon's cursor for this payment; what `stellar_watcher_cursors` stores.
    paging_token          TEXT NOT NULL,
    source_account        TEXT NOT NULL,
    destination_account   TEXT NOT NULL,
    -- `native` for XLM; otherwise the asset's code and its issuer. Issuer is
    -- recorded because anyone can issue a token called "USDC" — the code alone
    -- proves nothing.
    asset_code            TEXT NOT NULL,
    asset_issuer          TEXT,
    amount                NUMERIC(20, 7) NOT NULL CHECK (amount > 0),
    memo_type             TEXT NOT NULL
                              CHECK (memo_type IN ('none', 'id', 'text', 'hash', 'return')),
    -- The memo as Horizon reports it. Text so every memo type fits; only
    -- `id` memos can match an intent.
    memo                  TEXT,
    -- When the ledger that closed this transaction closed.
    ledger_closed_at      TIMESTAMPTZ NOT NULL,
    observed_at           TIMESTAMPTZ NOT NULL DEFAULT now(),

    -- What the watcher decided.
    --   credited       matched an intent and credited the wallet
    --   pending_review matched an intent but needs a human first (expired
    --                  intent, amount differs from what was asked)
    --   unmatched      no intent for the memo, or no memo at all
    --   rejected       not a deposit we accept (wrong asset or issuer, failed
    --                  or non-payment operation)
    status                TEXT NOT NULL
                              CHECK (status IN ('credited', 'pending_review', 'unmatched', 'rejected')),
    -- Why, in words an operator can act on. Required for everything except a
    -- clean credit.
    reason                TEXT,
    funding_reference     TEXT REFERENCES funding_intents (reference) ON DELETE RESTRICT,
    -- ON DELETE RESTRICT, never CASCADE: this row is part of the financial
    -- audit trail and must not vanish with the transaction it points at.
    ledger_transaction_id UUID REFERENCES ledger_transactions (id) ON DELETE RESTRICT,

    CONSTRAINT stellar_observed_payments_unique_operation
        UNIQUE (tx_hash, op_index),

    -- A credit has both the intent it fulfilled and the ledger entry it made;
    -- anything else has no ledger entry, because no money moved.
    CONSTRAINT stellar_observed_payments_credit_has_ledger_transaction
        CHECK ((status = 'credited') = (ledger_transaction_id IS NOT NULL)),
    CONSTRAINT stellar_observed_payments_credit_has_intent
        CHECK (status <> 'credited' OR funding_reference IS NOT NULL),
    CONSTRAINT stellar_observed_payments_non_credit_has_reason
        CHECK (status = 'credited' OR reason IS NOT NULL),
    -- Native has no issuer; everything else must name one.
    CONSTRAINT stellar_observed_payments_issuer_matches_asset
        CHECK ((asset_code = 'native') = (asset_issuer IS NULL))
);

-- The operator's queue: what still needs a human, oldest first.
CREATE INDEX stellar_observed_payments_needs_attention
    ON stellar_observed_payments (observed_at)
    WHERE status IN ('pending_review', 'unmatched');

-- "What happened to this user's deposit?" — joins back through the intent.
CREATE INDEX stellar_observed_payments_funding_reference
    ON stellar_observed_payments (funding_reference)
    WHERE funding_reference IS NOT NULL;
