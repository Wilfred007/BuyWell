-- Reconciliation issues: a detected disagreement between a payment
-- provider's record of a transaction and our own ledger's record of it
-- (P9-03/04, architecture reference §4.7's five-class taxonomy).
--
-- Generalized for both providers and both directions (Paystack collections,
-- Monnify disbursements) — legacy's `reconciliation_issues` table was
-- Paystack-only with a three-kind free-text `kind` column
-- (missing_local/amount_mismatch/status_mismatch); this keeps the same
-- write-only shape ("the table already exists ... which is the one part
-- worth keeping" per the reference) but widens `kind` to all five classes
-- and adds `severity` and `provider` so a class can never be mis-paged.
SET lock_timeout = '5s';

CREATE TABLE reconciliation_issues (
    id                    UUID PRIMARY KEY,
    provider              TEXT NOT NULL CHECK (provider IN ('paystack', 'monnify')),
    -- Absent only for `missing_from_provider`/`stuck_pending`, where the
    -- provider never mentioned this transaction at all.
    provider_reference    TEXT,
    -- Absent only for `missing_from_ledger`, where the ledger has never
    -- heard of it. ON DELETE RESTRICT, never CASCADE — a reconciliation
 -- issue is itself part of the financial audit trail
    -- and must not vanish with the transaction it is about.
    ledger_transaction_id UUID REFERENCES ledger_transactions (id) ON DELETE RESTRICT,
    kind                  TEXT NOT NULL CHECK (kind IN (
                              'missing_from_ledger', 'missing_from_provider',
                              'amount_mismatch', 'stuck_pending', 'status_mismatch'
                          )),
    -- Fixed by `kind` in application code (`Mismatch::severity`) and stored
    -- redundantly so an operator can filter/page on it without reproducing
    -- that mapping in SQL.
    severity              TEXT NOT NULL CHECK (severity IN ('critical', 'high', 'medium')),
    -- The mismatch's own comparison data (amounts/statuses on each side at
    -- detection time) — never authoritative on its own, but keeps the row
    -- self-explanatory without reconstructing what was compared.
    details               JSONB NOT NULL DEFAULT '{}'::jsonb,
    detected_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved              BOOLEAN NOT NULL DEFAULT FALSE,
    resolved_at           TIMESTAMPTZ,

    CONSTRAINT reconciliation_issues_resolved_at_matches_resolved
        CHECK (resolved = (resolved_at IS NOT NULL)),

    -- At least one side must be known, or there is nothing to reconcile.
    CONSTRAINT reconciliation_issues_has_a_subject
        CHECK (provider_reference IS NOT NULL OR ledger_transaction_id IS NOT NULL)
);

-- The query an alert or a dashboard actually runs: unresolved issues,
-- newest first.
CREATE INDEX reconciliation_issues_unresolved
    ON reconciliation_issues (detected_at DESC)
    WHERE NOT resolved;

CREATE INDEX reconciliation_issues_ledger_transaction_id
    ON reconciliation_issues (ledger_transaction_id)
    WHERE ledger_transaction_id IS NOT NULL;
