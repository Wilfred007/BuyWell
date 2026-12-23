-- Contact-discovery profile: one row per user, controlling phone-based
-- contact matching. Owned by the contacts bounded context, not identity —
-- `users` is read-only from here (a plain FK), never written.
SET lock_timeout = '5s';

CREATE TABLE contact_discovery_profiles (
    user_id               UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    phone_hash            TEXT NOT NULL,
    discoverable_by_phone BOOLEAN NOT NULL DEFAULT true,
    contact_sync_enabled  BOOLEAN NOT NULL DEFAULT false,
    last_synced_at        TIMESTAMPTZ,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX idx_contact_discovery_profiles_phone_hash
    ON contact_discovery_profiles (phone_hash);
