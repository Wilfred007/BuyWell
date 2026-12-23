-- Create conversations table
CREATE TABLE IF NOT EXISTS conversations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    participant1_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    participant2_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_type VARCHAR(20) NOT NULL, -- 'user_to_user' or 'user_to_vendor'
    store_id UUID REFERENCES stores(id) ON DELETE SET NULL, -- For vendor conversations
    room_name VARCHAR(255), -- LiveKit room name (e.g., "chat-{conversation_id}")
    encryption_key_id UUID, -- Reference to encryption key (for key rotation)
    last_message_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    -- Ensure unique conversation between two participants (with optional store)
    UNIQUE(participant1_id, participant2_id, store_id)
);

-- Create messages table (encrypted)
CREATE TABLE IF NOT EXISTS messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    sender_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    
    -- Message content (one of these will be populated)
    encrypted_message TEXT, -- For text messages (encrypted)
    encrypted_file_data TEXT, -- For file messages (encrypted file metadata/URL)
    
    message_type VARCHAR(20) DEFAULT 'text', -- 'text', 'image', 'audio', 'video', 'file', 'document'
    
    -- File metadata (for files/audio/video)
    file_name VARCHAR(255),
    file_size BIGINT, -- Size in bytes
    mime_type VARCHAR(100), -- e.g., 'image/jpeg', 'audio/mpeg', 'video/mp4'
    file_url TEXT, -- URL to stored file (Cloudflare or similar)
    file_duration INTEGER, -- For audio/video (in seconds)
    thumbnail_url TEXT, -- For videos/images
    
    -- Encryption
    nonce VARCHAR(64) NOT NULL, -- For AES-GCM encryption
    
    -- LiveKit tracking
    livekit_stream_id VARCHAR(255), -- Track if sent via LiveKit
    
    read_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create encryption keys table (for E2E encryption)
-- Each conversation has a shared encryption key
CREATE TABLE IF NOT EXISTS conversation_encryption_keys (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    key_encrypted_for_user1 TEXT NOT NULL, -- Key encrypted with user1's public key
    key_encrypted_for_user2 TEXT NOT NULL, -- Key encrypted with user2's public key
    key_version INTEGER DEFAULT 1, -- For key rotation
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes for conversations
CREATE INDEX IF NOT EXISTS idx_conversations_participant1 ON conversations(participant1_id);
CREATE INDEX IF NOT EXISTS idx_conversations_participant2 ON conversations(participant2_id);
CREATE INDEX IF NOT EXISTS idx_conversations_store ON conversations(store_id);
CREATE INDEX IF NOT EXISTS idx_conversations_last_message_at ON conversations(last_message_at DESC);
CREATE INDEX IF NOT EXISTS idx_conversations_type ON conversations(conversation_type);

-- Create indexes for messages
CREATE INDEX IF NOT EXISTS idx_messages_conversation ON messages(conversation_id);
CREATE INDEX IF NOT EXISTS idx_messages_sender ON messages(sender_id);
CREATE INDEX IF NOT EXISTS idx_messages_created_at ON messages(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_read_at ON messages(read_at) WHERE read_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_messages_type ON messages(message_type);

-- Create composite index for conversation messages query
CREATE INDEX IF NOT EXISTS idx_messages_conversation_created ON messages(conversation_id, created_at DESC);

-- Create indexes for encryption keys
CREATE INDEX IF NOT EXISTS idx_encryption_keys_conversation ON conversation_encryption_keys(conversation_id);
CREATE INDEX IF NOT EXISTS idx_encryption_keys_version ON conversation_encryption_keys(conversation_id, key_version DESC);

-- Add foreign key constraint for encryption_key_id in conversations
ALTER TABLE conversations 
ADD CONSTRAINT fk_conversations_encryption_key 
FOREIGN KEY (encryption_key_id) 
REFERENCES conversation_encryption_keys(id) 
ON DELETE SET NULL;

