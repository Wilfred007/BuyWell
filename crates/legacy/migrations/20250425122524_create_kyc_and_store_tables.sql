-- Create enum for KYC status
CREATE TYPE kyc_status AS ENUM ('Pending', 'Verified', 'Failed');

-- Create enum for store type
CREATE TYPE store_type AS ENUM ('Product', 'Service');

-- Create KYC verification table
CREATE TABLE kyc_verifications (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id),
    identifier_type VARCHAR(50) NOT NULL, -- 'BVN', 'NIN', etc.
    identifier_hash VARCHAR(255) NOT NULL,
    status kyc_status NOT NULL DEFAULT 'Pending',
    verification_data JSONB,
    verified_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(user_id, identifier_type)
);

-- Create index on user_id for faster lookups
CREATE INDEX IF NOT EXISTS kyc_verifications_user_id_idx ON kyc_verifications(user_id);

-- Create stores table
CREATE TABLE stores (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id UUID NOT NULL REFERENCES users(id),
    name VARCHAR(255) NOT NULL,
    description TEXT NOT NULL,
    logo_url VARCHAR(512) NOT NULL,
    banner_url VARCHAR(512) NOT NULL,
    contact_email VARCHAR(255) NOT NULL,
    store_type store_type NOT NULL,
    location VARCHAR(255) NOT NULL,
    address TEXT NOT NULL,
    settings JSONB,
    status VARCHAR(20) NOT NULL DEFAULT 'active',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create index on owner_id for faster lookups
CREATE INDEX IF NOT EXISTS stores_owner_id_idx ON stores(owner_id);