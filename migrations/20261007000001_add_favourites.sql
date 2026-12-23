SET lock_timeout = '5s';

-- One account-scoped bookmark of a user or a store. subject_id is polymorphic
-- (a user id or a store id) so it has no foreign key; reads drop rows whose
-- subject is gone or no longer visible to the owner. Categories are derived at
-- read time and deliberately not stored.
CREATE TABLE favourites (
    id            UUID PRIMARY KEY,
    owner_user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    subject_type  TEXT NOT NULL CHECK (subject_type IN ('user', 'store')),
    subject_id    UUID NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL,
    updated_at    TIMESTAMPTZ NOT NULL,
    CONSTRAINT favourites_unique_subject UNIQUE (owner_user_id, subject_type, subject_id)
);

CREATE INDEX idx_favourites_owner_recent
    ON favourites (owner_user_id, updated_at DESC, id DESC);

-- Audit trail and the source for the per-minute mutation rate limit. Holds ids
-- only: no names, image URLs or tokens.
CREATE TABLE favourite_audit (
    id            UUID PRIMARY KEY,
    actor_user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    subject_type  TEXT NOT NULL,
    subject_id    UUID NOT NULL,
    action        TEXT NOT NULL CHECK (action IN ('add', 'remove')),
    result        TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL
);

CREATE INDEX idx_favourite_audit_actor_recent
    ON favourite_audit (actor_user_id, created_at DESC);
