-- The product-facing wallet.
--
-- O2 treated a wallet as a projection of its `user_wallet` ledger account, but
-- the `WalletRepository` port persists a `Wallet` with its own `WalletId` and
-- creates wallet, account and snapshot together. This table is that gap closed
-- forward, rather than by editing an applied migration.
--
-- The split is the one the port documents: "what does this user have?" lives
-- here, "what do the books say?" lives in `ledger_accounts`. Both FKs are
-- ON DELETE RESTRICT — financial records outlive user erasure.
--
-- Name collision, same shape as `webhook_events`: legacy has its own `wallets`
-- table (DOUBLE PRECISION balance, no ledger behind it). The two never meet —
-- legacy's migrations are not applied to this database — and under
-- archive-and-rebuild legacy's copy does not survive.
SET lock_timeout = '5s';

CREATE TABLE wallets (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    -- One wallet per ledger account and one account per wallet: the wallet is a
    -- handle on the account, not a second place a balance could live.
    account_id UUID NOT NULL UNIQUE REFERENCES ledger_accounts (id) ON DELETE RESTRICT,
    currency   VARCHAR(3) NOT NULL CHECK (currency IN ('NGN', 'USD')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),

    -- Mirrors the partial unique index on `ledger_accounts`; a user cannot end
    -- up with two wallets in one currency by either route.
    CONSTRAINT wallets_one_per_user_currency UNIQUE (user_id, currency)
);
