-- Settings remain owner-scoped because StoreCallSettingsProvider resolves a
-- store through stores.owner_user_id. No unconsumed legacy schedule fields.
SET lock_timeout = '5s';

CREATE TABLE store_call_settings (
    id                      UUID PRIMARY KEY,
    user_id                 UUID NOT NULL UNIQUE REFERENCES users(id),
    call_waiting_enabled    BOOLEAN NOT NULL DEFAULT FALSE,
    queue_enabled           BOOLEAN NOT NULL DEFAULT FALSE,
    max_queue_size          INTEGER NOT NULL,
    queue_timeout_seconds   INTEGER NOT NULL,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT call_settings_max_queue_size_check CHECK (max_queue_size >= 0),
    CONSTRAINT call_settings_queue_timeout_check CHECK (queue_timeout_seconds >= 0)
);
