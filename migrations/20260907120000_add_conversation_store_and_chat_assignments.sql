SET lock_timeout = '5s';

-- Nullable: only conversations opened via a keyword/category chat request
-- carry a store — direct and group conversations between users stay NULL.
-- Metadata-only change (no default, no rewrite), safe inside a transaction.
ALTER TABLE conversations ADD COLUMN store_id UUID REFERENCES stores(id);

CREATE TABLE chat_assignments (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id   UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id          UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    assigned_to       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    assigned_by       UUID REFERENCES users(id),
    assignment_type   TEXT NOT NULL,
    status            TEXT NOT NULL,
    assigned_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at       TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- At most one active assignment per conversation — DB-enforced, matching
-- ChatAssignment::mark_transferred/mark_resolved always retiring the old
-- row before a new one is created.
CREATE UNIQUE INDEX idx_chat_assignments_one_active_per_conversation
    ON chat_assignments (conversation_id)
    WHERE status = 'active';

CREATE INDEX idx_chat_assignments_store_active
    ON chat_assignments (store_id)
    WHERE status = 'active';

CREATE INDEX idx_chat_assignments_assigned_to_active
    ON chat_assignments (assigned_to, store_id)
    WHERE status = 'active';

CREATE TABLE chat_assignment_history (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id   UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    from_user_id      UUID REFERENCES users(id),
    to_user_id        UUID REFERENCES users(id),
    assigned_by       UUID REFERENCES users(id),
    assignment_type   TEXT NOT NULL,
    reason            TEXT,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_chat_assignment_history_conversation
    ON chat_assignment_history (conversation_id, created_at DESC);

CREATE TABLE team_member_status (
    store_id                 UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    user_id                  UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    is_online                BOOLEAN NOT NULL DEFAULT FALSE,
    is_available_for_chats   BOOLEAN NOT NULL DEFAULT TRUE,
    last_activity_at         TIMESTAMPTZ,
    updated_at               TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (store_id, user_id)
);
