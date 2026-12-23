SET lock_timeout = '5s';

-- No row means the default: the user shares their presence.
CREATE TABLE user_presence_settings (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    share_presence BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL
);
