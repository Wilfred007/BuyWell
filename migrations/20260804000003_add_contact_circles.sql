-- Contact circles (product-facing name: "groups") and their membership.
-- `circle_type`/`role` are plain TEXT, matching users.status/users.role's
-- own convention in this workspace, not legacy's native-ENUM approach — see
-- spec §3.2 for why. Table names are deliberately distinct from legacy's
-- identically-purposed but differently-shaped contact_groups/
-- contact_group_members tables on the same physical database (spec §1).
SET lock_timeout = '5s';

CREATE TABLE contact_circles (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    creator_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name          VARCHAR(255) NOT NULL,
    description   TEXT,
    circle_type   TEXT NOT NULL DEFAULT 'personal',
    is_private    BOOLEAN NOT NULL DEFAULT true,
    max_members   INTEGER NOT NULL DEFAULT 1000,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE contact_circle_members (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    circle_id   UUID NOT NULL REFERENCES contact_circles(id) ON DELETE CASCADE,
    member_id   UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role        TEXT NOT NULL DEFAULT 'member',
    added_by    UUID NOT NULL REFERENCES users(id),
    joined_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (circle_id, member_id)
);

CREATE INDEX idx_contact_circle_members_circle_id ON contact_circle_members (circle_id);
