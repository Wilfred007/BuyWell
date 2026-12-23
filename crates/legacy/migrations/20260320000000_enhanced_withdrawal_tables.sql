-- Migration to support enhanced withdrawal flow: saved bank accounts and loyalty points

-- Table for saved bank accounts
CREATE TABLE IF NOT EXISTS user_saved_bank_accounts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    bank_name TEXT NOT NULL,
    bank_code TEXT NOT NULL,
    account_number TEXT NOT NULL,
    account_name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(user_id, account_number, bank_code)
);

-- Add loyalty points to users table
ALTER TABLE users ADD COLUMN IF NOT EXISTS loyalty_points BIGINT NOT NULL DEFAULT 0;

-- Index for faster lookups
CREATE INDEX IF NOT EXISTS idx_user_saved_bank_accounts_user_id ON user_saved_bank_accounts(user_id);
