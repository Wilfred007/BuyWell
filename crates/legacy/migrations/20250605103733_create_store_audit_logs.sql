-- Create store audit logs table
CREATE TABLE store_audit_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id),
    action VARCHAR(100) NOT NULL,
    entity_type VARCHAR(50) NOT NULL,
    entity_id UUID,
    old_values JSONB,
    new_values JSONB,
    metadata JSONB DEFAULT '{}'::jsonb,
    ip_address INET,
    user_agent TEXT,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_store_id ON store_audit_logs(store_id);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_user_id ON store_audit_logs(user_id);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_action ON store_audit_logs(action);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_entity_type ON store_audit_logs(entity_type);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_entity_id ON store_audit_logs(entity_id);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_created_at ON store_audit_logs(created_at);

-- Create composite indexes for common queries
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_store_action ON store_audit_logs(store_id, action);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_user_action ON store_audit_logs(user_id, action);
CREATE INDEX IF NOT EXISTS idx_store_audit_logs_entity_composite ON store_audit_logs(entity_type, entity_id);