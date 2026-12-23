-- The in-app notification feed. One row per notification, owned by exactly
-- one user. `users` is read-only from here (a plain FK), never written.
SET lock_timeout = '5s';

CREATE TABLE notifications (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    category   TEXT NOT NULL,
    title      TEXT NOT NULL,
    message    TEXT NOT NULL,
    -- A flat key/value map (see Notification::metadata's doc comment for
    -- why it's not arbitrary JSON), stored as a JSON object of string keys
    -- to string values.
    metadata   JSONB NOT NULL DEFAULT '{}'::jsonb,
    read_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Feed pagination: newest-first per user.
CREATE INDEX idx_notifications_user_created_at ON notifications (user_id, created_at DESC);

-- Unread-count and unread-filtered listing: a partial index, since only
-- unread rows are ever queried by this predicate.
CREATE INDEX idx_notifications_user_unread ON notifications (user_id) WHERE read_at IS NULL;
