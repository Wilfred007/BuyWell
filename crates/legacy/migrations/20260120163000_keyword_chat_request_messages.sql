-- Add messages table for keyword/category chat requests
-- This allows customers to send multiple messages while waiting for a vendor

CREATE TABLE IF NOT EXISTS keyword_category_chat_request_messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    request_id UUID NOT NULL REFERENCES keyword_category_chat_requests(id) ON DELETE CASCADE,
    message_text TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_request_messages_request
    ON keyword_category_chat_request_messages (request_id, created_at ASC);

-- Migrate existing initial messages to the new table
INSERT INTO keyword_category_chat_request_messages (request_id, message_text, created_at)
SELECT id, initial_message_text, created_at
FROM keyword_category_chat_requests
WHERE initial_message_text IS NOT NULL AND initial_message_text != '';
