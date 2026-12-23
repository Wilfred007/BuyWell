-- Create account recovery sessions table
CREATE TABLE account_recovery_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email VARCHAR(255) NOT NULL,
    email_otp_verified BOOLEAN NOT NULL DEFAULT FALSE,
    new_phone_number VARCHAR(20),
    phone_otp_verified BOOLEAN NOT NULL DEFAULT FALSE,
    pin_id VARCHAR(255),
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
    completed BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Create index on user_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_account_recovery_sessions_user_id ON account_recovery_sessions(user_id);

-- Create index on email for faster lookups
CREATE INDEX IF NOT EXISTS idx_account_recovery_sessions_email ON account_recovery_sessions(email);

-- Create index on expires_at for cleanup queries
CREATE INDEX IF NOT EXISTS idx_account_recovery_sessions_expires_at ON account_recovery_sessions(expires_at);

-- Create trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_account_recovery_sessions_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_update_account_recovery_sessions_updated_at
    BEFORE UPDATE ON account_recovery_sessions
    FOR EACH ROW
    EXECUTE FUNCTION update_account_recovery_sessions_updated_at();