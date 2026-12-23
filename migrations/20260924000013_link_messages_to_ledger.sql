-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY chat_transfer_messages_ledger_transaction_unique
    ON chat_transfer_messages (ledger_transaction_id);
