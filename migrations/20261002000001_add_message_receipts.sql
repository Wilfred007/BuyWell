SET lock_timeout = '5s';

-- One row per (message, receiving account) in direct and store conversations.
-- Group conversations get no rows. Absence of a row means "sent, unconfirmed".
CREATE TABLE message_receipts (
    message_id    UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    recipient_id  UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    delivered_at  TIMESTAMPTZ NOT NULL,
    read_at       TIMESTAMPTZ,
    PRIMARY KEY (message_id, recipient_id),
    CONSTRAINT message_receipts_read_after_delivery
        CHECK (read_at IS NULL OR read_at >= delivered_at)
);

-- The table is brand new and empty, so a plain index is safe here.
CREATE INDEX idx_message_receipts_recipient ON message_receipts (recipient_id);
