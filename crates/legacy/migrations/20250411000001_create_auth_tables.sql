-- Create users table
CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    phone_number VARCHAR(15) NOT NULL UNIQUE,
    status VARCHAR(20) NOT NULL DEFAULT 'active', -- active, inactive, blocked
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Create admins table
CREATE TABLE IF NOT EXISTS admins (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email VARCHAR(255) NOT NULL UNIQUE,
    phone_number VARCHAR(15) NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    status VARCHAR(20) NOT NULL DEFAULT 'active', -- active, inactive, blocked
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Create OTP table
CREATE TABLE IF NOT EXISTS otps (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID,
    admin_id UUID,
    phone_number VARCHAR(15) NOT NULL,
    otp_code CHAR(6) NOT NULL,
    otp_type VARCHAR(20) NOT NULL, -- user_auth, admin_auth, reset_password, etc.
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
    verified BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    CONSTRAINT fk_user FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE,
    CONSTRAINT fk_admin FOREIGN KEY(admin_id) REFERENCES admins(id) ON DELETE CASCADE,
    -- Either user_id or admin_id can be null, but not both
    CONSTRAINT check_user_or_admin CHECK (
        (user_id IS NOT NULL AND admin_id IS NULL) OR
        (user_id IS NULL AND admin_id IS NOT NULL) OR
        (user_id IS NULL AND admin_id IS NULL) -- For pre-registration OTPs
    )
);

-- Create indexes
CREATE INDEX IF NOT EXISTS idx_otps_user_id ON otps(user_id);
CREATE INDEX IF NOT EXISTS idx_otps_admin_id ON otps(admin_id);
CREATE INDEX IF NOT EXISTS idx_otps_phone_number ON otps(phone_number);
CREATE INDEX IF NOT EXISTS idx_otps_expires_at ON otps(expires_at);

-- Insert default admin
INSERT INTO admins (email, phone_number, password_hash)
VALUES (
    'iteoluwakisibello@gmail.com',
    '+2347000000000', -- Replace with actual phone number if available
    '$argon2id$v=19$m=19456,t=2,p=1$ZDgLc/j+P3q8lPZnwUWGsQ$gN34qVlNqsEDmJd30HWO6g5/CjjKQ2DveLbS92OUgCI' -- password: password@123
)
ON CONFLICT (email) DO NOTHING;