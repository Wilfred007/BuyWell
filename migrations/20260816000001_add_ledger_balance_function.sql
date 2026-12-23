-- The recomputed balance of an account, folded straight from `ledger_entries`
-- rather than read off the `ledger_balance_snapshots` cache.
--
-- Only `posted` transactions count: a `pending` withdrawal has already
-- reduced the *spendable* balance (via `pending_debits`), but it has not
-- moved money in the ledger's own terms, and folding it in here would make
-- this function disagree with the snapshot by design rather than by bug.
--
-- Orientation matters: a debit increases a debit-normal account (payment
-- gateway, settlement bank — assets) and decreases a credit-normal one (user
-- wallet, escrow, platform revenue — liabilities/income), the reverse for a
-- credit. This is `LedgerAccount::signed_effect` (crates/domain), restated in
-- SQL rather than called into, because a SQL function cannot call into Rust.
-- Getting this backwards would make every account look drifted that isn't —
-- verified against `crates/app/src/wallet/shared.rs::apply_snapshots`, the
-- single call site that actually advances a snapshot, before writing this.
SET lock_timeout = '5s';

CREATE FUNCTION ledger_balance(p_account_id UUID) RETURNS NUMERIC(20, 4)
    LANGUAGE sql
    STABLE
    SET search_path = public, pg_catalog
AS $$
    SELECT COALESCE(
        SUM(
            CASE
                WHEN a.kind IN ('user_wallet', 'escrow', 'platform_revenue') THEN
                    CASE WHEN e.direction = 'credit' THEN e.amount ELSE -e.amount END
                ELSE
                    CASE WHEN e.direction = 'debit' THEN e.amount ELSE -e.amount END
            END
        ),
        0
    )
    FROM ledger_entries e
    JOIN ledger_transactions t ON t.id = e.transaction_id
    JOIN ledger_accounts a ON a.id = e.account_id
    WHERE e.account_id = p_account_id
      AND t.status = 'posted';
$$;
