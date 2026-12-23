SET lock_timeout = '5s';

CREATE TABLE message_attachments (
    message_id UUID PRIMARY KEY
        REFERENCES messages(id) ON DELETE RESTRICT,
    media_id UUID NOT NULL
        REFERENCES media(id) ON DELETE RESTRICT,
    display_name VARCHAR(255),
    audio_duration_ms INTEGER
        CHECK (audio_duration_ms IS NULL OR audio_duration_ms >= 0)
);
