SET lock_timeout = '5s';

CREATE TABLE message_revisions (
    id BIGSERIAL PRIMARY KEY,
    message_id UUID NOT NULL REFERENCES messages(id) ON DELETE RESTRICT,
    previous_body TEXT NOT NULL,
    previous_edited_at TIMESTAMPTZ,
    replaced_at TIMESTAMPTZ NOT NULL
);
