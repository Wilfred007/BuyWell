SET lock_timeout = '5s';

-- Verbatim holding copies of the legacy end-to-end-encrypted chat data and the
-- legacy notification feed. Nothing in the application reads these.
--
-- Why not import into conversations/messages: legacy messages are ciphertext
-- (`encrypted_message` + `nonce`), decryptable only with the per-conversation
-- keys in `conversation_encryption_keys`, which are wrapped for each
-- participant's device. The new `messages.body` is a plain text column with no
-- key tables. Copying ciphertext into `body` would show users base64 noise, and
-- importing conversations without messages would show empty threads. The chat
-- key/format decision (owner) has to come first; until then the data is kept
-- exactly as it was so nothing is lost.
--
-- Columns mirror the legacy tables one to one. There are deliberately no
-- foreign keys: these are snapshots, and a missing or erased user must not
-- block or silently cascade over them. `legacy_notifications` is held rather
-- than imported because all 6,268 legacy rows are unread (legacy never wrote
-- read_at) and most point at conversations that do not exist in the new stack;
-- importing would open every user's inbox to thousands of stale unread items.

CREATE TABLE legacy_chat_conversations (
    id                   UUID PRIMARY KEY,
    participant1_id      UUID,
    participant2_id      UUID,
    conversation_type    TEXT NOT NULL,
    store_id             UUID,
    room_name            TEXT,
    encryption_key_id    UUID,
    last_message_at      TIMESTAMPTZ,
    created_at           TIMESTAMPTZ,
    updated_at           TIMESTAMPTZ,
    is_team_chat         BOOLEAN NOT NULL,
    unassigned_at        TIMESTAMPTZ,
    team_participant_id  UUID,
    initial_source       TEXT,
    source_metadata      JSONB,
    last_activity_at     TIMESTAMPTZ,
    name                 TEXT,
    description          TEXT,
    image_url            TEXT,
    imported_at          TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_chat_participants (
    id              UUID PRIMARY KEY,
    conversation_id UUID NOT NULL,
    user_id         UUID NOT NULL,
    role            TEXT NOT NULL,
    joined_at       TIMESTAMPTZ NOT NULL,
    left_at         TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    imported_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_chat_messages (
    id                   UUID PRIMARY KEY,
    conversation_id      UUID,
    sender_id            UUID NOT NULL,
    encrypted_message    TEXT,
    encrypted_file_data  TEXT,
    message_type         TEXT,
    file_name            TEXT,
    file_size            BIGINT,
    mime_type            TEXT,
    file_url             TEXT,
    file_duration        INTEGER,
    thumbnail_url        TEXT,
    nonce                TEXT NOT NULL,
    livekit_stream_id    TEXT,
    read_at              TIMESTAMPTZ,
    created_at           TIMESTAMPTZ,
    is_internal_note     BOOLEAN NOT NULL,
    responder_id         UUID,
    reply_to_message_id  UUID,
    reply_preview_text   TEXT,
    reply_preview_type   TEXT,
    reply_sender_id      UUID,
    reply_sender_name    TEXT,
    is_forwarded         BOOLEAN NOT NULL,
    original_message_id  UUID,
    edited_at            TIMESTAMPTZ,
    is_deleted           BOOLEAN NOT NULL,
    deleted_at           TIMESTAMPTZ,
    group_conversation_id UUID,
    imported_at          TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX legacy_chat_messages_conversation_idx ON legacy_chat_messages (conversation_id, created_at);

-- Wrapped conversation keys. Losing or altering these makes the ciphertext
-- above permanently unreadable, hence the verbatim copy.
CREATE TABLE legacy_chat_encryption_keys (
    id                       UUID PRIMARY KEY,
    conversation_id          UUID,
    key_encrypted_for_user1  TEXT NOT NULL,
    key_encrypted_for_user2  TEXT NOT NULL,
    key_version              INTEGER,
    created_at               TIMESTAMPTZ,
    group_conversation_id    UUID,
    user_id                  UUID,
    encrypted_key_for_user   TEXT,
    imported_at              TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_chat_message_reads (
    message_id  UUID NOT NULL,
    user_id     UUID NOT NULL,
    read_at     TIMESTAMPTZ NOT NULL,
    imported_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (message_id, user_id)
);

CREATE TABLE legacy_chat_assignments (
    id              UUID PRIMARY KEY,
    conversation_id UUID NOT NULL,
    store_id        UUID NOT NULL,
    assigned_to     UUID NOT NULL,
    assigned_by     UUID,
    assignment_type TEXT NOT NULL,
    status          TEXT NOT NULL,
    assigned_at     TIMESTAMPTZ NOT NULL,
    resolved_at     TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    imported_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_chat_assignment_history (
    id              UUID PRIMARY KEY,
    conversation_id UUID NOT NULL,
    from_user_id    UUID,
    to_user_id      UUID,
    assigned_by     UUID,
    assignment_type TEXT NOT NULL,
    reason          TEXT,
    created_at      TIMESTAMPTZ NOT NULL,
    imported_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_notifications (
    id          UUID PRIMARY KEY,
    user_id     UUID NOT NULL,
    store_id    UUID,
    type        TEXT NOT NULL,
    title       TEXT NOT NULL,
    message     TEXT NOT NULL,
    data        JSONB,
    read_at     TIMESTAMPTZ,
    created_at  TIMESTAMPTZ,
    imported_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX legacy_notifications_user_idx ON legacy_notifications (user_id, created_at);
