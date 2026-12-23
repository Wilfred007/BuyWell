SET lock_timeout = '5s';

ALTER TABLE outbox
    ADD CONSTRAINT outbox_kind_supported
    CHECK (kind IN ('payout', 'chat_transfer_message')) NOT VALID;

ALTER TABLE outbox VALIDATE CONSTRAINT outbox_kind_supported;

CREATE TABLE chat_transfer_messages (
    message_id UUID PRIMARY KEY REFERENCES messages(id) ON DELETE RESTRICT,
    ledger_transaction_id UUID NOT NULL
        REFERENCES ledger_transactions(id) ON DELETE RESTRICT,
    amount NUMERIC(20,4) NOT NULL CHECK (amount > 0),
    currency CHAR(3) NOT NULL,
    note VARCHAR(4096)
);
