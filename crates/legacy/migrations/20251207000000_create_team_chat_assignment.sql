-- Migration: Team Chat Assignment System
-- Created: 2025-12-07
-- Purpose: Enable team collaboration for customer chat conversations with auto-assignment and manual assignment capabilities

-- ============================================================================
-- 1. Create chat_assignments table
-- ============================================================================
CREATE TABLE IF NOT EXISTS chat_assignments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    assigned_to UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    assigned_by UUID REFERENCES users(id) ON DELETE SET NULL, -- NULL for auto-assignment
    assignment_type VARCHAR(20) NOT NULL DEFAULT 'manual' CHECK (assignment_type IN ('auto', 'manual')),
    status VARCHAR(20) NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'resolved', 'transferred')),
    assigned_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Partial unique index: only one active assignment per conversation
CREATE UNIQUE INDEX IF NOT EXISTS unique_active_assignment 
    ON chat_assignments(conversation_id) 
    WHERE status = 'active';

-- Regular indexes
CREATE INDEX IF NOT EXISTS idx_chat_assignments_conversation ON chat_assignments(conversation_id);
CREATE INDEX IF NOT EXISTS idx_chat_assignments_assigned_to ON chat_assignments(assigned_to);
CREATE INDEX IF NOT EXISTS idx_chat_assignments_store ON chat_assignments(store_id);
CREATE INDEX IF NOT EXISTS idx_chat_assignments_status ON chat_assignments(status);
CREATE INDEX IF NOT EXISTS idx_chat_assignments_store_status 
    ON chat_assignments(store_id, status) 
    -- very useful for finding active chats per store
    WHERE status = 'active';

-- ============================================================================
-- 2. Create chat_assignment_history table
-- ============================================================================
CREATE TABLE IF NOT EXISTS chat_assignment_history (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    from_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    to_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    assigned_by UUID REFERENCES users(id) ON DELETE SET NULL,
    assignment_type VARCHAR(20) NOT NULL CHECK (assignment_type IN ('auto', 'manual', 'transfer', 'unassign', 'resolve')),
    reason TEXT,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_chat_assignment_history_conversation ON chat_assignment_history(conversation_id);
CREATE INDEX IF NOT EXISTS idx_chat_assignment_history_to_user ON chat_assignment_history(to_user_id);
CREATE INDEX IF NOT EXISTS idx_chat_assignment_history_created_at ON chat_assignment_history(created_at DESC);

-- ============================================================================
-- 3. Create team_member_status table
-- ============================================================================
CREATE TABLE IF NOT EXISTS team_member_status (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    is_online BOOLEAN NOT NULL DEFAULT false,
    is_available_for_chats BOOLEAN NOT NULL DEFAULT true,
    active_chat_count INTEGER NOT NULL DEFAULT 0,
    last_activity_at TIMESTAMP WITH TIME ZONE,
    last_assignment_at TIMESTAMP WITH TIME ZONE,
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, store_id)
);

CREATE INDEX IF NOT EXISTS idx_team_member_status_store ON team_member_status(store_id);
CREATE INDEX IF NOT EXISTS idx_team_member_status_available 
    ON team_member_status(store_id, is_available_for_chats, is_online)
    WHERE is_available_for_chats = true AND is_online = true;
CREATE INDEX IF NOT EXISTS idx_team_member_status_workload 
    ON team_member_status(store_id, active_chat_count);

-- ============================================================================
-- 4. Create chat_internal_notes table
-- ============================================================================
CREATE TABLE IF NOT EXISTS chat_internal_notes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    author_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    note_content TEXT NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_chat_internal_notes_conversation ON chat_internal_notes(conversation_id);
CREATE INDEX IF NOT EXISTS idx_chat_internal_notes_created_at 
    ON chat_internal_notes(conversation_id, created_at DESC);

-- ============================================================================
-- 5. Modify conversations table
-- ============================================================================
ALTER TABLE conversations
ADD COLUMN IF NOT EXISTS is_team_chat BOOLEAN NOT NULL DEFAULT false,
ADD COLUMN IF NOT EXISTS unassigned_at TIMESTAMP WITH TIME ZONE;

CREATE INDEX IF NOT EXISTS idx_conversations_unassigned 
    ON conversations(store_id, unassigned_at)
    WHERE unassigned_at IS NOT NULL;

-- ============================================================================
-- 6. Modify messages table
-- ============================================================================
ALTER TABLE messages
ADD COLUMN IF NOT EXISTS is_internal_note BOOLEAN NOT NULL DEFAULT false,
ADD COLUMN IF NOT EXISTS responder_id UUID REFERENCES users(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_messages_responder 
    ON messages(responder_id) 
    WHERE responder_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_messages_internal_notes 
    ON messages(conversation_id, is_internal_note)
    WHERE is_internal_note = true;

-- ============================================================================
-- 7. Triggers for automatic workload counting
-- ============================================================================

-- Function: increment workload on new active assignment
CREATE OR REPLACE FUNCTION increment_team_member_workload()
RETURNS TRIGGER AS $$
BEGIN
    IF NEW.status = 'active' THEN
        INSERT INTO team_member_status (user_id, store_id, active_chat_count, updated_at, last_assignment_at)
        VALUES (NEW.assigned_to, NEW.store_id, 1, NOW(), NOW())
        ON CONFLICT (user_id, store_id) DO UPDATE
        SET active_chat_count = team_member_status.active_chat_count + 1,
            last_assignment_at = NOW(),
            updated_at = NOW();
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Function: decrement workload when assignment becomes inactive
CREATE OR REPLACE FUNCTION decrement_team_member_workload()
RETURNS TRIGGER AS $$
BEGIN
    IF OLD.status = 'active' AND NEW.status IN ('resolved', 'transferred') THEN
        UPDATE team_member_status
        SET active_chat_count = GREATEST(0, active_chat_count - 1),
            updated_at = NOW()
        WHERE user_id = OLD.assigned_to AND store_id = OLD.store_id;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Triggers
DROP TRIGGER IF EXISTS trigger_increment_workload ON chat_assignments;
CREATE TRIGGER trigger_increment_workload_increment
    AFTER INSERT ON chat_assignments
    FOR EACH ROW
    EXECUTE FUNCTION increment_team_member_workload();

DROP TRIGGER IF EXISTS trigger_decrement_workload ON chat_assignments;
CREATE TRIGGER trigger_workload_decrement
    AFTER UPDATE ON chat_assignments
    FOR EACH ROW
    WHEN (OLD.status IS DISTINCT FROM NEW.status)
    EXECUTE FUNCTION decrement_team_member_workload();

-- ============================================================================
-- Comments
-- ============================================================================
COMMENT ON TABLE chat_assignments IS 'Tracks which team member is currently assigned to each customer conversation';
COMMENT ON TABLE chat_assignment_history IS 'Audit trail of all assignment changes (assign, transfer, unassign, resolve)';
COMMENT ON TABLE team_member_status IS 'Tracks online status, availability, and current workload for team members per store';
COMMENT ON TABLE chat_internal_notes IS 'Private team-only notes on customer conversations, not visible to customers';
COMMENT ON COLUMN conversations.is_team_chat IS 'True for customer support chats that can be assigned to team members';
COMMENT ON COLUMN conversations.unassigned_at IS 'Timestamp when conversation became unassigned and entered the queue';
COMMENT ON COLUMN messages.is_internal_note IS 'Marks messages that are internal team notes (not visible to customer)';
COMMENT ON COLUMN messages.responder_id IS 'Team member who sent the message (NULL if sent by customer)';