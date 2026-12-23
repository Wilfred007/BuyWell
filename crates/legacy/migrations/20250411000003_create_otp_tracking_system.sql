-- Enhanced OTP Tracking System Migration
-- This migration adds comprehensive tracking capabilities to the existing OTP system

-- First, add tracking fields to the existing otps table
ALTER TABLE otps ADD COLUMN IF NOT EXISTS pin_id VARCHAR(255);
ALTER TABLE otps ADD COLUMN IF NOT EXISTS usage_count INTEGER DEFAULT 0;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS last_used_at TIMESTAMP WITH TIME ZONE;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS ip_address INET;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS user_agent TEXT;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS verification_attempts INTEGER DEFAULT 0;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS max_attempts INTEGER DEFAULT 3;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS is_blocked BOOLEAN DEFAULT FALSE;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS blocked_at TIMESTAMP WITH TIME ZONE;
ALTER TABLE otps ADD COLUMN IF NOT EXISTS source VARCHAR(50) DEFAULT 'default'; -- 'default', 'termii', 'manual'

-- Create comprehensive OTP usage logs table
CREATE TABLE IF NOT EXISTS otp_usage_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    otp_id UUID NOT NULL REFERENCES otps(id) ON DELETE CASCADE,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    admin_id UUID REFERENCES admins(id) ON DELETE SET NULL,
    action VARCHAR(50) NOT NULL, -- 'generated', 'sent', 'verified', 'failed_attempt', 'expired', 'blocked'
    otp_code VARCHAR(10), -- Store for audit purposes (consider encryption in production)
    phone_number VARCHAR(255),
    ip_address INET,
    user_agent TEXT,
    success BOOLEAN DEFAULT FALSE,
    error_message TEXT,
    metadata JSONB, -- Store additional context like device info, location, etc.
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Create OTP analytics summary table for quick reporting
CREATE TABLE IF NOT EXISTS otp_analytics (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    date DATE NOT NULL,
    otp_type VARCHAR(20) NOT NULL,
    total_generated INTEGER DEFAULT 0,
    total_sent INTEGER DEFAULT 0,
    total_verified INTEGER DEFAULT 0,
    total_failed_attempts INTEGER DEFAULT 0,
    total_expired INTEGER DEFAULT 0,
    total_blocked INTEGER DEFAULT 0,
    unique_users INTEGER DEFAULT 0,
    unique_phone_numbers INTEGER DEFAULT 0,
    success_rate DECIMAL(5,2) DEFAULT 0.00,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    UNIQUE(date, otp_type)
);

