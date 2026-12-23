-- Device tokens: one row per (user, physical device), for push delivery.
-- Owned by the notification bounded context. `users` is read-only from
-- here (a plain FK), never written.
SET lock_timeout = '5s';

CREATE TABLE device_tokens (
    id                UUID PRIMARY KEY,
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    platform          TEXT NOT NULL,
    token             TEXT NOT NULL,
    device_identifier TEXT NOT NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, device_identifier)
);
