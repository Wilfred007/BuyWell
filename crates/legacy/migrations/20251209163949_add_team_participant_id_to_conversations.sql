-- Add team_participant_id column to conversations table
-- This allows team members to be participants in store conversations
-- while keeping the store owner (participant2_id) as a participant
ALTER TABLE conversations
ADD COLUMN IF NOT EXISTS team_participant_id UUID REFERENCES users(id) ON DELETE SET NULL;

-- Create index for faster lookups
CREATE INDEX IF NOT EXISTS idx_conversations_team_participant 
ON conversations(team_participant_id) 
WHERE team_participant_id IS NOT NULL;

-- Add comment
COMMENT ON COLUMN conversations.team_participant_id IS 'Team member assigned to this conversation. Allows team member to participate while store owner (participant2_id) retains access.';

