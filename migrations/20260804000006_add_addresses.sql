-- User-owned saved delivery addresses. Owned by the geo bounded context.
-- `users` is read-only from here (a plain FK), never written.
SET lock_timeout = '5s';

CREATE TABLE addresses (
    id           UUID PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    full_name    TEXT NOT NULL,
    phone_number TEXT NOT NULL,
    address_line TEXT NOT NULL,
    state        TEXT NOT NULL,
    city         TEXT NOT NULL,
    is_default   BOOLEAN NOT NULL DEFAULT false,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- At most one default address per user, enforced by the database, not
-- application logic racing against itself.
CREATE UNIQUE INDEX addresses_one_default_per_user
    ON addresses (user_id)
    WHERE is_default;
