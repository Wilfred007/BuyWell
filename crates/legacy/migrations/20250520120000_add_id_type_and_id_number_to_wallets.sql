-- Add id_type and id_number columns to wallets table
ALTER TABLE wallets
ADD COLUMN IF NOT EXISTS id_type VARCHAR(20),
ADD COLUMN IF NOT EXISTS id_number VARCHAR(30);