-- Create OTP code usage tracking table (for tracking specific default tokens)
CREATE TABLE IF NOT EXISTS otp_code_usage (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    otp_code VARCHAR(10) NOT NULL,
    usage_count INTEGER DEFAULT 0,
    last_used_at TIMESTAMP WITH TIME ZONE,
    last_used_by_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    last_used_by_admin_id UUID REFERENCES admins(id) ON DELETE SET NULL,
    last_used_phone_number VARCHAR(255),
    is_default_token BOOLEAN DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    UNIQUE(otp_code)
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_otps_pin_id ON otps(pin_id);
CREATE INDEX IF NOT EXISTS idx_otps_usage_count ON otps(usage_count);
CREATE INDEX IF NOT EXISTS idx_otps_last_used_at ON otps(last_used_at);
CREATE INDEX IF NOT EXISTS idx_otps_ip_address ON otps(ip_address);
CREATE INDEX IF NOT EXISTS idx_otps_is_blocked ON otps(is_blocked);
CREATE INDEX IF NOT EXISTS idx_otps_source ON otps(source);

CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_otp_id ON otp_usage_logs(otp_id);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_user_id ON otp_usage_logs(user_id);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_admin_id ON otp_usage_logs(admin_id);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_action ON otp_usage_logs(action);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_created_at ON otp_usage_logs(created_at);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_phone_number ON otp_usage_logs(phone_number);
CREATE INDEX IF NOT EXISTS idx_otp_usage_logs_ip_address ON otp_usage_logs(ip_address);

CREATE INDEX IF NOT EXISTS idx_otp_analytics_date ON otp_analytics(date);
CREATE INDEX IF NOT EXISTS idx_otp_analytics_otp_type ON otp_analytics(otp_type);
CREATE INDEX IF NOT EXISTS idx_otp_analytics_date_type ON otp_analytics(date, otp_type);

CREATE INDEX IF NOT EXISTS idx_otp_code_usage_otp_code ON otp_code_usage(otp_code);
CREATE INDEX IF NOT EXISTS idx_otp_code_usage_last_used_at ON otp_code_usage(last_used_at);
CREATE INDEX IF NOT EXISTS idx_otp_code_usage_is_default_token ON otp_code_usage(is_default_token);

-- Insert default OTP codes for tracking
INSERT INTO otp_code_usage (otp_code, is_default_token, usage_count) VALUES
    ('123456', TRUE, 0),
    ('111111', TRUE, 0),
    ('222222', TRUE, 0),
    ('333333', TRUE, 0),
    ('444444', TRUE, 0),
    ('555555', TRUE, 0),
    ('666666', TRUE, 0),
    ('777777', TRUE, 0),
    ('888888', TRUE, 0),
    ('999999', TRUE, 0),
    ('000000', TRUE, 0)
ON CONFLICT (otp_code) DO NOTHING;

-- Create function to automatically update analytics
CREATE OR REPLACE FUNCTION update_otp_analytics()
RETURNS TRIGGER AS $$
BEGIN
    -- Update daily analytics when OTP usage logs are inserted
    INSERT INTO otp_analytics (date, otp_type, total_generated, total_sent, total_verified, total_failed_attempts, total_expired, total_blocked)
    SELECT 
        DATE(NEW.created_at),
        (SELECT otp_type FROM otps WHERE id = NEW.otp_id),
        CASE WHEN NEW.action = 'generated' THEN 1 ELSE 0 END,
        CASE WHEN NEW.action = 'sent' THEN 1 ELSE 0 END,
        CASE WHEN NEW.action = 'verified' THEN 1 ELSE 0 END,
        CASE WHEN NEW.action = 'failed_attempt' THEN 1 ELSE 0 END,
        CASE WHEN NEW.action = 'expired' THEN 1 ELSE 0 END,
        CASE WHEN NEW.action = 'blocked' THEN 1 ELSE 0 END
    ON CONFLICT (date, otp_type) DO UPDATE SET
        total_generated = otp_analytics.total_generated + EXCLUDED.total_generated,
        total_sent = otp_analytics.total_sent + EXCLUDED.total_sent,
        total_verified = otp_analytics.total_verified + EXCLUDED.total_verified,
        total_failed_attempts = otp_analytics.total_failed_attempts + EXCLUDED.total_failed_attempts,
        total_expired = otp_analytics.total_expired + EXCLUDED.total_expired,
        total_blocked = otp_analytics.total_blocked + EXCLUDED.total_blocked,
        updated_at = NOW();
    
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Create trigger for automatic analytics updates
CREATE TRIGGER trigger_update_otp_analytics
    AFTER INSERT ON otp_usage_logs
    FOR EACH ROW
    EXECUTE FUNCTION update_otp_analytics();

-- Add comments for documentation
COMMENT ON TABLE otp_usage_logs IS 'Comprehensive audit log for all OTP-related actions and events';
COMMENT ON TABLE otp_analytics IS 'Daily aggregated analytics for OTP usage patterns and success rates';
COMMENT ON TABLE otp_code_usage IS 'Tracks usage statistics for specific OTP codes, especially default tokens';

COMMENT ON COLUMN otps.pin_id IS 'External reference ID from OTP providers like Termii';
COMMENT ON COLUMN otps.usage_count IS 'Number of times this OTP has been used for verification attempts';
COMMENT ON COLUMN otps.verification_attempts IS 'Number of verification attempts made for this OTP';
COMMENT ON COLUMN otps.max_attempts IS 'Maximum allowed verification attempts before blocking';
COMMENT ON COLUMN otps.is_blocked IS 'Whether this OTP is blocked due to too many failed attempts';
COMMENT ON COLUMN otps.source IS 'Source of OTP generation: default, termii, manual, etc.';