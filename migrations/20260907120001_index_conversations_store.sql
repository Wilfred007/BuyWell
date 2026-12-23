-- no-transaction
-- `conversations` is a live, populated table (Phase 12 messaging is already
-- shipped) — CONCURRENTLY avoids locking it, and per CLAUDE.md this needs
-- its own migration file since it cannot run inside a transaction.
CREATE INDEX CONCURRENTLY idx_conversations_store
    ON conversations (store_id)
    WHERE store_id IS NOT NULL;
