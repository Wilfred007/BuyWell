-- Ledger entries: the append-only legs of every transaction.
--
-- This is the table balances derive from. Nothing else is authoritative:
-- `ledger_balance_snapshots` is a cache that must equal a fold over these rows.
SET lock_timeout = '5s';

CREATE TABLE ledger_entries (
    id             UUID PRIMARY KEY,

    -- The high-water mark `BalanceSnapshot::apply` advances. It is a BIGSERIAL
    -- rather than the UUID id because the domain rejects an out-of-order or
    -- replayed sequence, and a UUIDv4 carries no order to compare.
    --
    -- ORDERING RULE FOR CALLERS (O3): the sequence value is drawn at INSERT,
    -- not at COMMIT, so two concurrent writers to one account could otherwise
    -- commit out of `seq` order. Every writer MUST take
    -- `SELECT ... FOR UPDATE` on the account's `ledger_balance_snapshots` row
    -- *before* inserting entries for that account. Under that rule per-account
    -- `seq` order equals per-account commit order, which is what the snapshot
    -- high-water check assumes.
    seq            BIGSERIAL NOT NULL UNIQUE,

    transaction_id UUID NOT NULL REFERENCES ledger_transactions (id) ON DELETE RESTRICT,
    account_id     UUID NOT NULL REFERENCES ledger_accounts (id) ON DELETE RESTRICT,
    direction      entry_direction NOT NULL,

    -- Money is NUMERIC(20,4) — never DOUBLE PRECISION, never MONEY.
    -- `LedgerEntry::new` rejects a zero or negative amount; direction carries
    -- the sign, so an amount never does.
    amount         NUMERIC(20, 4) NOT NULL CHECK (amount > 0),

    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),

    -- Tautological against the current column type: NUMERIC(20,4) *rounds*
    -- input to four decimal places rather than rejecting it, so this can only
    -- ever be true by the time it runs. Real scale enforcement is
    -- `common::Money`, which rejects. Kept as a guard for a future widening of
    -- the column type — not as input validation, and not to be mistaken for it.
    CONSTRAINT ledger_entries_scale_bound CHECK (scale(amount) <= 4)
);

-- The account statement query: most recent entries for one account.
CREATE INDEX ledger_entries_account_created_at
    ON ledger_entries (account_id, created_at DESC);

-- The "give me every leg of this transaction" query, used by the balancing
-- trigger on every insert.
CREATE INDEX ledger_entries_transaction_id
    ON ledger_entries (transaction_id);
