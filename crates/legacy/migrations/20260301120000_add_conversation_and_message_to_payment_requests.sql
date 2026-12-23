-- Link payment requests to chat (conversation + message) when created from chat
ALTER TABLE payment_requests
  ADD COLUMN conversation_id UUID NULL REFERENCES conversations(id) ON DELETE SET NULL,
  ADD COLUMN message_id UUID NULL REFERENCES messages(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_payment_requests_conversation_id ON payment_requests(conversation_id);
CREATE INDEX IF NOT EXISTS idx_payment_requests_message_id ON payment_requests(message_id);
