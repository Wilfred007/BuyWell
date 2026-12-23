-- Tier 3: chat, chat requests, notifications. Run after 20_commerce.sql:
--   psql -v ON_ERROR_STOP=1 --single-transaction
-- See migration 20260930000003 for why encrypted chat and notifications are
-- held verbatim instead of imported. Only chat requests (plain-text, no crypto)
-- land in the real tables.
--
-- Not carried at all (no target, no value without one; still in the pre-import
-- backup): broadcast_*, instant_product_messages, instant_service_messages,
-- group_conversations (0 rows), message_reactions (0 rows), chat_internal_notes
-- (0 rows).

-- chat_requests ---------------------------------------------------------------
-- Same name-based category resolution as 20_commerce.sql (a migration may have
-- seeded a category with the legacy name); the temp table does not survive the
-- previous file's transaction, so rebuild it.
CREATE TEMP TABLE _store_cat_map AS
SELECT m.id AS legacy_id, c.id AS new_id
FROM legacy_src.store_category_mappings m
JOIN store_categories c ON c.name = m.name;

-- The target CHECK demands exactly one of keyword_id / category_id. A legacy
-- request with a keyword keeps it and drops the category; otherwise the
-- category is resolved, and a request with neither resolvable is skipped.
-- conversation_id is always NULL: the conversations were not imported.
INSERT INTO chat_requests (id, user_id, keyword_id, category_id, status, assigned_store_id, conversation_id, expires_at, created_at, updated_at)
SELECT r.id, r.user_id,
       CASE WHEN r.keyword_id IS NOT NULL THEN r.keyword_id END,
       CASE WHEN r.keyword_id IS NULL THEN m.new_id END,
       r.status,
       (SELECT s.id FROM stores s WHERE s.id = r.assigned_store_id),
       NULL, r.expires_at, r.created_at, r.updated_at
FROM legacy_src.keyword_category_chat_requests r
LEFT JOIN _store_cat_map m ON m.legacy_id = r.store_category_id
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = r.user_id)
  AND (   (r.keyword_id IS NOT NULL AND EXISTS (SELECT 1 FROM keywords k WHERE k.id = r.keyword_id))
       OR (r.keyword_id IS NULL AND m.new_id IS NOT NULL))
ON CONFLICT (id) DO NOTHING;

INSERT INTO chat_request_targets (id, request_id, store_id, score, response_status, notified_at, responded_at)
SELECT t.id, t.request_id, t.store_id, t.score::text::numeric, t.response_status, t.notified_at, t.responded_at
FROM legacy_src.keyword_category_chat_request_targets t
WHERE EXISTS (SELECT 1 FROM chat_requests r WHERE r.id = t.request_id)
  AND EXISTS (SELECT 1 FROM stores s WHERE s.id = t.store_id)
ON CONFLICT DO NOTHING;

INSERT INTO chat_request_messages (id, request_id, message_text, created_at)
SELECT m.id, m.request_id, m.message_text, m.created_at
FROM legacy_src.keyword_category_chat_request_messages m
WHERE EXISTS (SELECT 1 FROM chat_requests r WHERE r.id = m.request_id)
ON CONFLICT (id) DO NOTHING;

-- A request whose text lives only in initial_message_text (no message row) gets
-- it as its first message so the vendor still sees what was asked.
INSERT INTO chat_request_messages (id, request_id, message_text, created_at)
SELECT md5('legacy_chat_request_initial:' || r.id)::uuid, r.id, r.initial_message_text, r.created_at
FROM legacy_src.keyword_category_chat_requests r
WHERE EXISTS (SELECT 1 FROM chat_requests cr WHERE cr.id = r.id)
  AND NOT EXISTS (SELECT 1 FROM chat_request_messages x WHERE x.request_id = r.id)
ON CONFLICT (id) DO NOTHING;

-- verbatim holding copies ------------------------------------------------------
INSERT INTO legacy_chat_conversations (
    id, participant1_id, participant2_id, conversation_type, store_id, room_name, encryption_key_id,
    last_message_at, created_at, updated_at, is_team_chat, unassigned_at, team_participant_id,
    initial_source, source_metadata, last_activity_at, name, description, image_url
)
SELECT id, participant1_id, participant2_id, conversation_type, store_id, room_name, encryption_key_id,
       last_message_at, created_at, updated_at, is_team_chat, unassigned_at, team_participant_id,
       initial_source, source_metadata, last_activity_at, name, description, image_url
FROM legacy_src.conversations
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_chat_participants (id, conversation_id, user_id, role, joined_at, left_at, created_at, updated_at)
SELECT id, conversation_id, user_id, role, joined_at, left_at, created_at, updated_at
FROM legacy_src.conversation_participants
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_chat_messages (
    id, conversation_id, sender_id, encrypted_message, encrypted_file_data, message_type, file_name,
    file_size, mime_type, file_url, file_duration, thumbnail_url, nonce, livekit_stream_id, read_at,
    created_at, is_internal_note, responder_id, reply_to_message_id, reply_preview_text,
    reply_preview_type, reply_sender_id, reply_sender_name, is_forwarded, original_message_id,
    edited_at, is_deleted, deleted_at, group_conversation_id
)
SELECT id, conversation_id, sender_id, encrypted_message, encrypted_file_data, message_type, file_name,
       file_size, mime_type, file_url, file_duration, thumbnail_url, nonce, livekit_stream_id, read_at,
       created_at, is_internal_note, responder_id, reply_to_message_id, reply_preview_text,
       reply_preview_type, reply_sender_id, reply_sender_name, is_forwarded, original_message_id,
       edited_at, is_deleted, deleted_at, group_conversation_id
FROM legacy_src.messages
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_chat_encryption_keys (
    id, conversation_id, key_encrypted_for_user1, key_encrypted_for_user2, key_version, created_at,
    group_conversation_id, user_id, encrypted_key_for_user
)
SELECT id, conversation_id, key_encrypted_for_user1, key_encrypted_for_user2, key_version, created_at,
       group_conversation_id, user_id, encrypted_key_for_user
FROM legacy_src.conversation_encryption_keys
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_chat_message_reads (message_id, user_id, read_at)
SELECT message_id, user_id, read_at FROM legacy_src.message_reads
ON CONFLICT DO NOTHING;

INSERT INTO legacy_chat_assignments (id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, resolved_at, created_at, updated_at)
SELECT id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, resolved_at, created_at, updated_at
FROM legacy_src.chat_assignments
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_chat_assignment_history (id, conversation_id, from_user_id, to_user_id, assigned_by, assignment_type, reason, created_at)
SELECT id, conversation_id, from_user_id, to_user_id, assigned_by, assignment_type, reason, created_at
FROM legacy_src.chat_assignment_history
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_notifications (id, user_id, store_id, type, title, message, data, read_at, created_at)
SELECT id, user_id, store_id, type, title, message, data, read_at, created_at
FROM legacy_src.notifications
ON CONFLICT (id) DO NOTHING;
