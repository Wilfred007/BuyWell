-- The balancing constraint, asserted at COMMIT.
--
-- Both triggers are DEFERRABLE INITIALLY DEFERRED. That is not a performance
-- choice: the legs of a transaction are inserted one at a time, so an immediate
-- trigger would reject the first leg of every balanced pair.
SET lock_timeout = '5s';

-- Σ debits = Σ credits, and at least two legs, for the transaction the inserted
-- entry belongs to.
CREATE FUNCTION assert_ledger_transaction_balances() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = public, pg_catalog
AS $$
DECLARE
    debits  NUMERIC(20, 4);
    credits NUMERIC(20, 4);
    legs    INTEGER;
BEGIN
    SELECT
        COALESCE(SUM(amount) FILTER (WHERE direction = 'debit'), 0),
        COALESCE(SUM(amount) FILTER (WHERE direction = 'credit'), 0),
        COUNT(*)
    INTO debits, credits, legs
    FROM ledger_entries
    WHERE transaction_id = NEW.transaction_id;

    IF legs < 2 THEN
        RAISE EXCEPTION
            'ledger transaction % has % entries; double entry requires at least 2',
            NEW.transaction_id, legs
            USING ERRCODE = 'check_violation';
    END IF;

    IF debits <> credits THEN
        RAISE EXCEPTION
            'ledger transaction % does not balance: debits %, credits %',
            NEW.transaction_id, debits, credits
            USING ERRCODE = 'check_violation';
    END IF;

    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER ledger_entries_balance
    AFTER INSERT ON ledger_entries
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE FUNCTION assert_ledger_transaction_balances();

-- A transaction row with zero entries would never fire the trigger above, and
-- would commit happily as a money movement that moved nothing. This closes it.
CREATE FUNCTION assert_ledger_transaction_has_entries() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = public, pg_catalog
AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM ledger_entries WHERE transaction_id = NEW.id) THEN
        RAISE EXCEPTION 'ledger transaction % has no entries', NEW.id
            USING ERRCODE = 'check_violation';
    END IF;

    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER ledger_transactions_have_entries
    AFTER INSERT ON ledger_transactions
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW
    EXECUTE FUNCTION assert_ledger_transaction_has_entries();
