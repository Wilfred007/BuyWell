-- Create account deletion logs table to record user account deletions
CREATE TABLE account_deletion_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    deleted_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    ip_address INET,
    user_agent TEXT,
    metadata JSONB DEFAULT '{}'::jsonb,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_account_deletion_logs_user_id ON account_deletion_logs(user_id);
CREATE INDEX IF NOT EXISTS idx_account_deletion_logs_deleted_at ON account_deletion_logs(deleted_at);
CREATE INDEX IF NOT EXISTS idx_account_deletion_logs_created_at ON account_deletion_logs(created_at);




