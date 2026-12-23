SET lock_timeout = '5s';

ALTER TABLE messages
    ADD COLUMN message_kind TEXT NOT NULL DEFAULT 'text',
    ADD COLUMN reply_to_message_id UUID
        REFERENCES messages(id) ON DELETE RESTRICT,
    ADD COLUMN forwarded_from_message_id UUID
        REFERENCES messages(id) ON DELETE RESTRICT,
    ADD COLUMN edited_at TIMESTAMPTZ,
    ADD COLUMN deleted_at TIMESTAMPTZ,
    ADD CONSTRAINT messages_kind_check
        CHECK (
            message_kind IN (
                'text',
                'audio',
                'file',
                'money_request',
                'money_sent'
            )
        ) NOT VALID;
