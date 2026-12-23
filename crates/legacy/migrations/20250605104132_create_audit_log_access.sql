-- Create audit log access tracking table
CREATE TABLE audit_log_access (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id),
    store_id UUID REFERENCES stores(id),
    log_ids UUID[] NOT NULL,
    access_type VARCHAR(50) NOT NULL,
    filters_applied JSONB,
    accessed_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes
CREATE INDEX IF NOT EXISTS idx_audit_log_access_user_id ON audit_log_access(user_id);
CREATE INDEX IF NOT EXISTS idx_audit_log_access_store_id ON audit_log_access(store_id);
CREATE INDEX IF NOT EXISTS idx_audit_log_access_type ON audit_log_access(access_type);
CREATE INDEX IF NOT EXISTS idx_audit_log_access_accessed_at ON audit_log_access(accessed_at);

-- Create GIN index for log_ids array
CREATE INDEX IF NOT EXISTS idx_audit_log_access_log_ids ON audit_log_access USING GIN(log_ids);