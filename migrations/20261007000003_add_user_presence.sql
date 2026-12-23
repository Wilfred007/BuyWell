SET lock_timeout = '5s';

-- The server's last observed authenticated activity for a user. Written from
-- the server clock, throttled while a user is active and exactly when their
-- last session ends, so a crash or restart loses at most about 30 seconds of
-- precision. Whether the user is online right now lives in Redis, not here.
CREATE TABLE user_presence (
    user_id      UUID PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    last_seen_at TIMESTAMPTZ NOT NULL
);
