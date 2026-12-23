SET lock_timeout = '5s';

-- One row per directional block. Only presence reads this for now.
CREATE TABLE user_blocks (
    blocker_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    blocked_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (blocker_id, blocked_id),
    CONSTRAINT user_blocks_not_self CHECK (blocker_id <> blocked_id)
);

-- New, empty table, so a plain index is safe. Presence asks "who blocked X".
CREATE INDEX idx_user_blocks_blocked ON user_blocks (blocked_id);
