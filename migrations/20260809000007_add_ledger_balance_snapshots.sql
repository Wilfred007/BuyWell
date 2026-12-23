-- Balance snapshots: a cache of the fold over `ledger_entries`, kept honest by
-- a high-water mark.
--
-- `account_id` is the primary key, so there is exactly one row to lock per
-- account. That row is also the serialisation point for the ordering rule
-- documented on `ledger_entries.seq`: lock here first, then insert entries.
SET lock_timeout = '5s';

CREATE TABLE ledger_balance_snapshots (
    account_id     UUID PRIMARY KEY REFERENCES ledger_accounts (id) ON DELETE RESTRICT,
    -- Normal-balance oriented: a credit-normal wallet grows on credit. This is
    -- the number a user sees, and it is NOT the raw debit-minus-credit sum the
    -- conservation property uses (O1 spec §4.4).
    balance        NUMERIC(20, 4) NOT NULL DEFAULT 0,
    -- `BalanceSnapshot::apply` rejects a sequence that is not strictly greater
    -- than this, which is what makes a retried write a no-op instead of a
    -- double count.
    last_entry_seq BIGINT NOT NULL DEFAULT 0 CHECK (last_entry_seq >= 0),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Non-negative applies to `user_wallet` and `escrow` only (O1 decision D-1):
-- a negative escrow balance means more was released than deposited, which is a
-- defect. `payment_gateway`, `settlement_bank` and `platform_revenue` may go
-- negative — funds legitimately in transit.
--
-- This cannot be a CHECK constraint: the kind lives on another table, and a
-- CHECK may not query one.
CREATE FUNCTION assert_snapshot_non_negative() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = public, pg_catalog
AS $$
DECLARE
    account_kind ledger_account_kind;
BEGIN
    IF NEW.balance >= 0 THEN
        RETURN NEW;
    END IF;

    SELECT kind INTO account_kind
    FROM ledger_accounts
    WHERE id = NEW.account_id;

    IF account_kind IN ('user_wallet', 'escrow') THEN
        RAISE EXCEPTION
            'balance for % account % may not go negative: %',
            account_kind, NEW.account_id, NEW.balance
            USING ERRCODE = 'check_violation';
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER ledger_balance_snapshots_non_negative
    BEFORE INSERT OR UPDATE ON ledger_balance_snapshots
    FOR EACH ROW
    EXECUTE FUNCTION assert_snapshot_non_negative();
