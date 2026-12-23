-- Make channel_id nullable in routing_sessions
-- channel_id is only set when call starts (RINGING state), not during PREVIEWED state

ALTER TABLE routing_sessions 
  ALTER COLUMN channel_id DROP NOT NULL;

-- channel_id can be NULL during PREVIEWED status, but required for active sessions
-- The UNIQUE constraint remains to prevent duplicate channel_ids when set

COMMENT ON COLUMN routing_sessions.channel_id IS 'LiveKit channel ID - NULL during PREVIEWED state, set when call starts';
