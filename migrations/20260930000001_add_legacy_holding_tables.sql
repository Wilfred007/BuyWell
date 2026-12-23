SET lock_timeout = '5s';

-- Holding tables for data copied out of the legacy production database whose
-- final shape in the new stack is not decided yet (wallets, wallet history,
-- loyalty points). Nothing in the application reads these. They exist so the
-- legacy values survive the cutover verbatim and can be extracted into the real
-- ledger / rewards tables once those schemas are final, then dropped.
--
-- Money is NUMERIC(20,4). The legacy columns were double precision, so each
-- amount is stored twice: the rounded NUMERIC, and `*_raw`, the exact text of
-- the legacy float, so no precision decision made at import time is final.
--
-- user_id is RESTRICT, not CASCADE: these rows are financial records and must
-- outlive a user erasure request the same way ledger rows do.

CREATE TABLE legacy_wallets (
    id                UUID PRIMARY KEY,
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    account_number    TEXT NOT NULL,
    bank_name         TEXT NOT NULL,
    account_name      TEXT NOT NULL,
    bank_code         TEXT,
    account_reference TEXT,
    balance           NUMERIC(20,4) NOT NULL,
    balance_raw       TEXT NOT NULL,
    status            TEXT NOT NULL,
    id_type           TEXT,
    id_number         TEXT,
    created_at        TIMESTAMPTZ,
    updated_at        TIMESTAMPTZ,
    imported_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX legacy_wallets_user_id_idx ON legacy_wallets (user_id);

CREATE TABLE legacy_wallet_transactions (
    id              UUID PRIMARY KEY,
    user_id         UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    type            TEXT NOT NULL,
    amount          NUMERIC(20,4) NOT NULL,
    amount_raw      TEXT NOT NULL,
    fee_amount      NUMERIC(20,4) NOT NULL,
    fee_amount_raw  TEXT NOT NULL,
    gross_amount    NUMERIC(20,4),
    net_amount      NUMERIC(20,4),
    currency        TEXT NOT NULL,
    status          TEXT NOT NULL,
    reference       TEXT,
    source          TEXT,
    metadata        JSONB,
    created_at      TIMESTAMPTZ,
    imported_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX legacy_wallet_transactions_user_id_idx ON legacy_wallet_transactions (user_id);

-- Loyalty points are a different unit from naira and never mix with it, so
-- they get their own holding table instead of riding along with wallets.
CREATE TABLE legacy_user_loyalty_points (
    user_id     UUID PRIMARY KEY REFERENCES users(id) ON DELETE RESTRICT,
    points      BIGINT NOT NULL,
    imported_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
