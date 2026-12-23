-- Ledger entries are append-only. Corrections are new compensating entries,
-- never edits.
--
-- The rules are the real enforcement: a rule rewrites the statement before
-- privileges are considered, so it applies to every role including the table
-- owner and a superuser. Note the consequence, which the schema tests pin: an
-- UPDATE or DELETE against this table does not raise — it reports `0 rows
-- affected` and changes nothing. Code that needs to know it failed must check
-- the row count.
SET lock_timeout = '5s';

CREATE RULE ledger_entries_no_update AS
    ON UPDATE TO ledger_entries DO INSTEAD NOTHING;

CREATE RULE ledger_entries_no_delete AS
    ON DELETE TO ledger_entries DO INSTEAD NOTHING;

-- Defence in depth for the day a least-privilege application role exists.
-- `kudicall_app` is not provisioned in any environment yet (dev connects as the
-- owning role), and a migration that creates a cluster-wide role would couple
-- schema to environment. So: revoke if the role is there, no-op if it is not.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'kudicall_app') THEN
        REVOKE UPDATE, DELETE ON ledger_entries FROM kudicall_app;
    END IF;
END
$$;
