-- Tier 3b: legacy conversations and their members, with their original ids, so
-- ids the mobile app cached from the old API still resolve in /v1/messaging.
-- Run after 30_chat.sql:
--   psql -v ON_ERROR_STOP=1 --single-transaction
--
-- Only conversations and participants come across. Legacy messages are
-- end-to-end ciphertext that the new plain-text `messages.body` cannot hold, so
-- they stay in the legacy_chat_* holding tables (migration 20260930000003) and
-- an imported thread opens empty; new messages work as normal.
--
-- Mapping:
--   * user_to_user, store and user_to_vendor -> kind 'direct' between
--     participant1 and participant2 (legacy keeps no participant rows for them).
--     creator is participant1. store_id is kept when the store imported.
--   * group -> kind 'group', with the legacy participant rows that are still
--     members (left_at IS NULL). creator is the legacy 'owner' member, else the
--     earliest member.
--   * A conversation is skipped when a user it needs was not imported (a
--     deleted account): the foreign keys cannot be satisfied.
--   * Several legacy conversations between the same two users are all kept, so
--     every cached id resolves. The direct-conversation lookup takes any one.
--
-- Not carried: legacy_chat_assignments (agent assignment) and
-- keyword_category_chat_requests.conversation_id (left NULL by 30_chat.sql).

CREATE TEMP TABLE _conv_creator AS
SELECT c.id AS conversation_id,
       CASE WHEN c.conversation_type = 'group'
            THEN (SELECT p.user_id
                  FROM legacy_src.conversation_participants p
                  WHERE p.conversation_id = c.id AND p.left_at IS NULL
                    AND EXISTS (SELECT 1 FROM users u WHERE u.id = p.user_id)
                  ORDER BY (p.role = 'owner') DESC, p.joined_at, p.user_id
                  LIMIT 1)
            ELSE c.participant1_id
       END AS creator_id
FROM legacy_src.conversations c;

INSERT INTO conversations (id, kind, name, creator_id, store_id, created_at, updated_at)
SELECT c.id,
       CASE WHEN c.conversation_type = 'group' THEN 'group' ELSE 'direct' END,
       CASE WHEN c.conversation_type = 'group' THEN c.name END,
       cc.creator_id,
       (SELECT s.id FROM stores s WHERE s.id = c.store_id),
       COALESCE(c.created_at, now()),
       COALESCE(c.last_activity_at, c.last_message_at, c.updated_at, c.created_at, now())
FROM legacy_src.conversations c
JOIN _conv_creator cc ON cc.conversation_id = c.id
WHERE cc.creator_id IS NOT NULL
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = cc.creator_id)
  AND (c.conversation_type = 'group'
       OR (c.participant2_id IS NOT NULL
           AND EXISTS (SELECT 1 FROM users u WHERE u.id = c.participant2_id)))
ON CONFLICT (id) DO NOTHING;

-- Direct conversations: the two participants.
INSERT INTO conversation_participants (conversation_id, user_id, joined_at)
SELECT c.id, member.user_id, COALESCE(c.created_at, now())
FROM legacy_src.conversations c
CROSS JOIN LATERAL (VALUES (c.participant1_id), (c.participant2_id)) AS member(user_id)
WHERE c.conversation_type <> 'group'
  AND member.user_id IS NOT NULL
  AND EXISTS (SELECT 1 FROM conversations n WHERE n.id = c.id)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = member.user_id)
ON CONFLICT DO NOTHING;

-- Groups: the members who have not left.
INSERT INTO conversation_participants (conversation_id, user_id, joined_at)
SELECT p.conversation_id, p.user_id, COALESCE(p.joined_at, now())
FROM legacy_src.conversation_participants p
JOIN legacy_src.conversations c ON c.id = p.conversation_id AND c.conversation_type = 'group'
WHERE p.left_at IS NULL
  AND EXISTS (SELECT 1 FROM conversations n WHERE n.id = p.conversation_id)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = p.user_id)
ON CONFLICT DO NOTHING;
