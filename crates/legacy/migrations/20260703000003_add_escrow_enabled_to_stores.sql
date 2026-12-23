-- Stage 2 availability: callers who require escrow can filter to only escrow-enabled stores.
ALTER TABLE stores
    ADD COLUMN IF NOT EXISTS escrow_enabled BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX IF NOT EXISTS idx_stores_escrow_enabled
    ON stores(escrow_enabled)
    WHERE escrow_enabled = TRUE;
