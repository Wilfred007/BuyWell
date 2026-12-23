-- The transactional outbox.
--
-- This table is why an external HTTP call never happens inside an open database
-- transaction. The use case writes a row here inside the same
-- transaction as the ledger entries; a worker claims it afterwards with
-- `FOR UPDATE SKIP LOCKED` so multiple replicas do not collide.
SET lock_timeout = '5s';

CREATE TABLE outbox (
    id              UUID PRIMARY KEY,
    -- What the worker should do with it, e.g. 'payout.dispatch'.
    topic           TEXT NOT NULL,
    -- The ledger transaction, order, or other aggregate this message concerns.
    aggregate_id    UUID,
    payload         JSONB NOT NULL,
    status          outbox_status NOT NULL DEFAULT 'pending',
    attempts        INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    -- Backoff: the worker only claims rows whose time has come.
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_error      TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    dispatched_at   TIMESTAMPTZ,

    CONSTRAINT outbox_dispatched_at_matches_status
        CHECK ((status = 'dispatched') = (dispatched_at IS NOT NULL))
);

-- The claim query's index. Partial, so dispatched rows leave it entirely and
-- the worker's scan stays proportional to the backlog rather than to history.
CREATE INDEX outbox_due_pending
    ON outbox (next_attempt_at)
    WHERE status = 'pending';
