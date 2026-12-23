-- Create broadcast message deliveries table
-- Links each broadcast to the actual DM messages sent to each member
CREATE TABLE broadcast_message_deliveries (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    broadcast_message_id UUID NOT NULL REFERENCES broadcast_messages(id) ON DELETE CASCADE,
    member_user_id UUID NOT NULL REFERENCES users(id),
    dm_message_id UUID NOT NULL REFERENCES messages(id),
    UNIQUE (broadcast_message_id, member_user_id)
);

-- Index for fetching deliveries for a broadcast
CREATE INDEX idx_broadcast_deliveries_broadcast ON broadcast_message_deliveries(broadcast_message_id);

-- Index for looking up DM linkage
CREATE INDEX idx_broadcast_deliveries_dm ON broadcast_message_deliveries(dm_message_id);
