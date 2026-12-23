SET lock_timeout = '5s';

-- Append-only log backing the promotion leaderboard. Never updated or
-- deleted from the application — a correction is a new row, same
-- reasoning as ledger_entries, minus the financial stakes.
CREATE TABLE activity_events (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    action_type TEXT NOT NULL,
    points      INTEGER NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Serves the daily anti-farming cap check: "how many of this action has
-- this user recorded today".
CREATE INDEX idx_activity_events_user_action_occurred
    ON activity_events (user_id, action_type, occurred_at);

-- Serves the leaderboard aggregation: sum points by user within a window.
CREATE INDEX idx_activity_events_occurred_at
    ON activity_events (occurred_at);
