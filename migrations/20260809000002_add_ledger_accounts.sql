-- Ledger accounts: the nodes every entry attaches to.
--
-- `users` is read-only from here. The FK is ON DELETE RESTRICT, never CASCADE:
-- financial records must survive user erasure, so an
-- account with history blocks the delete rather than vanishing with it.
SET lock_timeout = '5s';

CREATE TABLE ledger_accounts (
    id            UUID PRIMARY KEY,
    kind          ledger_account_kind NOT NULL,
    -- Present exactly when the kind is user-owned (`is_user_owned`).
    owner_user_id UUID REFERENCES users (id) ON DELETE RESTRICT,
    currency      VARCHAR(3) NOT NULL CHECK (currency IN ('NGN', 'USD')),
    active        BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),

    -- `LedgerAccount::user_wallet` requires an owner; `LedgerAccount::platform`
    -- rejects one. The database says the same thing, so a hand-written INSERT
    -- cannot produce an account shape the domain cannot represent.
    CONSTRAINT ledger_accounts_owner_matches_kind
        CHECK ((kind = 'user_wallet') = (owner_user_id IS NOT NULL))
);

-- One wallet per user per currency (P5-03). Pure equality, so a partial btree
-- unique index is exactly the right tool; an EXCLUDE constraint would need the
-- btree_gist extension to express the same thing.
CREATE UNIQUE INDEX ledger_accounts_one_wallet_per_user_currency
    ON ledger_accounts (owner_user_id, currency)
    WHERE kind = 'user_wallet';

-- Platform accounts are singletons per (kind, currency). This is what makes
-- "find the platform revenue account for NGN" a total lookup rather than a
-- choice between two rows.
CREATE UNIQUE INDEX ledger_accounts_one_platform_account_per_kind_currency
    ON ledger_accounts (kind, currency)
    WHERE kind <> 'user_wallet';
