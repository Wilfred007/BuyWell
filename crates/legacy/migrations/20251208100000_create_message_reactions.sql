-- Add message reactions table for emoji reactions to messages
-- Migration: 20251208100000_create_message_reactions.sql

CREATE TABLE IF NOT EXISTS message_reactions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    message_id UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    reaction TEXT NOT NULL, -- Emoji as unicode string (e.g., "❤️", "👍", "😂")
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    -- One reaction type per user per message
    UNIQUE(message_id, user_id, reaction)
);

-- Indexes for performance
CREATE INDEX IF NOT EXISTS idx_message_reactions_message ON message_reactions(message_id);
CREATE INDEX IF NOT EXISTS idx_message_reactions_user ON message_reactions(user_id);
CREATE INDEX IF NOT EXISTS idx_message_reactions_created ON message_reactions(created_at DESC);

-- Index for counting reactions by type
CREATE INDEX IF NOT EXISTS idx_message_reactions_message_reaction ON message_reactions(message_id, reaction);
